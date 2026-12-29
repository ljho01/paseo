//! The icons of a remote host's pages. The app loads a tab's icon itself, which
//! would go past the tunnel, so it gets these as they are.

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, MainThreadMarker, Message};
use objc2_foundation::{
    NSArray, NSData, NSDataBase64EncodingOptions, NSError, NSHTTPURLResponse, NSMutableCopying,
    NSObject, NSObjectProtocol, NSOperationQueue, NSString, NSURLRequest, NSURLResponse,
    NSURLSession, NSURLSessionConfiguration, NSURLSessionDelegate, NSURLSessionTask,
    NSURLSessionTaskDelegate, NSURL,
};

use super::page::Page;
use super::store;
use crate::loopback;

/// The app keeps the icon with the tab, so it must not be a large picture.
const MAX_BYTES: usize = 256 * 1024;

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PaseoBrowserIconRedirects"]
    struct Redirects;

    unsafe impl NSObjectProtocol for Redirects {}

    unsafe impl NSURLSessionDelegate for Redirects {}

    unsafe impl NSURLSessionTaskDelegate for Redirects {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirect(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            request: &NSURLRequest,
            go_on: &block2::DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            let url = request.URL().and_then(|url| url.absoluteString());
            let url = url.map(|url| url.to_string()).unwrap_or_default();
            let request = request.mutableCopy();
            request.setURL(address(&url).as_deref());
            go_on.call((Retained::as_ptr(&request).cast_mut().cast(),));
        }
    }
);

fn address(url: &str) -> Option<Retained<NSURL>> {
    NSURL::URLWithString(&NSString::from_str(&loopback::aliased(url)))
}

/// Gives `page` the icon at `url` as a data URL, or an empty one without it.
pub fn load(page: &Page, url: String, mtm: MainThreadMarker) {
    let store = store::of(page.partition(), mtm);
    // SAFETY: the list that `remote::bind` set, which both take.
    let proxies: Option<Retained<NSArray>> = unsafe { msg_send![&store, proxyConfigurations] };
    let (Some(proxies), Some(address)) = (proxies.filter(|list| !list.is_empty()), address(&url))
    else {
        return page.set_icon(&url, String::new());
    };
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    // SAFETY: a plain initializer.
    let redirects: Retained<Redirects> = unsafe { msg_send![Redirects::alloc(), init] };
    let page = Weak::from_retained(&page.retain());
    let completion = block2::RcBlock::new(
        move |data: *mut NSData, response: *mut NSURLResponse, _error: *mut NSError| {
            // SAFETY: the session passes null or a live object for each.
            let icon = unsafe { data_url(data.as_ref(), response.as_ref()) };
            if let Some(page) = page.load() {
                page.set_icon(&url, icon.unwrap_or_default());
            }
        },
    );
    // SAFETY: the proxies are of the kind the property takes. The block stays on the
    // main thread, whose queue calls it.
    unsafe {
        let _: () = msg_send![&configuration, setProxyConfigurations: &*proxies];
        let session = NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
            &configuration,
            Some(ProtocolObject::from_ref(&*redirects)),
            Some(&NSOperationQueue::mainQueue()),
        );
        session
            .dataTaskWithURL_completionHandler(&address, &completion)
            .resume();
        session.finishTasksAndInvalidate();
    }
}

fn data_url(data: Option<&NSData>, response: Option<&NSURLResponse>) -> Option<String> {
    let (data, response) = (data?, response?);
    let status = response
        .downcast_ref::<NSHTTPURLResponse>()
        .map_or(200, |response| response.statusCode());
    let kind = response.MIMEType()?.to_string();
    if !(200..300).contains(&status) || !kind.starts_with("image/") || data.len() > MAX_BYTES {
        return None;
    }
    let base64 = data.base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
    Some(format!("data:{kind};base64,{base64}"))
}
