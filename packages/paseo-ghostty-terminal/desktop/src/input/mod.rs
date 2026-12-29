//! Turns what the user did into the bytes to send the program. Clipboard and
//! delivery are the caller's.

mod cursor;
mod keys;
mod pointer;
mod wheel;

#[cfg(test)]
mod tests;

use gpui::{Keystroke, Modifiers, Pixels, Point, ScrollDelta, Size};
use paseo_ghostty_vt::{
    Error, Key, KeyAction, KeyEncoder, KeyEvent, Mods, MouseAction, MouseEncoder, MouseEvent,
    MouseTracking, Terminal, WheelDirection,
};
use rn_gpui_module::{log_error, ModuleError};

use crate::session::{TerminalSession, Wheeled};
use keys::{is_app_shortcut, physical_key, PhysicalKey};
pub use keys::{AppShortcut, Intent, Platform, INTERRUPT};
pub use pointer::{select_word, Action, Mouse};
use pointer::{GridPointer, Held};
use wheel::{Turned, WheelAccumulator};

/// One wheel or trackpad event over the grid.
#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    /// In pixels of the window, or in lines.
    pub delta: ScrollDelta,
    /// Pixels of the window per one of the grid.
    pub zoom: f32,
    pub modifiers: Modifiers,
    /// From the top left of the grid.
    pub position: Point<Pixels>,
    pub cell: Size<Pixels>,
    /// Device pixels per logical one.
    pub scale: f32,
}

/// The input state of one view.
pub struct TerminalInput {
    keys: KeyEncoder,
    mouse: MouseEncoder,
    wheel: WheelAccumulator,
    platform: Platform,
    shortcuts: Vec<AppShortcut>,
    /// The keys whose press the program was sent, so that their release is too.
    held: Vec<String>,
    /// The mouse button that is down, and whose it is.
    press: Option<Held>,
}

impl TerminalInput {
    pub fn new(platform: Platform) -> TerminalInput {
        TerminalInput {
            // Both only fail for lack of memory.
            keys: KeyEncoder::new().expect("creating a key encoder"),
            mouse: MouseEncoder::new().expect("creating a mouse encoder"),
            wheel: WheelAccumulator::default(),
            platform,
            shortcuts: Vec::new(),
            held: Vec::new(),
            press: None,
        }
    }

    pub fn set_shortcuts(&mut self, shortcuts: Vec<AppShortcut>) {
        self.shortcuts = shortcuts;
    }

    /// See [`keys::intent`].
    pub fn intent(&self, keystroke: &Keystroke) -> Option<Intent> {
        keys::intent(keystroke, self.platform, &self.shortcuts)
    }

    /// The bytes for a press of a key the program is to encode.
    pub fn press(&mut self, terminal: &Terminal, keystroke: &Keystroke, repeat: bool) -> Vec<u8> {
        let action = if repeat {
            KeyAction::Repeat
        } else {
            KeyAction::Press
        };
        let name = key_name(keystroke);
        if !self.held.contains(&name) {
            self.held.push(name);
        }
        self.encode(terminal, keystroke, action)
    }

    /// Scrolls the viewport by `pages`, each of which keeps a row in view, or
    /// returns the key's bytes for a program that uses the Kitty protocol.
    pub fn page(
        &mut self,
        session: &TerminalSession,
        keystroke: &Keystroke,
        pages: isize,
        repeat: bool,
    ) -> Vec<u8> {
        session.wheel(|terminal| {
            if terminal.input_modes().kitty_keyboard_flags != 0 {
                return Wheeled::Send(self.press(terminal, keystroke, repeat));
            }
            Wheeled::Scroll(pages * (terminal.rows() as isize - 1))
        })
    }

    /// The bytes for a release, or `None` if the program never saw the press.
    /// Only the Kitty keyboard protocol reports releases.
    pub fn release(&mut self, terminal: &Terminal, keystroke: &Keystroke) -> Option<Vec<u8>> {
        let name = key_name(keystroke);
        let index = self.held.iter().position(|held| *held == name)?;
        self.held.remove(index);
        Some(self.encode(terminal, keystroke, KeyAction::Release))
    }

    /// What the input method typed, if it is the program's to have.
    pub fn text<'a>(&self, text: &'a str) -> Option<&'a str> {
        if text.chars().all(char::is_control) {
            return None;
        }
        // The second key of an app chord has no modifiers, so GPUI types it
        // after handing it to the app.
        let mut chars = text.chars();
        let first = chars.next()?;
        if chars.next().is_none() {
            let typed = Keystroke {
                key: first.to_lowercase().to_string(),
                modifiers: Modifiers {
                    shift: first.is_uppercase(),
                    ..Modifiers::default()
                },
                ..Keystroke::default()
            };
            if is_app_shortcut(&typed, &self.shortcuts) {
                return None;
            }
        }
        Some(text)
    }

    /// Scrolls the viewport, or returns what to tell a program that handles the
    /// wheel itself: mouse reports while it tracks the mouse, and arrow keys on
    /// the alternate screen.
    pub fn wheel(&mut self, session: &TerminalSession, wheel: &Wheel) -> Vec<u8> {
        session.wheel(|terminal| self.route_wheel(terminal, wheel))
    }

    fn route_wheel(&mut self, terminal: &Terminal, wheel: &Wheel) -> Wheeled {
        let shift = wheel.modifiers.shift;
        let modes = terminal.input_modes();
        // Shift scrolls past a program that tracks the mouse.
        let reports = modes.mouse_tracking != MouseTracking::None && !shift;
        let history = terminal.scrollbar();
        let hidden = history.total.saturating_sub(history.visible);
        let turned = Turned {
            delta: wheel.delta,
            zoom: wheel.zoom,
            shift,
            alt: wheel.modifiers.alt,
            platform: self.platform,
            cell_height: f32::from(wheel.cell.height),
            viewport_rows: terminal.rows(),
            above: history.offset,
            below: hidden.saturating_sub(history.offset),
        };
        if !reports && !modes.alternate_screen {
            return Wheeled::Scroll(-(self.wheel.rows(turned) as isize));
        }
        let bytes = match self.wheel.step(turned) {
            0 => Vec::new(),
            step if reports => self.wheel_report(terminal, wheel, step > 0),
            step if modes.alternate_scroll => {
                let arrow = if step > 0 { "up" } else { "down" };
                self.arrows(terminal, arrow, 1)
            }
            _ => Vec::new(),
        };
        Wheeled::Send(bytes)
    }

    fn arrows(&mut self, terminal: &Terminal, arrow: &str, steps: usize) -> Vec<u8> {
        let keystroke = Keystroke {
            key: arrow.to_string(),
            ..Keystroke::default()
        };
        self.encode(terminal, &keystroke, KeyAction::Press)
            .repeat(steps)
    }

    fn wheel_report(&mut self, terminal: &Terminal, wheel: &Wheel, up: bool) -> Vec<u8> {
        let grid = (terminal.cols(), terminal.rows());
        let at = GridPointer::new(grid, wheel.position, wheel.cell, wheel.scale);
        let event = MouseEvent {
            action: MouseAction::Wheel(if up {
                WheelDirection::Up
            } else {
                WheelDirection::Down
            }),
            mods: mods(wheel.modifiers, false),
            pointer: at.pointer,
            any_button_pressed: false,
        };
        let report = self.mouse.encode(terminal, &at.geometry, &event);
        encoded("mouse", report)
    }

    fn encode(&mut self, terminal: &Terminal, keystroke: &Keystroke, action: KeyAction) -> Vec<u8> {
        let physical = physical_key(&keystroke.key);
        let modifiers = keystroke.modifiers;
        if action != KeyAction::Release && terminal.input_modes().kitty_keyboard_flags == 0 {
            if let Some(bytes) = xterm_bytes(keystroke) {
                return bytes;
            }
        }
        let shift = modifiers.shift || physical.is_some_and(|key| key.implied_shift);
        let unshifted = match physical {
            Some(PhysicalKey { unshifted, .. }) => unshifted,
            None => keystroke.key.chars().next(),
        };
        // Named keys such as Enter type no text of their own.
        let text = match unshifted {
            None => String::new(),
            Some(_) => {
                let from_name = || match keystroke.key.as_str() {
                    "space" => " ".to_string(),
                    name if shift => name.to_uppercase(),
                    name => name.to_string(),
                };
                if self.types_from_key_name(modifiers) {
                    from_name()
                } else {
                    keystroke.key_char.clone().unwrap_or_else(from_name)
                }
            }
        };
        let shift_typed_it = shift && unshifted.is_some_and(|plain| text != plain.to_string());
        let event = KeyEvent {
            action,
            key: physical.map_or(Key::UNIDENTIFIED, |key| key.key),
            mods: mods(modifiers, shift),
            consumed_mods: if shift_typed_it {
                Mods::SHIFT
            } else {
                Mods::default()
            },
            text: &text,
            unshifted,
            composing: false,
        };
        encoded("key", self.keys.encode(terminal, &event))
    }

    /// Whether the modifiers make the key itself matter, not what the layout
    /// typed with it. Option is Alt on macOS, though the layout typed a symbol.
    fn types_from_key_name(&self, modifiers: Modifiers) -> bool {
        modifiers.control || (self.platform == Platform::Mac && modifiers.alt)
    }
}

/// The bytes of an encoding, or none and a log line if it failed. The line says
/// nothing about what was typed.
fn encoded(operation: &str, result: Result<Vec<u8>, Error>) -> Vec<u8> {
    result.unwrap_or_else(|error| {
        log_error(
            &format!("PaseoGhosttyTerminalView {operation} encoding"),
            &ModuleError::new(error.to_string()),
        );
        Vec::new()
    })
}

/// What xterm.js sends for a key with modifiers, where Ghostty's legacy encoding
/// has sequences that shells do not know. Nothing at all for some, and `None`
/// where the two agree.
fn xterm_bytes(keystroke: &Keystroke) -> Option<Vec<u8>> {
    let Modifiers {
        control,
        alt,
        platform,
        ..
    } = keystroke.modifiers;
    let key = physical_key(&keystroke.key)?;
    let shift = keystroke.modifiers.shift || key.implied_shift;
    if !control && !alt && !shift && !platform {
        return None;
    }
    let sent = |text: &str| Some(text.as_bytes().to_vec());
    let typed = match key.key {
        Key::TAB if shift => return sent("\x1b[Z"),
        Key::TAB => return sent("\t"),
        // With these it copies and pastes on some systems.
        Key::INSERT if control || shift => return sent(""),
        Key::INSERT => return sent("\x1b[2~"),
        Key::PAGE_UP if !control => return sent("\x1b[5~"),
        Key::PAGE_DOWN if !control => return sent("\x1b[6~"),
        Key::F3 => {
            let held = u8::from(shift)
                + 2 * u8::from(alt)
                + 4 * u8::from(control)
                + 8 * u8::from(platform);
            return sent(&format!("\x1b[1;{}R", held + 1));
        }
        Key::ENTER => '\r',
        Key::ESCAPE => '\x1b',
        _ => match (key.unshifted?, control, alt) {
            (_, false, false) => return None,
            (plain, true, false) => match control_character(plain, shift) {
                Some(character) => character,
                None => return sent(""),
            },
            (plain @ ('a'..='z' | ' '), true, true) => char::from(plain as u8 & 0x1f),
            (plain, ..) if shift => key.shifted.unwrap_or(plain.to_ascii_uppercase()),
            (plain, ..) => plain,
        },
    };
    sent(&if alt {
        format!("\x1b{typed}")
    } else {
        typed.to_string()
    })
}

/// What Control makes of the key that types `plain`.
fn control_character(plain: char, shift: bool) -> Option<char> {
    match (plain, shift) {
        ('a'..='z' | ' ' | '[' | '\\' | ']', false) => Some(char::from(plain as u8 & 0x1f)),
        ('3'..='7', false) => Some(char::from(plain as u8 - b'3' + 0x1b)),
        ('8', false) => Some('\x7f'),
        ('/', false) | ('-', true) => Some('\x1f'),
        ('2', true) => Some('\0'),
        ('6', true) => Some('\x1e'),
        _ => None,
    }
}

/// Names a key the same whether or not Shift is still held when it comes up.
fn key_name(keystroke: &Keystroke) -> String {
    match physical_key(&keystroke.key) {
        Some(key) => key.code.to_string(),
        None => keystroke.key.clone(),
    }
}

fn mods(modifiers: Modifiers, shift: bool) -> Mods {
    [
        (modifiers.shift || shift, Mods::SHIFT),
        (modifiers.control, Mods::CTRL),
        (modifiers.alt, Mods::ALT),
        (modifiers.platform, Mods::SUPER),
    ]
    .into_iter()
    .filter_map(|(held, key)| held.then_some(key))
    .fold(Mods::default(), |all, key| all | key)
}
