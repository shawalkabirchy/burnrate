//! Plan-fit advice: is this the right Claude plan for how you actually use it?
//!
//! Built from the peak of every 5-hour and weekly window Burnrate has seen.
//! Max 5x and Max 20x are assumed to give 5x and 20x Pro's limits.

use crate::alerts::fmt_duration;
use crate::store::WindowRecord;
use serde::Serialize;

const DAY: i64 = 24 * 3600 * 1000;
/// How long window peaks are kept.
const KEEP_MS: i64 = 35 * DAY;
/// Advice looks at this many recent days.
const PERIOD_DAYS: i64 = 14;
/// No advice before this much history...
const MIN_DAYS: i64 = 7;
/// ...or before this many observed 5-hour windows.
const MIN_FIVE_HOUR_WINDOWS: usize = 5;
const AT_LIMIT: f64 = 99.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tier {
    Pro,
    Max5,
    Max20,
    /// Team, Enterprise, or a Max plan whose size isn't known.
    Other,
}

impl Tier {
    /// From Claude Code's sign-in: `subscriptionType` ("pro", "max", ...) and
    /// `rateLimitTier` ("default_claude_ai", "default_claude_max_5x", ...).
    pub fn from_creds(subscription: Option<&str>, rate_limit_tier: Option<&str>) -> Option<Tier> {
        let rlt = rate_limit_tier.unwrap_or_default().to_ascii_lowercase();
        if rlt.contains("max_20x") {
            return Some(Tier::Max20);
        }
        if rlt.contains("max_5x") {
            return Some(Tier::Max5);
        }
        match subscription.map(str::to_ascii_lowercase).as_deref() {
            Some("pro") => Some(Tier::Pro),
            Some(_) => Some(Tier::Other),
            None => None,
        }
    }
}

/// Friendly plan name for the panel badge: "Pro", "Max 5x", "Team".
pub fn plan_label(subscription: Option<&str>, rate_limit_tier: Option<&str>) -> Option<String> {
    match Tier::from_creds(subscription, rate_limit_tier)? {
        Tier::Pro => Some("Pro".into()),
        Tier::Max5 => Some("Max 5x".into()),
        Tier::Max20 => Some("Max 20x".into()),
        Tier::Other => subscription.map(capitalize),
    }
}

/// Note the latest reading of one window: raise its peak and remember when it first hit the limit.
pub fn record(history: &mut Vec<WindowRecord>, kind: &str, reset_ms: i64, pct: f64, now: i64) {
    match history.iter_mut().find(|r| r.kind == kind && r.reset_ms == reset_ms) {
        Some(r) => {
            r.peak_pct = r.peak_pct.max(pct);
            if pct >= AT_LIMIT && r.hit_at_ms.is_none() {
                r.hit_at_ms = Some(now);
            }
        }
        None => history.push(WindowRecord {
            kind: kind.to_owned(),
            reset_ms,
            peak_pct: pct,
            hit_at_ms: (pct >= AT_LIMIT).then_some(now),
            first_seen_ms: now,
        }),
    }
    history.retain(|r| r.reset_ms >= now - KEEP_MS);
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PlanFit {
    /// `collecting` | `fits` | `upgrade` | `downgrade` | `stats`
    pub verdict: &'static str,
    pub headline: String,
    pub detail: String,
    pub caveat: Option<String>,
}

const CAVEAT: &str = "Estimate from the windows Burnrate saw. Assumes Max 5x and Max 20x give 5x and 20x Pro's limits.";

pub fn assess(history: &[WindowRecord], tier: Option<Tier>, now: i64) -> PlanFit {
    let days_seen = history.iter().map(|r| r.first_seen_ms).min().map(|f| (now - f) / DAY).unwrap_or(0);
    let since = now - PERIOD_DAYS * DAY;
    let five: Vec<&WindowRecord> = history.iter().filter(|r| r.kind == "five_hour" && r.reset_ms >= since).collect();

    if days_seen < MIN_DAYS || five.len() < MIN_FIVE_HOUR_WINDOWS {
        let detail = if days_seen < MIN_DAYS {
            let left = MIN_DAYS - days_seen;
            format!("Plan advice after {left} more day{} of use.", if left == 1 { "" } else { "s" })
        } else {
            "Plan advice after a few more 5-hour windows of use.".to_owned()
        };
        return PlanFit { verdict: "collecting", headline: "Learning how you use Claude".into(), detail, caveat: None };
    }

    let hits: Vec<i64> = five.iter().filter_map(|r| r.hit_at_ms.map(|h| (r.reset_ms.min(now) - h).max(0))).collect();
    let waited: i64 = hits.iter().sum();
    let five_peak = five.iter().map(|r| r.peak_pct).fold(0.0, f64::max);
    let week_peak = history
        .iter()
        .filter(|r| r.kind == "seven_day" && r.reset_ms >= since)
        .map(|r| r.peak_pct)
        .fold(0.0, f64::max);
    let days = days_seen.min(PERIOD_DAYS);

    let mut stats = match hits.len() {
        0 => format!("Never hit the 5-hour limit in {days} days."),
        n => format!(
            "Hit the 5-hour limit {} in {days} days ({} waiting).",
            match n {
                1 => "once".to_owned(),
                2 => "twice".to_owned(),
                n => format!("{n} times"),
            },
            fmt_duration(waited)
        ),
    };
    stats += &format!(" Weekly peak {}%.", week_peak.round());

    let busy = hits.len() >= 3 || week_peak >= 90.0;
    let peak = five_peak.max(week_peak);
    let fit = |verdict, headline: &str, extra: Option<String>| PlanFit {
        verdict,
        headline: headline.to_owned(),
        detail: match extra {
            Some(e) => format!("{stats} {e}"),
            None => stats.clone(),
        },
        caveat: matches!(verdict, "upgrade" | "downgrade").then(|| CAVEAT.to_owned()),
    };

    match tier {
        Some(Tier::Pro) if busy => fit("upgrade", "Max 5x would give you room", Some("Max 5x has about 5x Pro's limits.".into())),
        Some(Tier::Max5) if busy => fit("upgrade", "Max 20x would give you room", Some("Max 20x has about 4x Max 5x's limits.".into())),
        Some(Tier::Max20) if busy => fit("fits", "You're on the largest plan", None),
        Some(Tier::Max20) if peak <= 20.0 => fit(
            "downgrade",
            "Max 5x would likely be enough",
            Some(format!("Your peaks would be about {}% of Max 5x's limits.", (peak * 4.0).round())),
        ),
        Some(Tier::Max5) if peak <= 15.0 => fit(
            "downgrade",
            "Pro would likely be enough",
            Some(format!("Your peaks would be about {}% of Pro's limits.", (peak * 5.0).round())),
        ),
        Some(Tier::Pro | Tier::Max5 | Tier::Max20) => fit("fits", "Your plan fits", None),
        _ => fit("stats", "Your usage", None),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3600 * 1000;

    /// `days` days of history: one 5-hour window per day at `five_peak` (the first `hits`
    /// of them hit the limit an hour before reset) and a weekly window at `week_peak`.
    fn history(days: i64, five_peak: f64, hits: usize, week_peak: f64) -> Vec<WindowRecord> {
        let mut h: Vec<WindowRecord> = (0..days)
            .map(|d| {
                let reset = NOW - d * DAY;
                let hit = (d as usize) < hits;
                WindowRecord {
                    kind: "five_hour".into(),
                    reset_ms: reset,
                    peak_pct: if hit { 100.0 } else { five_peak },
                    hit_at_ms: hit.then_some(reset - HOUR),
                    first_seen_ms: reset - 5 * HOUR,
                }
            })
            .collect();
        h.push(WindowRecord {
            kind: "seven_day".into(),
            reset_ms: NOW + DAY,
            peak_pct: week_peak,
            hit_at_ms: None,
            first_seen_ms: NOW - (days - 1) * DAY - 5 * HOUR,
        });
        h
    }

    #[test]
    fn collects_before_a_week() {
        let f = assess(&history(3, 40.0, 0, 20.0), Some(Tier::Pro), NOW);
        assert_eq!(f.verdict, "collecting");
        assert!(f.detail.contains("5 more days"), "2 days seen: {}", f.detail);
    }

    #[test]
    fn busy_pro_should_upgrade() {
        let f = assess(&history(10, 60.0, 3, 70.0), Some(Tier::Pro), NOW);
        assert_eq!(f.verdict, "upgrade");
        assert!(f.headline.contains("Max 5x"));
        assert!(f.detail.contains("3 times") && f.detail.contains("3h 0m waiting"), "{}", f.detail);
        assert!(f.caveat.is_some());
    }

    #[test]
    fn light_max20_could_downgrade() {
        let f = assess(&history(10, 10.0, 0, 12.0), Some(Tier::Max20), NOW);
        assert_eq!(f.verdict, "downgrade");
        assert!(f.detail.contains("48%"), "peak 12% is 48% of Max 5x: {}", f.detail);
    }

    #[test]
    fn moderate_max5_fits() {
        let f = assess(&history(10, 50.0, 1, 40.0), Some(Tier::Max5), NOW);
        assert_eq!(f.verdict, "fits");
        assert!(f.detail.contains("once"), "{}", f.detail);
    }

    #[test]
    fn unknown_plan_gets_stats_only() {
        let f = assess(&history(10, 50.0, 0, 40.0), Some(Tier::Other), NOW);
        assert_eq!(f.verdict, "stats");
        assert!(f.detail.starts_with("Never hit"));
    }

    #[test]
    fn record_tracks_peak_and_first_hit() {
        let mut h = Vec::new();
        record(&mut h, "five_hour", NOW, 40.0, NOW - 3 * HOUR);
        record(&mut h, "five_hour", NOW, 100.0, NOW - 2 * HOUR);
        record(&mut h, "five_hour", NOW, 100.0, NOW - HOUR);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].peak_pct, 100.0);
        assert_eq!(h[0].hit_at_ms, Some(NOW - 2 * HOUR));
        record(&mut h, "five_hour", NOW + 40 * DAY, 5.0, NOW + 40 * DAY);
        assert_eq!(h.len(), 1, "old windows are pruned");
    }

    #[test]
    fn tiers_from_credentials() {
        assert_eq!(Tier::from_creds(Some("pro"), Some("default_claude_ai")), Some(Tier::Pro));
        assert_eq!(Tier::from_creds(Some("max"), Some("default_claude_max_20x")), Some(Tier::Max20));
        assert_eq!(Tier::from_creds(Some("max"), Some("default_claude_max_5x")), Some(Tier::Max5));
        assert_eq!(Tier::from_creds(Some("team"), None), Some(Tier::Other));
        assert_eq!(plan_label(Some("max"), Some("default_claude_max_5x")).as_deref(), Some("Max 5x"));
        assert_eq!(plan_label(Some("team"), None).as_deref(), Some("Team"));
    }
}
