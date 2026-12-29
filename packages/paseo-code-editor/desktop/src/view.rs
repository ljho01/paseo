//! The `PaseoCodeEditor` host component.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, point, px, AnyElement, App, AppContext, Bounds, ElementInputHandler, Entity, FocusHandle,
    IntoElement, KeyDownEvent, Keystroke, Pixels, Point, Window,
};
use react_native_gpui::extensions::input::EditCommand;
use react_native_gpui::extensions::InteractiveComponent;
use rn_gpui_module::HostId;

use crate::document::Document;
use crate::event::{Command, Event};
use crate::menu::register_view;
use crate::registry::{self, EditorId, Shared};
use crate::surface::EditorSurface;
use crate::{
    OnEditorEvent, PaseoCodeEditorChanged, PaseoCodeEditorContext, PaseoCodeEditorProps,
    PaseoCodeEditorSpec,
};

/// Connects a node, which has the focus and gets the keys, to its editor.
#[derive(Default)]
pub struct Controller {
    shown: RefCell<Option<Shown>>,
    /// The node's, known once it has painted.
    focus: RefCell<Option<FocusHandle>>,
    /// JS asked for focus before there was a node to give it to.
    focus_requested: Cell<bool>,
}

struct Shown {
    id: EditorId,
    shared: Arc<Shared>,
    surface: Entity<EditorSurface>,
}

impl Controller {
    fn surface(&self) -> Option<Entity<EditorSurface>> {
        let shown = self.shown.borrow();
        shown.as_ref().map(|shown| shown.surface.clone())
    }

    fn read<T>(&self, read: impl FnOnce(&mut Document) -> T) -> Option<T> {
        self.shown.borrow().as_ref()?.shared.with(read)
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        match &*self.focus.borrow() {
            Some(focus) => window.focus(focus, cx),
            None => self.focus_requested.set(true),
        }
    }

    fn blur(&self, window: &mut Window, cx: &mut App) {
        self.focus_requested.set(false);
        let focused = self.focus.borrow().as_ref().map(|f| f.is_focused(window));
        if focused == Some(true) {
            window.blur(cx);
        }
    }

    pub fn run(&self, command: Command, cx: &mut App) {
        if let Some(surface) = self.surface() {
            surface.update(cx, |surface, cx| surface.run(command, cx));
        }
    }

    /// What the context menu offers, and whether each can be chosen.
    pub fn menu(&self) -> Option<Vec<(Command, bool)>> {
        self.read(|document| {
            let selected = document.selection.iter().any(|s| s.anchor != s.head);
            let mut menu = vec![
                (Command::Copy, selected),
                (Command::Paste, true),
                (Command::SelectAll, true),
            ];
            if document.config().editable {
                menu.insert(0, (Command::Cut, selected));
            }
            menu
        })
    }
}

impl InteractiveComponent for Controller {
    fn claims_keystroke(&self, keystroke: &Keystroke, _cx: &App) -> bool {
        self.read(|document| document.keys.claim(keystroke))
            .unwrap_or_default()
    }

    fn takes_text(&self, _cx: &App) -> bool {
        self.read(|document| document.config().editable)
            .unwrap_or_default()
    }

    fn on_key_down(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        if let Some(surface) = self.surface() {
            surface.update(cx, |surface, cx| {
                surface.end_composition(window, cx);
                surface.key_down(event);
            });
        }
    }

    fn on_edit_command(&self, command: EditCommand, window: &mut Window, cx: &mut App) -> bool {
        let command = match command {
            EditCommand::Undo => Command::Undo,
            EditCommand::Redo => Command::Redo,
            EditCommand::Cut => Command::Cut,
            EditCommand::Copy => Command::Copy,
            EditCommand::Paste => Command::Paste,
            EditCommand::SelectAll => Command::SelectAll,
            _ => return false,
        };
        if let Some(surface) = self.surface() {
            surface.update(cx, |surface, cx| surface.end_composition(window, cx));
            self.run(command, cx);
        }
        true
    }

    fn takes_dropped_text(&self, cx: &App) -> bool {
        self.takes_text(cx)
    }

    fn on_text_dropped(
        &self,
        text: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(surface) = self.surface() {
            surface.update(cx, |surface, cx| {
                surface.end_composition(window, cx);
                surface.text_dropped(text, position);
            });
        }
    }

    fn handle_input(
        &self,
        bounds: Bounds<Pixels>,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.focus.replace(Some(focus.clone()));
        if self.focus_requested.take() {
            let focus = focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let Some(surface) = self.surface() else {
            return;
        };
        surface.update(cx, |surface, cx| surface.track_focus(focus, window, cx));
        window.handle_input(focus, ElementInputHandler::new(bounds, surface), cx);
    }
}

pub struct EditorView {
    controller: Rc<Controller>,
    emit: Rc<dyn Fn(Event)>,
    offset: Rc<Cell<Point<Pixels>>>,
}

impl EditorView {
    fn show(&mut self, tag: i32, number: i32, cx: &mut App) {
        let id: EditorId = (HostId::of_tag(tag).unwrap_or(HostId::FIRST), number);
        let shown = &self.controller.shown;
        if shown.borrow().as_ref().is_some_and(|shown| shown.id == id) {
            return;
        }
        let shared = registry::attach(id);
        let emit = self.emit.clone();
        let offset = self.offset.clone();
        let surface = cx.new(|cx| EditorSurface::new(id, shared.clone(), emit, offset, cx));
        shown.replace(Some(Shown {
            id,
            shared,
            surface,
        }));
    }
}

impl PaseoCodeEditorSpec for EditorView {
    fn create(props: &PaseoCodeEditorProps, cx: &mut PaseoCodeEditorContext) -> Self {
        let events = cx.event_sender();
        let mut view = EditorView {
            controller: Rc::default(),
            emit: Rc::new(move |event| {
                if let Ok(event) = serde_json::to_string(&event) {
                    events.editor_event(OnEditorEvent { event });
                }
            }),
            offset: Rc::default(),
        };
        let tag = cx.tag();
        // A mount batch, which is what creates and updates a node, has an `App`.
        if let Some(app) = cx.host_mut().app() {
            view.show(tag, props.editor(), app);
        }
        cx.host_mut().set_interactive(view.controller.clone());
        register_view(tag, &view.controller);
        view
    }

    fn update(
        &mut self,
        props: &PaseoCodeEditorProps,
        _changed: PaseoCodeEditorChanged,
        cx: &mut PaseoCodeEditorContext,
    ) {
        let tag = cx.tag();
        if let Some(app) = cx.host_mut().app() {
            self.show(tag, props.editor(), app);
        }
    }

    fn focus(&mut self, cx: &mut PaseoCodeEditorContext) {
        cx.with_window(|window, app| self.controller.focus(window, app));
    }

    fn blur(&mut self, cx: &mut PaseoCodeEditorContext) {
        cx.with_window(|window, app| self.controller.blur(window, app));
    }

    fn render(
        &mut self,
        _props: &PaseoCodeEditorProps,
        _window: &mut Window,
        cx: &mut PaseoCodeEditorContext,
    ) -> AnyElement {
        let place = cx.host().unrounded();
        self.offset.set(point(px(place.x), px(place.y)));
        match self.controller.surface() {
            Some(surface) => surface.into_any_element(),
            None => div().into_any_element(),
        }
    }
}
