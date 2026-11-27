//! What the relay prints: your own statusline (chained) or a compact Burnrate line.

use crate::live::LiveRecord;
use chrono::{Local, TimeZone};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where the statusline that was configured before Burnrate's is kept.
pub fn chain_path(data_dir: &Path) -> PathBuf {
    data_dir.join("statusline-chain.json")
}

/// The command of the statusline Burnrate replaced, if any.
pub fn chained_command(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(chain_path(data_dir)).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.pointer("/statusLine/command").and_then(Value::as_str).map(str::to_owned)
}

/// Run the original statusline command with the same input, the way Claude Code would:
/// through Git Bash when that's what launched us, otherwise through PowerShell.
/// Returns its output, or `None` if it couldn't run or failed.
pub fn run_chained(command: &str, input: &[u8]) -> Option<Vec<u8>> {
    let mut cmd = if std::env::var_os("MSYSTEM").is_some() {
        let mut c = Command::new(find_git_bash()?);
        c.arg("-c").arg(command);
        c
    } else {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encode_powershell(command)]);
        c
    };
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // Feed stdin from another thread so a chatty child can't deadlock us on a full pipe.
    let stdin = child.stdin.take();
    let input = input.to_vec();
    let feeder = std::thread::spawn(move || {
        if let Some(mut s) = stdin {
            let _ = s.write_all(&input);
        }
    });
    let out = child.wait_with_output().ok()?;
    let _ = feeder.join();
    out.status.success().then_some(out.stdout)
}

/// Git Bash, found the way Claude Code finds it. Skips WSL's `bash.exe` in System32.
fn find_git_bash() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| {
            let d = dir.to_string_lossy().to_ascii_lowercase();
            !d.contains("system32") && !d.contains("windowsapps")
        })
        .map(|dir| dir.join("bash.exe"))
        .find(|p| p.is_file())
        .or_else(|| Some(PathBuf::from(r"C:\Program Files\Git\bin\bash.exe")).filter(|p| p.is_file()))
}

/// PowerShell's `-EncodedCommand`: base64 of UTF-16LE. Avoids every quoting pitfall.
fn encode_powershell(command: &str) -> String {
    let bytes: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64(&bytes)
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Burnrate's own statusline: `5h 54% · resets 4:40 PM · week 6% · ctx 23%`.
pub fn format_line(rec: &LiveRecord, now_s: i64) -> String {
    let mut parts = Vec::new();
    if let Some(w) = rec.five_hour.filter(|w| w.resets_at > now_s) {
        match Local.timestamp_opt(w.resets_at, 0).single() {
            Some(t) => parts.push(format!("5h {:.0}% · resets {}", w.pct, t.format("%-I:%M %p"))),
            None => parts.push(format!("5h {:.0}%", w.pct)),
        }
    }
    if let Some(w) = rec.seven_day.filter(|w| w.resets_at > now_s) {
        parts.push(format!("week {:.0}%", w.pct));
    }
    if let Some(c) = rec.context_pct {
        parts.push(format!("ctx {c:.0}%"));
    }
    if parts.is_empty() {
        rec.model.clone().unwrap_or_else(|| "Burnrate".to_owned())
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::LiveWindow;

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // `echo hi` as UTF-16LE, the form PowerShell's -EncodedCommand expects.
        assert_eq!(encode_powershell("echo hi"), "ZQBjAGgAbwAgAGgAaQA=");
    }

    #[test]
    fn compact_line() {
        let now = 1_800_000_000;
        let rec = LiveRecord {
            five_hour: Some(LiveWindow { pct: 54.4, resets_at: now + 3600 }),
            seven_day: Some(LiveWindow { pct: 6.0, resets_at: now + 86_400 }),
            context_pct: Some(23.0),
            ..Default::default()
        };
        let line = format_line(&rec, now);
        assert!(line.starts_with("5h 54% · resets "), "{line}");
        assert!(line.ends_with(" · week 6% · ctx 23%"), "{line}");

        let reset_passed = LiveRecord { five_hour: Some(LiveWindow { pct: 99.0, resets_at: now - 1 }), ..Default::default() };
        assert_eq!(format_line(&reset_passed, now), "Burnrate");
    }
}
