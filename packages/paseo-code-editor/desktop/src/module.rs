//! The `NativeCodeEditor` TurboModule. Every method returns something, so that
//! it runs at once on the JS thread and in order.

use std::sync::Arc;
use std::time::Instant;

use rn_gpui_module::{HostId, ModuleError};

use crate::document::{Document, Update};
use crate::glide::KEY;
use crate::registry::{self, Shared};
use crate::{NativeCodeEditorEvents, NativeCodeEditorSpec};

pub struct CodeEditorModule {
    window: HostId,
}

fn parse(update: &str) -> Result<Update, ModuleError> {
    serde_json::from_str(update).map_err(|error| ModuleError::new(error.to_string()))
}

impl CodeEditorModule {
    fn editor(&self, id: i32) -> Option<Arc<Shared>> {
        registry::get((self.window, id))
    }

    /// Answers about the document, or with nothing when it is not open, or has no
    /// view yet and so no layout.
    fn ask(&self, id: i32, answer: impl FnOnce(&mut Document) -> Option<Vec<f64>>) -> Vec<f64> {
        self.editor(id)
            .and_then(|shared| shared.with(answer).flatten())
            .unwrap_or_default()
    }
}

fn offset(value: f64) -> usize {
    value.max(0.) as usize
}

impl NativeCodeEditorSpec for CodeEditorModule {
    fn new(events: NativeCodeEditorEvents) -> Self {
        CodeEditorModule {
            window: events.host(),
        }
    }

    fn open(&self, id: i32, text: String, update: String) -> Result<bool, ModuleError> {
        let mut document = Document::open(&text);
        document.update(parse(&update)?);
        registry::open((self.window, id), document);
        Ok(true)
    }

    fn close(&self, id: i32) -> Result<bool, ModuleError> {
        registry::close((self.window, id));
        Ok(true)
    }

    fn update(&self, id: i32, update: String, more: bool) -> Result<bool, ModuleError> {
        let update = parse(&update)?;
        let Some(shared) = self.editor(id) else {
            return Ok(false);
        };
        let updated = shared.with(|document| document.update(update));
        if !more {
            shared.repaint();
        }
        Ok(updated.is_some())
    }

    fn geometry(&self, id: i32) -> Result<Vec<f64>, ModuleError> {
        Ok(self.ask(id, |document| {
            let geometry = *document.geometry();
            let face = document.face()?;
            let (space, line_height) = (face.space, face.line_height);
            let text_height = face.text_height;
            let (top, left) = document.scroll();
            let shown = document.near();
            Some(vec![
                geometry.width.into(),
                geometry.height.into(),
                geometry.gutter.into(),
                geometry.client_width.into(),
                geometry.client_height.into(),
                geometry.scroll_width.into(),
                geometry.scroll_height,
                left.into(),
                top,
                line_height.into(),
                text_height.into(),
                space.into(),
                shown.start as f64,
                shown.end as f64,
            ])
        }))
    }

    fn scroll_to(&self, id: i32, left: f64, top: f64) -> Result<bool, ModuleError> {
        let moved = self
            .editor(id)
            .and_then(|shared| shared.change(|document| document.scroll_to(top, left as f32)));
        Ok(moved.unwrap_or_default())
    }

    fn scroll_by(&self, id: i32, left: f64, top: f64) -> Result<bool, ModuleError> {
        let now = Instant::now();
        let known = self
            .editor(id)
            .and_then(|shared| shared.change(|document| document.glide_by(left, top, KEY, now)));
        Ok(known.is_some())
    }

    fn coords_at(&self, id: i32, at: f64, side: i32) -> Result<Vec<f64>, ModuleError> {
        Ok(self.ask(id, |document| {
            let rect = document.coords_at(offset(at), side)?;
            Some(
                [rect.left, rect.top, rect.right, rect.bottom]
                    .map(f64::from)
                    .to_vec(),
            )
        }))
    }

    fn offset_at(&self, id: i32, x: f64, y: f64) -> Result<Vec<f64>, ModuleError> {
        Ok(self.ask(id, |document| {
            let (offset, side) = document.offset_at(x as f32, y as f32)?;
            Some(vec![offset as f64, side.into()])
        }))
    }

    fn line_box(&self, id: i32, at: f64) -> Result<Vec<f64>, ModuleError> {
        Ok(self.ask(id, |document| {
            let line_height = f64::from(document.face()?.line_height);
            let place = document.rope().line_at(offset(at));
            let top = place.row as f64 * line_height;
            Some(vec![top, top + place.line.rows as f64 * line_height])
        }))
    }

    fn line_at_height(&self, id: i32, height: f64) -> Result<f64, ModuleError> {
        let line = self.ask(id, |document| {
            let line_height = f64::from(document.face()?.line_height);
            let row = (height / line_height).max(0.) as usize;
            Some(vec![document.rope().line_at_row(row).start as f64])
        });
        Ok(line.first().copied().unwrap_or_default())
    }
}
