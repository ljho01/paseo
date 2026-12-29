//! The editor's context menu. The host component paints the node; this renderer
//! only answers the request for a menu, which a component renderer is the one
//! thing core asks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui::{AnyElement, App, Window};
use react_native_gpui::extensions::input::{
    ContextMenuItem, ContextMenuTrigger, InputContext, InputSpec, Propagation,
};
use react_native_gpui::extensions::{ComponentNode, ComponentRenderer, StoreHandle};
use serde_json::Value;

use crate::event::Command;
use crate::view::Controller;

thread_local! {
    /// The mounted views by node tag, which is all that the menu hook is given.
    static VIEWS: RefCell<HashMap<i32, Weak<Controller>>> = RefCell::default();
}

/// Lets the menu of node `tag` reach `controller`, until it is dropped.
pub fn register_view(tag: i32, controller: &Rc<Controller>) {
    VIEWS.with_borrow_mut(|views| {
        views.retain(|_, view| view.strong_count() > 0);
        views.insert(tag, Rc::downgrade(controller));
    });
}

fn view(tag: i32) -> Option<Rc<Controller>> {
    VIEWS.with_borrow(|views| views.get(&tag)?.upgrade())
}

const COMMANDS: [(Command, &str, &str); 4] = [
    (Command::Cut, "cut", "Cut"),
    (Command::Copy, "copy", "Copy"),
    (Command::Paste, "paste", "Paste"),
    (Command::SelectAll, "selectAll", "Select All"),
];

fn item((command, enabled): (Command, bool)) -> Option<ContextMenuItem> {
    let (_, id, label) = COMMANDS.iter().find(|(known, ..)| *known == command)?;
    let item = ContextMenuItem::new(*id, *label);
    Some(if enabled { item } else { item.disabled() })
}

pub struct EditorMenu;

impl ComponentRenderer for EditorMenu {
    fn render(&self, _: &ComponentNode, _: &mut Window, _: &mut App) -> Option<AnyElement> {
        None
    }

    /// The host component runs them.
    fn command(&self, _: &ComponentNode, _: &str, _: &Value, _: &StoreHandle, _: &mut App) -> bool {
        true
    }

    fn input(&self, _node: &ComponentNode) -> InputSpec {
        InputSpec {
            context_menu: true,
            ..InputSpec::default()
        }
    }

    fn on_context_menu(
        &self,
        node: &ComponentNode,
        trigger: &ContextMenuTrigger,
        context: &mut InputContext<'_>,
    ) -> Propagation {
        if let Some(offered) = view(node.tag).and_then(|view| view.menu()) {
            let tag = node.tag;
            let mut items: Vec<ContextMenuItem> = offered.into_iter().filter_map(item).collect();
            items.insert(items.len() - 1, ContextMenuItem::separator());
            context.show_menu(items, trigger.position, move |id, cx| {
                let chosen = COMMANDS.iter().find(|(_, known, _)| *known == id);
                if let (Some(view), Some((command, ..))) = (view(tag), chosen) {
                    view.run(*command, cx);
                }
            });
        }
        Propagation::Stop
    }
}
