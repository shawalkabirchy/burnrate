//! The live feed: Burnrate's relay as Claude Code's statusline (opt-in, from the tray).
//!
//! Turning it on edits only the `statusLine` entry of Claude Code's settings.json
//! (your own statusline keeps working, chained through the relay). Turning it off,
//! or uninstalling Burnrate, puts your statusline back.

use crate::engine::Shared;
use burnrate_statusline::settings::{self, Current};
use burnrate_statusline::{claude_dir, data_dir, RELAY_EXE, RESTORED_MARKER};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

/// The statusline command for the relay installed next to `burnrate.exe`.
#[cfg(not(feature = "store"))]
fn relay_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(RELAY_EXE);
    if !exe.is_file() {
        return Err("The statusline relay is missing from Burnrate's folder. Reinstall Burnrate.".to_owned());
    }
    settings::relay_command(&exe, dirs::home_dir().as_deref())
}

/// The Store build's relay. Programs inside an MSIX package can't be run from their
/// install folder, so the package gives the relay an app execution alias, which Windows
/// puts in `%LOCALAPPDATA%\Microsoft\WindowsApps` (see msix/AppxManifest.xml).
#[cfg(feature = "store")]
fn relay_command() -> Result<String, String> {
    let exe = dirs::data_local_dir().unwrap_or_default().join(r"Microsoft\WindowsApps").join(RELAY_EXE);
    // The alias is a reparse point that can't be opened as a file: check it without following it.
    if std::fs::symlink_metadata(&exe).is_err() {
        return Err("The statusline relay's alias is missing. Turn on \"burnrate-statusline.exe\" in \
                    Settings > Apps > Advanced app settings > App execution aliases."
            .to_owned());
    }
    settings::relay_command(&exe, dirs::home_dir().as_deref())
}

pub fn enable() -> Result<(), String> {
    settings::install(&claude_dir(), &data_dir(), &relay_command()?)
}

pub fn disable() -> Result<(), String> {
    settings::uninstall(&claude_dir(), &data_dir()).map(|_| ())
}

/// Keep the feed connected while it's on: follow Burnrate if it moved, reconnect after
/// an update (the uninstaller restores your statusline), and stop if you replaced or
/// removed Burnrate's statusline yourself, without ever overwriting your change.
pub fn check(app: &AppHandle) {
    let marker = data_dir().join(RESTORED_MARKER);
    let restored_by_update = marker.exists();
    let lost = match settings::current(&claude_dir()) {
        Current::Ours(cmd) => {
            if relay_command().is_ok_and(|c| c != cmd) {
                let _ = enable();
            }
            false
        }
        _ if restored_by_update => enable().is_err(),
        Current::Other | Current::None => true,
    };
    let _ = std::fs::remove_file(&marker);
    if lost {
        set_enabled(app, false);
        let _ = app
            .notification()
            .builder()
            .title("Burnrate's live feed is off")
            .body("Claude Code's statusline was changed. Turn the live feed back on from the tray menu.")
            .show();
    }
}

/// Record the setting and keep the tray checkbox in step.
pub fn set_enabled(app: &AppHandle, on: bool) {
    let shared = app.state::<Shared>();
    shared.data.lock().unwrap().settings.live_feed = on;
    shared.persist();
    crate::tray::set_live_checked(app, on);
}
