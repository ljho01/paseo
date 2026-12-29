//! Whose a press is, and where it lands: the program's while it tracks the
//! mouse, and otherwise the selection's.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use gpui::{Modifiers, Pixels, Point, Size};
use paseo_ghostty_vt::{
    Click, MouseAction, MouseButton, MouseEvent, MouseTracking, Pointer, Selection,
    SurfaceGeometry, Terminal,
};

use super::cursor::arrows_to;
use super::{encoded, mods, Platform, TerminalInput};
use crate::links::Link;
use crate::session::{Pressed, TerminalSession};

/// The longest an Option+click takes that moves the program's cursor.
const CURSOR_CLICK: Duration = Duration::from_millis(500);

/// The pointer doing something over the grid.
#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    pub action: Action,
    pub modifiers: Modifiers,
    /// From the top left of the grid. It may be outside.
    pub position: Point<Pixels>,
    pub cell: Size<Pixels>,
    /// Device pixels per logical one.
    pub scale: f32,
    pub time: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// `clicks` counts presses in quick succession, from 1.
    Down {
        button: MouseButton,
        clicks: usize,
    },
    Move,
    Up {
        button: MouseButton,
    },
    /// Time passing while the left button is held, for a drag that scrolls.
    Autoscroll,
}

/// Who the held button belongs to, decided when it went down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Held {
    Program(MouseButton),
    Selection {
        since: Instant,
        /// Whether it selects a rectangle, which Option does.
        block: bool,
    },
}

/// A position over the grid as Ghostty takes it: in whole device pixels, with
/// every cell the same whole number of them.
pub(super) struct GridPointer {
    pub geometry: SurfaceGeometry,
    pub pointer: Pointer,
}

impl GridPointer {
    /// `grid` is the terminal's columns and rows.
    pub fn new(
        (cols, rows): (u16, u16),
        position: Point<Pixels>,
        cell: Size<Pixels>,
        scale: f32,
    ) -> GridPointer {
        let size = |logical: Pixels| {
            NonZeroU32::new((f32::from(logical) * scale).round().max(1.) as u32)
                .expect("at least a pixel")
        };
        let (cell_width, cell_height) = (size(cell.width), size(cell.height));
        let geometry = SurfaceGeometry {
            screen_width: u32::from(cols) * cell_width.get(),
            screen_height: NonZeroU32::new(u32::from(rows) * cell_height.get())
                .expect("a terminal has a row"),
            cell_width,
            cell_height,
            padding_top: 0,
            padding_bottom: 0,
            padding_left: 0,
            padding_right: 0,
        };
        // In cells, then pixels, so that rounding the cell cannot move a column.
        let pointer = Pointer {
            x: position.x / cell.width * cell_width.get() as f32,
            y: position.y / cell.height * cell_height.get() as f32,
        };
        GridPointer { geometry, pointer }
    }

    fn at(grid: (u16, u16), mouse: &Mouse) -> GridPointer {
        GridPointer::new(grid, mouse.position, mouse.cell, mouse.scale)
    }

    /// The nearest point on the grid. A program is only told about cells it has.
    fn clamped(mut self) -> GridPointer {
        let last = |length: u32| (length - 1) as f32;
        self.pointer.x = self.pointer.x.clamp(0., last(self.geometry.screen_width));
        self.pointer.y = self
            .pointer
            .y
            .clamp(0., last(self.geometry.screen_height.get()));
        self
    }
}

/// Selects what a press that opens the context menu is on: a link, or a word. A
/// selection that is already there stays.
pub fn select_word(session: &TerminalSession, mouse: &Mouse, link: Option<&Link>) {
    session.select(|selection| {
        let at = GridPointer::at(selection.grid(), mouse);
        let cells = link.and_then(|link| {
            let (first, last) = (link.cells.first()?, link.cells.last()?);
            Some(((first.0, first.1.start), (last.0, last.1.end - 1)))
        });
        match cells {
            Some(_) if selection.contains(at.pointer, &at.geometry) => {}
            Some((first, last)) => selection.select_cells(first, last),
            None => selection.select_word(at.pointer, &at.geometry),
        }
    });
}

fn tracks_mouse(terminal: &Terminal) -> bool {
    terminal.input_modes().mouse_tracking != MouseTracking::None
}

impl TerminalInput {
    /// Whether a program that tracks the mouse gets the pointer. Shift takes it
    /// back, to select.
    fn program_has_mouse(terminal: &Terminal, modifiers: Modifiers) -> bool {
        tracks_mouse(terminal) && !modifiers.shift
    }

    /// Selects, or returns what to tell a program that tracks the mouse.
    pub fn mouse(&mut self, session: &TerminalSession, mouse: &Mouse) -> Vec<u8> {
        match mouse.action {
            Action::Down { button, clicks } => self.mouse_down(session, mouse, button, clicks),
            Action::Move => match self.press {
                Some(Held::Program(button)) => {
                    self.report(session, mouse, MouseAction::Motion(Some(button)), true)
                }
                Some(Held::Selection { block, .. }) => {
                    session.select(|selection| {
                        let at = GridPointer::at(selection.grid(), mouse);
                        selection.drag(at.pointer, &at.geometry, block);
                    });
                    Vec::new()
                }
                None => session
                    .read(|terminal| {
                        if !Self::program_has_mouse(terminal, mouse.modifiers) {
                            return Vec::new();
                        }
                        self.encode_mouse(terminal, mouse, MouseAction::Motion(None), false)
                    })
                    .unwrap_or_default(),
            },
            Action::Up { button } => match self.press {
                Some(Held::Program(pressed)) if pressed == button => {
                    self.press = None;
                    self.report(session, mouse, MouseAction::Release(button), false)
                }
                Some(Held::Selection { since, .. }) if button == MouseButton::Left => {
                    self.press = None;
                    session.select(|selection| selection.release());
                    if mouse.modifiers.alt && mouse.time.duration_since(since) < CURSOR_CLICK {
                        self.bring_cursor(session, mouse)
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            },
            Action::Autoscroll => {
                if let Some(Held::Selection { block, .. }) = self.press {
                    session.select(|selection| {
                        if selection.autoscroll().is_none() {
                            return;
                        }
                        let at = GridPointer::at(selection.grid(), mouse);
                        selection.autoscroll_tick(at.pointer, &at.geometry, block);
                    });
                }
                Vec::new()
            }
        }
    }

    fn mouse_down(
        &mut self,
        session: &TerminalSession,
        mouse: &Mouse,
        button: MouseButton,
        clicks: usize,
    ) -> Vec<u8> {
        self.press = None;
        session.press(|terminal| {
            if Self::program_has_mouse(terminal, mouse.modifiers) {
                self.press = Some(Held::Program(button));
                let action = MouseAction::Press(button);
                return Pressed::Report {
                    bytes: self.encode_mouse(terminal, mouse, action, true),
                    clears: button != MouseButton::Right,
                };
            }
            // Control and a click is how macOS asks for the context menu.
            let menu = self.platform == Platform::Mac && mouse.modifiers.control;
            if button != MouseButton::Left || menu {
                return Pressed::Ignored;
            }
            self.press = Some(Held::Selection {
                since: mouse.time,
                block: mouse.modifiers.alt,
            });
            // Over a program that tracks the mouse, Shift only takes the
            // pointer back, so there it starts a selection like a plain press.
            let extends = mouse.modifiers.shift && clicks == 1 && !tracks_mouse(terminal);
            Pressed::Select(move |selection: &mut Selection<'_>| {
                let at = GridPointer::at(selection.grid(), mouse);
                if extends && selection.extend(at.pointer, &at.geometry) {
                    return;
                }
                let click = match clicks {
                    0 | 1 => Click::Single,
                    2 => Click::Double,
                    _ => Click::Triple,
                };
                selection.press(at.pointer, &at.geometry, click);
            })
        })
    }

    /// Moves the program's cursor to where the mouse is with arrow keys, unless
    /// the click selected something or the screen the cursor is on is scrolled
    /// away.
    fn bring_cursor(&mut self, session: &TerminalSession, mouse: &Mouse) -> Vec<u8> {
        let selected = session.selected_text().unwrap_or_default();
        if selected.chars().nth(1).is_some() {
            return Vec::new();
        }
        session.clear_selection();
        session
            .read(|terminal| {
                if !terminal.is_at_bottom() {
                    return Vec::new();
                }
                let grid = (terminal.cols(), terminal.rows());
                let at = GridPointer::at(grid, mouse).clamped();
                let row = at.pointer.y as u32 / at.geometry.cell_height;
                let column = at.pointer.x as u32 / at.geometry.cell_width;
                arrows_to(terminal, (row as u16, column as u16))
                    .into_iter()
                    .flat_map(|(arrow, count)| self.arrows(terminal, arrow, count))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn report(
        &mut self,
        session: &TerminalSession,
        mouse: &Mouse,
        action: MouseAction,
        any_button_pressed: bool,
    ) -> Vec<u8> {
        session
            .read(|terminal| self.encode_mouse(terminal, mouse, action, any_button_pressed))
            .unwrap_or_default()
    }

    /// What to tell a program that tracks the mouse.
    fn encode_mouse(
        &mut self,
        terminal: &Terminal,
        mouse: &Mouse,
        action: MouseAction,
        any_button_pressed: bool,
    ) -> Vec<u8> {
        let grid = (terminal.cols(), terminal.rows());
        let at = GridPointer::at(grid, mouse).clamped();
        let event = MouseEvent {
            action,
            mods: mods(mouse.modifiers, false),
            pointer: at.pointer,
            any_button_pressed,
        };
        let report = self.mouse.encode(terminal, &at.geometry, &event);
        encoded("mouse", report)
    }
}
