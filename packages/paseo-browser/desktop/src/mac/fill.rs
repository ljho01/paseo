//! Fills a partition that is new to this app with what another browser kept in it: cookies, and the
//! `localStorage` of its sites. WebKit has a public way to set the first. The second belongs to an
//! origin, so a page nobody sees stands in for each site without asking its server for anything.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::OnceLock;

use block2::RcBlock;
use futures::channel::oneshot;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{
    ns_string, NSDate, NSError, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires,
    NSHTTPCookieName, NSHTTPCookiePath, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy,
    NSHTTPCookieSameSiteStrict, NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary,
    NSObject, NSObjectProtocol, NSRect, NSString,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationDelegate, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};

use super::store;
use super::web_view::request;

pub struct Contents {
    pub cookies: Vec<Cookie>,
    pub sites: Vec<Site>,
}

pub struct Cookie {
    pub name: String,
    pub value: String,
    /// With a dot in front when subdomains get the cookie too.
    pub domain: String,
    pub path: String,
    /// In seconds since 1970.
    pub expires: f64,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<SameSite>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SameSite {
    Lax,
    Strict,
}

pub struct Site {
    pub origin: String,
    /// The `localStorage` as JSON, a list of pairs of a key and its value.
    pub storage: String,
}

/// Answers what a partition starts with, once for each start of the app that uses the partition.
type Filler = fn(partition: &str) -> Option<Contents>;

static FILLER: OnceLock<Filler> = OnceLock::new();

/// Lets `filler` say what a partition holds before its first page loads.
pub fn fill_partitions(filler: Filler) {
    let _ = FILLER.set(filler);
}

type Waiting = Vec<Box<dyn FnOnce()>>;

thread_local! {
    /// The partitions this start has used, with what waits until they are filled.
    static USED: RefCell<HashMap<String, Option<Waiting>>> = RefCell::default();
}

/// Runs `then` when a page of `partition` can load `url`: at once, but for the first one of a
/// partition that has to be filled.
pub fn before_load(
    partition: &str,
    url: &str,
    mtm: MainThreadMarker,
    then: impl FnOnce() + 'static,
) {
    let used = USED.with_borrow_mut(|used| match used.get_mut(partition) {
        Some(Some(waiting)) => {
            waiting.push(Box::new(then));
            None
        }
        Some(None) => Some((true, then)),
        None => {
            used.insert(partition.to_string(), None);
            Some((false, then))
        }
    });
    let Some((is_filled, then)) = used else {
        return;
    };
    let filler = FILLER.get().filter(|_| !is_filled);
    let Some(mut contents) = filler.and_then(|filler| filler(partition)) else {
        return then();
    };
    let first: Waiting = vec![Box::new(then)];
    USED.with_borrow_mut(|used| used.insert(partition.to_string(), Some(first)));
    // The page waits for its own site, and the others follow while it loads.
    contents
        .sites
        .sort_by_key(|site| !is_page_of(url, &site.origin));
    let own = contents
        .sites
        .first()
        .is_some_and(|site| is_page_of(url, &site.origin));
    let store = store::of(partition, mtm);
    let writer = SiteWriter::new(&store, partition, contents.sites, mtm);
    let filled = partition.to_string();
    let ready = move || {
        let waiting = USED.with_borrow_mut(|used| used.insert(filled, None));
        for then in waiting.flatten().into_iter().flatten() {
            then();
        }
    };
    set_cookies(&store, &contents.cookies, move || {
        if own {
            writer.ivars().ready.replace(Some(Box::new(ready)));
        } else {
            ready();
        }
        writer.load_next();
    });
}

/// Stops filling `partition`, and keeps what was there for it from ever coming back. By the end,
/// nothing writes to the partition any more.
pub async fn forget(partition: &str) {
    if USED.with_borrow(|used| !used.contains_key(partition)) {
        if let Some(filler) = FILLER.get() {
            drop(filler(partition));
        }
    }
    let ended = WRITING.with_borrow(|writing| {
        let writer = writing
            .iter()
            .find(|writer| writer.ivars().partition == partition)?;
        writer.ivars().sites.borrow_mut().clear();
        let (until_end, ended) = oneshot::channel::<()>();
        writer.ivars().until_end.borrow_mut().push(until_end);
        Some(ended)
    });
    if let Some(ended) = ended {
        let _ = ended.await;
    }
}

fn is_page_of(url: &str, origin: &str) -> bool {
    url.strip_prefix(origin)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

fn set_cookies(store: &WKWebsiteDataStore, cookies: &[Cookie], done: impl FnOnce() + 'static) {
    // SAFETY: plain calls on the main thread; WebKit calls each block once, also there.
    unsafe {
        let jar = store.httpCookieStore();
        let cookies: Vec<_> = cookies.iter().filter_map(http_cookie).collect();
        if cookies.is_empty() {
            return done();
        }
        let left = Rc::new(Cell::new(cookies.len()));
        let done = Rc::new(Cell::new(Some(done)));
        for cookie in cookies {
            let (left, done) = (left.clone(), done.clone());
            let set = RcBlock::new(move || {
                left.set(left.get() - 1);
                if left.get() > 0 {
                    return;
                }
                if let Some(done) = done.take() {
                    done();
                }
            });
            jar.setCookie_completionHandler(&cookie, Some(&set));
        }
    }
}

fn http_cookie(cookie: &Cookie) -> Option<Retained<NSHTTPCookie>> {
    let properties = NSMutableDictionary::<NSString, AnyObject>::new();
    let set = |key: &NSString, value: &str| {
        let value = NSString::from_str(value);
        // SAFETY: a dictionary that is ours, with a key that copies itself.
        unsafe {
            properties.setObject_forKey(&value, ProtocolObject::from_ref(key));
        }
    };
    // SAFETY: Foundation's constants, and what its documentation wants for each of them. `HttpOnly`
    // is the name `isHTTPOnly` reads, which has no constant.
    unsafe {
        set(NSHTTPCookieName, &cookie.name);
        set(NSHTTPCookieValue, &cookie.value);
        set(NSHTTPCookieDomain, &cookie.domain);
        set(NSHTTPCookiePath, &cookie.path);
        properties.setObject_forKey(
            &NSDate::dateWithTimeIntervalSince1970(cookie.expires),
            ProtocolObject::from_ref(NSHTTPCookieExpires),
        );
        if cookie.secure {
            set(NSHTTPCookieSecure, "TRUE");
        }
        if cookie.http_only {
            set(ns_string!("HttpOnly"), "TRUE");
        }
        if let Some(same_site) = cookie.same_site {
            let policy = match same_site {
                SameSite::Lax => NSHTTPCookieSameSiteLax,
                SameSite::Strict => NSHTTPCookieSameSiteStrict,
            };
            properties
                .setObject_forKey(policy, ProtocolObject::from_ref(NSHTTPCookieSameSitePolicy));
        }
        NSHTTPCookie::cookieWithProperties(&properties)
    }
}

struct SiteWriterIvars {
    web_view: Retained<WKWebView>,
    partition: String,
    sites: RefCell<VecDeque<Site>>,
    /// What waits for the site that is written now.
    ready: RefCell<Option<Box<dyn FnOnce()>>>,
    /// Dropped when nothing is written any more.
    until_end: RefCell<Vec<oneshot::Sender<()>>>,
}

thread_local! {
    /// A web view only holds its delegate weakly.
    static WRITING: RefCell<Vec<Retained<SiteWriter>>> = RefCell::default();
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserSiteWriter"]
    #[ivars = SiteWriterIvars]
    struct SiteWriter;

    unsafe impl NSObjectProtocol for SiteWriter {}

    unsafe impl WKNavigationDelegate for SiteWriter {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.next();
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _: &WKWebView, _: Option<&WKNavigation>, _: &NSError) {
            self.next();
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_to_load(&self, _: &WKWebView, _: Option<&WKNavigation>, _: &NSError) {
            self.next();
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_ended(&self, _web_view: &WKWebView) {
            self.next();
        }
    }
);

impl SiteWriter {
    /// Writes the storage of `sites` once `load_next` is called.
    fn new(
        store: &WKWebsiteDataStore,
        partition: &str,
        sites: Vec<Site>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        // SAFETY: plain constructors and setters on the main thread.
        unsafe {
            let configuration = WKWebViewConfiguration::new(mtm);
            configuration.setWebsiteDataStore(store);
            let web_view = WKWebView::initWithFrame_configuration(
                mtm.alloc(),
                NSRect::default(),
                &configuration,
            );
            let this = mtm.alloc::<Self>().set_ivars(SiteWriterIvars {
                web_view,
                partition: partition.to_string(),
                sites: RefCell::new(sites.into()),
                ready: RefCell::default(),
                until_end: RefCell::default(),
            });
            let this: Retained<Self> = msg_send![super(this), init];
            this.ivars()
                .web_view
                .setNavigationDelegate(Some(ProtocolObject::from_ref(&*this)));
            WRITING.with_borrow_mut(|writing| writing.push(this.clone()));
            this
        }
    }

    /// The site that loaded has written its storage.
    fn next(&self) {
        self.let_pages_load();
        self.load_next();
    }

    fn let_pages_load(&self) {
        if let Some(ready) = self.ivars().ready.take() {
            ready();
        }
    }

    fn load_next(&self) {
        loop {
            let next = self.ivars().sites.borrow_mut().pop_front();
            let Some(site) = next else { break };
            if let Some(request) = request(&site.origin) {
                let html = NSString::from_str(&writer(&site.storage));
                // SAFETY: a plain call on the main thread.
                unsafe {
                    self.ivars()
                        .web_view
                        .loadSimulatedRequest_responseHTMLString(&request, &html);
                }
                return;
            }
        }
        // SAFETY: a plain setter on the main thread.
        unsafe { self.ivars().web_view.setNavigationDelegate(None) };
        self.let_pages_load();
        self.ivars().until_end.take();
        WRITING.with_borrow_mut(|writing| writing.retain(|other| !std::ptr::eq(&**other, self)));
    }
}

/// A page that writes `storage`, but for what the site has stored in this app already.
fn writer(storage: &str) -> String {
    // Inside a script, a string must not hold the start of a tag.
    let storage = storage.replace('<', "\\u003c");
    format!(
        "<meta charset=utf-8><script>for (const [key, value] of {storage}) {{
  try {{
    if (localStorage.getItem(key) === null) localStorage.setItem(key, value);
  }} catch {{}}
}}</script>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_belongs_to_the_site_it_is_on() {
        let origin = "http://localhost:80";
        for url in [
            "http://localhost:80",
            "http://localhost:80/a",
            "http://localhost:80?a",
        ] {
            assert!(is_page_of(url, origin), "{url}");
        }
        for url in [
            "http://localhost:8080/",
            "https://localhost:80/",
            "about:blank",
            "",
        ] {
            assert!(!is_page_of(url, origin), "{url}");
        }
    }

    #[test]
    fn a_stored_value_cannot_end_the_script() {
        let page = writer(r#"[["a","</script><!--"]]"#);
        assert_eq!(page.matches('<').count(), 3);
        assert!(page.contains(r#"[["a","\u003c/script>\u003c!--"]]"#));
    }

    #[test]
    fn a_cookie_keeps_what_guards_it() {
        let cookie = |domain: &str, guarded: bool| Cookie {
            name: "session".into(),
            value: "a=b, c".into(),
            domain: domain.into(),
            path: "/app".into(),
            expires: 4_000_000_000.0,
            secure: guarded,
            http_only: guarded,
            same_site: guarded.then_some(SameSite::Strict),
        };
        let guarded = http_cookie(&cookie(".example.com", true)).unwrap();
        assert_eq!(guarded.value().to_string(), "a=b, c");
        assert_eq!(guarded.domain().to_string(), ".example.com");
        assert_eq!(guarded.path().to_string(), "/app");
        assert!(guarded.isSecure() && guarded.isHTTPOnly() && !guarded.isSessionOnly());
        // SAFETY: a constant of Foundation.
        let strict = unsafe { NSHTTPCookieSameSiteStrict };
        assert_eq!(guarded.sameSitePolicy().as_deref(), Some(strict));

        let open = http_cookie(&cookie("example.com", false)).unwrap();
        assert_eq!(open.domain().to_string(), "example.com");
        assert!(!open.isSecure() && !open.isHTTPOnly());
        assert_eq!(open.sameSitePolicy(), None);
    }
}
