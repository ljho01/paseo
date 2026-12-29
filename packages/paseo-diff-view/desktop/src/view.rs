//! The `PaseoDiffView` host component.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Entity, IntoElement, KeyDownEvent, Keystroke, Subscription, Window,
};
use react_native_gpui::extensions::input::EditCommand;
use react_native_gpui::extensions::InteractiveComponent;
use rn_gpui_module::{log_error, ModuleError};

use crate::painter::Highlight;
use crate::surface::{DiffSurface, SurfaceEvent};
use crate::{
    OnDiffCommand, OnDiffPress, OnDiffScroll, PaseoDiffViewChanged, PaseoDiffViewContext,
    PaseoDiffViewEventSender, PaseoDiffViewProps, PaseoDiffViewSpec,
};

pub struct DiffView {
    surface: Option<(Entity<DiffSurface>, Subscription)>,
    keys: Rc<Keys>,
    events: PaseoDiffViewEventSender,
}

impl DiffView {
    fn apply(
        &mut self,
        props: &PaseoDiffViewProps,
        changed: Option<&PaseoDiffViewChanged>,
        cx: &mut PaseoDiffViewContext,
    ) {
        self.keys.has_selection.set(props.has_selection());
        let drawing = changed
            .is_none_or(|changed| changed.drawing())
            .then(|| serde_json::from_str(props.drawing()));
        let selection = props
            .selection()
            .iter()
            .map(|highlight| Highlight {
                file: highlight.file.max(0) as usize,
                x: highlight.x,
                y: highlight.y,
                width: highlight.width,
                left: highlight.left,
                right: highlight.right,
            })
            .collect();
        let active_file = usize::try_from(props.active_file()).ok();

        // A mount batch, which is what creates and updates a node, has an `App`.
        let Some(app) = cx.host_mut().app() else {
            return;
        };
        let (surface, _) = self.surface.get_or_insert_with(|| {
            let surface = app.new(|_| DiffSurface::default());
            let events = self.events.clone();
            let subscription = app.subscribe(&surface, move |_, event, _| send(&events, event));
            (surface, subscription)
        });
        surface.update(app, |surface, cx| {
            match drawing {
                Some(Ok(drawing)) => surface.set_drawing(drawing, cx),
                Some(Err(error)) => {
                    log_error("PaseoDiffView", &ModuleError::new(error.to_string()));
                }
                None => {}
            }
            surface.set_marks(selection, active_file, cx);
        });
    }
}

impl PaseoDiffViewSpec for DiffView {
    fn create(props: &PaseoDiffViewProps, cx: &mut PaseoDiffViewContext) -> Self {
        let events = cx.event_sender();
        let keys = Rc::new(Keys {
            has_selection: Cell::new(false),
            events: events.clone(),
        });
        cx.host_mut().set_interactive(keys.clone());
        let mut view = DiffView {
            surface: None,
            keys,
            events,
        };
        view.apply(props, None, cx);
        view
    }

    fn update(
        &mut self,
        props: &PaseoDiffViewProps,
        changed: PaseoDiffViewChanged,
        cx: &mut PaseoDiffViewContext,
    ) {
        self.apply(props, Some(&changed), cx);
    }

    fn render(
        &mut self,
        _props: &PaseoDiffViewProps,
        _window: &mut Window,
        _cx: &mut PaseoDiffViewContext,
    ) -> AnyElement {
        match &self.surface {
            Some((surface, _)) => surface.clone().into_any_element(),
            None => gpui::Empty.into_any_element(),
        }
    }
}

fn send(events: &PaseoDiffViewEventSender, event: &SurfaceEvent) {
    match event {
        &SurfaceEvent::Press {
            at,
            button,
            click_count,
            control,
        } => events.diff_press(OnDiffPress {
            x: at.x.into(),
            y: at.y.into(),
            button,
            click_count: click_count as i32,
            ctrl_key: control,
        }),
        SurfaceEvent::Scroll { path, offset } => events.diff_scroll(OnDiffScroll {
            path: path.clone(),
            offset: *offset,
        }),
    }
}

/// The keys and Edit commands of the focused view.
struct Keys {
    has_selection: Cell<bool>,
    events: PaseoDiffViewEventSender,
}

impl Keys {
    fn command(&self, command: &str) {
        self.events.diff_command(OnDiffCommand {
            command: command.to_string(),
        });
    }
}

impl InteractiveComponent for Keys {
    /// Escape belongs to the view only while it has a selection to give up.
    fn claims_keystroke(&self, keystroke: &Keystroke, _: &App) -> bool {
        keystroke.key == "escape" && !keystroke.modifiers.modified() && self.has_selection.get()
    }

    fn on_key_down(&self, event: &KeyDownEvent, _: &mut Window, cx: &mut App) {
        if self.claims_keystroke(&event.keystroke, cx) {
            self.command("clearSelection");
        }
    }

    fn on_edit_command(&self, command: EditCommand, _: &mut Window, _: &mut App) -> bool {
        match command {
            EditCommand::Copy if self.has_selection.get() => {
                self.command("copy");
            }
            EditCommand::SelectAll => self.command("selectAll"),
            _ => return false,
        }
        true
    }
}
