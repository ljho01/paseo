//! Renders Markdown files to pictures without a display, for work on the
//! Markdown engine:
//!
//!   markdown_shot <props.json> <width> <out dir> <file.md>...
//!
//! `props.json` holds the normalized `markdownStyle` prop and the `desktop` prop.
//! Next to each picture goes a text file with the engine's own geometry.
use gpui::{div, prelude::*, px, size, Context, HeadlessAppContext, IntoElement, Render, Window};
use rn_gpui_enriched_markdown::interaction::InteractionState;
use rn_gpui_enriched_markdown::layout::{layout_document, LaidOutDocument};
use rn_gpui_enriched_markdown::model::{DesktopOptions, MarkdownSnapshot};
use rn_gpui_enriched_markdown::render::render_document;
use rn_gpui_enriched_markdown::selection::Highlights;
use std::ffi::{c_char, c_int, CStr, CString};
use std::path::Path;
use std::sync::Arc;

extern "C" {
    fn rn_gpui_markdown_bench_stages(
        markdown: *const c_char,
        is_gfm: bool,
        style_json: *const c_char,
        out_parse_ns: *mut f64,
        out_highlight_ns: *mut f64,
        out_serialize_ns: *mut f64,
        out_json: *mut *mut c_char,
        out_json_len: *mut usize,
    ) -> c_int;
    fn rn_gpui_markdown_bench_free(ptr: *mut c_char);
}

struct Shot {
    doc: Arc<LaidOutDocument>,
    interaction: Arc<InteractionState>,
}

const MARGIN: f32 = 16.0;

impl Render for Shot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(gpui::white())
            .p(px(MARGIN))
            .child(render_document(
                &self.doc,
                1,
                &self.interaction,
                &Highlights::default(),
                None,
            ))
    }
}

fn snapshot(markdown: &str, style: &CString, desktop: &DesktopOptions) -> MarkdownSnapshot {
    let markdown = CString::new(markdown).expect("no nul bytes in the Markdown");
    let (mut parse, mut highlight, mut serialize) = (0.0, 0.0, 0.0);
    let mut json: *mut c_char = std::ptr::null_mut();
    let mut len = 0usize;
    let json = unsafe {
        let code = rn_gpui_markdown_bench_stages(
            markdown.as_ptr(),
            true,
            style.as_ptr(),
            &mut parse,
            &mut highlight,
            &mut serialize,
            &mut json,
            &mut len,
        );
        assert_eq!(code, 0, "the bridge failed");
        let text = CStr::from_ptr(json).to_str().expect("UTF-8").to_owned();
        rn_gpui_markdown_bench_free(json);
        text
    };
    let mut snapshot: MarkdownSnapshot = serde_json::from_str(&json).expect("a snapshot");
    snapshot.desktop = desktop.clone();
    snapshot
}

fn main() {
    rn_gpui_autolink::ensure_linked();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [props, width, out, files @ ..] = args.as_slice() else {
        panic!("usage: markdown_shot <props.json> <width> <out dir> <file.md>...");
    };
    let props = std::fs::read_to_string(props).expect("the props");
    let props: serde_json::Value = serde_json::from_str(&props).expect("props as JSON");
    let style = CString::new(props["markdownStyle"].to_string()).expect("a style");
    let desktop: DesktopOptions =
        serde_json::from_value(props["desktop"].clone()).expect("desktop options");
    let width: f32 = width.parse().expect("a width");
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    cx.allow_parking();
    cx.update(|cx| react_native_gpui::host_component::install_text_service(cx, 2.0));
    for file in files {
        let markdown = std::fs::read_to_string(file).expect("the Markdown");
        let doc = Arc::new(layout_document(
            &snapshot(&markdown, &style, &desktop),
            Some(width),
        ));
        let name = Path::new(file)
            .file_stem()
            .expect("a name")
            .to_string_lossy();
        std::fs::write(
            Path::new(out).join(format!("{name}.txt")),
            format!("{doc:#?}"),
        )
        .expect("write the geometry");
        let window = cx
            .open_window(
                size(px(width + MARGIN * 2.0), px(doc.height + MARGIN * 2.0)),
                |_, cx| {
                    cx.new(|_| Shot {
                        doc,
                        interaction: Arc::default(),
                    })
                },
            )
            .expect("a window");
        // Pictures load after the first frame.
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame");
        }
        cx.capture_screenshot(window.into())
            .expect("a picture")
            .save(Path::new(out).join(format!("{name}.png")))
            .expect("write the picture");
    }
}
