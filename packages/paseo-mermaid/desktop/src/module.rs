//! The `NativeMermaid` TurboModule.

use rn_gpui_module::ModuleError;

use crate::{library, DiagramSize, NativeMermaidEvents, NativeMermaidSpec};

pub struct MermaidModule;

impl NativeMermaidSpec for MermaidModule {
    fn new(_events: NativeMermaidEvents) -> Self {
        MermaidModule
    }

    async fn render(&self, diagram: String) -> Result<DiagramSize, ModuleError> {
        match library::render(&diagram).await {
            Some(drawing) => Ok(DiagramSize {
                width: drawing.width.into(),
                height: drawing.height.into(),
            }),
            None => Err(ModuleError::new("Mermaid cannot draw this diagram")),
        }
    }
}
