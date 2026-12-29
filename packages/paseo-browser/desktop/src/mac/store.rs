//! Where pages keep cookies, storage and caches: a WebKit data store for each
//! partition, which survives a restart of the app.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_foundation::{NSDate, NSError, NSString, NSUUID};
use objc2_web_kit::WKWebsiteDataStore;
use sha2::{Digest, Sha256};

thread_local! {
    /// WebKit wants one object for each store: what is set on one (a proxy, for
    /// example) is not seen by another.
    static STORES: RefCell<HashMap<String, Retained<WKWebsiteDataStore>>> = RefCell::default();
}

/// WebKit names a store by a UUID, so the partition's name is folded into one.
fn identifier(partition: &str) -> Retained<NSUUID> {
    let digest = Sha256::digest(partition.as_bytes());
    let mut bytes: [u8; 16] = digest[..16].try_into().expect("a digest has 32 bytes");
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    // From text, because `NSUUID::from_bytes` fails objc2's check of method types on macOS 27, which
    // debug builds make.
    let mut text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    for dash in [20, 16, 12, 8] {
        text.insert(dash, '-');
    }
    NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(&text)).expect("a UUID")
}

pub fn of(partition: &str, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    STORES.with_borrow_mut(|stores| {
        stores
            .entry(partition.to_string())
            // SAFETY: a plain constructor on the main thread.
            .or_insert_with(|| unsafe {
                WKWebsiteDataStore::dataStoreForIdentifier(&identifier(partition), mtm)
            })
            .clone()
    })
}

/// Deletes everything in the store.
pub async fn clear(partition: &str, mtm: MainThreadMarker) {
    super::fill::forget(partition).await;
    let store = of(partition, mtm);
    let (done, finished) = futures::channel::oneshot::channel();
    let done = std::cell::Cell::new(Some(done));
    let completion = block2::RcBlock::new(move || {
        if let Some(done) = done.take() {
            let _ = done.send(());
        }
    });
    // SAFETY: plain calls on the main thread; WebKit calls the block once.
    unsafe {
        store.removeDataOfTypes_modifiedSince_completionHandler(
            &WKWebsiteDataStore::allWebsiteDataTypes(mtm),
            &NSDate::distantPast(),
            &completion,
        );
    }
    let _ = finished.await;
}

/// Deletes the store itself, which no page may be using any more. Its data has
/// to go first: WebKit refuses to delete a store that is still open somewhere.
pub async fn remove(partition: &str, mtm: MainThreadMarker) -> Result<(), String> {
    clear(partition, mtm).await;
    STORES.with_borrow_mut(|stores| stores.remove(partition));
    let (done, finished) = futures::channel::oneshot::channel();
    let done = std::cell::Cell::new(Some(done));
    let completion = block2::RcBlock::new(move |error: *mut NSError| {
        // SAFETY: WebKit passes null or a live error.
        let error = unsafe { error.as_ref() }.map(|error| error.localizedDescription().to_string());
        if let Some(done) = done.take() {
            let _ = done.send(error);
        }
    });
    // SAFETY: a plain call on the main thread; WebKit calls the block once.
    unsafe {
        WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
            &identifier(partition),
            &completion,
            mtm,
        );
    }
    match finished.await {
        Ok(Some(error)) => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::identifier;
    use sha2::{Digest, Sha256};

    #[test]
    fn partitions_have_stores_of_their_own() {
        let first = identifier("persist:paseo-browser");
        assert_eq!(first, identifier("persist:paseo-browser"));
        assert_ne!(first, identifier("persist:paseo-profile-work"));
        let start: String = Sha256::digest(b"persist:paseo-browser")[..4]
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        assert!(first.UUIDString().to_string().starts_with(&start));
    }
}
