//! Files that a page saves, and links that open outside the app.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSModalResponseOK, NSSavePanel, NSWorkspace};
use objc2_foundation::{
    NSFileManager, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSString, NSURLRequest,
    NSURLResponse, NSURL,
};
use objc2_web_kit::{WKDownload, WKDownloadDelegate, WKDownloadRedirectPolicy};

use super::dialogs;
use super::web_view::{request, PageWebView};
use crate::{loopback, policy};

define_class!(
    /// Asks where to put each file. One object serves the pages of this Mac and one
    /// those of remote hosts, because a download goes on after its page has closed
    /// and does not keep its delegate.
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserDownloads"]
    #[ivars = DownloadsIvars]
    struct Downloads;

    unsafe impl NSObjectProtocol for Downloads {}

    unsafe impl WKDownloadDelegate for Downloads {
        // The content rules, which keep a remote host's page off this Mac, do not
        // see where a server sends a download.
        #[unsafe(method(download:willPerformHTTPRedirection:newRequest:decisionHandler:))]
        fn redirect(
            &self,
            _download: &WKDownload,
            _response: &NSHTTPURLResponse,
            request: &NSURLRequest,
            decide: &block2::DynBlock<dyn Fn(WKDownloadRedirectPolicy)>,
        ) {
            let url = request.URL().and_then(|url| url.absoluteString());
            let leaves = self.ivars().are_remote
                && url.is_some_and(|url| loopback::is_loopback(&url.to_string()));
            decide.call((if leaves {
                WKDownloadRedirectPolicy::Cancel
            } else {
                WKDownloadRedirectPolicy::Allow
            },));
        }

        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            download: &WKDownload,
            _response: &NSURLResponse,
            suggested: &NSString,
            answer: &block2::DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let panel = NSSavePanel::savePanel(self.mtm());
            panel.setNameFieldStringValue(suggested);
            let answer = answer.copy();
            let chosen = panel.clone();
            // SAFETY: a plain getter on the main thread.
            let window = unsafe { download.webView() }.and_then(|view| view.window());
            dialogs::show_panel(&panel, window.as_deref(), move |response| {
                let url = (response == NSModalResponseOK)
                    .then(|| chosen.URL())
                    .flatten();
                if let Some(url) = &url {
                    // The panel asked about replacing the file, and WebKit only
                    // writes a new one.
                    let _ = NSFileManager::defaultManager().removeItemAtURL_error(url);
                }
                answer.call((url.as_deref().map_or(std::ptr::null_mut(), |url| {
                    std::ptr::from_ref(url).cast_mut()
                }),));
            });
        }
    }
);

struct DownloadsIvars {
    are_remote: bool,
}

impl Downloads {
    fn new(are_remote: bool) -> Retained<Self> {
        let mtm = MainThreadMarker::new().expect("pages are on the main thread");
        let this = mtm.alloc::<Self>().set_ivars(DownloadsIvars { are_remote });
        // SAFETY: the superclass's initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    static LOCAL: Retained<Downloads> = Downloads::new(false);
    static REMOTE: Retained<Downloads> = Downloads::new(true);
}

/// `is_remote` is whether the download is of a page of a remote host.
pub fn take(download: &WKDownload, is_remote: bool) {
    let downloads = if is_remote { &REMOTE } else { &LOCAL };
    downloads.with(|downloads| {
        // SAFETY: the download keeps a weak reference, and the thread the object.
        unsafe { download.setDelegate(Some(ProtocolObject::from_ref(&**downloads))) };
    });
}

/// Saves what is at `url`, with the cookies of the page.
pub fn start(web_view: &PageWebView, url: &str, is_remote: bool) {
    let Some(request) = request(url).filter(|_| policy::allows_download(url)) else {
        return;
    };
    let completion = block2::RcBlock::new(move |download: std::ptr::NonNull<WKDownload>| {
        // SAFETY: WebKit passes the download it started.
        take(unsafe { download.as_ref() }, is_remote);
    });
    // SAFETY: a plain call on the main thread; WebKit calls the block once.
    unsafe { web_view.startDownloadUsingRequest_completionHandler(&request, &completion) };
}

/// Opens a web link in the system's browser.
pub fn open_outside(url: &str) {
    if !policy::allows_url(url) {
        return;
    }
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}
