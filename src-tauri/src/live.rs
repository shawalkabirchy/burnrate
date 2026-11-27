//! The live feed as the widget sees it: current plan limits and open Claude Code sessions.
//! The relay (`statusline/`) writes the records; see `feed.rs` for turning it on.

use crate::projects::display_name;
use crate::usage;
use burnrate_statusline::live::{LiveRecord, LiveWindow};
use serde::Serialize;

/// A live window in the usage endpoint's shape, so the same forecast code handles both.
pub fn to_window(w: &LiveWindow) -> usage::Window {
    usage::Window {
        utilization: Some(w.pct),
        resets_at: chrono::DateTime::from_timestamp(w.resets_at, 0).map(|d| d.to_rfc3339()),
    }
}

/// The newest record that carries plan limits (`records` is newest first).
pub fn newest_limits(records: &[LiveRecord]) -> Option<&LiveRecord> {
    records.iter().find(|r| r.five_hour.is_some() || r.seven_day.is_some())
}

#[derive(Serialize, Clone, Debug)]
pub struct SessionView {
    pub session_id: String,
    pub name: String,
    pub path: String,
    pub model: Option<String>,
    /// Context window used, 0–100.
    pub context_pct: Option<f64>,
    pub updated_ms: i64,
}

/// Sessions active in the last `recent_ms`, newest first.
pub fn sessions(records: &[LiveRecord], now: i64, recent_ms: i64, limit: usize) -> Vec<SessionView> {
    records
        .iter()
        .filter(|r| now - r.t_ms <= recent_ms)
        .take(limit)
        .map(|r| {
            let path = r.project_dir.clone().or_else(|| r.cwd.clone()).unwrap_or_default();
            SessionView {
                session_id: r.session_id.clone(),
                name: if path.is_empty() { "Claude Code".to_owned() } else { display_name(&path) },
                path,
                model: r.model.clone(),
                context_pct: r.context_pct,
                updated_ms: r.t_ms,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, t_ms: i64, five: Option<f64>) -> LiveRecord {
        LiveRecord {
            t_ms,
            session_id: id.into(),
            project_dir: Some(r"D:\Code\my-app".into()),
            five_hour: five.map(|pct| LiveWindow { pct, resets_at: 1_800_000_000 }),
            ..Default::default()
        }
    }

    #[test]
    fn converts_to_the_endpoint_shape() {
        let w = to_window(&LiveWindow { pct: 54.0, resets_at: 1_800_000_000 });
        assert_eq!(w.utilization, Some(54.0));
        let parsed = chrono::DateTime::parse_from_rfc3339(w.resets_at.as_deref().unwrap()).unwrap();
        assert_eq!(parsed.timestamp(), 1_800_000_000);
    }

    #[test]
    fn picks_newest_limits_and_recent_sessions() {
        let records = [rec("a", 9_000, None), rec("b", 8_000, Some(40.0)), rec("c", 1_000, Some(30.0))];
        assert_eq!(newest_limits(&records).unwrap().session_id, "b");
        let s = sessions(&records, 10_000, 5_000, 6);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "my-app");
    }
}
