//! The `PaseoBrowserPageView` host component.

use gpui::{div, AnyElement, IntoElement, Window};
use react_native_gpui::native_surface::{NativeViewHandle, NativeViewParent, Result};
use rn_gpui_module::HostId;

use crate::{
    pages, PageId, PaseoBrowserPageViewChanged, PaseoBrowserPageViewContext,
    PaseoBrowserPageViewProps, PaseoBrowserPageViewSpec,
};

pub struct PageView;

fn page(props: &PaseoBrowserPageViewProps, cx: &PaseoBrowserPageViewContext) -> PageId {
    PageId {
        window: HostId::of_tag(cx.tag()).unwrap_or(HostId::FIRST),
        browser: props.browser_id().to_string(),
    }
}

impl PaseoBrowserPageViewSpec for PageView {
    fn create(_props: &PaseoBrowserPageViewProps, _cx: &mut PaseoBrowserPageViewContext) -> Self {
        PageView
    }

    fn update(
        &mut self,
        _props: &PaseoBrowserPageViewProps,
        _changed: PaseoBrowserPageViewChanged,
        _cx: &mut PaseoBrowserPageViewContext,
    ) {
    }

    fn render(
        &mut self,
        _props: &PaseoBrowserPageViewProps,
        _window: &mut Window,
        _cx: &mut PaseoBrowserPageViewContext,
    ) -> AnyElement {
        div().into_any_element()
    }

    fn create_view(
        &mut self,
        props: &PaseoBrowserPageViewProps,
        _parent: &NativeViewParent<'_>,
        _window: &mut Window,
        cx: &mut PaseoBrowserPageViewContext,
    ) -> Result<NativeViewHandle> {
        pages::create_view(&page(props, cx))
    }

    fn update_view(
        &mut self,
        view: NativeViewHandle,
        props: &PaseoBrowserPageViewProps,
        changed: PaseoBrowserPageViewChanged,
        cx: &mut PaseoBrowserPageViewContext,
    ) {
        if changed.browser_id() {
            pages::show_in(view, &page(props, cx));
        }
    }
}
