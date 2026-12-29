//! The page's context menu, with the entries of the Electron app.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::NSString;

use super::guest::MenuTarget;
use super::web_view::PageWebView;
use crate::policy;

/// What WebKit tags its own entries with. Only it can correct the word or copy
/// the image under the pointer.
mod tag {
    pub const COPY_IMAGE: isize = 6;
    pub const SPELLING_GUESS: isize = 15;
    pub const NO_GUESSES: isize = 16;
    pub const LEARN_SPELLING: isize = 18;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Separator,
    /// WebKit's entry at this position, under another title if there is one.
    WebKit(usize, Option<&'static str>),
    Own(Command, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    OpenLink,
    CopyLink,
    SaveImage,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Command {
    /// The title, the action and the key shown beside it.
    fn describe(self) -> (&'static str, Sel, &'static str) {
        match self {
            Command::OpenLink => ("Open Link in Browser", sel!(paseoOpenLink:), ""),
            Command::CopyLink => ("Copy Link Address", sel!(paseoCopyLink:), ""),
            Command::SaveImage => ("Save Image As…", sel!(paseoSaveImage:), ""),
            Command::Cut => ("Cut", sel!(cut:), "x"),
            Command::Copy => ("Copy", sel!(copy:), "c"),
            Command::Paste => ("Paste", sel!(paste:), "v"),
            Command::SelectAll => ("Select All", sel!(selectAll:), "a"),
        }
    }
}

/// `tags` are those of WebKit's entries, in order.
fn entries(target: &MenuTarget, tags: &[isize]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let position = |tag| tags.iter().position(|other| *other == tag);
    if let Some(learn) = position(tag::LEARN_SPELLING) {
        let is_guess = |position: &usize| tags[*position] == tag::SPELLING_GUESS;
        entries.extend(
            (0..tags.len())
                .filter(is_guess)
                .map(|at| Entry::WebKit(at, None)),
        );
        if entries.is_empty() {
            entries.extend(
                position(tag::NO_GUESSES).map(|at| Entry::WebKit(at, Some("No suggestions"))),
            );
        }
        entries.push(Entry::Separator);
        entries.push(Entry::WebKit(learn, Some("Add to Dictionary")));
        entries.push(Entry::Separator);
    }
    let is_web_link = policy::allows_url(&target.link) && !target.link.starts_with("about:");
    if !target.link.is_empty() && is_web_link {
        entries.push(Entry::Own(Command::OpenLink, true));
        entries.push(Entry::Own(Command::CopyLink, true));
        entries.push(Entry::Separator);
    }
    if !target.image.is_empty() {
        entries.extend(position(tag::COPY_IMAGE).map(|at| Entry::WebKit(at, None)));
        entries.push(Entry::Own(Command::SaveImage, true));
        entries.push(Entry::Separator);
    }
    if target.editable {
        entries.push(Entry::Own(Command::Cut, target.has_selection));
    }
    entries.push(Entry::Own(Command::Copy, target.has_selection));
    entries.push(Entry::Own(Command::Paste, target.editable));
    entries.push(Entry::Separator);
    entries.push(Entry::Own(Command::SelectAll, true));
    entries
}

pub fn rebuild(menu: &NSMenu, target: &MenuTarget, web_view: &PageWebView) {
    let mtm = web_view.mtm();
    let offered = menu.itemArray();
    let tags: Vec<isize> = offered.iter().map(|item| item.tag()).collect();
    let items: Vec<Retained<NSMenuItem>> = entries(target, &tags)
        .into_iter()
        .map(|entry| match entry {
            Entry::Separator => NSMenuItem::separatorItem(mtm),
            Entry::WebKit(position, title) => {
                let item = offered.objectAtIndex(position);
                if let Some(title) = title {
                    item.setTitle(&NSString::from_str(title));
                }
                item
            }
            Entry::Own(command, enabled) => {
                let (title, action, key) = command.describe();
                let item = NSMenuItem::new(mtm);
                item.setTitle(&NSString::from_str(title));
                item.setKeyEquivalent(&NSString::from_str(key));
                if enabled {
                    let target: &AnyObject = web_view;
                    // SAFETY: the web view has each action, and outlives its menu.
                    unsafe {
                        item.setTarget(Some(target));
                        item.setAction(Some(action));
                    }
                }
                item
            }
        })
        .collect();
    menu.removeAllItems();
    for item in &items {
        menu.addItem(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WebKit's entries for a misspelled word in a text field.
    const SPELLING: [isize; 7] = [15, 15, 0, 17, 18, 0, 13];

    fn titles(target: &MenuTarget, tags: &[isize]) -> Vec<String> {
        let title = |entry| match entry {
            Entry::Separator => "-".to_string(),
            Entry::WebKit(at, title) => {
                title.map_or_else(|| format!("#{at}"), |title| format!("#{at} {title}"))
            }
            Entry::Own(command, true) => command.describe().0.to_string(),
            Entry::Own(command, false) => format!("({})", command.describe().0),
        };
        entries(target, tags).into_iter().map(title).collect()
    }

    #[test]
    fn a_page_offers_to_copy_its_selection() {
        let target = MenuTarget::default();
        assert_eq!(
            titles(&target, &[12, 0]),
            ["(Copy)", "(Paste)", "-", "Select All"]
        );
        let target = MenuTarget {
            has_selection: true,
            ..target
        };
        assert_eq!(
            titles(&target, &[12, 0]),
            ["Copy", "(Paste)", "-", "Select All"]
        );
    }

    #[test]
    fn a_linked_image_has_both_groups() {
        let target = MenuTarget {
            link: "https://example.com/".to_string(),
            image: "https://example.com/a.png".to_string(),
            ..MenuTarget::default()
        };
        assert_eq!(
            titles(&target, &[33, 1, 2, 3, 0, 4, 5, 6]),
            [
                "Open Link in Browser",
                "Copy Link Address",
                "-",
                "#7",
                "Save Image As…",
                "-",
                "(Copy)",
                "(Paste)",
                "-",
                "Select All"
            ]
        );
    }

    #[test]
    fn a_link_that_no_browser_opens_has_no_entries() {
        for link in ["mailto:a@example.com", "javascript:void 0", "about:blank"] {
            let target = MenuTarget {
                link: link.to_string(),
                ..MenuTarget::default()
            };
            assert_eq!(titles(&target, &[]).len(), 4, "{link}");
        }
    }

    #[test]
    fn a_misspelled_word_comes_first() {
        let target = MenuTarget {
            editable: true,
            ..MenuTarget::default()
        };
        assert_eq!(
            titles(&target, &SPELLING),
            [
                "#0",
                "#1",
                "-",
                "#4 Add to Dictionary",
                "-",
                "(Cut)",
                "(Copy)",
                "Paste",
                "-",
                "Select All"
            ]
        );
        assert_eq!(
            titles(&target, &[16, 0, 17, 18, 0])[..4],
            ["#0 No suggestions", "-", "#3 Add to Dictionary", "-"]
        );
    }
}
