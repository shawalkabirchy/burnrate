//! Burn-rate forecast: "at this pace, when do I hit 100%?"

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Forecast {
    /// Not enough data yet.
    #[default]
    Unknown,
    AtLimit,
    /// No usage recently.
    Idle,
    /// You'll be at `projected_pct` when the window resets.
    Safe { projected_pct: f64 },
    /// You'll hit 100% at `at_ms`, before the window resets.
    /// `safe_per_hour` is the pace (percent per hour) that would just last until the reset.
    HitsLimit { at_ms: i64, safe_per_hour: f64 },
}

pub struct Params {
    /// How far back to look for the "current pace".
    pub lookback_ms: i64,
    /// Minimum span of recent samples before trusting the recent pace.
    pub min_span_ms: i64,
    /// Use the average since the window started instead of the recent pace.
    /// Better for the weekly window, where usage follows a day/night rhythm.
    pub prefer_average: bool,
    /// How much of the window must have passed before forecasting at all.
    /// For the week, one busy morning stretched over 7 days is noise, not a forecast.
    pub min_elapsed_ms: i64,
}

const MIN: i64 = 60_000;

pub const FIVE_HOUR: Params =
    Params { lookback_ms: 40 * MIN, min_span_ms: 10 * MIN, prefer_average: false, min_elapsed_ms: 5 * MIN };
pub const WEEK: Params =
    Params { lookback_ms: 6 * 60 * MIN, min_span_ms: 60 * MIN, prefer_average: true, min_elapsed_ms: 24 * 60 * MIN };

/// `points` are `(time_ms, percent)` samples, oldest first.
/// Returns the forecast and the pace in percent per hour.
pub fn forecast(
    points: &[(i64, f64)],
    now: i64,
    current: f64,
    reset_ms: i64,
    window_start_ms: i64,
    p: &Params,
) -> (Forecast, Option<f64>) {
    if current >= 99.5 {
        return (Forecast::AtLimit, None);
    }
    let remaining = reset_ms - now;
    if remaining <= 0 {
        return (Forecast::Unknown, None);
    }

    let elapsed = now - window_start_ms;
    if elapsed < p.min_elapsed_ms && p.prefer_average {
        return (Forecast::Unknown, None);
    }
    let average = (elapsed >= p.min_elapsed_ms && current > 0.0).then(|| current / elapsed as f64);

    let from = (now - p.lookback_ms).max(window_start_ms);
    let recent: Vec<(i64, f64)> = points.iter().copied().filter(|(t, _)| *t >= from && *t <= now).collect();
    let recent_rate = match (recent.first(), recent.last()) {
        (Some(first), Some(last)) if recent.len() >= 2 && last.0 - first.0 >= p.min_span_ms => {
            slope(&recent).map(|s| s.max(0.0))
        }
        _ => None,
    };

    let rate = if p.prefer_average { average.or(recent_rate) } else { recent_rate.or(average) };
    let Some(rate) = rate else { return (Forecast::Unknown, None) };

    let per_hour = rate * 3_600_000.0;
    if per_hour < 0.01 {
        return (Forecast::Idle, Some(0.0));
    }
    let projected = current + rate * remaining as f64;
    if projected < 100.0 {
        (Forecast::Safe { projected_pct: projected }, Some(per_hour))
    } else {
        let at_ms = now + ((100.0 - current) / rate) as i64;
        let safe_per_hour = (100.0 - current) / (remaining as f64 / 3_600_000.0);
        (Forecast::HitsLimit { at_ms, safe_per_hour }, Some(per_hour))
    }
}

/// Least-squares slope in percent per millisecond.
fn slope(pts: &[(i64, f64)]) -> Option<f64> {
    let n = pts.len() as f64;
    let t0 = pts[0].0;
    let mx = pts.iter().map(|(t, _)| (t - t0) as f64).sum::<f64>() / n;
    let my = pts.iter().map(|(_, y)| *y).sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (t, y) in pts {
        let dx = (t - t0) as f64 - mx;
        num += dx * (y - my);
        den += dx * dx;
    }
    (den > 0.0).then(|| num / den)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    /// Samples every minute over the last `mins` minutes, rising linearly from `from` to `to`.
    fn ramp(mins: i64, from: f64, to: f64) -> Vec<(i64, f64)> {
        (0..=mins).map(|i| (NOW - (mins - i) * MIN, from + (to - from) * i as f64 / mins as f64)).collect()
    }

    #[test]
    fn hits_limit_when_pace_is_high() {
        // Window started 60 min ago; 30% -> 40% over the last 30 min = 20%/h.
        let start = NOW - 60 * MIN;
        let (f, rate) = forecast(&ramp(30, 30.0, 40.0), NOW, 40.0, start + 300 * MIN, start, &FIVE_HOUR);
        let Forecast::HitsLimit { at_ms, safe_per_hour } = f else { panic!("expected HitsLimit, got {f:?}") };
        assert!((at_ms - (NOW + 180 * MIN)).abs() < 2 * MIN, "60% left at 20%/h = 3h");
        assert!((rate.unwrap() - 20.0).abs() < 0.5);
        assert!((safe_per_hour - 15.0).abs() < 0.01, "60% left over the 4h until reset = 15%/h");
    }

    #[test]
    fn safe_when_pace_is_slow() {
        // 37% -> 40% over 30 min = 6%/h; 4h left => ~64% at reset.
        let start = NOW - 60 * MIN;
        let (f, _) = forecast(&ramp(30, 37.0, 40.0), NOW, 40.0, start + 300 * MIN, start, &FIVE_HOUR);
        let Forecast::Safe { projected_pct } = f else { panic!("expected Safe, got {f:?}") };
        assert!((projected_pct - 64.0).abs() < 1.0);
    }

    #[test]
    fn idle_when_flat() {
        let start = NOW - 60 * MIN;
        let (f, _) = forecast(&ramp(30, 40.0, 40.0), NOW, 40.0, start + 300 * MIN, start, &FIVE_HOUR);
        assert_eq!(f, Forecast::Idle);
    }

    #[test]
    fn at_limit() {
        let start = NOW - 60 * MIN;
        let (f, _) = forecast(&[], NOW, 100.0, start + 300 * MIN, start, &FIVE_HOUR);
        assert_eq!(f, Forecast::AtLimit);
    }

    #[test]
    fn falls_back_to_window_average_without_history() {
        // 40% used in the first 60 min = 40%/h; 60% left => 1.5h.
        let start = NOW - 60 * MIN;
        let (f, _) = forecast(&[], NOW, 40.0, start + 300 * MIN, start, &FIVE_HOUR);
        let Forecast::HitsLimit { at_ms, .. } = f else { panic!("expected HitsLimit, got {f:?}") };
        assert!((at_ms - (NOW + 90 * MIN)).abs() < MIN);
    }

    #[test]
    fn weekly_uses_average_since_window_start() {
        // 20% in 2 days = 10%/day; 5 days left => 70% at reset.
        let start = NOW - 2 * 24 * 60 * MIN;
        let reset = start + 7 * 24 * 60 * MIN;
        let (f, _) = forecast(&ramp(60, 10.0, 20.0), NOW, 20.0, reset, start, &WEEK);
        let Forecast::Safe { projected_pct } = f else { panic!("expected Safe, got {f:?}") };
        assert!((projected_pct - 70.0).abs() < 0.5);
    }

    #[test]
    fn weekly_waits_for_a_full_day() {
        // 6% in the first 6 hours would naively project to ~170%. Too early to say.
        let start = NOW - 6 * 60 * MIN;
        let reset = start + 7 * 24 * 60 * MIN;
        let (f, _) = forecast(&ramp(60, 4.0, 6.0), NOW, 6.0, reset, start, &WEEK);
        assert_eq!(f, Forecast::Unknown);
    }
}
