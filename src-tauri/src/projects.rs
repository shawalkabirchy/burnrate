//! Per-project token usage from Claude Code's local session logs
//! (`~/.claude/projects/<project>/*.jsonl`).
//!
//! Files are read incrementally (only new bytes since the last scan). Only token
//! counts, timestamps and the project folder are kept; message content is never stored.

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Keep a little more than a week so the weekly view is always complete.
const KEEP_MS: i64 = 8 * 24 * 3600 * 1000;

#[derive(Clone, Debug)]
struct Rec {
    ts: i64,
    folder: String,
    input: u64,
    output: u64,
    cache_write: u64,
    cache_read: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct ProjectRow {
    pub name: String,
    /// Full path of the project (empty for the "N more" row).
    pub path: String,
    /// Input + output + cache-write tokens. Cache reads are excluded: they're
    /// huge in Claude Code but cheap, so they'd drown out the real signal.
    pub tokens: u64,
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    /// Number of model responses.
    pub messages: u32,
    /// The project's most recent Claude Code session, for "Reopen at reset".
    pub session_id: Option<String>,
}

#[derive(Default)]
pub struct Scanner {
    offsets: HashMap<PathBuf, u64>,
    /// Keyed by message id + request id. Claude Code writes one line per content
    /// block, all carrying the same usage, so this dedups them.
    msgs: HashMap<String, Rec>,
    /// Project folder -> the directory Claude Code was launched in.
    names: HashMap<String, String>,
    /// Project folder -> (timestamp, id) of its latest main session.
    sessions: HashMap<String, (i64, String)>,
}

impl Scanner {
    pub fn scan(&mut self, root: &Path, now_ms: i64) {
        let min_ts = now_ms - KEEP_MS;
        let cutoff = SystemTime::now() - Duration::from_millis(KEEP_MS as u64);
        let Ok(entries) = std::fs::read_dir(root) else { return };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let folder = entry.file_name().to_string_lossy().into_owned();
            let mut files = Vec::new();
            collect_jsonl(&dir, 0, &mut files);
            for file in files {
                let recent = std::fs::metadata(&file)
                    .and_then(|m| m.modified())
                    .map(|t| t >= cutoff)
                    .unwrap_or(false);
                if recent {
                    self.read_new_lines(&file, &folder, min_ts);
                }
            }
        }
        self.msgs.retain(|_, r| r.ts >= min_ts);
    }

    fn read_new_lines(&mut self, path: &Path, folder: &str, min_ts: i64) {
        let Ok(mut file) = File::open(path) else { return };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut offset = self.offsets.get(path).copied().unwrap_or(0);
        if offset > len {
            offset = 0; // file was truncated or replaced
        }
        if offset == len || file.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let mut buf = Vec::with_capacity((len - offset) as usize);
        if file.read_to_end(&mut buf).is_err() {
            return;
        }
        // Only consume complete lines; a partial last line is picked up next scan.
        let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else { return };
        for line in buf[..last_nl].split(|&b| b == b'\n') {
            self.ingest(line, folder, min_ts);
        }
        self.offsets.insert(path.to_path_buf(), offset + last_nl as u64 + 1);
    }

    fn ingest(&mut self, line: &[u8], folder: &str, min_ts: i64) {
        let has_usage = contains(line, b"\"usage\"");
        let wants_name = !self.names.contains_key(folder) && contains(line, b"\"cwd\"");
        if !has_usage && !wants_name {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else { return };

        if wants_name {
            if let Some(cwd) = v.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                self.names.insert(folder.to_owned(), cwd.to_owned());
            }
        }
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let Some(msg) = v.get("message") else { return };
        let Some(usage) = msg.get("usage") else { return };
        let Some(ts) = v.get("timestamp").and_then(Value::as_str).and_then(parse_ts) else { return };
        if ts < min_ts {
            return;
        }
        let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
        let rec = Rec {
            ts,
            folder: folder.to_owned(),
            input: n("input_tokens"),
            output: n("output_tokens"),
            cache_write: n("cache_creation_input_tokens"),
            cache_read: n("cache_read_input_tokens"),
        };
        if rec.input + rec.output + rec.cache_write + rec.cache_read == 0 {
            return;
        }
        // Remember the latest session, skipping subagent (sidechain) transcripts.
        if let Some(sid) = v.get("sessionId").and_then(Value::as_str) {
            if v.get("isSidechain").and_then(Value::as_bool) != Some(true)
                && self.sessions.get(folder).is_none_or(|(t, _)| ts >= *t)
            {
                self.sessions.insert(folder.to_owned(), (ts, sid.to_owned()));
            }
        }
        let id = msg.get("id").and_then(Value::as_str);
        let req = v.get("requestId").and_then(Value::as_str);
        let key = match (id, req) {
            (Some(i), Some(r)) => format!("{i}:{r}"),
            (Some(i), None) => i.to_owned(),
            _ => match v.get("uuid").and_then(Value::as_str) {
                Some(u) => u.to_owned(),
                None => return,
            },
        };
        self.msgs
            .entry(key)
            .and_modify(|e| {
                // Streamed lines can carry partial counts; keep the largest.
                e.input = e.input.max(rec.input);
                e.output = e.output.max(rec.output);
                e.cache_write = e.cache_write.max(rec.cache_write);
                e.cache_read = e.cache_read.max(rec.cache_read);
            })
            .or_insert(rec);
    }

    /// Top projects since `since_ms`, largest first. Beyond `limit`, the rest are folded into one row.
    pub fn summarize(&self, since_ms: i64, limit: usize) -> Vec<ProjectRow> {
        let mut by_folder: HashMap<&str, ProjectRow> = HashMap::new();
        for r in self.msgs.values().filter(|r| r.ts >= since_ms) {
            let row = by_folder.entry(r.folder.as_str()).or_insert_with(|| {
                let path = self.names.get(&r.folder).cloned().unwrap_or_else(|| r.folder.clone());
                let session_id = self.sessions.get(&r.folder).map(|(_, id)| id.clone());
                ProjectRow { name: display_name(&path), path, session_id, ..Default::default() }
            });
            row.input += r.input;
            row.output += r.output;
            row.cache_write += r.cache_write;
            row.cache_read += r.cache_read;
            row.messages += 1;
        }
        let mut rows: Vec<ProjectRow> = by_folder
            .into_values()
            .map(|mut r| {
                r.tokens = r.input + r.output + r.cache_write;
                r
            })
            .collect();
        rows.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));

        if limit > 1 && rows.len() > limit {
            let rest = rows.split_off(limit - 1);
            let mut other = ProjectRow { name: format!("{} more projects", rest.len()), ..Default::default() };
            for r in rest {
                other.tokens += r.tokens;
                other.input += r.input;
                other.output += r.output;
                other.cache_write += r.cache_write;
                other.cache_read += r.cache_read;
                other.messages += r.messages;
            }
            rows.push(other);
        }
        rows
    }
}

fn collect_jsonl(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Subagent transcripts live in <session>/subagents/*.jsonl.
            if depth < 3 {
                collect_jsonl(&path, depth + 1, out);
            }
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

pub fn display_name(path: &str) -> String {
    Path::new(path.trim_end_matches(&['\\', '/'][..]))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

fn parse_ts(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis())
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedups_streamed_lines_and_names_the_project() {
        let mut s = Scanner::default();
        let now = parse_ts("2026-11-27T12:00:00Z").unwrap();
        let lines: [&[u8]; 4] = [
            br#"{"type":"user","cwd":"D:\\Code\\my-app","timestamp":"2026-11-27T11:00:00Z"}"#,
            br#"{"type":"assistant","sessionId":"s-main","requestId":"req_1","timestamp":"2026-11-27T11:00:01Z","message":{"id":"msg_1","usage":{"input_tokens":10,"output_tokens":5,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000}}}"#,
            br#"{"type":"assistant","requestId":"req_1","timestamp":"2026-11-27T11:00:02Z","message":{"id":"msg_1","usage":{"input_tokens":10,"output_tokens":50,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000}}}"#,
            br#"{"type":"assistant","requestId":"req_0","timestamp":"2026-11-10T11:00:00Z","message":{"id":"msg_0","usage":{"input_tokens":999,"output_tokens":999}}}"#,
        ];
        for line in lines {
            s.ingest(line, "D--Code-my-app", now - KEEP_MS);
        }
        let rows = s.summarize(now - 3_600_000, 6);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "my-app");
        assert_eq!(rows[0].messages, 1, "two lines of one message, old message dropped");
        assert_eq!(rows[0].output, 50);
        assert_eq!(rows[0].tokens, 10 + 50 + 100);
        assert_eq!(rows[0].cache_read, 1000);
        assert_eq!(rows[0].session_id.as_deref(), Some("s-main"));
    }

    #[test]
    fn folds_extra_projects_into_one_row() {
        let mut s = Scanner::default();
        let now = parse_ts("2026-11-27T12:00:00Z").unwrap();
        for i in 0..8 {
            let line = format!(
                r#"{{"type":"assistant","requestId":"r{i}","timestamp":"2026-11-27T11:00:00Z","message":{{"id":"m{i}","usage":{{"output_tokens":{}}}}}}}"#,
                (i + 1) * 100
            );
            s.ingest(line.as_bytes(), &format!("proj{i}"), now - KEEP_MS);
        }
        let rows = s.summarize(now - 3_600_000, 4);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].tokens, 800);
        assert_eq!(rows[3].name, "5 more projects");
        assert_eq!(rows[3].tokens, 100 + 200 + 300 + 400 + 500);
    }
}
