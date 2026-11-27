//! Shared by Burnrate and its statusline relay.
//!
//! Claude Code runs a statusline command after every reply and pipes it a JSON
//! description of the session, including plan limits and context usage. The relay
//! (`burnrate-statusline.exe`) saves that to a small file per session, which the
//! widget watches. This gives instant updates without polling the usage endpoint.

pub mod live;
pub mod relay;
pub mod settings;

use std::path::PathBuf;

/// Burnrate's app identifier; its data lives in `%APPDATA%\<APP_ID>`.
pub const APP_ID: &str = "dev.burnrate.widget";
/// File name of the relay, installed next to `burnrate.exe`.
pub const RELAY_EXE: &str = "burnrate-statusline.exe";
/// Left by the uninstaller (also run during updates) after it restored the user's
/// statusline, so the next start of Burnrate knows to turn the live feed back on.
pub const RESTORED_MARKER: &str = "statusline-restored-by-uninstaller";

/// Claude Code's config directory (`CLAUDE_CONFIG_DIR`, or `~/.claude`).
pub fn claude_dir() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => dirs::home_dir().unwrap_or_default().join(".claude"),
    }
}

/// Burnrate's data directory, the same folder Tauri uses for the app.
pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join(APP_ID)
}

/// Where the relay drops one file per Claude Code session.
pub fn live_dir() -> PathBuf {
    data_dir().join("live")
}
