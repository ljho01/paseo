//! Terminals by session id, and who is looking at each. No UI framework here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_channel::{Receiver, Sender};
use paseo_ghostty_vt::{
    CellSize, Direction, Error, Line, MouseTracking, Palette, Selection, Terminal, TerminalOptions,
};

use crate::screen::{Found, Highlight, Screen, Viewport};

/// The most output parsed under one lock, so that a large write never holds up
/// a view for long.
const WRITE_SLICE: usize = 64 * 1024;

/// The most matches find counts and marks next to the scrollbar.
pub const FIND_LIMIT: usize = 20_000;

/// Names one render hold of a session. A terminal numbers its own holds from
/// the start, so this also says which of the session's terminals it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldId {
    terminal: u64,
    hold: u64,
}

/// The input modes JS follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReportedModes {
    pub bracketed_paste: bool,
    pub focus_reporting: bool,
    pub mouse_tracking: bool,
    pub alternate_screen: bool,
    pub kitty_keyboard_flags: u8,
}

impl ReportedModes {
    fn of(terminal: &Terminal) -> Self {
        let modes = terminal.input_modes();
        ReportedModes {
            bracketed_paste: modes.bracketed_paste,
            focus_reporting: modes.focus_reporting,
            mouse_tracking: modes.mouse_tracking != MouseTracking::None,
            alternate_screen: modes.alternate_screen,
            kitty_keyboard_flags: modes.kitty_keyboard_flags,
        }
    }
}

/// Where a turn of the wheel goes.
pub enum Wheeled {
    /// These bytes, to the program.
    Send(Vec<u8>),
    /// The viewport, by this many rows; negative is up, into the scrollback.
    Scroll(isize),
}

/// Whose a press on the grid is.
pub enum Pressed<S: FnOnce(&mut Selection<'_>)> {
    /// The program's: it is told this.
    Report {
        bytes: Vec<u8>,
        /// Whether the selection goes. It stays for the menu that the press opens.
        clears: bool,
    },
    /// The selection's, which changes this way.
    Select(S),
    /// Nobody's.
    Ignored,
}

fn clear(selection: &mut Selection<'_>) {
    if selection.is_active() {
        selection.clear();
    }
}

#[derive(Default)]
pub struct SessionRegistry {
    /// A session is listed while it has a terminal or a viewer. Lock this before
    /// a session, never after.
    sessions: Mutex<HashMap<String, Arc<TerminalSession>>>,
    next_viewer: AtomicU64,
}

impl SessionRegistry {
    pub fn get(&self, id: &str) -> Option<Arc<TerminalSession>> {
        lock(&self.sessions).get(id).cloned()
    }

    /// Gives `id` a new terminal, replacing any it had.
    pub fn create(
        &self,
        id: &str,
        options: TerminalOptions,
        highlight: Highlight,
    ) -> Result<Option<ReportedModes>, Error> {
        let terminal = Terminal::new(options)?;
        let mut sessions = lock(&self.sessions);
        let session = sessions.entry(id.to_string()).or_default();
        Ok(session.install(terminal, highlight))
    }

    /// Frees the terminal. Views of `id` stay attached.
    pub fn destroy(&self, id: &str) {
        let mut sessions = lock(&self.sessions);
        if sessions.get(id).is_some_and(|session| session.close()) {
            sessions.remove(id);
        }
    }

    /// Attaches a view to `id`, whether or not it has a terminal yet. The
    /// receiver yields when there is something new to paint.
    pub fn attach(self: &Arc<Self>, id: &str, presented: bool) -> (Viewer, Receiver<()>) {
        // One pending wakeup says everything more of them would.
        let (wake, wakeups) = async_channel::bounded(1);
        let viewer = self.next_viewer.fetch_add(1, Ordering::Relaxed);
        let mut sessions = lock(&self.sessions);
        let session = sessions.entry(id.to_string()).or_default().clone();
        // Listed with the registry locked, so a destroy cannot drop the entry
        // in between.
        lock(&session.state).viewers.push(ViewerSlot {
            id: viewer,
            presented: false,
            snapshot_stale: true,
            wake,
        });
        drop(sessions);
        session.set_presented(viewer, presented);
        let viewer = Viewer {
            registry: self.clone(),
            session,
            session_id: id.to_string(),
            id: viewer,
        };
        (viewer, wakeups)
    }

    /// How many ids have a terminal or a viewer.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        lock(&self.sessions).len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn detach(&self, id: &str, viewer: u64) {
        let mut sessions = lock(&self.sessions);
        if sessions
            .get(id)
            .is_some_and(|session| session.remove_viewer(viewer))
        {
            sessions.remove(id);
        }
    }
}

/// One view's attachment to a session, detached on drop.
pub struct Viewer {
    registry: Arc<SessionRegistry>,
    session: Arc<TerminalSession>,
    session_id: String,
    id: u64,
}

impl Viewer {
    pub fn session(&self) -> &Arc<TerminalSession> {
        &self.session
    }

    /// What to paint, or `None` without a terminal. See [`TerminalSession::screen`].
    pub fn screen(&self) -> Option<Arc<Screen>> {
        self.session.screen()
    }

    /// The hold in progress. See [`Terminal::render_hold`].
    pub fn render_hold(&self) -> Option<HoldId> {
        self.session.render_hold()
    }

    /// Stops waiting for the frame of hold `id`, and wakes every view to paint
    /// what there is of it.
    pub fn release_render_hold(&self, id: HoldId) {
        self.session.release_render_hold(id);
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Whether the user can see the view. Hidden views are never woken.
    pub fn set_presented(&self, presented: bool) {
        self.session.set_presented(self.id, presented);
    }

    /// Whether a wakeup that has arrived should still repaint. The view may
    /// have been hidden, or a replay started, since it was sent.
    pub fn claim_repaint(&self) -> bool {
        self.session.claim_repaint(self.id)
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.registry.detach(&self.session_id, self.id);
    }
}

#[derive(Default)]
pub struct TerminalSession {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    terminal: Option<Terminal>,
    /// How many terminals the session has been given.
    installed: u64,
    /// A replay is rebuilding the terminal.
    replaying: bool,
    /// What views last painted, and keep painting during a replay.
    screen: Option<Arc<Screen>>,
    highlight: Highlight,
    modes: ReportedModes,
    viewers: Vec<ViewerSlot>,
    find: Option<Find>,
    /// What a program last put on the clipboard, until it is taken.
    clipboard: Option<String>,
    /// What to send programs that asked about their images.
    replies: Vec<u8>,
    /// See [`TerminalSession::set_cell_size`].
    cell: CellSize,
}

/// An open find.
struct Find {
    /// Whether the last look at the matches found any.
    found: bool,
    /// See [`Found::rows`]. `None` once output may have changed them.
    rows: Option<Arc<[u32]>>,
}

struct ViewerSlot {
    id: u64,
    presented: bool,
    /// The view has a change to paint once it is shown.
    snapshot_stale: bool,
    wake: Sender<()>,
}

impl ViewerSlot {
    /// Wakes the view if the user can see it, or remembers that it missed a
    /// change.
    fn wake(&mut self) {
        self.snapshot_stale = !self.presented;
        if self.presented {
            // Full means a wakeup is already on its way.
            let _ = self.wake.try_send(());
        }
    }
}

impl State {
    /// Wakes the viewers, unless a replay is still building the screen up.
    fn repaint(&mut self) {
        if !self.replaying {
            self.viewers.iter_mut().for_each(ViewerSlot::wake);
        }
    }

    fn select(&mut self, change: impl FnOnce(&mut Selection<'_>)) {
        let Some(terminal) = self.terminal.as_mut() else {
            return;
        };
        let before = terminal.selection().shown();
        change(&mut terminal.selection());
        if terminal.selection().shown() != before {
            self.repaint();
        }
    }

    fn forget_found_rows(&mut self) {
        if let Some(find) = &mut self.find {
            find.rows = None;
        }
    }

    fn apply_cell_size(&mut self) {
        if let Some(terminal) = &mut self.terminal {
            // Fails only without memory. Images keep the size they have then.
            let _ = terminal.set_cell_size(self.cell);
        }
    }

    fn render_hold(&self) -> Option<HoldId> {
        Some(HoldId {
            terminal: self.installed,
            hold: self.terminal.as_ref()?.render_hold()?,
        })
    }

    /// Brings the screen up to date, unless a replay holds it back.
    fn refresh(&mut self) {
        if self.replaying {
            return;
        }
        let Some(terminal) = self.terminal.as_mut() else {
            return;
        };
        let viewport = Viewport {
            highlight: self.highlight,
            has_selection: terminal.selection().is_active(),
            scrollbar: Some(terminal.scrollbar()),
            mouse_tracking: self.modes.mouse_tracking,
            cell: self.cell.whole(),
            found: self.find.as_mut().map(|find| find.look(terminal)),
        };
        if let Ok(mut frame) = terminal.frame() {
            let previous = self.screen.as_ref();
            self.screen = Some(Screen::capture(&mut frame, previous, viewport));
        }
    }

    /// Changes the terminal with `write`, which writes output to it.
    fn write<T>(&mut self, write: impl FnOnce(&mut Terminal) -> T) -> Option<T> {
        let terminal = self.terminal.as_mut()?;
        let written = match &mut self.find {
            // What the user is looking at stays put, even at the bottom.
            Some(find) => {
                find.rows = None;
                if find.found {
                    terminal.in_place(write)
                } else {
                    write(terminal)
                }
            }
            None => write(terminal),
        };
        if let Some(text) = terminal.take_clipboard_write() {
            self.clipboard = (!self.replaying).then_some(text);
        }
        let replies = terminal.take_replies();
        if !self.replaying {
            self.replies.extend(replies);
        }
        Some(written)
    }

    /// Shows a change, unless a replay is still building it up. Returns the
    /// input modes if the change moved them.
    fn publish(&mut self) -> Option<ReportedModes> {
        if self.replaying {
            return None;
        }
        self.repaint();
        let modes = ReportedModes::of(self.terminal.as_ref()?);
        (std::mem::replace(&mut self.modes, modes) != modes).then_some(modes)
    }
}

impl Find {
    fn look(&mut self, terminal: &mut Terminal) -> Arc<Found> {
        let scrolls = !terminal.input_modes().alternate_screen;
        let mut search = terminal.search();
        let results = search.results();
        self.found = results.total > 0;
        let rows = self.rows.get_or_insert_with(|| {
            let mut rows = if scrolls { search.rows() } else { Vec::new() };
            rows.truncate(FIND_LIMIT);
            rows.into()
        });
        Arc::new(Found {
            spans: results.viewport,
            total: results.total,
            selected: results.selected,
            rows: rows.clone(),
        })
    }
}

impl TerminalSession {
    /// Feeds pty output. Sequences may be split across calls.
    pub fn write(&self, output: &[u8]) -> Option<ReportedModes> {
        for mut slice in output.chunks(WRITE_SLICE) {
            loop {
                let next = lock(&self.state).write(|it| it.write_until_image(&mut slice))?;
                let Some(image) = next else {
                    break;
                };
                // Views do not wait for it.
                let image = image.decode();
                lock(&self.state).write(|it| it.show_image(image))?;
            }
        }
        lock(&self.state).publish()
    }

    /// The text a program put on the clipboard since the last call. What a
    /// replay repeats is not news.
    pub fn take_clipboard_write(&self) -> Option<String> {
        lock(&self.state).clipboard.take()
    }

    /// What to send programs that asked about their images, since the last call.
    /// What a replay repeats has been answered.
    pub fn take_replies(&self) -> Vec<u8> {
        std::mem::take(&mut lock(&self.state).replies)
    }

    /// Says how large a cell is in the views. Images are placed by it.
    pub fn set_cell_size(&self, cell: CellSize) {
        let mut state = lock(&self.state);
        if std::mem::replace(&mut state.cell, cell) != cell {
            state.apply_cell_size();
        }
    }

    /// Opens find, or searches again. See [`paseo_ghostty_vt::Search::find`].
    pub fn find(&self, query: &str, direction: Option<Direction>) -> Result<(), Error> {
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_mut() else {
            return Ok(());
        };
        terminal.search().find(query, direction)?;
        let mut find = Find {
            found: false,
            rows: None,
        };
        find.look(terminal);
        state.find = Some(find);
        state.repaint();
        Ok(())
    }

    /// Closes find. What it selected stays selected.
    pub fn end_find(&self) -> Result<(), Error> {
        let mut state = lock(&self.state);
        if state.find.take().is_none() {
            return Ok(());
        }
        if let Some(terminal) = state.terminal.as_mut() {
            terminal.search().set_query("")?;
        }
        state.repaint();
        Ok(())
    }

    pub fn set_scrollback_lines(&self, lines: usize) -> Result<(), Error> {
        self.change(|terminal| terminal.set_scrollback_lines(lines))
            .map(|_| ())
    }

    /// The line of output that row `row` of the viewport is part of.
    pub fn line(&self, row: u16) -> Option<Line> {
        self.read(|terminal| terminal.line(row))
    }

    /// Resets the terminal and holds repaints until [`Self::replay_end`].
    pub fn replay_begin(&self) {
        let mut state = lock(&self.state);
        state.refresh();
        state.replaying = true;
        if let Some(terminal) = state.terminal.as_mut() {
            terminal.reset();
        }
        state.forget_found_rows();
    }

    pub fn replay_end(&self) -> Option<ReportedModes> {
        let mut state = lock(&self.state);
        state.replaying = false;
        state.publish()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<Option<ReportedModes>, Error> {
        self.change(|terminal| terminal.resize(cols, rows))
    }

    pub fn set_theme(
        &self,
        palette: &Palette,
        highlight: Highlight,
    ) -> Result<Option<ReportedModes>, Error> {
        // One lock, so no view paints one theme's cells with another's selection.
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_mut() else {
            return Ok(None);
        };
        terminal.set_palette(palette)?;
        state.highlight = highlight;
        Ok(state.publish())
    }

    pub fn clear(&self) -> Option<ReportedModes> {
        let mut state = lock(&self.state);
        state.terminal.as_mut()?.reset();
        state.forget_found_rows();
        state.publish()
    }

    /// Reads the terminal, for encoding input against its modes.
    pub fn read<T>(&self, read: impl FnOnce(&Terminal) -> T) -> Option<T> {
        lock(&self.state).terminal.as_ref().map(read)
    }

    /// The text there is to copy, or `None` with no selected text.
    pub fn selected_text(&self) -> Option<String> {
        // Ghostty reads a selection through its mutable handle.
        let text = lock(&self.state).terminal.as_mut()?.selection().text();
        text.filter(|text| !text.is_empty())
    }

    /// Changes what is selected, and wakes the views if that shows.
    pub fn select(&self, change: impl FnOnce(&mut Selection<'_>)) {
        lock(&self.state).select(change);
    }

    /// Drops the selection, if there is one. A following Shift+click still
    /// extends from where the last press was.
    pub fn clear_selection(&self) {
        self.select(clear);
    }

    /// Lets `route` decide whose a press is and carries that out before the
    /// terminal can change. Returns what to send the program.
    pub fn press<S: FnOnce(&mut Selection<'_>)>(
        &self,
        route: impl FnOnce(&Terminal) -> Pressed<S>,
    ) -> Vec<u8> {
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_ref() else {
            return Vec::new();
        };
        match route(terminal) {
            Pressed::Report { bytes, clears } => {
                if clears {
                    state.select(clear);
                }
                bytes
            }
            Pressed::Select(change) => {
                state.select(change);
                Vec::new()
            }
            Pressed::Ignored => Vec::new(),
        }
    }

    /// Lets `route` decide where a turn of the wheel goes and carries that out
    /// before the terminal can change. Returns what to send the program.
    pub fn wheel(&self, route: impl FnOnce(&Terminal) -> Wheeled) -> Vec<u8> {
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_mut() else {
            return Vec::new();
        };
        match route(terminal) {
            Wheeled::Send(bytes) => bytes,
            Wheeled::Scroll(rows) => {
                terminal.scroll_delta(rows);
                state.repaint();
                Vec::new()
            }
        }
    }

    /// Puts `row` of the scrollback at the top of the viewport.
    pub fn scroll_to(&self, row: u64) {
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_mut() else {
            return;
        };
        if terminal.scrollbar().offset != row {
            terminal.scroll_to(row);
            state.repaint();
        }
    }

    /// Returns the viewport to where output appears, if it was scrolled away.
    pub fn scroll_to_bottom(&self) {
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_mut() else {
            return;
        };
        if terminal.is_at_bottom() {
            return;
        }
        terminal.scroll_to_bottom();
        state.repaint();
    }

    /// The viewport to paint, or `None` without a terminal.
    ///
    /// A replay holds back the previous screen. A program inside synchronized
    /// output (DEC 2026) holds back everything since its frame began.
    pub fn screen(&self) -> Option<Arc<Screen>> {
        let mut state = lock(&self.state);
        state.refresh();
        state.screen.clone()
    }

    fn render_hold(&self) -> Option<HoldId> {
        lock(&self.state).render_hold()
    }

    fn release_render_hold(&self, id: HoldId) {
        let mut state = lock(&self.state);
        if state.render_hold() != Some(id) {
            return;
        }
        if let Some(terminal) = state.terminal.as_mut() {
            terminal.release_render_hold(id.hold);
        }
        state.repaint();
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Terminal) -> Result<(), Error>,
    ) -> Result<Option<ReportedModes>, Error> {
        let mut state = lock(&self.state);
        let Some(terminal) = state.terminal.as_mut() else {
            return Ok(None);
        };
        change(terminal)?;
        state.forget_found_rows();
        Ok(state.publish())
    }

    fn install(&self, terminal: Terminal, highlight: Highlight) -> Option<ReportedModes> {
        let mut state = lock(&self.state);
        state.terminal = Some(terminal);
        state.apply_cell_size();
        state.highlight = highlight;
        state.installed += 1;
        state.replaying = false;
        state.screen = None;
        state.find = None;
        state.clipboard = None;
        state.replies.clear();
        state.publish()
    }

    /// Returns whether nothing is left to keep the session listed.
    fn close(&self) -> bool {
        let mut state = lock(&self.state);
        state.terminal = None;
        state.replaying = false;
        state.screen = None;
        state.find = None;
        state.modes = ReportedModes::default();
        state.repaint();
        state.viewers.is_empty()
    }

    /// Returns whether nothing is left to keep the session listed.
    fn remove_viewer(&self, id: u64) -> bool {
        let mut state = lock(&self.state);
        state.viewers.retain(|viewer| viewer.id != id);
        state.viewers.is_empty() && state.terminal.is_none()
    }

    fn set_presented(&self, id: u64, presented: bool) {
        let mut state = lock(&self.state);
        let replaying = state.replaying;
        // A view stops timing a hold while hidden, so it has to see it again.
        let held = state.render_hold().is_some();
        let Some(viewer) = state.viewers.iter_mut().find(|viewer| viewer.id == id) else {
            return;
        };
        let shown = presented && !viewer.presented;
        viewer.presented = presented;
        if shown && (viewer.snapshot_stale || held) && !replaying {
            viewer.wake();
        }
    }

    fn claim_repaint(&self, id: u64) -> bool {
        let mut state = lock(&self.state);
        // The end of the replay wakes every view again.
        if state.replaying {
            return false;
        }
        let Some(viewer) = state.viewers.iter_mut().find(|viewer| viewer.id == id) else {
            return false;
        };
        viewer.snapshot_stale = !viewer.presented;
        viewer.presented
    }
}

/// A panic while holding a lock is logged by the module runtime; the terminal
/// stays usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests {
    use paseo_ghostty_vt::{CharacterWidths, CursorStyle, Rgb};

    use super::*;

    pub(crate) fn options() -> TerminalOptions {
        TerminalOptions {
            cols: 80,
            rows: 24,
            character_widths: CharacterWidths::Graphemes,
            scrollback_lines: 100,
            palette: Palette::default(),
            cursor_style: CursorStyle::Bar,
            cursor_blink: true,
        }
    }

    pub(crate) fn create(registry: &SessionRegistry, id: &str) {
        registry
            .create(id, options(), Highlight::default())
            .unwrap();
    }

    fn session() -> (Arc<SessionRegistry>, Arc<TerminalSession>) {
        let registry = Arc::<SessionRegistry>::default();
        create(&registry, "a");
        let session = registry.get("a").unwrap();
        (registry, session)
    }

    fn background(screen: Option<Arc<Screen>>) -> Option<Rgb> {
        screen.map(|screen| screen.background)
    }

    #[test]
    fn output_wakes_a_visible_view_once_until_it_listens() {
        let (registry, session) = session();
        let (_viewer, wakeups) = registry.attach("a", true);
        wakeups.try_recv().unwrap();

        session.write(b"one");
        session.write(b"two");

        assert!(wakeups.try_recv().is_ok());
        assert!(wakeups.try_recv().is_err());
    }

    #[test]
    fn hidden_views_stay_asleep_while_the_terminal_keeps_up() {
        let (registry, session) = session();
        let (viewer, wakeups) = registry.attach("a", true);
        wakeups.try_recv().unwrap();
        viewer.set_presented(false);

        session.write(b"later");
        session.clear();
        assert!(session.write(b"\x1b[?2004h").unwrap().bracketed_paste);

        assert!(wakeups.try_recv().is_err());

        viewer.set_presented(true);

        assert!(wakeups.try_recv().is_ok());
        // Caught up, so showing it again has nothing to add.
        viewer.set_presented(false);
        viewer.set_presented(true);
        assert!(wakeups.try_recv().is_err());
    }

    #[test]
    fn showing_an_up_to_date_view_does_not_wake_it() {
        let (registry, _session) = session();
        let (viewer, wakeups) = registry.attach("a", true);
        wakeups.try_recv().unwrap();

        viewer.set_presented(false);
        viewer.set_presented(true);

        assert!(wakeups.try_recv().is_err());
    }

    #[test]
    fn a_replay_replaces_the_terminal_and_shows_it_at_the_end() {
        let (registry, session) = session();
        session.write(b"\x1b[?2004h");
        let (_viewer, wakeups) = registry.attach("a", true);
        let _ = wakeups.try_recv();

        session.replay_begin();
        assert_eq!(session.write(b"replayed"), None);
        assert_eq!(session.write(b"\x1b[?1049h"), None);
        assert!(wakeups.try_recv().is_err());

        let modes = session.replay_end().unwrap();

        assert!(wakeups.try_recv().is_ok());
        assert!(modes.alternate_screen);
        assert!(!modes.bracketed_paste);
    }

    #[test]
    fn moving_the_viewport_during_a_replay_wakes_nobody() {
        let (registry, session) = session();
        let (_viewer, wakeups) = registry.attach("a", true);
        let _ = wakeups.try_recv();
        session.replay_begin();
        session.write("line\r\n".repeat(100).as_bytes());

        session.wheel(|_| Wheeled::Scroll(-3));
        assert!(wakeups.try_recv().is_err());
        session.scroll_to_bottom();
        assert!(wakeups.try_recv().is_err());
    }

    #[test]
    fn views_keep_their_background_until_a_replay_ends() {
        let (_registry, session) = session();
        let themed = |red| Palette {
            background: Rgb { r: red, g: 0, b: 0 },
            ..Palette::default()
        };
        session
            .set_theme(&themed(10), Highlight::default())
            .unwrap();

        session.replay_begin();
        session
            .set_theme(&themed(20), Highlight::default())
            .unwrap();
        session.replay_begin();
        assert_eq!(
            background(session.screen()),
            Some(Rgb { r: 10, g: 0, b: 0 })
        );

        session.replay_end();
        assert_eq!(
            background(session.screen()),
            Some(Rgb { r: 20, g: 0, b: 0 })
        );
    }

    #[test]
    fn releasing_an_unfinished_frame_shows_it_and_wakes_the_views() {
        let (registry, session) = session();
        let first_letter = |session: &TerminalSession| {
            let screen = session.screen().unwrap();
            screen.rows[0].cell(0).unwrap().text.to_string()
        };
        session.write(b"old");
        let (viewer, wakeups) = registry.attach("a", true);
        wakeups.try_recv().unwrap();
        session.write(b"\x1b[?2026h\x1b[Hnew");
        wakeups.try_recv().unwrap();
        assert_eq!(first_letter(&session), "o");

        viewer.release_render_hold(viewer.render_hold().unwrap());

        assert!(wakeups.try_recv().is_ok());
        assert_eq!(viewer.render_hold(), None);
        assert_eq!(first_letter(&session), "n");
    }

    #[test]
    fn showing_a_view_during_a_hold_wakes_it_to_time_the_hold() {
        let (registry, session) = session();
        session.write(b"\x1b[?2026h");
        let (viewer, wakeups) = registry.attach("a", true);
        wakeups.try_recv().unwrap();
        assert!(viewer.claim_repaint());

        viewer.set_presented(false);
        viewer.set_presented(true);

        assert!(wakeups.try_recv().is_ok());
    }

    #[test]
    fn input_modes_are_reported_when_they_change() {
        let (_registry, session) = session();

        let paste = session.write(b"\x1b[?2004h").unwrap();
        assert!(paste.bracketed_paste);
        assert_eq!(session.write(b"\x1b[?2004h text"), None);

        assert!(session.write(b"\x1b[?1049h").unwrap().alternate_screen);
        assert_eq!(session.write(b"\x1b[>5u").unwrap().kitty_keyboard_flags, 5);
        assert!(session.write(b"\x1b[?1004h").unwrap().focus_reporting);
        assert!(session.write(b"\x1b[?1000h").unwrap().mouse_tracking);
        assert_eq!(session.clear(), Some(ReportedModes::default()));
    }

    #[test]
    fn a_sequence_split_between_write_slices_is_still_read() {
        let (_registry, session) = session();
        let mut output = vec![b'a'; WRITE_SLICE - 3];
        output.extend_from_slice(b"\x1b[?2004h");

        assert!(session.write(&output).unwrap().bracketed_paste);
    }

    fn found(session: &TerminalSession) -> Option<(usize, Option<usize>, Vec<u32>)> {
        let found = session.screen()?.viewport.found.clone()?;
        Some((found.total, found.selected, found.rows.to_vec()))
    }

    #[test]
    fn find_shows_what_it_found_until_it_ends() {
        let (registry, session) = session();
        session.write(b"needle\r\nhay\r\nneedle");
        let (_viewer, wakeups) = registry.attach("a", true);
        wakeups.try_recv().unwrap();
        assert_eq!(found(&session), None);

        session.find("needle", None).unwrap();
        assert!(wakeups.try_recv().is_ok());
        assert_eq!(found(&session), Some((2, Some(0), vec![0, 2])));

        session.write(b" needle\r\nneedle");
        assert_eq!(found(&session), Some((4, Some(2), vec![0, 2, 3])));
        session.find("nothing", None).unwrap();
        assert_eq!(found(&session), Some((0, None, vec![])));

        session.find("needle", None).unwrap();
        wakeups.try_recv().unwrap();
        session.end_find().unwrap();
        assert!(wakeups.try_recv().is_ok());
        assert_eq!(found(&session), None);
        assert_eq!(session.selected_text().as_deref(), Some("needle"));
    }

    #[test]
    fn output_does_not_scroll_past_what_find_found() {
        let (_registry, session) = session();
        let offset = |session: &TerminalSession| session.read(|t| t.scrollbar().offset).unwrap();
        session.write(b"needle\r\n");

        session.find("hay", None).unwrap();
        session.write("line\r\n".repeat(30).as_bytes());
        assert_eq!(offset(&session), 8);

        session.find("needle", None).unwrap();
        session.scroll_to_bottom();
        session.write("line\r\n".repeat(30).as_bytes());
        assert_eq!(offset(&session), 8);

        session.end_find().unwrap();
        session.scroll_to_bottom();
        session.write(b"line\r\n");
        assert_eq!(offset(&session), 39);
    }

    #[test]
    fn a_program_writes_the_clipboard_once_and_not_in_a_replay() {
        let (_registry, session) = session();
        session.write(b"\x1b]52;c;b25l\x07");
        assert_eq!(session.take_clipboard_write().as_deref(), Some("one"));
        assert_eq!(session.take_clipboard_write(), None);

        session.replay_begin();
        session.write(b"\x1b]52;c;b25l\x07");
        session.replay_end();
        assert_eq!(session.take_clipboard_write(), None);
    }

    #[test]
    fn a_program_hears_about_an_image_once_and_not_in_a_replay() {
        const QUERY: &[u8] = b"\x1b_Ga=q,i=1,s=1,v=1,f=24;AAAA\x1b\\";
        let (_registry, session) = session();
        session.write(QUERY);
        assert_eq!(session.take_replies(), b"\x1b_Gi=1;OK\x1b\\");
        assert!(session.take_replies().is_empty());

        session.replay_begin();
        session.write(QUERY);
        session.replay_end();
        assert!(session.take_replies().is_empty());
    }

    #[test]
    fn a_new_terminal_places_images_by_the_cell_the_views_have() {
        let (registry, session) = session();
        session.set_cell_size(CellSize {
            width: 8.,
            height: 16.,
            scale: 1.,
        });
        create(&registry, "a");
        session.write(b"\x1b_Ga=T,f=24,s=1,v=1,c=2,r=1;AAAA\x1b\\");
        let screen = session.screen().unwrap();
        assert_eq!(screen.images[0].placement.size, (16, 16));
    }

    #[test]
    fn a_view_stays_attached_from_before_create_until_after_destroy() {
        let registry = Arc::<SessionRegistry>::default();
        let (viewer, wakeups) = registry.attach("a", true);
        assert_eq!(viewer.screen(), None);
        wakeups.try_recv().unwrap();

        create(&registry, "a");
        wakeups.try_recv().unwrap();
        assert!(viewer.screen().is_some());

        registry.destroy("a");
        wakeups.try_recv().unwrap();
        assert_eq!(viewer.screen(), None);

        create(&registry, "a");
        assert!(wakeups.try_recv().is_ok());
    }

    #[test]
    fn a_session_is_forgotten_once_it_has_no_terminal_and_no_view() {
        let (registry, _session) = session();
        let (first, _) = registry.attach("a", true);
        let (second, _) = registry.attach("a", false);

        registry.destroy("a");
        drop(first);
        assert_eq!(registry.len(), 1);
        drop(second);
        assert!(registry.is_empty());

        create(&registry, "a");
        registry.destroy("a");
        assert!(registry.is_empty());
    }
}
