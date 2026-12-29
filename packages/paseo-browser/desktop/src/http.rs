//! Gives the servers of a remote host the real names of their loopback addresses,
//! and the pages the aliases, in the headers of plain HTTP. See `loopback`.

use std::collections::VecDeque;

use crate::loopback;

/// No server takes a head this large, so this is something else.
const LARGEST_HEAD: usize = 1024 * 1024;

enum State {
    /// Collects a head up to its empty line.
    Head(Vec<u8>),
    Body(u64),
    /// Collects the line with the size of the next chunk.
    ChunkSize(Vec<u8>),
    Chunk(u64),
    /// The lines after the last chunk. Holds the length of the current one.
    Trailer(usize),
    /// The rest is not for this to read.
    Raw,
}

fn head() -> State {
    State::Head(Vec::new())
}

/// The bytes one way over a connection.
struct Direction(State);

impl Direction {
    /// Passes `input` on. `change` rewrites a head and says what comes after it.
    fn pass(
        &mut self,
        mut input: &[u8],
        output: &mut Vec<u8>,
        mut change: impl FnMut(&[u8], &mut Vec<u8>) -> State,
    ) {
        while !input.is_empty() {
            let next = match &mut self.0 {
                State::Raw => {
                    output.extend_from_slice(input);
                    return;
                }
                State::Head(bytes) => {
                    let searched = bytes.len().saturating_sub(3);
                    let before = bytes.len();
                    bytes.extend_from_slice(input);
                    let end = bytes[searched..]
                        .windows(4)
                        .position(|window| window == b"\r\n\r\n")
                        .map(|at| searched + at + 4);
                    let Some(end) = end else {
                        if bytes.len() > LARGEST_HEAD {
                            output.append(bytes);
                            self.0 = State::Raw;
                        }
                        return;
                    };
                    input = &input[end - before..];
                    change(&bytes[..end], output)
                }
                State::Body(left) | State::Chunk(left) => {
                    let taken = input
                        .len()
                        .min(usize::try_from(*left).unwrap_or(usize::MAX));
                    output.extend_from_slice(&input[..taken]);
                    input = &input[taken..];
                    *left -= taken as u64;
                    if *left > 0 {
                        return;
                    }
                    if matches!(self.0, State::Body(_)) {
                        head()
                    } else {
                        State::ChunkSize(Vec::new())
                    }
                }
                State::ChunkSize(line) => {
                    let end = input.iter().position(|&byte| byte == b'\n');
                    let taken = end.map_or(input.len(), |end| end + 1);
                    output.extend_from_slice(&input[..taken]);
                    line.extend_from_slice(&input[..taken]);
                    input = &input[taken..];
                    if end.is_none() {
                        return;
                    }
                    match chunk_size(line) {
                        Some(0) => State::Trailer(0),
                        // The chunk ends with a line break.
                        Some(size) => State::Chunk(size.saturating_add(2)),
                        None => State::Raw,
                    }
                }
                State::Trailer(length) => {
                    let byte = input[0];
                    output.push(byte);
                    input = &input[1..];
                    match byte {
                        b'\n' if *length == 0 => head(),
                        b'\n' => State::Trailer(0),
                        b'\r' => continue,
                        _ => State::Trailer(*length + 1),
                    }
                }
            };
            self.0 = next;
        }
    }

    /// What is held back, for a connection that ends in the middle of a head.
    fn rest(&mut self) -> Vec<u8> {
        match std::mem::replace(&mut self.0, State::Raw) {
            State::Head(bytes) => bytes,
            _ => Vec::new(),
        }
    }
}

fn chunk_size(line: &[u8]) -> Option<u64> {
    let line = std::str::from_utf8(line).ok()?;
    let size = line.split(';').next()?.trim();
    u64::from_str_radix(size, 16).ok()
}

/// What a head says of the body after it.
#[derive(Default)]
struct Body {
    length: Option<u64>,
    chunked: bool,
}

impl Body {
    fn state(&self) -> Option<State> {
        if self.chunked {
            Some(State::ChunkSize(Vec::new()))
        } else {
            match self.length? {
                0 => Some(head()),
                length => Some(State::Body(length)),
            }
        }
    }
}

/// Writes the head to `output` with the values that `change` gives for the
/// headers, whose names it gets in lower case. An empty value leaves one out.
fn rewrite(
    head: &[u8],
    output: &mut Vec<u8>,
    change: impl Fn(&str, &str) -> Option<String>,
) -> Body {
    let mut body = Body::default();
    for line in head.split_inclusive(|&byte| byte == b'\n') {
        let header = std::str::from_utf8(line)
            .ok()
            .and_then(|line| line.trim_end().split_once(':'))
            .filter(|(name, _)| !name.is_empty() && !name.contains([' ', '\t']));
        let Some((name, value)) = header else {
            output.extend_from_slice(line);
            continue;
        };
        let (key, value) = (name.to_ascii_lowercase(), value.trim());
        match key.as_str() {
            "content-length" => body.length = value.parse().ok(),
            "transfer-encoding" => {
                body.chunked = value.to_ascii_lowercase().ends_with("chunked");
            }
            _ => {}
        }
        match change(&key, value) {
            Some(value) => output.extend_from_slice(format!("{name}: {value}\r\n").as_bytes()),
            None => output.extend_from_slice(line),
        }
    }
    body
}

fn changed(value: &str, change: impl Fn(&str) -> String) -> Option<String> {
    Some(change(value)).filter(|changed| changed != value)
}

fn request_header(name: &str, value: &str) -> Option<String> {
    match name {
        "host" => loopback::real_host_and_port(value),
        "origin" | "referer" => changed(value, loopback::real),
        _ => None,
    }
}

fn response_header(name: &str, value: &str) -> Option<String> {
    match name {
        "location" | "content-location" | "access-control-allow-origin" => {
            changed(value, loopback::aliased)
        }
        "content-security-policy" | "content-security-policy-report-only" => {
            changed(value, loopback::policy_with_aliases)
        }
        "set-cookie" => without_loopback_domain(value),
        _ => None,
    }
}

/// A cookie for the domain `localhost` is one for the host that sets it.
fn without_loopback_domain(cookie: &str) -> Option<String> {
    let is_loopback_domain = |part: &&str| {
        part.split_once('=').is_some_and(|(name, domain)| {
            let domain = domain.trim().trim_start_matches('.');
            name.trim().eq_ignore_ascii_case("domain")
                && loopback::is_loopback(&format!("http://{domain}"))
        })
    };
    let parts: Vec<_> = cookie.split(';').collect();
    let kept: Vec<_> = parts
        .iter()
        .copied()
        .filter(|part| !is_loopback_domain(part))
        .collect();
    (kept.len() < parts.len()).then(|| kept.join(";"))
}

/// What a response needs to know of its request.
#[derive(Default)]
struct Asked {
    is_head: bool,
    /// The origin of the page, if this is its own server. The content rules make a
    /// request to `localhost` one to another server, which would have to allow it.
    own_origin: Option<String>,
}

impl Asked {
    fn new(request: &[u8]) -> Self {
        let origin = header(request, "origin").and_then(|origin| origin.strip_prefix("http://"));
        Asked {
            is_head: request.starts_with(b"HEAD "),
            own_origin: origin
                .filter(|&origin| header(request, "host") == Some(origin))
                .map(|origin| format!("http://{origin}")),
        }
    }
}

fn header<'a>(head: &'a [u8], name: &str) -> Option<&'a str> {
    let head = std::str::from_utf8(head).ok()?;
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then(|| value.trim()))
}

/// The requests and responses of one connection.
pub struct Exchange {
    requests: Direction,
    responses: Direction,
    /// The requests without a response so far.
    asked: VecDeque<Asked>,
    has_begun: bool,
}

impl Exchange {
    pub fn new() -> Self {
        Exchange {
            requests: Direction(head()),
            responses: Direction(head()),
            asked: VecDeque::new(),
            has_begun: false,
        }
    }

    fn stop_reading(&mut self) {
        self.requests.0 = State::Raw;
        self.responses.0 = State::Raw;
    }

    pub fn request(&mut self, input: &[u8]) -> Vec<u8> {
        let mut output = Vec::with_capacity(input.len() + 64);
        let Some(first) = input.first() else {
            return output;
        };
        // TLS, or HTTP/2, which begins with a request of its own.
        if !std::mem::replace(&mut self.has_begun, true)
            && (!first.is_ascii_uppercase() || input.starts_with(b"PRI "))
        {
            self.stop_reading();
        }
        let asked = &mut self.asked;
        self.requests.pass(input, &mut output, |request, output| {
            asked.push_back(Asked::new(request));
            let body = rewrite(request, output, request_header);
            body.state().unwrap_or_else(head)
        });
        output
    }

    pub fn response(&mut self, input: &[u8]) -> Vec<u8> {
        let mut output = Vec::with_capacity(input.len() + 64);
        let asked = &mut self.asked;
        let mut switches = false;
        self.responses.pass(input, &mut output, |response, output| {
            let status = response
                .strip_prefix(b"HTTP/1.")
                .and_then(|line| line.get(2..5))
                .and_then(|status| std::str::from_utf8(status).ok())
                .and_then(|status| status.parse::<u16>().ok());
            let Some(status) = status else {
                output.extend_from_slice(response);
                return State::Raw;
            };
            let body = rewrite(response, output, response_header);
            let asked = if (100..200).contains(&status) {
                Asked::default()
            } else {
                asked.pop_front().unwrap_or_default()
            };
            if let Some(origin) = asked.own_origin {
                if header(response, "access-control-allow-origin").is_none() {
                    output.truncate(output.len() - 2);
                    let allowed = format!(
                        "Access-Control-Allow-Origin: {origin}\r\n\
                         Access-Control-Allow-Credentials: true\r\n\r\n"
                    );
                    output.extend_from_slice(allowed.as_bytes());
                }
            }
            match status {
                101 => {
                    switches = true;
                    State::Raw
                }
                100..=199 => head(),
                _ if asked.is_head => head(),
                204 | 304 => head(),
                _ => body.state().unwrap_or(State::Raw),
            }
        });
        if switches {
            self.stop_reading();
        }
        output
    }

    /// The end of a request that the page broke off.
    pub fn end_of_requests(&mut self) -> Vec<u8> {
        self.requests.rest()
    }

    pub fn end_of_responses(&mut self) -> Vec<u8> {
        self.responses.rest()
    }
}

#[cfg(test)]
mod tests {
    use super::Exchange;

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    /// The same bytes in pieces of every size give the same result.
    fn in_pieces(
        input: &str,
        pass: impl Fn(&mut Exchange, &[u8]) -> Vec<u8>,
        before: &str,
    ) -> String {
        let run = |size: usize| {
            let mut exchange = Exchange::new();
            exchange.request(before.as_bytes());
            let mut output = Vec::new();
            for piece in input.as_bytes().chunks(size) {
                output.extend(pass(&mut exchange, piece));
            }
            text(output)
        };
        let whole = run(input.len());
        for size in 1..input.len() {
            assert_eq!(run(size), whole, "in pieces of {size}");
        }
        whole
    }

    #[test]
    fn a_server_gets_requests_for_its_own_name() {
        let request = "POST /a?u=http://paseo-loopback.localhost HTTP/1.1\r\n\
             Host: paseo-loopback.localhost:3000\r\n\
             origin: http://paseo-loopback.localhost:3000\r\n\
             Referer: http://paseo-loopback-127-0-0-1.localhost/x\r\n\
             Content-Length: 41\r\n\r\n\
             Host: paseo-loopback.localhost:3000\r\n\r\n\r\n\
             GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
        assert_eq!(
            in_pieces(request, Exchange::request, ""),
            "POST /a?u=http://paseo-loopback.localhost HTTP/1.1\r\n\
             Host: localhost:3000\r\n\
             origin: http://localhost:3000\r\n\
             Referer: http://127.0.0.1/x\r\n\
             Content-Length: 41\r\n\r\n\
             Host: paseo-loopback.localhost:3000\r\n\r\n\r\n\
             GET / HTTP/1.1\r\nHost: example.com\r\n\r\n"
        );
    }

    #[test]
    fn a_page_gets_responses_for_the_alias() {
        let response = "HTTP/1.1 100 Continue\r\n\r\n\
             HTTP/1.1 302 Found\r\nLocation: http://localhost:3000/b\r\n\
             Access-Control-Allow-Origin: http://127.0.0.1:1\r\n\
             Set-Cookie: a=1; Domain=localhost; Path=/\r\n\
             Set-Cookie: b=1; Domain=example.com\r\n\
             Transfer-Encoding: chunked\r\n\r\n\
             1a;x=y\r\nLocation: http://localhost\r\n\r\n0\r\nX-End: 1\r\n\r\n\
             HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n\
             HTTP/1.1 200 OK\r\nLocation: /c\r\n\r\nLocation: http://localhost/\r\n\r\n";
        assert_eq!(
            in_pieces(response, Exchange::response, "GET / HTTP/1.1\r\n\r\n"),
            "HTTP/1.1 100 Continue\r\n\r\n\
             HTTP/1.1 302 Found\r\nLocation: http://paseo-loopback.localhost:3000/b\r\n\
             Access-Control-Allow-Origin: http://paseo-loopback-127-0-0-1.localhost:1\r\n\
             Set-Cookie: a=1; Path=/\r\n\
             Set-Cookie: b=1; Domain=example.com\r\n\
             Transfer-Encoding: chunked\r\n\r\n\
             1a;x=y\r\nLocation: http://localhost\r\n\r\n0\r\nX-End: 1\r\n\r\n\
             HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n\
             HTTP/1.1 200 OK\r\nLocation: /c\r\n\r\nLocation: http://localhost/\r\n\r\n"
        );
    }

    #[test]
    fn a_page_reads_what_its_own_server_answers() {
        let host = "paseo-loopback.localhost:3000";
        let ask =
            |origin: &str| format!("GET / HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\n\r\n");
        let answer = "HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\na";
        assert_eq!(
            in_pieces(answer, Exchange::response, &ask(&format!("http://{host}"))),
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nAccess-Control-Allow-Origin: http://{host}\r\n\
                 Access-Control-Allow-Credentials: true\r\n\r\na"
            )
        );
        let other = ask("http://paseo-loopback.localhost:4000");
        assert_eq!(in_pieces(answer, Exchange::response, &other), answer);
    }

    #[test]
    fn the_response_to_head_has_no_body() {
        let mut exchange = Exchange::new();
        exchange.request(b"HEAD / HTTP/1.1\r\n\r\nGET / HTTP/1.1\r\n\r\n");
        exchange.response(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n");
        assert_eq!(
            text(exchange.response(b"HTTP/1.1 302 Found\r\nLocation: http://localhost/\r\n\r\n")),
            "HTTP/1.1 302 Found\r\nLocation: http://paseo-loopback.localhost/\r\n\r\n"
        );
    }

    #[test]
    fn web_sockets_and_tls_pass_unread() {
        let mut exchange = Exchange::new();
        exchange.request(b"GET /ws HTTP/1.1\r\nUpgrade: websocket\r\n\r\n");
        let answer = b"HTTP/1.1 101 Switching Protocols\r\n\r\nHTTP/1.1 200 OK\r\nLoc";
        assert_eq!(exchange.response(answer), answer);
        assert_eq!(exchange.request(b"\x81\x02hi"), b"\x81\x02hi");
        assert_eq!(exchange.response(b"\x81\x02hi"), b"\x81\x02hi");

        let mut exchange = Exchange::new();
        assert_eq!(exchange.request(b"\x16\x03\x01"), b"\x16\x03\x01");
        assert_eq!(exchange.response(b"\x16\x03\x03"), b"\x16\x03\x03");
    }

    #[test]
    fn a_broken_off_head_still_arrives() {
        let mut exchange = Exchange::new();
        assert_eq!(exchange.request(b"GET / HT"), b"");
        assert_eq!(exchange.end_of_requests(), b"GET / HT");
        assert_eq!(exchange.end_of_responses(), b"");
    }
}
