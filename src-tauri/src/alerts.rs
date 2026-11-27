//! Windows notifications: 80% / 95% thresholds, "on pace to run out", and "limit reset".
//! Each alert fires at most once per window.

use crate::forecast::Forecast;
use crate::store::Persisted;
use chrono::{Local, TimeZone};

pub struct Alert {
    pub title: String,
    pub body: String,
}

const THRESHOLDS: [u32; 2] = [80, 95];
const MIN: i64 = 60_000;

/// `key` is `five_hour` or `seven_day`; `label` is the human name ("5-hour", "weekly").
pub fn evaluate(p: &mut Persisted, key: &str, label: &str, pct: f64, reset_ms: i64, fc: &Forecast, now: i64) -> Option<Alert> {
    let mut alert = None;
    for th in THRESHOLDS {
        let k = format!("{key}:{reset_ms}:{th}");
        if pct >= th as f64 && !p.fired.contains(&k) {
            p.fired.push(k);
            // If several thresholds are crossed at once, only the highest is shown.
            alert = Some(Alert {
                title: format!("{} limit at {}%", capitalize(label), pct.round()),
                body: format!("Resets {}.", describe_reset(reset_ms, now)),
            });
        }
    }
    if alert.is_some() {
        return alert;
    }

    if let Forecast::HitsLimit { at_ms, .. } = fc {
        let k = format!("{key}:{reset_ms}:pace");
        let worth_it = if key == "five_hour" { at_ms - now <= 90 * MIN && pct >= 40.0 } else { pct >= 50.0 };
        if worth_it && !p.fired.contains(&k) {
            p.fired.push(k);
            return Some(Alert {
                title: format!("On pace to hit your {label} limit"),
                body: format!(
                    "At this rate you'll run out around {}, before it resets {}.",
                    fmt_clock(*at_ms, now),
                    describe_reset(reset_ms, now)
                ),
            });
        }
    }
    None
}

/// "Your limit has reset", for windows where we warned you. Also prunes old keys.
pub fn check_resets(p: &mut Persisted, now: i64) -> Vec<Alert> {
    let mut windows: Vec<(String, i64)> = Vec::new();
    for k in &p.fired {
        let Some((name, reset, kind)) = split_key(k) else { continue };
        if kind != "reset" && reset <= now && !windows.iter().any(|(n, r)| n == name && *r == reset) {
            windows.push((name.to_owned(), reset));
        }
    }

    let mut out = Vec::new();
    for (name, reset) in windows {
        let k = format!("{name}:{reset}:reset");
        if p.fired.contains(&k) {
            continue;
        }
        p.fired.push(k);
        // Don't announce a reset that happened hours ago (e.g. the PC was asleep).
        if now - reset <= 30 * MIN {
            let label = if name == "five_hour" { "5-hour" } else { "weekly" };
            out.push(Alert {
                title: format!("Your {label} limit has reset"),
                body: "You're back to 0%. Happy building.".into(),
            });
        }
    }

    let cutoff = now - 8 * 24 * 60 * MIN;
    p.fired.retain(|k| split_key(k).is_some_and(|(_, reset, _)| reset >= cutoff));
    out
}

fn split_key(k: &str) -> Option<(&str, i64, &str)> {
    let mut parts = k.rsplitn(3, ':');
    let kind = parts.next()?;
    let reset = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    Some((name, reset, kind))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn describe_reset(reset_ms: i64, now: i64) -> String {
    format!("in {} ({})", fmt_duration(reset_ms - now), fmt_clock(reset_ms, now))
}

pub fn fmt_duration(ms: i64) -> String {
    let m = (ms.max(0) + MIN - 1) / MIN;
    let (d, h, mm) = (m / 1440, (m % 1440) / 60, m % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {mm}m")
    } else {
        format!("{mm}m")
    }
}

pub fn fmt_clock(ms: i64, now: i64) -> String {
    let (Some(t), Some(n)) = (Local.timestamp_millis_opt(ms).single(), Local.timestamp_millis_opt(now).single()) else {
        return String::new();
    };
    if t.date_naive() == n.date_naive() {
        t.format("%-I:%M %p").to_string()
    } else {
        t.format("%a %-I:%M %p").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_fires_once_per_window() {
        let mut p = Persisted::default();
        let now = 1_800_000_000_000;
        let reset = now + 60 * MIN;
        assert!(evaluate(&mut p, "five_hour", "5-hour", 82.0, reset, &Forecast::Unknown, now).is_some());
        assert!(evaluate(&mut p, "five_hour", "5-hour", 83.0, reset, &Forecast::Unknown, now).is_none());
        assert!(evaluate(&mut p, "five_hour", "5-hour", 96.0, reset, &Forecast::Unknown, now).is_some());
        // A new window starts fresh.
        assert!(evaluate(&mut p, "five_hour", "5-hour", 82.0, reset + 300 * MIN, &Forecast::Unknown, now).is_some());
    }

    #[test]
    fn reset_notice_only_for_warned_windows() {
        let mut p = Persisted::default();
        let now = 1_800_000_000_000;
        let reset = now + 10 * MIN;
        evaluate(&mut p, "five_hour", "5-hour", 85.0, reset, &Forecast::Unknown, now);
        assert!(check_resets(&mut p, now).is_empty(), "not reset yet");
        assert_eq!(check_resets(&mut p, reset + MIN).len(), 1);
        assert!(check_resets(&mut p, reset + 2 * MIN).is_empty(), "only once");
    }
}
