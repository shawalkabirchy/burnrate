//! The refresh loop: read logs and the live feed, fetch limits when needed, forecast,
//! alert, reopen queued sessions, then push a snapshot to the UI.

use crate::alerts;
use crate::credentials::{self, CredError, Creds};
use crate::forecast::{self, Forecast};
use crate::live::{self, SessionView};
use crate::plan_fit::{self, PlanFit, Tier};
use crate::projects::{display_name, ProjectRow, Scanner};
use crate::resume;
use crate::store::{self, Persisted, ResumeItem, Sample};
use crate::usage::{self, FetchError, Share, UsageData};
use burnrate_statusline::live::LiveRecord;
use chrono::{Local, TimeZone};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

pub const FIVE_MS: i64 = 5 * 3600 * 1000;
pub const WEEK_MS: i64 = 7 * 24 * 3600 * 1000;
const MIN: i64 = 60 * 1000;

/// Longest pause between ticks (log scan, countdowns, live-feed checks).
const TICK_MAX: Duration = Duration::from_secs(60);
/// Shortest pause between ticks, however often the live feed or "Refresh" wakes us.
const TICK_MIN: Duration = Duration::from_secs(5);
/// How often to ask the usage endpoint. Anthropic rate-limits it (Claude Code uses it
/// too), so once a minute is too often. With the live feed on, it's only a fallback.
const API_POLL: Duration = Duration::from_secs(5 * 60);
const API_POLL_LIVE: Duration = Duration::from_secs(10 * 60);
/// While live data flows, still refresh the endpoint-only details (usage split, Opus/Sonnet) now and then.
const API_DETAILS_EVERY: Duration = Duration::from_secs(15 * 60);
/// Never call the endpoint more often than this, even if "Refresh" is clicked repeatedly.
const API_MIN_GAP: Duration = Duration::from_secs(15);

/// Live readings newer than this count as current.
const LIVE_FRESH_MS: i64 = 2 * MIN;
/// Session files are deleted after a week.
const LIVE_KEEP_MS: i64 = 7 * 24 * 60 * MIN;
/// The panel lists sessions active in the last half hour.
const SESSION_RECENT_MS: i64 = 30 * MIN;
const SESSION_ROWS: usize = 6;

/// The forecast only needs recent history.
const SAMPLE_KEEP_MS: i64 = 6 * 60 * MIN;
/// The live feed can update every few seconds; one sample per half minute is plenty.
const SAMPLE_GAP_MS: i64 = 30 * 1000;
const PROJECT_ROWS: usize = 6;

/// Offer "Reopen at reset" from this much of the 5-hour limit (the weekly limit must be reached).
const RESUME_FROM_PCT: f64 = 90.0;
/// Queued sessions reopen this long after the reset, so the new window is surely open.
const RESUME_DELAY_MS: i64 = 30 * 1000;
/// If the PC was off at the reset, don't pop up terminals more than this late.
const RESUME_MAX_LATE_MS: i64 = 12 * 60 * MIN;

const SIGNED_OUT: &str = "Sign in to Claude Code to see your plan limits (run `claude`, then /login).";
const EXPIRED: &str = "Claude Code's sign-in token has expired. Use Claude Code once and it refreshes automatically.";

#[derive(Serialize, Clone, Debug, Default)]
pub struct WindowView {
    pub pct: f64,
    /// `None` when there's no active window (the 5-hour window starts with your next message).
    pub reset_ms: Option<i64>,
    /// When the window started; the UI places the even-pace marker from this.
    pub start_ms: Option<i64>,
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
pub struct ResumeView {
    pub path: String,
    pub name: String,
    pub reset_ms: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Snapshot {
    /// `loading` | `ok` | `stale` (showing last known data) | `attention` (no data; see message)
    pub status: &'static str,
    pub message: Option<String>,
    pub plan: Option<String>,
    /// Email of the account Claude Code is signed in to; `None` when hidden or signed out.
    pub account: Option<String>,
    pub updated_ms: Option<i64>,
    pub five_hour: Option<WindowView>,
    pub seven_day: Option<WindowView>,
    /// Model-specific weekly limits (Opus / Sonnet), when the plan has them.
    pub models: Vec<Share>,
    /// How this week's usage splits across Claude Code, Chats, etc.
    pub surfaces: Vec<Share>,
    pub projects: ProjectsView,
    /// Is this the right plan? `None` until there's data.
    pub plan_fit: Option<PlanFit>,
    pub live_feed: bool,
    /// Claude Code sessions active recently (live feed only).
    pub sessions: Vec<SessionView>,
    /// Sessions queued to reopen at a reset.
    pub resume: Vec<ResumeView>,
    /// When a session queued now would reopen; `None` when no limit is close.
    pub resume_reset_ms: Option<i64>,
    pub expanded: bool,
    pub version: &'static str,
}

impl Snapshot {
    pub fn loading(expanded: bool) -> Self {
        Self {
            status: "loading",
            message: None,
            plan: None,
            account: None,
            updated_ms: None,
            five_hour: None,
            seven_day: None,
            models: Vec::new(),
            surfaces: Vec::new(),
            projects: ProjectsView::default(),
            plan_fit: None,
            live_feed: false,
            sessions: Vec::new(),
            resume: Vec::new(),
            resume_reset_ms: None,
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
    /// Set by "Refresh now": the next tick asks the endpoint even if live data is current.
    pub force_api: AtomicBool,
    pub state_path: PathBuf,
}

impl Shared {
    pub fn persist(&self) {
        let json = serde_json::to_string(&*self.data.lock().unwrap());
        if let Ok(json) = json {
            store::save(&self.state_path, &json);
        }
    }

    pub fn refresh_now(&self) {
        self.force_api.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }
}

/// What the usage endpoint said (or why it wasn't asked).
enum Api {
    Data(UsageData),
    SignedOut,
    Expired,
    Unauthorized,
    RateLimited(Option<u64>),
    Failed(String),
}

struct Poller {
    client: reqwest::Client,
    backoff: u32,
    /// Earliest time for the next scheduled endpoint call.
    next_api: Instant,
    last_api: Option<Instant>,
    /// The last problem with the endpoint, shown until data arrives.
    message: Option<String>,
    next_feed_check: Instant,
}

pub async fn run(app: AppHandle) {
    let mut poll = Poller {
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("burnrate/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client"),
        backoff: 0,
        next_api: Instant::now(),
        last_api: None,
        message: None,
        next_feed_check: Instant::now(),
    };
    loop {
        let started = Instant::now();
        let pause = tick(&app, &mut poll).await.clamp(TICK_MIN, TICK_MAX);
        let shared = app.state::<Shared>();
        tokio::select! {
            _ = tokio::time::sleep(pause) => {}
            _ = shared.wake.notified() => {
                let since = started.elapsed();
                if since < TICK_MIN {
                    tokio::time::sleep(TICK_MIN - since).await;
                }
            }
        }
    }
}

/// Watch the live feed's folder and wake the loop when a session file changes.
pub async fn watch_live(app: AppHandle) {
    let dir = burnrate_statusline::live_dir();
    let mut last = burnrate_statusline::live::newest_mtime(&dir);
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let m = burnrate_statusline::live::newest_mtime(&dir);
        if m != last {
            last = m;
            app.state::<Shared>().wake.notify_one();
        }
    }
}

/// One refresh. Returns how long to wait before the next one.
async fn tick(app: &AppHandle, poll: &mut Poller) -> Duration {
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

    // 2. The live feed: one file per Claude Code session, updated after every reply.
    if shared.data.lock().unwrap().settings.live_feed && Instant::now() >= poll.next_feed_check {
        poll.next_feed_check = Instant::now() + Duration::from_secs(60);
        crate::feed::check(app);
    }
    let live_on = shared.data.lock().unwrap().settings.live_feed;
    let now = now_ms();
    let records = burnrate_statusline::live::read_all(&burnrate_statusline::live_dir(), now, LIVE_KEEP_MS);
    let fresh_live = live::newest_limits(&records).filter(|r| now - r.t_ms <= LIVE_FRESH_MS).cloned();

    // 3. Plan limits from the endpoint, when due. With current live data it's only
    //    needed now and then, for details the live feed doesn't carry.
    let creds = credentials::read();
    let account = creds.as_ref().ok().and_then(|_| credentials::account_email());
    let (plan, tier) = match &creds {
        Ok(c) => {
            let (sub, rlt) = (c.plan.as_deref(), c.rate_limit_tier.as_deref());
            (plan_fit::plan_label(sub, rlt), Tier::from_creds(sub, rlt))
        }
        Err(_) => (None, None),
    };
    let forced = shared.force_api.swap(false, Ordering::SeqCst);
    let gap_ok = poll.last_api.is_none_or(|t| t.elapsed() >= API_MIN_GAP);
    let details_due = poll.last_api.is_none_or(|t| t.elapsed() >= API_DETAILS_EVERY);
    let due = Instant::now() >= poll.next_api && (fresh_live.is_none() || details_due);
    let api = if gap_ok && (forced || due) { Some(ask_endpoint(&poll.client, &creds).await) } else { None };
    drop(creds); // don't keep the token in memory longer than needed

    if let Some(a) = &api {
        poll.last_api = Some(Instant::now());
        let (wait, message) = schedule(a, &mut poll.backoff, live_on);
        poll.next_api = Instant::now() + wait;
        poll.message = message;
    }
    // The live watcher wakes us when Claude Code is busy, so idle ticks can be slow.
    let pause = if fresh_live.is_some() { TICK_MAX } else { poll.next_api.saturating_duration_since(Instant::now()) };

    // 4. Update state, forecast, alerts. No awaits while the lock is held.
    let now = now_ms();
    let (snapshot, notes, alerts_on, json, reopen) = {
        let mut p = shared.data.lock().unwrap();
        let mut notes = alerts::check_resets(&mut p, now);

        // Newest data: the endpoint's answer, else a current live reading on top of the last one.
        let fresh = match api {
            Some(Api::Data(d)) => {
                p.last = Some(d);
                p.last_ok_ms = Some(now);
                true
            }
            _ => match &fresh_live {
                Some(rec) => {
                    let merged = merge_live(p.last.take(), rec);
                    p.last = Some(merged);
                    p.last_ok_ms = Some(p.last_ok_ms.unwrap_or(0).max(rec.t_ms));
                    true
                }
                None => false,
            },
        };
        if fresh && p.samples.last().is_none_or(|s| now - s.t >= SAMPLE_GAP_MS) {
            let d = p.last.as_ref();
            let sample = Sample {
                t: now,
                five: d.and_then(|d| d.five_hour.as_ref()).and_then(|w| w.utilization),
                week: d.and_then(|d| d.seven_day.as_ref()).and_then(|w| w.utilization),
            };
            p.samples.push(sample);
        }
        p.samples.retain(|s| s.t >= now - SAMPLE_KEEP_MS);

        let message = if fresh { None } else { poll.message.clone() };
        let stale_after = if live_on { 12 * MIN } else { 7 * MIN };
        let recent = p.last_ok_ms.is_some_and(|t| now - t <= stale_after);
        let status = match (p.last.is_some(), message.is_some()) {
            (false, false) => "loading",
            (false, true) => "attention",
            (true, false) if fresh || recent => "ok",
            _ => "stale",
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
                        plan_fit::record(&mut p.history, key, reset, v.pct, now);
                        if let Some(a) = alerts::evaluate(&mut p, key, label, v.pct, reset, &v.forecast, now) {
                            notes.push(a);
                        }
                    }
                }
            }
        }

        // Sessions whose limit has reset: take them off the queue and reopen them below.
        let (reopen, waiting): (Vec<ResumeItem>, Vec<ResumeItem>) =
            std::mem::take(&mut p.resume_queue).into_iter().partition(|r| now >= r.reset_ms + RESUME_DELAY_MS);
        p.resume_queue = waiting;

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
            account: account.filter(|_| p.settings.show_account),
            updated_ms: p.last_ok_ms,
            resume_reset_ms: blocking_reset(five.as_ref(), week.as_ref()),
            five_hour: five,
            seven_day: week,
            models,
            surfaces,
            projects,
            plan_fit: last.is_some().then(|| plan_fit::assess(&p.history, tier, now)),
            live_feed: live_on,
            sessions: if live_on { live::sessions(&records, now, SESSION_RECENT_MS, SESSION_ROWS) } else { Vec::new() },
            resume: resume_views(&p),
            expanded: p.settings.expanded,
            version: env!("CARGO_PKG_VERSION"),
        };
        let json = serde_json::to_string(&*p).ok();
        (snapshot, notes, p.settings.alerts, json, reopen)
    };

    // 5. Persist, push to UI and tray, notify, reopen sessions.
    if let Some(json) = json {
        store::save(&shared.state_path, &json);
    }
    *shared.snapshot.lock().unwrap() = snapshot.clone();
    let _ = app.emit("snapshot", &snapshot);
    crate::tray::update(app, &snapshot);
    if alerts_on {
        for a in notes {
            notify(app, &a.title, &a.body);
        }
    }
    for item in reopen {
        reopen_session(app, &item, now);
    }
    pause
}

async fn ask_endpoint(client: &reqwest::Client, creds: &Result<Creds, CredError>) -> Api {
    match creds {
        Err(CredError::Missing) => Api::SignedOut,
        Err(CredError::Unreadable) => Api::Failed("Couldn't read Claude Code's sign-in file. Retrying.".into()),
        Ok(c) if c.is_expired(now_ms()) => Api::Expired,
        Ok(c) => match usage::fetch(client, &c.access_token).await {
            Ok(d) => Api::Data(d),
            Err(FetchError::Unauthorized) => Api::Unauthorized,
            Err(FetchError::RateLimited(ra)) => Api::RateLimited(ra),
            Err(FetchError::Status(s)) => Api::Failed(format!("The usage service returned HTTP {s}. Retrying.")),
            Err(FetchError::Network) => Api::Failed("Offline. Can't reach Anthropic right now.".into()),
            Err(FetchError::Parse) => Api::Failed("Unexpected response from the usage service.".into()),
        },
    }
}

/// When to ask the endpoint next, and what to tell the user, after this answer.
fn schedule(api: &Api, backoff: &mut u32, live_on: bool) -> (Duration, Option<String>) {
    match api {
        Api::Data(_) => {
            *backoff = 0;
            (if live_on { API_POLL_LIVE } else { API_POLL }, None)
        }
        Api::SignedOut => (Duration::from_secs(120), Some(SIGNED_OUT.to_owned())),
        Api::Expired => (API_POLL, Some(EXPIRED.to_owned())), // no request made; cheap to re-check
        Api::Unauthorized => (Duration::from_secs(180), Some(EXPIRED.to_owned())),
        Api::RateLimited(retry_after) => {
            *backoff += 1;
            // 10, then 20 minutes, or longer if Anthropic asks.
            let secs = retry_after.unwrap_or(0).max((300u64 << (*backoff).min(2)).min(1200));
            let msg = format!(
                "Anthropic is rate-limiting usage checks. Retrying in {}.",
                alerts::fmt_duration(secs as i64 * 1000)
            );
            (Duration::from_secs(secs), Some(msg))
        }
        Api::Failed(m) => {
            *backoff += 1;
            (Duration::from_secs((60u64 << (*backoff).min(3)).min(600)), Some(m.clone()))
        }
    }
}

/// A live reading on top of the last full reading, which keeps the endpoint-only details.
fn merge_live(last: Option<UsageData>, rec: &LiveRecord) -> UsageData {
    let mut d = last.unwrap_or_default();
    if let Some(w) = &rec.five_hour {
        d.five_hour = Some(live::to_window(w));
    }
    if let Some(w) = &rec.seven_day {
        d.seven_day = Some(live::to_window(w));
    }
    d
}

/// The reset a session queued now would wait for: the 5-hour window once it's nearly
/// used up, or the weekly window once it's used up (whichever is later).
fn blocking_reset(five: Option<&WindowView>, week: Option<&WindowView>) -> Option<i64> {
    let at = |w: Option<&WindowView>, from: f64| w.filter(|w| w.pct >= from).and_then(|w| w.reset_ms);
    [at(five, RESUME_FROM_PCT), at(week, 99.5)].into_iter().flatten().max()
}

fn resume_views(p: &Persisted) -> Vec<ResumeView> {
    p.resume_queue
        .iter()
        .map(|r| ResumeView { path: r.path.clone(), name: display_name(&r.path), reset_ms: r.reset_ms })
        .collect()
}

/// Queue (`Some`) or unqueue (`None`) a project, then show the change right away.
pub fn set_resume(app: &AppHandle, path: &str, session_id: Option<String>, queue: bool) -> Result<(), String> {
    let shared = app.state::<Shared>();
    let reset_ms = if queue {
        if !Path::new(path).is_dir() {
            return Err("That project folder no longer exists.".to_owned());
        }
        Some(shared.snapshot.lock().unwrap().resume_reset_ms.ok_or("You're not close to a limit right now.")?)
    } else {
        None
    };
    let views = {
        let mut p = shared.data.lock().unwrap();
        p.resume_queue.retain(|r| r.path != path);
        if let Some(reset_ms) = reset_ms {
            let session_id = session_id.filter(|id| resume::valid_session_id(id));
            p.resume_queue.push(ResumeItem { path: path.to_owned(), session_id, reset_ms });
        }
        resume_views(&p)
    };
    shared.persist();
    let snapshot = {
        let mut s = shared.snapshot.lock().unwrap();
        s.resume = views;
        s.clone()
    };
    let _ = app.emit("snapshot", &snapshot);
    Ok(())
}

fn reopen_session(app: &AppHandle, item: &ResumeItem, now: i64) {
    let name = display_name(&item.path);
    if now - item.reset_ms > RESUME_MAX_LATE_MS {
        notify(app, "Your limit reset while Burnrate wasn't running", &format!("{name} wasn't reopened."));
        return;
    }
    match resume::launch(Path::new(&item.path), item.session_id.as_deref()) {
        Ok(()) => notify(app, "Your limit has reset", &format!("Reopened {name} in a new terminal.")),
        Err(e) => notify(app, "Couldn't reopen your session", &format!("{name}: {e}")),
    }
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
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
    Some(WindowView { pct, reset_ms: Some(reset), start_ms: Some(start), forecast, rate_per_hour })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn view(pct: f64, reset: i64) -> WindowView {
        WindowView { pct, reset_ms: Some(reset), ..Default::default() }
    }

    #[test]
    fn polls_gently_and_backs_off_when_rate_limited() {
        let mut backoff = 0;
        assert_eq!(schedule(&Api::RateLimited(None), &mut backoff, false).0.as_secs(), 600);
        assert_eq!(schedule(&Api::RateLimited(None), &mut backoff, false).0.as_secs(), 1200);
        assert_eq!(schedule(&Api::RateLimited(None), &mut backoff, false).0.as_secs(), 1200);
        assert_eq!(schedule(&Api::RateLimited(Some(3600)), &mut backoff, false).0.as_secs(), 3600);
        let data = Api::Data(Default::default());
        assert_eq!(schedule(&data, &mut backoff, false).0.as_secs(), 300);
        assert_eq!(backoff, 0);
        assert_eq!(schedule(&data, &mut backoff, true).0.as_secs(), 600);
    }

    #[test]
    fn resume_waits_for_the_blocking_limit() {
        assert_eq!(blocking_reset(Some(&view(50.0, 100)), Some(&view(40.0, 900))), None, "nothing close");
        assert_eq!(blocking_reset(Some(&view(92.0, 100)), Some(&view(40.0, 900))), Some(100), "5-hour nearly used");
        assert_eq!(blocking_reset(Some(&view(20.0, 100)), Some(&view(100.0, 900))), Some(900), "weekly used up");
        assert_eq!(blocking_reset(Some(&view(100.0, 100)), Some(&view(100.0, 900))), Some(900), "both: the later one");
    }

    #[test]
    fn live_readings_keep_endpoint_details() {
        let last = UsageData { surfaces: vec![Share { label: "Chats".into(), pct: 10.0 }], ..Default::default() };
        let rec = LiveRecord {
            five_hour: Some(burnrate_statusline::live::LiveWindow { pct: 61.0, resets_at: 1_800_000_000 }),
            ..Default::default()
        };
        let d = merge_live(Some(last), &rec);
        assert_eq!(d.five_hour.unwrap().utilization, Some(61.0));
        assert!(d.seven_day.is_none());
        assert_eq!(d.surfaces.len(), 1);
    }
}
