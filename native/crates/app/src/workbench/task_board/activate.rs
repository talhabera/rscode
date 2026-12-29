//! Brings the app that runs a session to the front, for a session outside this window's terminals.

/// Activates the nearest app with a Dock icon among `pids`, a process and its parents. False when there is none, as
/// for a session under a detached multiplexer, or when the system refuses.
#[cfg(target_os = "macos")]
pub(super) fn activate_app(pids: &[u32]) -> bool {
    use objc2::{MainThreadMarker, available};
    use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication};

    let Some(main_thread) = MainThreadMarker::new() else { return false };
    // This app is in front already: a session under it has no terminal to show.
    let others = pids.iter().filter(|pid| **pid != std::process::id());
    let app = others.filter_map(|pid| NSRunningApplication::runningApplicationWithProcessIdentifier(i32::try_from(*pid).ok()?)).find(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular);
    let Some(app) = app else { return false };
    // Since macOS 14 the app in front hands the activation over, otherwise the system may ignore the request.
    if available!(macos = 14.0) {
        NSApplication::sharedApplication(main_thread).yieldActivationToApplication(&app);
    }
    app.activateWithOptions(NSApplicationActivationOptions::empty())
}

/// GPUI has no way to raise another app's window here, so the caller says where the session is.
#[cfg(not(target_os = "macos"))]
pub(super) fn activate_app(_pids: &[u32]) -> bool {
    false
}
