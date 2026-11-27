//! The refresh loop: read logs, fetch limits, forecast, alert, then push a snapshot to the UI.

use crate::alerts;
use crate::credentials::{self, CredError};
use crate::forecast::{self, Forecast};
use crate::projects::{ProjectRow, Scanner};
use crate::store::{self, Persisted, Sample};
use crate::usage::{self, FetchError, Share, UsageData};
use chrono::{Local, TimeZone};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

pub const FIVE_MS: i64 = 5 * 3600 * 1000;
pub const WEEK_MS: i64 = 7 * 24 * 3600 * 1000;
const POLL: Duration = Duration::from_secs(60);
/// Never hit the API more often than this, even if "Refresh" is clicked repeatedly.
const MIN_GAP: Duration = Duration::from_secs(15);
/// The forecast only needs recent history.
const SAMPLE_KEEP_MS: i64 = 6 * 3600 * 1000;
const PROJECT_ROWS: usize = 6;

const SIGNED_OUT: &str = "Sign in to Claude Code to see your plan limits (run `claude`, then /login).";
const EXPIRED: &str = "Claude Code's sign-in token has expired. Use Claude Code once and it refreshes automatically.";

#[derive(Serialize, Clone, Debug, Default)]
pub struct WindowView {
    pub pct: f64,
    /// `None` when there's no active window (the 5-hour window starts with your next message).
    pub reset_ms: Option<i64>,
    pub forecast: Forecast,
    pub rate_per_hour: Option<f64>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct ProjectsView {
    pub five_hour: Vec<ProjectRow>,
    pub today: Vec<ProjectRow>,
    pub week: Vec<ProjectRow>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Snapshot {
    /// `loading` | `ok` | `stale` (showing last known data) | `attention` (no data; see message)
    pub status: &'static str,
    pub message: Option<String>,
    pub plan: Option<String>,
    pub updated_ms: Option<i64>,
    pub five_hour: Option<WindowView>,
    pub seven_day: Option<WindowView>,
    /// Model-specific weekly limits (Opus / Sonnet), when the plan has them.
    pub models: Vec<Share>,
    /// How this week's usage splits across Claude Code, Chats, etc.
    pub surfaces: Vec<Share>,
    pub projects: ProjectsView,
    pub expanded: bool,
    pub version: &'static str,
}

impl Snapshot {
    pub fn loading(expanded: bool) -> Self {
        Self {
            status: "loading",
            message: None,
            plan: None,
            updated_ms: None,
            five_hour: None,
            seven_day: None,
            models: Vec::new(),
            surfaces: Vec::new(),
            projects: ProjectsView::default(),
            expanded,
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

pub struct Shared {
    pub data: Mutex<Persisted>,
    pub snapshot: Mutex<Snapshot>,
    pub scanner: Arc<Mutex<Scanner>>,
    pub wake: tokio::sync::Notify,
    pub state_path: PathBuf,
}

impl Shared {
    pub fn persist(&self) {
        let json = serde_json::to_string(&*self.data.lock().unwrap());
        if let Ok(json) = json {
            store::save(&self.state_path, &json);
        }
    }
}

enum Outcome {
    Data(UsageData),
    SignedOut,
    Expired,
    Unauthorized,
    RateLimited(Option<u64>),
    Failed(String),
}

pub async fn run(app: AppHandle) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("burnrate/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("http client");
    let mut backoff = 0u32;
    loop {
        let started = Instant::now();
        let delay = tick(&app, &client, &mut backoff).await;
        let shared = app.state::<Shared>();
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = shared.wake.notified() => {
                let since = started.elapsed();
                if since < MIN_GAP {
                    tokio::time::sleep(MIN_GAP - since).await;
                }
            }
        }
    }
}

async fn tick(app: &AppHandle, client: &reqwest::Client, backoff: &mut u32) -> Duration {
    let shared = app.state::<Shared>();

    // 1. Local session logs (blocking file IO, off the async runtime).
    let scanner = shared.scanner.clone();
    let root = credentials::claude_dir().join("projects");
    let scan_now = now_ms();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        if let Ok(mut s) = scanner.lock() {
            s.scan(&root, scan_now);
        }
    })
    .await;

    // 2. Plan limits.
    let creds = credentials::read();
    let plan = creds.as_ref().ok().and_then(|c| c.plan.clone());
    let outcome = match &creds {
        Err(CredError::Missing) => Outcome::SignedOut,
        Err(CredError::Unreadable) => Outcome::Failed("Couldn't read Claude Code's sign-in file. Retrying.".into()),
        Ok(c) if c.is_expired(now_ms()) => Outcome::Expired,
        Ok(c) => match usage::fetch(client, &c.access_token).await {
            Ok(d) => Outcome::Data(d),
            Err(FetchError::Unauthorized) => Outcome::Unauthorized,
            Err(FetchError::RateLimited(ra)) => Outcome::RateLimited(ra),
            Err(FetchError::Status(s)) => Outcome::Failed(format!("The usage service returned HTTP {s}. Retrying.")),
            Err(FetchError::Network) => Outcome::Failed("Offline. Can't reach Anthropic right now.".into()),
            Err(FetchError::Parse) => Outcome::Failed("Unexpected response from the usage service.".into()),
        },
    };
    drop(creds); // don't keep the token in memory longer than needed

    // 3. Update state, forecast, alerts. No awaits while the lock is held.
    let now = now_ms();
    let mut delay = POLL;
    let (snapshot, notes, alerts_on, json) = {
        let mut p = shared.data.lock().unwrap();
        let mut notes = alerts::check_resets(&mut p, now);

        let mut fresh = false;
        let mut message = None;
        match outcome {
            Outcome::Data(d) => {
                fresh = true;
                *backoff = 0;
                p.samples.push(Sample {
                    t: now,
                    five: d.five_hour.as_ref().and_then(|w| w.utilization),
                    week: d.seven_day.as_ref().and_then(|w| w.utilization),
                });
                p.last = Some(d);
                p.last_ok_ms = Some(now);
            }
            Outcome::SignedOut => {
                message = Some(SIGNED_OUT.to_owned());
                delay = Duration::from_secs(120);
            }
            Outcome::Expired => message = Some(EXPIRED.to_owned()), // no request made; cheap to re-check
            Outcome::Unauthorized => {
                message = Some(EXPIRED.to_owned());
                delay = Duration::from_secs(180);
            }
            Outcome::RateLimited(retry_after) => {
                *backoff += 1;
                let secs = retry_after.unwrap_or(0).max(60u64 << (*backoff).min(4)).min(900);
                delay = Duration::from_secs(secs);
                message = Some(format!(
                    "Anthropic is rate-limiting usage checks. Retrying in {}.",
                    alerts::fmt_duration(secs as i64 * 1000)
                ));
            }
            Outcome::Failed(m) => {
                *backoff += 1;
                delay = Duration::from_secs((60u64 << (*backoff).min(3)).min(600));
                message = Some(m);
            }
        }
        p.samples.retain(|s| s.t >= now - SAMPLE_KEEP_MS);

        let status = if fresh {
            "ok"
        } else if p.last.is_some() {
            "stale"
        } else {
            "attention"
        };

        let last = p.last.clone();
        let (mut five, mut week, mut week_start) = (None, None, None);
        let (mut models, mut surfaces) = (Vec::new(), Vec::new());
        if let Some(d) = &last {
            five = build_window(&mut p, "five_hour", d.five_hour.as_ref(), None, FIVE_MS, &forecast::FIVE_HOUR, now, |s| s.five);
            week_start = d.week_started_at.as_deref().and_then(parse_ms);
            week = build_window(&mut p, "seven_day", d.seven_day.as_ref(), week_start, WEEK_MS, &forecast::WEEK, now, |s| s.week);
            for (label, w) in [("Opus", &d.seven_day_opus), ("Sonnet", &d.seven_day_sonnet)] {
                if let Some(pct) = w.as_ref().and_then(|w| w.utilization) {
                    models.push(Share { label: label.to_owned(), pct });
                }
            }
            if d.surfaces.iter().any(|s| s.pct > 0.0) {
                surfaces = d.surfaces.iter().filter(|s| s.pct > 0.0).cloned().collect();
            }
        }

        if fresh {
            for (key, label, view) in [("five_hour", "5-hour", &five), ("seven_day", "weekly", &week)] {
                if let Some(v) = view {
                    if let Some(reset) = v.reset_ms {
                        if let Some(a) = alerts::evaluate(&mut p, key, label, v.pct, reset, &v.forecast, now) {
                            notes.push(a);
                        }
                    }
                }
            }
        }

        let five_since = five.as_ref().and_then(|v| v.reset_ms).map(|r| r - FIVE_MS);
        let week_since = week_start
            .or_else(|| week.as_ref().and_then(|v| v.reset_ms).map(|r| r - WEEK_MS))
            .unwrap_or(now - WEEK_MS);
        let projects = {
            let s = shared.scanner.lock().unwrap();
            ProjectsView {
                five_hour: five_since.map(|t| s.summarize(t, PROJECT_ROWS)).unwrap_or_default(),
                today: s.summarize(local_midnight_ms(), PROJECT_ROWS),
                week: s.summarize(week_since, PROJECT_ROWS),
            }
        };

        let snapshot = Snapshot {
            status,
            message,
            plan,
            updated_ms: p.last_ok_ms,
            five_hour: five,
            seven_day: week,
            models,
            surfaces,
            projects,
            expanded: p.settings.expanded,
            version: env!("CARGO_PKG_VERSION"),
        };
        let json = serde_json::to_string(&*p).ok();
        (snapshot, notes, p.settings.alerts, json)
    };

    // 4. Persist, push to UI and tray, notify.
    if let Some(json) = json {
        store::save(&shared.state_path, &json);
    }
    *shared.snapshot.lock().unwrap() = snapshot.clone();
    let _ = app.emit("snapshot", &snapshot);
    crate::tray::update(app, &snapshot);
    if alerts_on {
        for a in notes {
            let _ = app.notification().builder().title(a.title).body(a.body).show();
        }
    }
    delay
}

#[allow(clippy::too_many_arguments)]
fn build_window(
    p: &mut Persisted,
    key: &str,
    w: Option<&usage::Window>,
    start_override: Option<i64>,
    window_ms: i64,
    params: &forecast::Params,
    now: i64,
    pick: fn(&Sample) -> Option<f64>,
) -> Option<WindowView> {
    let w = w?;
    let pct = w.utilization.unwrap_or(0.0);
    let Some(raw_reset) = w.resets_at.as_deref().and_then(parse_ms) else {
        return Some(WindowView { pct, ..Default::default() });
    };
    let reset = canonical_reset(p, key, raw_reset);
    if reset <= now {
        // Showing cached data from before a reset: the window is back to zero.
        return Some(WindowView::default());
    }
    let start = start_override.filter(|s| *s < now).unwrap_or(reset - window_ms);
    let points: Vec<(i64, f64)> = p.samples.iter().filter_map(|s| pick(s).map(|v| (s.t, v))).collect();
    let (forecast, rate_per_hour) = forecast::forecast(&points, now, pct, reset, start, params);
    Some(WindowView { pct, reset_ms: Some(reset), forecast, rate_per_hour })
}

/// The API's `resets_at` jitters by fractions of a second between calls.
/// Treat anything within 10 minutes of the known reset as the same window.
fn canonical_reset(p: &mut Persisted, key: &str, raw: i64) -> i64 {
    match p.resets.get(key) {
        Some(&known) if (known - raw).abs() <= 10 * 60 * 1000 => known,
        _ => {
            p.resets.insert(key.to_owned(), raw);
            raw
        }
    }
}

fn parse_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis())
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn local_midnight_ms() -> i64 {
    let midnight = Local::now().date_naive().and_hms_opt(0, 0, 0).expect("valid time");
    Local
        .from_local_datetime(&midnight)
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or_else(|| now_ms() - 24 * 3600 * 1000)
}
