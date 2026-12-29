//! The `PaseoMermaidView` host component.

use gpui::{AnyElement, AppContext, Entity, IntoElement, Window};

use crate::surface::MermaidSurface;
use crate::{
    PaseoMermaidViewChanged, PaseoMermaidViewContext, PaseoMermaidViewProps, PaseoMermaidViewSpec,
};

pub struct MermaidView {
    surface: Option<Entity<MermaidSurface>>,
}

impl MermaidView {
    fn apply(&mut self, props: &PaseoMermaidViewProps, cx: &mut PaseoMermaidViewContext) {
        // A mount batch, which is what creates and updates a node, has an `App`.
        let Some(app) = cx.host_mut().app() else {
            return;
        };
        let surface = self
            .surface
            .get_or_insert_with(|| app.new(MermaidSurface::new));
        surface.update(app, |surface, cx| surface.set_request(props.diagram(), cx));
    }
}

impl PaseoMermaidViewSpec for MermaidView {
    fn create(props: &PaseoMermaidViewProps, cx: &mut PaseoMermaidViewContext) -> Self {
        let mut view = MermaidView { surface: None };
        view.apply(props, cx);
        view
    }

    fn update(
        &mut self,
        props: &PaseoMermaidViewProps,
        _changed: PaseoMermaidViewChanged,
        cx: &mut PaseoMermaidViewContext,
    ) {
        self.apply(props, cx);
    }

    fn render(
        &mut self,
        _props: &PaseoMermaidViewProps,
        _window: &mut Window,
        _cx: &mut PaseoMermaidViewContext,
    ) -> AnyElement {
        match &self.surface {
            Some(surface) => surface.clone().into_any_element(),
            None => gpui::Empty.into_any_element(),
        }
    }
}
