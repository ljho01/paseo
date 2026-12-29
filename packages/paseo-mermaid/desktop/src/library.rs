//! The diagrams drawn lately, so that one that scrolls back into sight is there
//! at once. A request is its own name: the same one always gives the same
//! drawing.

use std::collections::HashMap;
use std::panic;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use futures::channel::oneshot;
use rn_gpui_module::{log_error, ModuleError};
use serde::Deserialize;

use crate::drawing::Drawing;
use crate::engine;

/// `None` when Mermaid cannot draw the request.
pub type Outcome = Option<Arc<Drawing>>;

/// More than the app itself remembers the sizes of.
const LIMIT: usize = 64;

#[derive(Default)]
struct Library {
    finished: HashMap<String, (Outcome, u64)>,
    waiting: HashMap<String, Vec<oneshot::Sender<Outcome>>>,
    uses: u64,
}

impl Library {
    fn find(&mut self, request: &str) -> Option<Outcome> {
        self.uses += 1;
        let (outcome, used) = self.finished.get_mut(request)?;
        *used = self.uses;
        Some(outcome.clone())
    }

    fn insert(&mut self, request: String, outcome: Outcome) {
        self.uses += 1;
        self.finished.insert(request, (outcome, self.uses));
        if self.finished.len() > LIMIT {
            let oldest = self.finished.iter().min_by_key(|(_, (_, used))| *used);
            if let Some(oldest) = oldest.map(|(request, _)| request.clone()) {
                self.finished.remove(&oldest);
            }
        }
    }
}

fn library() -> MutexGuard<'static, Library> {
    static LIBRARY: LazyLock<Mutex<Library>> = LazyLock::new(Mutex::default);
    LIBRARY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The outcome of a request that has one.
pub fn find(request: &str) -> Option<Outcome> {
    library().find(request)
}

/// Draws a request, unless it has been drawn or is being drawn.
pub async fn render(request: &str) -> Outcome {
    let (sender, receiver) = oneshot::channel();
    {
        let mut library = library();
        if let Some(outcome) = library.find(request) {
            return outcome;
        }
        let waiting = library.waiting.entry(request.to_string()).or_default();
        waiting.push(sender);
        if waiting.len() == 1 {
            let request = request.to_string();
            engine::run(request.clone(), move |answer| finish(request, answer));
        }
    }
    receiver.await.ok().flatten()
}

fn finish(request: String, answer: Option<String>) {
    // Those who wait get an answer even if a drawing makes one of the SVG crates panic.
    let parse = |answer: String| {
        let drawing = panic::catch_unwind(|| Drawing::parse(&answer, pixel_ratio(&request)));
        let error = match drawing {
            Ok(Ok(drawing)) => return drawing,
            Ok(Err(error)) => error.to_string(),
            Err(_) => "The drawing cannot be read".to_string(),
        };
        log_error("NativeMermaid", &ModuleError::new(error));
        None
    };
    let outcome = answer.and_then(parse);
    let outcome = outcome.map(Arc::new);
    let waiting = {
        let mut library = library();
        library.insert(request.clone(), outcome.clone());
        library.waiting.remove(&request)
    };
    for sender in waiting.into_iter().flatten() {
        let _ = sender.send(outcome.clone());
    }
}

fn pixel_ratio(request: &str) -> f64 {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Request {
        pixel_ratio: f64,
    }
    serde_json::from_str(request)
        .map(|request: Request| request.pixel_ratio)
        .ok()
        .filter(|ratio| *ratio > 0.)
        .unwrap_or(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_used_outcome_goes_first() {
        let mut library = Library::default();
        for index in 0..LIMIT {
            library.insert(index.to_string(), None);
        }
        assert!(library.find("0").is_some());

        library.insert("next".into(), None);

        assert!(library.find("0").is_some());
        assert!(library.find("1").is_none());
        assert_eq!(library.finished.len(), LIMIT);
    }

    #[test]
    fn a_request_says_its_pixel_ratio() {
        assert_eq!(pixel_ratio(r#"{"source":"pie","pixelRatio":2}"#), 2.);
        assert_eq!(pixel_ratio("{}"), 1.);
    }
}
