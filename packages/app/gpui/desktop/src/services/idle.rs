//! How long the user has been away from the computer.

use super::commands::Commands;

pub const COMMANDS: Commands = &[("desktop_get_system_idle_time", |_| {
    // Whole seconds in milliseconds, as Electron's `powerMonitor` counts them.
    seconds()
        .map(|seconds| (seconds.floor() * 1000.0).into())
        .ok_or_else(|| "The system did not report an idle time".into())
})];

fn seconds() -> Option<f64> {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    const COMBINED_SESSION_STATE: i32 = 0;
    const ANY_INPUT_EVENT_TYPE: u32 = u32::MAX;
    // SAFETY: a plain query that takes no pointers.
    let seconds = unsafe {
        CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT_TYPE)
    };
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
}
