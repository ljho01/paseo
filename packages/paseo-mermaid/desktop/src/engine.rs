//! The thread that Mermaid runs on. Its runtime starts with the first diagram
//! and goes away after a while without one.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::Duration;
use std::{slice, thread};

use rn_gpui_module::{log_error, ModuleError};

use crate::{ink, text};

/// Built by `build-runtime.mjs` of the app.
static SCRIPT: &[u8] = include_bytes!("runtime.gen.js");

/// Loading the script again takes about as long as drawing a large diagram, and
/// keeping it takes tens of megabytes.
const IDLE: Duration = Duration::from_secs(30);

/// Mermaid's parsers recurse, and the engine counts on a main thread's stack.
const STACK_SIZE: usize = 8 << 20;

type Reply = Box<dyn FnOnce(Option<String>) + Send>;

struct Job {
    request: String,
    reply: Reply,
}

/// Draws the diagram of `request` after those asked for before it. `reply` gets
/// the answer of the script on the engine's thread.
pub fn run(request: String, reply: impl FnOnce(Option<String>) + Send + 'static) {
    static QUEUE: OnceLock<Sender<Job>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (sender, receiver) = channel();
        thread::Builder::new()
            .name("paseo.mermaid".into())
            .stack_size(STACK_SIZE)
            .spawn(move || serve(&receiver))
            .expect("spawn the Mermaid thread");
        sender
    });
    let reply = Box::new(reply);
    // The thread lives as long as the queue.
    let _ = queue.send(Job { request, reply });
}

fn serve(jobs: &Receiver<Job>) {
    let mut runtime = None;
    loop {
        let job = if runtime.is_some() {
            match jobs.recv_timeout(IDLE) {
                Err(RecvTimeoutError::Timeout) => {
                    runtime = None;
                    continue;
                }
                job => job.ok(),
            }
        } else {
            jobs.recv().ok()
        };
        let Some(Job { request, reply }) = job else {
            return;
        };
        let answer =
            ready(&mut runtime).and_then(|runtime| runtime.call(c"renderDiagram", &request));
        if let Err(error) = &answer {
            log_error("NativeMermaid", &ModuleError::new(error.clone()));
            // A script that threw may have left its page half done.
            runtime = None;
        }
        reply(answer.ok());
    }
}

fn ready(runtime: &mut Option<Runtime>) -> Result<&mut Runtime, String> {
    match runtime {
        Some(runtime) => Ok(runtime),
        none => Ok(none.insert(Runtime::new()?)),
    }
}

/// Stays on the thread that made it.
struct Runtime(NonNull<ffi::Runtime>);

impl Runtime {
    fn new() -> Result<Self, String> {
        let host = ffi::Host {
            measure_text,
            ink_between,
            line_breaks,
        };
        let mut error = ffi::Text::EMPTY;
        // SAFETY: the script is static, and the host's functions are.
        let runtime = unsafe {
            ffi::paseo_mermaid_runtime_new(SCRIPT.as_ptr(), SCRIPT.len(), &host, &mut error)
        };
        NonNull::new(runtime)
            .map(Runtime)
            .ok_or_else(|| error.take())
    }

    fn call(&mut self, function: &CStr, argument: &str) -> Result<String, String> {
        // SAFETY: the runtime is alive and this is its thread.
        let answer = unsafe {
            ffi::paseo_mermaid_runtime_call(
                self.0.as_ptr(),
                function.as_ptr(),
                argument.as_ptr().cast(),
                argument.len(),
            )
        };
        let failed = answer.failed;
        let text = answer.take();
        if failed {
            Err(text)
        } else {
            Ok(text)
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: nothing uses the runtime after this, and this is its thread.
        unsafe { ffi::paseo_mermaid_runtime_delete(self.0.as_ptr()) };
    }
}

/// # Safety
/// `data` has `length` bytes that the caller keeps for the call.
unsafe fn argument(data: *const c_char, length: usize) -> String {
    if length == 0 {
        return String::new();
    }
    let bytes: &[u8] = unsafe { slice::from_raw_parts(data.cast(), length) };
    String::from_utf8_lossy(bytes).into_owned()
}

/// # Safety
/// As for `argument`, twice.
unsafe fn styled(text: *const ffi::StyledText) -> (String, text::Face, f64) {
    let text = unsafe { &*text };
    let (content, families) = unsafe {
        (
            argument(text.text, text.text_length),
            argument(text.families, text.families_length),
        )
    };
    let face = text::Face::new(&families, text.weight, text.italic);
    (content, face, text.size)
}

unsafe extern "C" fn measure_text(
    text: *const ffi::StyledText,
    sink: *mut c_void,
    answer: ffi::Numbers,
) {
    let (text, face, size) = unsafe { styled(text) };
    let numbers = text::measure(&text, &face, size);
    unsafe { answer(sink, numbers.as_ptr(), numbers.len()) };
}

unsafe extern "C" fn ink_between(
    text: *const ffi::StyledText,
    top: f64,
    bottom: f64,
    sink: *mut c_void,
    answer: ffi::Numbers,
) {
    let (text, face, size) = unsafe { styled(text) };
    let numbers = ink::between(&text, &face, size, top, bottom);
    unsafe { answer(sink, numbers.as_ptr(), numbers.len()) };
}

unsafe extern "C" fn line_breaks(
    text: *const c_char,
    text_length: usize,
    sink: *mut c_void,
    answer: ffi::Numbers,
) {
    let numbers = text::line_breaks(&unsafe { argument(text, text_length) });
    unsafe { answer(sink, numbers.as_ptr(), numbers.len()) };
}

/// `cpp/ScriptRuntime.cpp`.
mod ffi {
    use std::ffi::{c_char, c_void};
    use std::{ptr, slice};

    #[repr(C)]
    pub struct Runtime {
        _opaque: [u8; 0],
    }

    pub type Numbers = unsafe extern "C" fn(sink: *mut c_void, values: *const f64, count: usize);

    #[repr(C)]
    pub struct StyledText {
        pub text: *const c_char,
        pub text_length: usize,
        pub families: *const c_char,
        pub families_length: usize,
        pub size: f64,
        pub weight: f64,
        pub italic: bool,
    }

    #[repr(C)]
    pub struct Host {
        pub measure_text: unsafe extern "C" fn(*const StyledText, *mut c_void, Numbers),
        pub ink_between: unsafe extern "C" fn(*const StyledText, f64, f64, *mut c_void, Numbers),
        pub line_breaks: unsafe extern "C" fn(*const c_char, usize, *mut c_void, Numbers),
    }

    #[repr(C)]
    pub struct Text {
        data: *mut c_char,
        length: usize,
        pub failed: bool,
    }

    impl Text {
        pub const EMPTY: Text = Text {
            data: ptr::null_mut(),
            length: 0,
            failed: true,
        };

        pub fn take(self) -> String {
            if self.data.is_null() {
                return String::new();
            }
            // SAFETY: the C++ side allocated this many bytes and gave them up.
            let bytes = unsafe { slice::from_raw_parts(self.data.cast(), self.length) };
            let text = String::from_utf8_lossy(bytes).into_owned();
            unsafe { paseo_mermaid_text_free(self) };
            text
        }
    }

    unsafe extern "C" {
        pub fn paseo_mermaid_runtime_new(
            script: *const u8,
            length: usize,
            host: *const Host,
            error: *mut Text,
        ) -> *mut Runtime;
        pub fn paseo_mermaid_runtime_call(
            runtime: *mut Runtime,
            name: *const c_char,
            argument: *const c_char,
            length: usize,
        ) -> Text;
        pub fn paseo_mermaid_runtime_delete(runtime: *mut Runtime);
        pub fn paseo_mermaid_text_free(text: Text);
    }
}
