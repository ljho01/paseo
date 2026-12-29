//! Takes out of a terminal's output what [`super`] handles, and leaves the rest
//! as it is for the library.

use std::borrow::Cow;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// Longer sequences are dropped.
pub(super) const BODY_LIMIT: usize = 32 * 1024 * 1024 / 3 * 4;

/// The most that is held back to see what a sequence is. All that matter are
/// known by then.
const HEAD_LIMIT: usize = 32;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Piece<'a> {
    Output(Cow<'a, [u8]>),
    Request(Request),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Request {
    /// `ESC P … q …`, with the numbers before and what comes after the `q`.
    Sixel { parameters: Vec<u32>, data: Vec<u8> },
    /// `OSC 1337 ; …`.
    Iterm { command: Command, data: Vec<u8> },
    /// `ESC _ G …`, with a PNG file or a part of one. The library handles the others.
    Kitty { data: Vec<u8> },
    /// XTSMGRAPHICS, `CSI ? … S`.
    GraphicsAttributes(Vec<u32>),
    /// XTWINOPS, `CSI … t`.
    WindowSize(Vec<u32>),
}

/// What iTerm2's protocol can ask for that concerns images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    File,
    MultipartFile,
    FilePart,
    FileEnd,
    ReportCellSize,
}

const COMMANDS: [(&[u8], Command); 5] = [
    (b"1337;File=", Command::File),
    (b"1337;MultipartFile=", Command::MultipartFile),
    (b"1337;FilePart=", Command::FilePart),
    (b"1337;FileEnd", Command::FileEnd),
    (b"1337;ReportCellSize", Command::ReportCellSize),
];

#[derive(Default)]
pub(super) struct Scanner {
    /// What the output so far ends with, when that may become a request.
    head: Vec<u8>,
    /// The request whose end has not come yet.
    open: Option<Open>,
    /// More of a file is to come in the next [`Request::Kitty`].
    is_in_file: bool,
}

struct Open {
    request: Request,
    overlong: bool,
}

/// What the bytes from an `ESC` on are.
enum Head {
    Other,
    /// More bytes will tell.
    Undecided,
    /// The first `length` bytes start a request, whose data follows.
    Start {
        request: Request,
        length: usize,
    },
    /// The first `length` bytes are a whole one.
    Whole {
        request: Request,
        length: usize,
    },
}

impl Scanner {
    /// The next piece of `output`, which is taken off its front. `None` when all
    /// of it has been.
    pub fn next<'a>(&mut self, output: &mut &'a [u8]) -> Option<Piece<'a>> {
        loop {
            if self.open.is_some() {
                match self.read_data(output)? {
                    Some(request) => return Some(Piece::Request(request)),
                    None => continue,
                }
            }
            if !self.head.is_empty() {
                match self.read_head(output)? {
                    Some(piece) => return Some(piece),
                    None => continue,
                }
            }
            if output.is_empty() {
                return None;
            }
            let (at, head) = find(output, self.is_in_file);
            if at > 0 {
                let (before, rest) = output.split_at(at);
                *output = rest;
                return Some(Piece::Output(before.into()));
            }
            match head {
                Head::Other => {}
                Head::Undecided => {
                    self.head = output.to_vec();
                    *output = &[];
                }
                Head::Start { request, length } => {
                    *output = &output[length..];
                    self.open(request);
                }
                Head::Whole { request, length } => {
                    *output = &output[length..];
                    return Some(Piece::Request(request));
                }
            }
        }
    }

    /// Goes on with the head that earlier output ended with. `None` when `output`
    /// is used up.
    fn read_head<'a>(&mut self, output: &mut &'a [u8]) -> Option<Option<Piece<'a>>> {
        loop {
            let (&byte, rest) = output.split_first()?;
            self.head.push(byte);
            match Head::of(&self.head, self.is_in_file) {
                Head::Undecided => *output = rest,
                // The byte may start something itself.
                Head::Other => {
                    self.head.pop();
                    let head = std::mem::take(&mut self.head);
                    return Some(Some(Piece::Output(head.into())));
                }
                Head::Start { request, .. } => {
                    *output = rest;
                    self.head.clear();
                    self.open(request);
                    return Some(None);
                }
                Head::Whole { request, .. } => {
                    *output = rest;
                    self.head.clear();
                    return Some(Some(Piece::Request(request)));
                }
            }
        }
    }

    fn open(&mut self, request: Request) {
        self.open = Some(Open {
            request,
            overlong: false,
        });
    }

    /// Goes on with the open request. `None` when `output` is used up, and
    /// `Some(None)` when the request came to nothing.
    fn read_data(&mut self, output: &mut &[u8]) -> Option<Option<Request>> {
        let open = self.open.as_mut()?;
        let (data, ends_with_bell) = match &mut open.request {
            Request::Iterm { data, .. } => (data, true),
            Request::Sixel { data, .. } | Request::Kitty { data } => (data, false),
            Request::GraphicsAttributes(_) | Request::WindowSize(_) => unreachable!("have no data"),
        };
        let is_end = |byte: &u8| matches!(*byte, ESC | CAN | SUB) || ends_with_bell && *byte == BEL;
        let end = output.iter().position(is_end);
        let (more, rest) = output.split_at(end.unwrap_or(output.len()));
        *output = rest;
        open.overlong |= data.len() + more.len() > BODY_LIMIT;
        if open.overlong {
            *data = Vec::new();
        } else {
            data.extend_from_slice(more);
        }
        let last = *rest.first()?;
        // An ESC is also where the next sequence starts, or the rest of this
        // one's end, which means nothing on its own.
        if last != ESC {
            *output = &rest[1..];
        }
        let open = self.open.take()?;
        let cancelled = open.overlong || matches!(last, CAN | SUB);
        if let Request::Kitty { data } = &open.request {
            self.is_in_file = !cancelled && kitty_has(data, b"m=1");
        }
        Some((!cancelled).then_some(open.request))
    }
}

/// Where in `output` the first request may start, and what is there. Without one
/// that is the end.
fn find(output: &[u8], is_in_file: bool) -> (usize, Head) {
    for at in memchr::memchr_iter(ESC, output) {
        match Head::of(&output[at..], is_in_file) {
            Head::Other => {}
            head => return (at, head),
        }
    }
    (output.len(), Head::Other)
}

impl Head {
    /// `bytes` start with an `ESC`.
    fn of(bytes: &[u8], is_in_file: bool) -> Head {
        let head = &bytes[..bytes.len().min(HEAD_LIMIT)];
        let decided = match head {
            [_] => None,
            [_, b'P', rest @ ..] => numbers(rest).map(|(parameters, last)| match last {
                b'q' => Head::Start {
                    request: Request::Sixel {
                        parameters: parse(parameters),
                        data: Vec::new(),
                    },
                    length: 2 + parameters.len() + 1,
                },
                _ => Head::Other,
            }),
            [_, b'[', b'?', rest @ ..] => numbers(rest).map(|(parameters, last)| match last {
                b'S' => Head::Whole {
                    request: Request::GraphicsAttributes(parse(parameters)),
                    length: 3 + parameters.len() + 1,
                },
                _ => Head::Other,
            }),
            [_, b'[', rest @ ..] => numbers(rest).map(|(parameters, last)| match last {
                b't' if matches!(parse(parameters)[0], 14 | 16 | 18) => Head::Whole {
                    request: Request::WindowSize(parse(parameters)),
                    length: 2 + parameters.len() + 1,
                },
                _ => Head::Other,
            }),
            [_, b']', rest @ ..] => {
                let named = |(name, _): &&(&[u8], Command)| rest.starts_with(name);
                match COMMANDS.iter().find(named) {
                    Some((name, command)) => Some(Head::Start {
                        request: Request::Iterm {
                            command: *command,
                            data: Vec::new(),
                        },
                        length: 2 + name.len(),
                    }),
                    None => {
                        let maybe = COMMANDS.iter().any(|(name, _)| name.starts_with(rest));
                        (!maybe).then_some(Head::Other)
                    }
                }
            }
            [_, b'_'] => None,
            [_, b'_', b'G', ..] if is_in_file => Some(Head::Start {
                request: Request::Kitty { data: Vec::new() },
                length: 3,
            }),
            [_, b'_', b'G', rest @ ..] => match kitty_png(rest) {
                Some(length) => Some(Head::Start {
                    request: Request::Kitty {
                        data: rest[..length].into(),
                    },
                    length: 3 + length,
                }),
                None => {
                    let maybe = !rest.iter().any(|byte| matches!(byte, b';' | &ESC));
                    (!maybe).then_some(Head::Other)
                }
            },
            _ => Some(Head::Other),
        };
        decided.unwrap_or(if bytes.len() < HEAD_LIMIT {
            Head::Undecided
        } else {
            Head::Other
        })
    }
}

/// Whether the command of a Kitty sequence, which is before its data, has `field`.
pub(super) fn kitty_has(data: &[u8], field: &[u8]) -> bool {
    let command = data.split(|byte| *byte == b';').next().unwrap_or_default();
    command.split(|byte| *byte == b',').any(|it| it == field)
}

/// Where in `data` a Kitty command has said that a PNG file follows.
fn kitty_png(data: &[u8]) -> Option<usize> {
    const FORMAT: &[u8] = b"f=100";
    let command = data.split(|byte| *byte == b';').next()?;
    let at = memchr::memmem::find(command, FORMAT)?;
    let starts_field = at == 0 || command[at - 1] == b',';
    starts_field.then_some(at + FORMAT.len())
}

/// The numbers that a control sequence starts with, and the byte after them.
/// `None` if that byte is still to come.
fn numbers(bytes: &[u8]) -> Option<(&[u8], u8)> {
    let is_number = |byte: &u8| byte.is_ascii_digit() || *byte == b';';
    let length = bytes.iter().position(|byte| !is_number(byte))?;
    Some((&bytes[..length], bytes[length]))
}

/// A number left out is zero.
fn parse(numbers: &[u8]) -> Vec<u32> {
    let parse = |digits: &[u8]| {
        digits.iter().fold(0u32, |number, digit| {
            number
                .saturating_mul(10)
                .saturating_add(u32::from(digit - b'0'))
        })
    };
    numbers.split(|byte| *byte == b';').map(parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `chunks` hold for the library, and the requests among it.
    fn scan(chunks: &[&[u8]]) -> (String, Vec<Request>) {
        let mut scanner = Scanner::default();
        let mut output = Vec::new();
        let mut requests = Vec::new();
        for mut chunk in chunks.iter().copied() {
            while let Some(piece) = scanner.next(&mut chunk) {
                match piece {
                    Piece::Output(bytes) => output.extend_from_slice(&bytes),
                    Piece::Request(request) => requests.push(request),
                }
            }
        }
        (String::from_utf8(output).unwrap(), requests)
    }

    fn sixel(parameters: &[u32], data: &str) -> Request {
        Request::Sixel {
            parameters: parameters.into(),
            data: data.into(),
        }
    }

    fn iterm(command: Command, data: &str) -> Request {
        Request::Iterm {
            command,
            data: data.into(),
        }
    }

    #[test]
    fn requests_are_taken_out_wherever_the_output_is_cut() {
        let output = "a\x1b[1mb\x1bP0;1q#0~-~\x1b\\c\x1b]1337;File=inline=1:QUJD\x07d\
            \x1b[?2;1S\x1b[14t\x1b]0;title\x07\x1b[?25hé\x1b]1337;FileEnd\x1b\\!";
        let expected = (
            "a\x1b[1mb\x1b\\cd\x1b]0;title\x07\x1b[?25hé\x1b\\!".to_owned(),
            vec![
                sixel(&[0, 1], "#0~-~"),
                iterm(Command::File, "inline=1:QUJD"),
                Request::GraphicsAttributes(vec![2, 1]),
                Request::WindowSize(vec![14]),
                iterm(Command::FileEnd, ""),
            ],
        );
        assert_eq!(scan(&[output.as_bytes()]), expected);
        for size in 1..20 {
            let chunks: Vec<_> = output.as_bytes().chunks(size).collect();
            assert_eq!(scan(&chunks), expected, "{size}");
        }
    }

    #[test]
    fn everything_else_is_left_alone() {
        for output in [
            // Requests for the state of a setting and for terminfo.
            "\x1bP$qm\x1b\\\x1bP+q544e\x1b\\",
            "\x1b[22;0t\x1b[8;24;80t\x1b[S\x1b[3S\x1b[?1049h",
            "\x1b]1337;CurrentDir=/tmp\x07\x1b]133;A\x07\x1b]8;;http://a\x07",
            "\x1b_Ga=T;AAAA\x1b\\",
            "\x1b_Gm=1;AAAA\x1b\\\x1b_Ga=T,f=32,if=100;AAAA\x1b\\\x1b_X\x1b\\",
            "\x1b\x1b\x1b[31m\x1b",
        ] {
            let whole = format!("{output}.");
            assert_eq!(scan(&[whole.as_bytes()]), (whole.clone(), vec![]));
            let bytes: Vec<_> = whole.as_bytes().chunks(1).collect();
            assert_eq!(scan(&bytes), (whole.clone(), vec![]));
        }
    }

    #[test]
    fn a_png_in_the_kitty_protocol_is_taken_out_with_all_its_parts() {
        let kitty = |data: &str| Request::Kitty { data: data.into() };
        let output = "a\x1b_Ga=T,f=100,m=1;AB\x1b\\b\x1b_Gm=1;CD\x1b\\\x1b_Gm=0;E=\x1b\\c\
            \x1b_Gm=0;FF\x1b\\";
        let expected = (
            "a\x1b\\b\x1b\\\x1b\\c\x1b_Gm=0;FF\x1b\\".to_owned(),
            vec![kitty("a=T,f=100,m=1;AB"), kitty("m=1;CD"), kitty("m=0;E=")],
        );
        for size in 1..60 {
            let chunks: Vec<_> = output.as_bytes().chunks(size).collect();
            assert_eq!(scan(&chunks), expected, "{size}");
        }
    }

    #[test]
    fn a_cancelled_request_is_none() {
        assert_eq!(scan(&[b"\x1bPq~~\x18a"]), ("a".into(), vec![]));
        assert_eq!(scan(&[b"\x1b]1337;File=\x1aa"]), ("a".into(), vec![]));
        // Any other sequence ends one.
        let (output, requests) = scan(&[b"\x1bPq~~\x1b[31ma"]);
        assert_eq!(
            (output.as_str(), requests),
            ("\x1b[31ma", vec![sixel(&[0], "~~")])
        );
    }
}
