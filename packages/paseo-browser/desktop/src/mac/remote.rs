//! What keeps the pages of a remote host on its network: they reach nothing but
//! through a port of `proxy`, and what WebKit would send past it is off.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, CString};

use futures::channel::oneshot;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{msg_send, sel, MainThreadMarker};
use objc2_foundation::{
    ns_string, NSArray, NSDictionary, NSError, NSObject, NSObjectProtocol, NSSet, NSString,
};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKPreferences, WKUserContentController,
    WKWebViewConfiguration, WKWebpagePreferences,
};

use rn_gpui_module::{log_error, HostId, ModuleError};

use super::{features, store};
use crate::{loopback, proxy};

pub const SCRIPT: &str = include_str!("remote.js");

const PARTITION_PREFIX: &str = "persist:paseo-browser-host-";
const RULES: &str = "paseo-loopback";

/// Features that open connections of their own, or run scripts that the content
/// rules do not see. A page of a remote host has none of them.
const REQUIRED_OFF: [&str; 4] = [
    "PeerConnectionEnabled",
    "ServiceWorkersEnabled",
    "SharedWorkerEnabled",
    "WebTransportEnabled",
];
const OFF: [&str; 4] = [
    "LinkPreconnect",
    "LinkPreconnectEarlyHintsEnabled",
    "SafeBrowsingEnabled",
    "SpeculationRulesPrefetchEnabled",
];

#[link(name = "Network", kind = "framework")]
extern "C" {
    // Each returns an object with a reference of its own.
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> *mut NSObject;
    fn nw_proxy_config_create_socksv5(endpoint: *mut NSObject) -> *mut NSObject;
    fn nw_proxy_config_set_username_and_password(
        config: *mut NSObject,
        user: *const c_char,
        password: *const c_char,
    );
    fn nw_proxy_config_set_failover_allowed(config: *mut NSObject, allowed: Bool);
}

thread_local! {
    static CONTENT_RULES: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
    /// The ports of each partition, one for each window that has a tunnel to the
    /// host. The pages of all windows go through the last.
    static BOUND: RefCell<HashMap<String, Vec<(HostId, u16)>>> = RefCell::default();
}

pub fn is_remote(partition: &str) -> bool {
    partition.starts_with(PARTITION_PREFIX)
}

/// Whether the pages of `partition` have their way to the network, which only
/// those of remote hosts have to wait for.
pub fn can_open(partition: &str) -> bool {
    !is_remote(partition) || BOUND.with_borrow(|bound| bound.contains_key(partition))
}

pub fn forget(partition: &str) {
    BOUND.with_borrow_mut(|bound| bound.remove(partition));
}

/// The configuration of a proxy at `port`, and no connection without it.
fn configuration(port: u16) -> Result<Retained<NSObject>, String> {
    let password = proxy::password(port).ok_or("The proxy port is closed")?;
    let text = |text: &str| CString::new(text).map_err(|error| error.to_string());
    let (host, port) = (text("127.0.0.1")?, text(&port.to_string())?);
    let (user, password) = (text(proxy::USER)?, text(&password)?);
    // SAFETY: the texts live through the calls, which take the objects the ones
    // before them made. Each result has a reference that `Retained` takes over.
    unsafe {
        let endpoint = Retained::from_raw(nw_endpoint_create_host(host.as_ptr(), port.as_ptr()))
            .ok_or("The proxy port has no address")?;
        let endpoint = Retained::as_ptr(&endpoint).cast_mut();
        let config = Retained::from_raw(nw_proxy_config_create_socksv5(endpoint))
            .ok_or("The system has no SOCKS proxies")?;
        let raw = Retained::as_ptr(&config).cast_mut();
        nw_proxy_config_set_username_and_password(raw, user.as_ptr(), password.as_ptr());
        nw_proxy_config_set_failover_allowed(raw, Bool::NO);
        Ok(config)
    }
}

/// Sends the pages of `partition` through `port` of `window` from now on.
pub async fn bind(
    window: HostId,
    partition: &str,
    port: u16,
    mtm: MainThreadMarker,
) -> Result<(), String> {
    if !is_remote(partition) {
        return Err(format!("{partition} is not of a remote host"));
    }
    if !is_supported(mtm) {
        return Err(
            "This version of macOS cannot keep a remote host's pages off this computer's network"
                .into(),
        );
    }
    if CONTENT_RULES.with_borrow(Option::is_none) {
        let rules = compile_rules(mtm).await?;
        CONTENT_RULES.replace(Some(rules));
    }
    route(partition, port, mtm)?;
    BOUND.with_borrow_mut(|bound| {
        let ports = bound.entry(partition.to_string()).or_default();
        ports.retain(|(owner, _)| *owner != window);
        ports.push((window, port));
    });
    Ok(())
}

/// The ports of `window` have closed. Pages that went through one of them take
/// that of another window.
pub fn let_go(window: HostId, mtm: MainThreadMarker) {
    let moved = BOUND.with_borrow_mut(|bound| {
        let mut moved = Vec::new();
        for (partition, ports) in bound {
            let last = ports.last().copied();
            if ports.iter().any(|(owner, _)| *owner != window) {
                ports.retain(|(owner, _)| *owner != window);
            }
            match ports.last() {
                Some(next) if Some(*next) != last => moved.push((partition.clone(), next.1)),
                _ => {}
            }
        }
        moved
    });
    for (partition, port) in moved {
        if let Err(error) = route(&partition, port, mtm) {
            log_error("NativePaseoBrowser", &ModuleError::new(error));
        }
    }
}

fn route(partition: &str, port: u16, mtm: MainThreadMarker) -> Result<(), String> {
    let configurations = NSArray::from_retained_slice(&[configuration(port)?]);
    let store = store::of(partition, mtm);
    // SAFETY: a public property since macOS 14, which takes a list of these.
    unsafe {
        let _: () = msg_send![&store, setProxyConfigurations: &*configurations];
    }
    Ok(())
}

async fn compile_rules(mtm: MainThreadMarker) -> Result<Retained<WKContentRuleList>, String> {
    let (done, finished) = oneshot::channel();
    let done = std::cell::Cell::new(Some(done));
    let completion =
        block2::RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
            // SAFETY: WebKit passes null or a live object for each.
            let result = unsafe {
                Retained::retain(list).ok_or_else(|| {
                    let description = error.as_ref().map(|error| error.localizedDescription());
                    description.map_or_else(String::new, |text| text.to_string())
                })
            };
            if let Some(done) = done.take() {
                let _ = done.send(result);
            }
        });
    let rules = NSString::from_str(&loopback::content_rules());
    // SAFETY: plain calls on the main thread; WebKit calls the block once.
    unsafe {
        let store =
            WKContentRuleListStore::defaultStore(mtm).ok_or("There are no content rules")?;
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(ns_string!(RULES)),
            Some(&rules),
            Some(&completion),
        );
    }
    finished
        .await
        .unwrap_or_else(|_| Err("The content rules did not compile".into()))
}

/// Whether this WebKit has all that `configure` needs. It is private, so a later
/// one may not.
fn is_supported(mtm: MainThreadMarker) -> bool {
    let features = features::all();
    // SAFETY: a plain constructor on the main thread.
    let page = unsafe { WKWebpagePreferences::new(mtm) };
    let preferences = unsafe { WKPreferences::new(mtm) };
    REQUIRED_OFF
        .iter()
        .all(|name| features.iter().any(|(key, _)| key == name))
        && page.respondsToSelector(sel!(_setActiveContentRuleListActionPatterns:))
        && preferences.respondsToSelector(sel!(_setEnabled:forFeature:))
}

/// Prepares the pages that `configuration` makes, and the windows they open.
pub fn configure(configuration: &WKWebViewConfiguration) {
    // SAFETY: plain calls on the main thread. `bind` has checked the private
    // selectors, whose arguments are as in the headers of WebKit.
    unsafe {
        let preferences = configuration.preferences();
        features::turn_off(&preferences, &REQUIRED_OFF);
        features::turn_off(&preferences, &OFF);
        preferences.setFraudulentWebsiteWarningEnabled(false);
        if preferences.respondsToSelector(sel!(_setDNSPrefetchingEnabled:)) {
            let _: () = msg_send![&preferences, _setDNSPrefetchingEnabled: Bool::NO];
        }
        // A rule may only block. These allow the list's redirects.
        let everywhere = NSSet::from_retained_slice(&[NSString::from_str("*://*/*")]);
        let patterns = NSDictionary::from_slices(&[ns_string!(RULES)], &[&*everywhere]);
        let page: Retained<WKWebpagePreferences> = configuration.defaultWebpagePreferences();
        let _: () = msg_send![&page, _setActiveContentRuleListActionPatterns: &*patterns];
    }
}

pub fn install_rules(controller: &WKUserContentController) {
    CONTENT_RULES.with_borrow(|rules| {
        if let Some(rules) = rules {
            // SAFETY: a plain call on the main thread.
            unsafe { controller.addContentRuleList(rules) };
        }
    });
}
