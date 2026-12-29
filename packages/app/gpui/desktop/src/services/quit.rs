//! What happens between the wish to quit and the end of the app: the JavaScript of each window saves
//! what was typed last, the connections close, and the daemon this app launched stops first when the user does
//! not want it to go on.
//!
//! The order is the one of `quit-lifecycle.ts` in the Electron shell. Every step has a limit, so the
//! app ends even when one of them hangs.

use super::{daemon, local_transport, logs, updates};
use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{class, msg_send, sel, MainThreadMarker};
use objc2_app_kit::NSApplication;
use rn_gpui_module::HostId;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// What the JavaScript of a window hears about quitting.
pub trait Listener: Send + Sync {
    /// The app is about to end, or only this window. It waits a moment for [`saved`]. Only for
    /// JavaScript that asked for it with [`wait_for_saving`].
    fn will_quit(&self);
    /// The app ends once the daemon has stopped, which can take seconds.
    fn waits_for_daemon(&self);
}

struct Window {
    listener: Arc<dyn Listener>,
    saves: bool,
}

static WINDOWS: Mutex<BTreeMap<HostId, Window>> = Mutex::new(BTreeMap::new());
/// Who waits for a window to save.
static WAITING_FOR: Mutex<Vec<(HostId, mpsc::Sender<()>)>> = Mutex::new(Vec::new());

fn windows() -> MutexGuard<'static, BTreeMap<HostId, Window>> {
    WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn waiting() -> MutexGuard<'static, Vec<(HostId, mpsc::Sender<()>)>> {
    WAITING_FOR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// JavaScript that hangs loses what it has not saved.
const SAVE_LIMIT: Duration = Duration::from_secs(2);
/// Longer than the daemon gets to stop.
const STOP_LIMIT: Duration = Duration::from_secs(20);
/// For AppKit and the renderer, once nothing is left to wait for.
const END_LIMIT: Duration = Duration::from_secs(5);

const RUNNING: u8 = 0;
const WAITING: u8 = 1;
const DONE: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(RUNNING);

const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;
const TERMINATE_LATER: usize = 2;

/// AppKit waits for `replyToApplicationShouldTerminate:`.
static OWES_REPLY: AtomicBool = AtomicBool::new(false);

/// Takes part in quitting. Call it once per start of a window's JavaScript.
pub fn install(window: HostId, listener: impl Listener + 'static) {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    let listener = Window {
        listener: Arc::new(listener),
        saves: false,
    };
    windows().insert(window, listener);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    rn_gpui_module::spawn_main(Box::new(|| {
        Box::pin(async {
            let main = MainThreadMarker::new().expect("runs on the main thread");
            let app = NSApplication::sharedApplication(main);
            // SAFETY: GPUI's delegate and application have no such methods of their own, and the
            // signatures are the ones that `NSApplicationDelegate` and `NSApplication` declare.
            unsafe {
                let delegate: *mut AnyObject = msg_send![&app, delegate];
                let Some(delegate) = delegate.as_ref() else {
                    return;
                };
                let class = delegate.class() as *const _ as *mut _;
                let method: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize =
                    should_terminate;
                let method: Imp = std::mem::transmute(method);
                class_addMethod(
                    class,
                    sel!(applicationShouldTerminate:),
                    method,
                    c"Q@:@".as_ptr(),
                );
                let class = AnyObject::class(&app) as *const _ as *mut _;
                let method: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) = terminate_once;
                let method: Imp = std::mem::transmute(method);
                class_addMethod(class, sel!(terminate:), method, c"v@:@".as_ptr());
            }
        })
    }));
    quit_on_signals();
}

/// The window's JavaScript has something to save when it ends.
pub fn wait_for_saving(window: HostId) {
    if let Some(window) = windows().get_mut(&window) {
        window.saves = true;
    }
}

/// The window's JavaScript has saved what it had to.
pub fn saved(window: HostId) {
    for (_, waiting) in waiting().extract_if(.., |(saving, _)| *saving == window) {
        let _ = waiting.send(());
    }
}

/// The window is gone.
pub fn forget(window: HostId) {
    windows().remove(&window);
    saved(window);
}

/// Has the JavaScript of a window that ends save what was typed last, and waits for it.
pub fn save(window: HostId) {
    let listener = windows()
        .get(&window)
        .filter(|window| window.saves)
        .map(|window| window.listener.clone());
    let Some(listener) = listener else {
        return;
    };
    let (sender, saved) = mpsc::channel();
    waiting().push((window, sender));
    listener.will_quit();
    if saved.recv_timeout(SAVE_LIMIT).is_err() {
        logs::write("warn", "[quit] a window did not save in time");
    }
}

/// AppKit asks this for Quit in the menu and the Dock, for a logout and for `App.quit()`.
extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    if may_end() {
        TERMINATE_NOW
    } else if asked_by_another_process() {
        // A logout, a restart and a shutdown stop for good at an app that cancels, so they have to
        // wait for this one.
        OWES_REPLY.store(true, Ordering::SeqCst);
        TERMINATE_LATER
    } else {
        // Not `NSTerminateLater`: GPUI quits from a block of the main queue, which AppKit would
        // then wait in, so that neither the answer nor a frame could follow.
        TERMINATE_CANCEL
    }
}

/// AppKit ends the app at once when it is asked again while it waits for a reply.
extern "C-unwind" fn terminate_once(app: &AnyObject, _: Sel, sender: *mut AnyObject) {
    if !OWES_REPLY.load(Ordering::SeqCst) {
        // SAFETY: the method this one stands in for, with its own argument.
        let _: () = unsafe { msg_send![super(app, class!(NSApplication)), terminate: sender] };
    }
}

/// Whether this runs for the Apple event that asks an app to quit.
fn asked_by_another_process() -> bool {
    const QUIT: u32 = u32::from_be_bytes(*b"quit");
    // SAFETY: both classes have these methods with these signatures.
    unsafe {
        let manager: Retained<AnyObject> =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let event: Option<Retained<AnyObject>> = msg_send![&manager, currentAppleEvent];
        event.is_some_and(|event| {
            let id: u32 = msg_send![&event, eventID];
            id == QUIT
        })
    }
}

/// Whether the app can end at once. If not, it ends by itself when everything has stopped.
fn may_end() -> bool {
    begin();
    STATE.load(Ordering::SeqCst) == DONE
}

/// Ends the app as Quit in the menu does.
pub fn quit() {
    begin();
}

/// Starts to quit, once. Any thread may call this, so that a signal ends an app whose main thread
/// hangs.
fn begin() {
    let started = STATE.compare_exchange(RUNNING, WAITING, Ordering::SeqCst, Ordering::SeqCst);
    if started.is_err() {
        return;
    }
    std::thread::spawn(|| {
        let stop_daemon = daemon::quit_work();
        if stop_daemon.is_some() {
            for window in windows().values() {
                window.listener.waits_for_daemon();
            }
        }
        // One after another: each stores the drafts of all, so it first has to hear what the one
        // before it has stored.
        let open: Vec<_> = windows().keys().copied().collect();
        for window in open {
            save(window);
        }
        local_transport::close_all();
        if let Some(stop_daemon) = stop_daemon {
            if !finishes_within(STOP_LIMIT, stop_daemon) {
                logs::write("error", "[quit] the daemon did not stop in time");
            }
        }
        if !finishes_within(updates::QUIT_LIMIT, updates::install_on_quit) {
            logs::write("warn", "[quit] the update was not checked in time");
        }
        STATE.store(DONE, Ordering::SeqCst);
        terminate();
        std::thread::sleep(END_LIMIT);
        logs::write("error", "[quit] the app did not end in time");
        // SAFETY: ends the process at once, without the handlers that may be what hangs.
        unsafe { libc::_exit(0) };
    });
}

fn finishes_within(limit: Duration, work: impl FnOnce() + Send + 'static) -> bool {
    let (sender, finished) = mpsc::channel();
    std::thread::spawn(move || {
        work();
        let _ = sender.send(());
    });
    finished.recv_timeout(limit).is_ok()
}

fn terminate() {
    rn_gpui_module::spawn_main(Box::new(|| {
        Box::pin(async {
            let main = MainThreadMarker::new().expect("runs on the main thread");
            let app = NSApplication::sharedApplication(main);
            if OWES_REPLY.swap(false, Ordering::SeqCst) {
                app.replyToApplicationShouldTerminate(true);
            } else {
                app.terminate(None);
            }
        })
    }));
}

/// `kill`, Ctrl+C in the terminal that started the app, and closing that terminal quit it like the
/// menu does.
fn quit_on_signals() {
    static PIPE: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn handler(_: libc::c_int) {
        // SAFETY: `write` may be called in a signal handler.
        unsafe { libc::write(PIPE.load(Ordering::SeqCst), [0u8].as_ptr().cast(), 1) };
    }
    let mut ends = [0; 2];
    // SAFETY: the pipe stays open for the life of the process. A handler, unlike an ignored
    // signal, is not passed on to the programs this app starts.
    let reader = unsafe {
        if libc::pipe(ends.as_mut_ptr()) != 0 {
            return;
        }
        for end in ends {
            libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        PIPE.store(ends[1], Ordering::SeqCst);
        let handler = handler as extern "C" fn(libc::c_int) as libc::sighandler_t;
        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
            libc::signal(signal, handler);
        }
        ends[0]
    };
    std::thread::spawn(move || {
        let mut byte = 0u8;
        // SAFETY: reads one byte into `byte`.
        if unsafe { libc::read(reader, (&mut byte as *mut u8).cast(), 1) } == 1 {
            logs::write("info", "[quit] a signal asked the app to end");
            begin();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Recorder(HostId, mpsc::Sender<HostId>);

    impl Listener for Recorder {
        fn will_quit(&self) {
            let _ = self.1.send(self.0);
            saved(self.0);
        }
        fn waits_for_daemon(&self) {}
    }

    #[test]
    fn a_window_saves_for_itself_alone() {
        let (sender, asked) = mpsc::channel();
        let [first, second, third] = [(); 3].map(|()| HostId::reserve().unwrap());
        for window in [first, second, third] {
            let listener = Recorder(window, sender.clone());
            windows().insert(
                window,
                Window {
                    listener: Arc::new(listener),
                    saves: false,
                },
            );
        }
        wait_for_saving(first);
        wait_for_saving(second);

        save(second);
        save(third);
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [second]);

        forget(second);
        save(second);
        save(first);
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [first]);
        assert!(waiting().is_empty());
        for window in [first, third] {
            forget(window);
        }
    }

    #[test]
    fn a_step_that_hangs_is_left_behind() {
        assert!(finishes_within(Duration::from_secs(10), || {}));
        let (_keep, never) = mpsc::channel::<()>();
        assert!(!finishes_within(Duration::from_millis(20), move || {
            let _ = never.recv();
        }));
    }
}
