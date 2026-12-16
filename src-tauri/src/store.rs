//! Small JSON state file in %APPDATA%\dev.burnrate.widget\state.json.

use crate::usage::UsageData;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    /// Physical top-left position of the widget.
    pub position: Option<(i32, i32)>,
    pub always_on_top: bool,
    pub expanded: bool,
    pub alerts: bool,
    /// Limits from Claude Code's statusline after every reply (see `feed.rs`).
    pub live_feed: bool,
    /// Look for a new version on GitHub daily (see `updates.rs`).
    pub check_updates: bool,
    /// Show the signed-in account's email in the panel (off for screenshots and screen sharing).
    pub show_account: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { position: None, always_on_top: true, expanded: false, alerts: true, live_feed: false, check_updates: true, show_account: true }
    }
}

/// One reading of the plan limits, used for the burn-rate forecast.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Sample {
    pub t: i64,
    pub five: Option<f64>,
    pub week: Option<f64>,
}

/// The peak of one limit window, kept for plan-fit advice.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WindowRecord {
    /// `five_hour` or `seven_day`.
    pub kind: String,
    /// Canonical reset time; identifies the window.
    pub reset_ms: i64,
    pub peak_pct: f64,
    /// When this window first reached its limit, if it did.
    pub hit_at_ms: Option<i64>,
    pub first_seen_ms: i64,
}

/// A Claude Code session to reopen once a limit resets.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResumeItem {
    /// Project folder to open the terminal in.
    pub path: String,
    /// Session to resume; without one, `claude --continue` picks the latest.
    pub session_id: Option<String>,
    pub reset_ms: i64,
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Persisted {
    pub settings: Settings,
    pub samples: Vec<Sample>,
    /// Alert keys already sent, e.g. `five_hour:<reset_ms>:80`.
    pub fired: Vec<String>,
    /// Last good reading, shown (dimmed) while offline.
    pub last: Option<UsageData>,
    pub last_ok_ms: Option<i64>,
    /// Canonical reset time per window. The API's `resets_at` jitters by fractions
    /// of a second between calls; this keeps alert keys stable within one window.
    pub resets: HashMap<String, i64>,
    /// Per-window peaks for the last few weeks (plan-fit advice).
    pub history: Vec<WindowRecord>,
    /// Sessions queued to reopen at the next reset.
    pub resume_queue: Vec<ResumeItem>,
    /// The newest version we've told the user about.
    pub notified_update: Option<String>,
}

impl Persisted {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            // Tolerate a UTF-8 BOM, which some editors add when the file is hand-edited.
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }
}

/// Write atomically so a crash never leaves a half-written file.
pub fn save(path: &Path, json: &str) {
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}
