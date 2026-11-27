//! One small JSON file per Claude Code session, written by the relay and read by the widget.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::time::SystemTime;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct LiveWindow {
    /// Percent of the limit used, 0–100.
    pub pct: f64,
    /// Unix seconds.
    pub resets_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct LiveRecord {
    /// When the relay last ran for this session.
    pub t_ms: i64,
    pub session_id: String,
    pub cwd: Option<String>,
    pub project_dir: Option<String>,
    pub model: Option<String>,
    /// Context window used, 0–100. `None` before the first reply.
    pub context_pct: Option<f64>,
    /// Plan limits. Absent before the first reply, and once a window has reset.
    pub five_hour: Option<LiveWindow>,
    pub seven_day: Option<LiveWindow>,
}

/// Session ids become file names, so only allow plain characters.
pub fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Pick out what Burnrate needs from Claude Code's statusline input. Everything else
/// (cost, prompt text, PR info, ...) is ignored and never stored.
pub fn parse(v: &Value, now_ms: i64) -> Option<LiveRecord> {
    let session_id = v.get("session_id")?.as_str()?;
    if !valid_session_id(session_id) {
        return None;
    }
    let text = |pointer: &str| v.pointer(pointer).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    let window = |key: &str| {
        let w = v.get("rate_limits")?.get(key)?;
        let pct = w.get("used_percentage")?.as_f64()?;
        let mut resets_at = w.get("resets_at").and_then(|r| r.as_i64().or_else(|| r.as_f64().map(|f| f as i64)))?;
        if resets_at > 100_000_000_000 {
            resets_at /= 1000; // milliseconds, in case the format ever changes
        }
        Some(LiveWindow { pct, resets_at })
    };
    Some(LiveRecord {
        t_ms: now_ms,
        session_id: session_id.to_owned(),
        cwd: text("/workspace/current_dir").or_else(|| text("/cwd")),
        project_dir: text("/workspace/project_dir"),
        model: text("/model/display_name"),
        context_pct: v.pointer("/context_window/used_percentage").and_then(Value::as_f64),
        five_hour: window("five_hour"),
        seven_day: window("seven_day"),
    })
}

/// Save a session's record atomically, so the widget never reads half a file.
pub fn write(dir: &Path, rec: &LiveRecord) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", rec.session_id));
    let tmp = dir.join(format!("{}.json.tmp", rec.session_id));
    std::fs::write(&tmp, serde_json::to_vec(rec)?)?;
    std::fs::rename(&tmp, &path)
}

/// All session records no older than `max_age_ms`, newest first. Older files are deleted.
pub fn read_all(dir: &Path, now_ms: i64, max_age_ms: i64) -> Vec<LiveRecord> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        if ext != "json" && ext != "tmp" {
            continue;
        }
        let rec = (ext == "json")
            .then(|| std::fs::read(&path).ok())
            .flatten()
            .and_then(|b| serde_json::from_slice::<LiveRecord>(&b).ok());
        match rec {
            Some(r) if now_ms - r.t_ms <= max_age_ms => out.push(r),
            _ => {
                let old = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_none_or(|age| age.as_millis() as i64 > max_age_ms);
                if old {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.t_ms));
    out
}

/// Latest modification time of any session file; the widget polls this to notice updates.
pub fn newest_mtime(dir: &Path) -> Option<SystemTime> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| e.metadata().and_then(|m| m.modified()).ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example from Claude Code's statusline docs (trimmed of fields Burnrate ignores).
    const DOCS_EXAMPLE: &str = r#"{
      "cwd": "/current/working/directory",
      "session_id": "abc123",
      "transcript_path": "/path/to/transcript.jsonl",
      "model": { "id": "claude-opus-5-5", "display_name": "Opus" },
      "workspace": { "current_dir": "/current/working/directory", "project_dir": "/original/project/directory", "added_dirs": [] },
      "version": "2.1.90",
      "cost": { "total_cost_usd": 0.01234 },
      "context_window": { "total_input_tokens": 15500, "context_window_size": 200000, "used_percentage": 8, "remaining_percentage": 92 },
      "rate_limits": {
        "five_hour": { "used_percentage": 23.5, "resets_at": 1738425600 },
        "seven_day": { "used_percentage": 41.2, "resets_at": 1738857600 }
      }
    }"#;

    #[test]
    fn parses_the_docs_example() {
        let v: Value = serde_json::from_str(DOCS_EXAMPLE).unwrap();
        let r = parse(&v, 42).unwrap();
        assert_eq!(r.t_ms, 42);
        assert_eq!(r.session_id, "abc123");
        assert_eq!(r.cwd.as_deref(), Some("/current/working/directory"));
        assert_eq!(r.project_dir.as_deref(), Some("/original/project/directory"));
        assert_eq!(r.model.as_deref(), Some("Opus"));
        assert_eq!(r.context_pct, Some(8.0));
        assert_eq!(r.five_hour, Some(LiveWindow { pct: 23.5, resets_at: 1738425600 }));
        assert_eq!(r.seven_day, Some(LiveWindow { pct: 41.2, resets_at: 1738857600 }));
    }

    #[test]
    fn missing_limits_and_bad_ids() {
        let v: Value = serde_json::from_str(r#"{"session_id":"s1","context_window":{"used_percentage":null}}"#).unwrap();
        let r = parse(&v, 0).unwrap();
        assert!(r.five_hour.is_none() && r.context_pct.is_none());
        for bad in [r#"{"session_id":"../evil"}"#, r#"{"session_id":""}"#, r#"{}"#] {
            assert!(parse(&serde_json::from_str(bad).unwrap(), 0).is_none(), "{bad}");
        }
    }

    #[test]
    fn write_read_and_expire() {
        let dir = std::env::temp_dir().join(format!("burnrate-live-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rec = |id: &str, t_ms| LiveRecord { t_ms, session_id: id.into(), ..Default::default() };
        write(&dir, &rec("old", 1_000)).unwrap();
        write(&dir, &rec("new", 9_000)).unwrap();
        let all = read_all(&dir, 10_000, 5_000);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].session_id, "new");
        assert!(newest_mtime(&dir).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
