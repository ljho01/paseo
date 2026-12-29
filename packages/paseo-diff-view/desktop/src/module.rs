//! The `NativeDiffText` TurboModule. Its calls return a value, so they run on
//! the JS thread, during layout.

use rn_gpui_module::ModuleError;

use crate::text::{code_font, shape_plain, shaper, Utf16Offsets};
use crate::{NativeDiffTextEvents, NativeDiffTextSpec};

pub struct DiffTextModule;

impl NativeDiffTextSpec for DiffTextModule {
    fn new(_events: NativeDiffTextEvents) -> Self {
        DiffTextModule
    }

    fn measure(&self, text: String, family: String, size: f64) -> Result<f64, ModuleError> {
        Ok(widths(&text, &[f64::INFINITY], &family, size)?[0])
    }

    fn measure_ends(
        &self,
        text: String,
        ends: Vec<f64>,
        family: String,
        size: f64,
    ) -> Result<Vec<f64>, ModuleError> {
        widths(&text, &ends, &family, size)
    }
}

/// The width of `text` up to each of the UTF-16 offsets `ends`.
fn widths(text: &str, ends: &[f64], family: &str, size: f64) -> Result<Vec<f64>, ModuleError> {
    let shaper = shaper().ok_or_else(|| ModuleError::new("The app has no fonts yet"))?;
    let font = code_font(family, &shaper);
    let line = shape_plain(text.to_string(), &font, size as f32, 0, &shaper);
    let mut offsets = Utf16Offsets::new(text);
    Ok(ends
        .iter()
        .map(|&end| f64::from(f32::from(line.x_for_index(offsets.byte(end as usize)))))
        .collect())
}
