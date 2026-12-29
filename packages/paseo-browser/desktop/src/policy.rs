//! What pages may do, as in the Electron app.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

/// Whether a page may be at `url`: only web pages and the empty page.
pub fn allows_url(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(scheme, _)| scheme);
    url.is_empty()
        || url.eq_ignore_ascii_case("about:blank")
        || scheme.is_some_and(|scheme| {
            scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
        })
}

/// Whether a frame inside a page may be at `url`. Its own markup is content the
/// page already has.
pub fn allows_frame_url(url: &str) -> bool {
    allows_url(url) || url.eq_ignore_ascii_case("about:srcdoc")
}

/// Whether a link may save `url` to a file. Files that a page makes itself have
/// `blob:` and `data:` URLs.
pub fn allows_download(url: &str) -> bool {
    allows_url(url) || url.starts_with("blob:") || url.starts_with("data:")
}

/// How a page that asks for a new window gets it.
#[derive(Debug, PartialEq, Eq)]
pub enum NewWindow {
    Refused,
    /// A window of its own, which keeps `window.opener`.
    Popup,
    /// A tab of the workspace, which only takes the URL.
    Tab,
}

/// `wants_popup` is the browser's reading of the features the page asked for. A
/// form that posts needs a real window too: a tab would turn it into a GET.
pub fn new_window(url: &str, wants_popup: bool, has_body: bool) -> NewWindow {
    if !allows_url(url) {
        NewWindow::Refused
    } else if wants_popup || has_body {
        NewWindow::Popup
    } else {
        NewWindow::Tab
    }
}

/// The keys the app keeps from the page.
#[derive(Debug, PartialEq, Eq)]
pub enum ReservedKey {
    FocusUrl,
    Reload,
    ForceReload,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Modifiers {
    pub command: bool,
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}

pub fn reserved_key(key: &str, modifiers: Modifiers) -> Option<ReservedKey> {
    if !modifiers.command || modifiers.control || modifiers.option {
        return None;
    }
    match (key.to_ascii_lowercase().as_str(), modifiers.shift) {
        ("l", false) => Some(ReservedKey::FocusUrl),
        ("r", false) => Some(ReservedKey::Reload),
        ("r", true) => Some(ReservedKey::ForceReload),
        _ => None,
    }
}

/// The scale of a zoom level: 20 percent for each step, as in Chromium.
pub fn zoom_scale(level: f64) -> f64 {
    1.2_f64.powf(level)
}

/// The levels of 25 and 500 percent, where Chromium stops.
pub const ZOOM_LEVELS: std::ops::RangeInclusive<f64> = -7.603..=8.827;

/// A load that failed, by the name and number that Chromium has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadError(&'static str, i32);

impl LoadError {
    pub const FAILED: Self = Self("ERR_FAILED", -2);
    pub const ABORTED: Self = Self("ERR_ABORTED", -3);
    pub const SOCKS_CONNECTION_FAILED: Self = Self("ERR_SOCKS_CONNECTION_FAILED", -120);
    pub const INVALID_URL: Self = Self("ERR_INVALID_URL", -300);
    pub const UNSAFE_PORT: Self = Self("ERR_UNSAFE_PORT", -312);

    /// The error for a code of `NSURLErrorDomain`. `cause` is the system's error
    /// number beneath it, and `has_page` whether the page had begun to arrive.
    pub fn of(code: isize, cause: Option<isize>, has_page: bool) -> Self {
        match code {
            -999 => Self::ABORTED,
            -1000 | -1002 => Self::INVALID_URL,
            -1001 => Self("ERR_CONNECTION_TIMED_OUT", -118),
            -1003 | -1006 => Self("ERR_NAME_NOT_RESOLVED", -105),
            -1004 if cause.is_some_and(is_unreachable) => Self("ERR_ADDRESS_UNREACHABLE", -109),
            -1004 => Self("ERR_CONNECTION_REFUSED", -102),
            // Electron has no names for a page that ends early and for one that does
            // not decode.
            -1005 if has_page => Self("", -354),
            -1015 | -1016 => Self("", -330),
            // The system does not tell a server that hangs up from one that resets
            // the connection.
            -1005 => Self("ERR_EMPTY_RESPONSE", -324),
            -1007 => Self("ERR_TOO_MANY_REDIRECTS", -310),
            -1009 => Self("ERR_INTERNET_DISCONNECTED", -106),
            -1011 => Self("ERR_INVALID_RESPONSE", -320),
            -1017 => Self("ERR_INVALID_HTTP_RESPONSE", -370),
            -1022 => Self("ERR_BLOCKED_BY_CLIENT", -20),
            -1102 => Self("ERR_UNSAFE_REDIRECT", -311),
            -1200 => Self("ERR_SSL_PROTOCOL_ERROR", -107),
            -1201 | -1204 => Self("ERR_CERT_DATE_INVALID", -201),
            -1202 | -1203 => Self("ERR_CERT_AUTHORITY_INVALID", -202),
            -1205 | -1206 => Self("ERR_BAD_SSL_CLIENT_AUTH_CERT", -117),
            _ => Self::FAILED,
        }
    }

    /// What the pane shows before the address.
    pub fn name(self) -> &'static str {
        match self.0 {
            "" => "Failed to load page",
            name => name,
        }
    }

    /// Electron's text for who asked for the load.
    pub fn of_url(self, url: &str) -> String {
        format!("{} ({}) loading '{url}'", self.0, self.1)
    }
}

/// `ENETDOWN`, `ENETUNREACH`, `EHOSTDOWN` and `EHOSTUNREACH`.
fn is_unreachable(cause: isize) -> bool {
    matches!(cause, 50 | 51 | 64 | 65)
}

/// Whether a load through a proxy that fails with `code` did not get to a server.
/// Chromium does not tell why, and the system calls a refused connection a bad URL.
pub fn is_proxy_error(code: isize) -> bool {
    matches!(code, -1000 | -1003 | -1004 | -1005 | -1006 | -1009)
}

/// Where the top left corner of a popup goes, in AppKit's coordinates: up from the
/// bottom of the main screen, which has the size `main`. Like WebKit's `screenX` and
/// `screenY`, `place` counts from the left of the main screen, but down from the top
/// of the screen that the app's window is on, which is at `screen_top`.
pub fn popup_corner(
    place: Option<(f64, f64)>,
    size: (f64, f64),
    main: (f64, f64),
    screen_top: f64,
) -> (f64, f64) {
    match place {
        Some((left, top)) => (left, screen_top - top),
        None => ((main.0 - size.0) / 2.0, (main.1 + size.1) / 2.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_and_the_empty_page_open() {
        for url in [
            "http://localhost:3000/a",
            "https://example.com",
            "HTTPS://EXAMPLE.COM",
            "about:blank",
            "",
        ] {
            assert!(allows_url(url), "{url}");
        }
        for url in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,a",
            "blob:https://example.com/1",
            "paseo://h/local",
            "about:srcdoc",
            "example.com",
        ] {
            assert!(!allows_url(url), "{url}");
        }
        assert!(allows_frame_url("about:srcdoc"));
        assert!(!allows_frame_url("data:text/html,a"));
        assert!(allows_download("blob:https://example.com/1"));
        assert!(!allows_download("file:///etc/hosts"));
    }

    #[test]
    fn a_new_window_is_a_popup_only_when_the_page_needs_one() {
        let url = "https://example.com/login";
        assert_eq!(new_window(url, true, false), NewWindow::Popup);
        assert_eq!(new_window(url, false, true), NewWindow::Popup);
        assert_eq!(new_window(url, false, false), NewWindow::Tab);
        assert_eq!(
            new_window("file:///etc/hosts", true, true),
            NewWindow::Refused
        );
    }

    #[test]
    fn a_popup_goes_where_its_page_asked_on_the_screen_of_the_app() {
        let (size, main) = ((500.0, 400.0), (1500.0, 1000.0));
        // `screenX` and `screenY` of the page, so the corner of the app's window.
        let place = Some((-400.0, 100.0));
        assert_eq!(popup_corner(place, size, main, 1000.0), (-400.0, 900.0));
        // A second screen above the main one.
        assert_eq!(popup_corner(place, size, main, 2400.0), (-400.0, 2300.0));
        // The middle of the main screen, whichever one the app is on.
        assert_eq!(popup_corner(None, size, main, 1000.0), (500.0, 700.0));
        assert_eq!(popup_corner(None, size, main, 2400.0), (500.0, 700.0));
    }

    #[test]
    fn the_app_keeps_command_l_and_command_r() {
        let command = Modifiers {
            command: true,
            ..Modifiers::default()
        };
        let shift = Modifiers {
            shift: true,
            ..command
        };
        assert_eq!(reserved_key("l", command), Some(ReservedKey::FocusUrl));
        assert_eq!(reserved_key("r", command), Some(ReservedKey::Reload));
        assert_eq!(reserved_key("R", shift), Some(ReservedKey::ForceReload));
        assert_eq!(reserved_key("l", shift), None);
        assert_eq!(reserved_key("l", Modifiers::default()), None);
        for modifiers in [
            Modifiers {
                control: true,
                ..command
            },
            Modifiers {
                option: true,
                ..command
            },
        ] {
            assert_eq!(reserved_key("r", modifiers), None);
        }
    }

    #[test]
    fn failed_loads_have_the_texts_of_electron() {
        let url = "http://localhost:1/";
        let texts = |error: LoadError| (error.name(), error.of_url(url));
        assert_eq!(
            texts(LoadError::of(-1004, Some(61), false)),
            (
                "ERR_CONNECTION_REFUSED",
                "ERR_CONNECTION_REFUSED (-102) loading 'http://localhost:1/'".to_string()
            )
        );
        assert_eq!(
            LoadError::of(-1004, Some(64), false).name(),
            "ERR_ADDRESS_UNREACHABLE"
        );
        assert_eq!(
            LoadError::of(-1005, None, false).name(),
            "ERR_EMPTY_RESPONSE"
        );
        assert_eq!(
            texts(LoadError::of(-1005, None, true)),
            (
                "Failed to load page",
                " (-354) loading 'http://localhost:1/'".to_string()
            )
        );
        assert_eq!(LoadError::of(-9999, None, false), LoadError::FAILED);
    }
}
