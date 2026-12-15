//! "Start with Windows".
//!
//! The installer build uses the usual `Run` registry key (tauri-plugin-autostart).
//! The Microsoft Store build is an MSIX package, which starts at sign-in through the
//! `BurnrateStartup` task declared in its manifest (msix/AppxManifest.xml) instead.

use tauri::AppHandle;

#[cfg(not(feature = "store"))]
pub fn is_enabled(app: &AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Turn it on or off. Returns whether it is on afterwards.
#[cfg(not(feature = "store"))]
pub fn set(app: &AppHandle, on: bool) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    let _ = if on { launcher.enable() } else { launcher.disable() };
    launcher.is_enabled().unwrap_or(false)
}

#[cfg(feature = "store")]
mod task {
    use windows::core::h;
    use windows::ApplicationModel::{StartupTask, StartupTaskState};

    fn get() -> windows::core::Result<StartupTask> {
        StartupTask::GetAsync(h!("BurnrateStartup"))?.join()
    }

    pub fn is_on(state: StartupTaskState) -> bool {
        state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy
    }

    pub fn state() -> Option<StartupTaskState> {
        get().and_then(|t| t.State()).ok()
    }

    /// The new state. Windows won't let an app turn its startup task back on after the
    /// user turned it off in Settings (`DisabledByUser`); only Settings can.
    pub fn set(on: bool) -> Option<StartupTaskState> {
        let task = get().ok()?;
        if on {
            task.RequestEnableAsync().ok()?.join().ok()
        } else {
            task.Disable().ok()?;
            task.State().ok()
        }
    }
}

#[cfg(feature = "store")]
pub fn is_enabled(_app: &AppHandle) -> bool {
    task::state().is_some_and(task::is_on)
}

#[cfg(feature = "store")]
pub fn set(app: &AppHandle, on: bool) -> bool {
    use windows::ApplicationModel::StartupTaskState;
    match task::set(on) {
        Some(StartupTaskState::DisabledByUser) if on => {
            // Send them to Settings > Apps > Startup, where it can be turned back on.
            let _ = std::process::Command::new("explorer.exe").arg("ms-settings:startupapps").spawn();
            let _ = app;
            false
        }
        Some(state) => task::is_on(state),
        None => is_enabled(app),
    }
}
