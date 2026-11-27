//! Turning the live feed on and off: Burnrate's entry in Claude Code's `settings.json`.
//!
//! Turning it on keeps any statusline you already had (it's chained, so you still
//! see it) and backs the file up first. Turning it off puts your statusline back.
//! Only the `statusLine` key is ever touched; other keys keep their values and order.

use crate::relay::chain_path;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// Every command Burnrate writes contains this, which is how we recognise our entry.
pub const MARKER: &str = "burnrate-statusline";

pub fn settings_path(claude_dir: &Path) -> PathBuf {
    claude_dir.join("settings.json")
}

fn is_ours(status_line: &Value) -> bool {
    status_line.get("command").and_then(Value::as_str).is_some_and(|c| c.contains(MARKER))
}

/// What `statusLine` in Claude Code's settings currently is.
#[derive(Debug, PartialEq)]
pub enum Current {
    /// Burnrate's relay, with this command.
    Ours(String),
    /// Someone else's statusline.
    Other,
    None,
}

pub fn current(claude_dir: &Path) -> Current {
    let Ok((map, _)) = load(&settings_path(claude_dir)) else { return Current::None };
    match map.get("statusLine") {
        Some(sl) if is_ours(sl) => Current::Ours(sl.get("command").and_then(Value::as_str).unwrap_or_default().to_owned()),
        Some(_) => Current::Other,
        None => Current::None,
    }
}

/// The command to put in settings for the relay at `exe`. Claude Code runs it through
/// Git Bash or PowerShell, and no quoting works in both, so the path must have no spaces.
pub fn relay_command(exe: &Path, home: Option<&Path>) -> Result<String, String> {
    let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let full = fwd(exe);
    if !full.contains(' ') {
        return Ok(full);
    }
    // `~` is expanded by both shells, even when the home folder has a space in it.
    if let Some(rel) = home.and_then(|h| exe.strip_prefix(h).ok()).map(fwd) {
        if !rel.contains(' ') {
            return Ok(format!("~/{rel}"));
        }
    }
    if let Some(short) = short_path(exe).map(|p| fwd(&p)).filter(|s| !s.contains(' ')) {
        return Ok(short);
    }
    Err("Burnrate's folder has a space in its path, which Claude Code's statusline can't run. \
         Reinstall Burnrate to its default folder to use the live feed."
        .to_owned())
}

/// Point Claude Code's statusline at the relay. Safe to call again (e.g. after the app moved).
pub fn install(claude_dir: &Path, data_dir: &Path, command: &str) -> Result<(), String> {
    let path = settings_path(claude_dir);
    let (mut map, original) = load(&path)?;
    let mut entry = match map.get("statusLine") {
        Some(sl) if is_ours(sl) => sl.as_object().cloned().unwrap_or_default(),
        other => {
            // First install: remember the user's statusline so the relay can chain it
            // and uninstall can restore it, and back the whole file up.
            match other {
                Some(sl) => write_atomic(&chain_path(data_dir), &json!({ "statusLine": sl }).to_string())?,
                None => {
                    let _ = std::fs::remove_file(chain_path(data_dir));
                }
            }
            if let Some(text) = &original {
                std::fs::write(path.with_file_name("settings.json.burnrate-backup"), text)
                    .map_err(|e| format!("Couldn't back up Claude Code's settings: {e}"))?;
            }
            // Keep options like `padding` from the user's entry.
            other.and_then(Value::as_object).cloned().unwrap_or_default()
        }
    };
    entry.insert("type".into(), "command".into());
    entry.insert("command".into(), command.into());
    map.insert("statusLine".into(), Value::Object(entry));
    save(&path, map, original.as_deref())
}

/// Put back the statusline that was there before. Returns whether settings changed.
/// If the user has since replaced Burnrate's entry with their own, it's left alone.
pub fn uninstall(claude_dir: &Path, data_dir: &Path) -> Result<bool, String> {
    let chain = chain_path(data_dir);
    let previous = std::fs::read_to_string(&chain)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("statusLine").cloned());
    let path = settings_path(claude_dir);
    let mut changed = false;
    if path.exists() {
        let (mut map, original) = load(&path)?;
        if map.get("statusLine").is_some_and(is_ours) {
            match previous {
                Some(p) => {
                    map.insert("statusLine".into(), p);
                }
                None => {
                    map.shift_remove("statusLine");
                }
            }
            save(&path, map, original.as_deref())?;
            changed = true;
        }
    }
    let _ = std::fs::remove_file(chain);
    Ok(changed)
}

/// Parse settings.json; a missing file is an empty object. Returns the original text too.
fn load(path: &Path) -> Result<(Map<String, Value>, Option<String>), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Map::new(), None)),
        Err(e) => return Err(format!("Couldn't read Claude Code's settings: {e}")),
    };
    match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(map)) => Ok((map, Some(text))),
        _ => Err("Claude Code's settings.json isn't valid JSON, so Burnrate left it alone. Fix it and try again.".to_owned()),
    }
}

/// Write settings in Claude Code's own format (2-space JSON), keeping a BOM or trailing newline if there was one.
fn save(path: &Path, map: Map<String, Value>, original: Option<&str>) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| e.to_string())?;
    if let Some(o) = original {
        if o.starts_with('\u{feff}') {
            text.insert(0, '\u{feff}');
        }
        if o.ends_with('\n') {
            text.push_str(if o.ends_with("\r\n") { "\r\n" } else { "\n" });
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    write_atomic(path, &text)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("burnrate-tmp");
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| format!("Couldn't write {}: {e}", path.display()))
}

#[cfg(windows)]
fn short_path(path: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(long: *const u16, short: *mut u16, len: u32) -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; 1024];
    // SAFETY: `wide` is NUL-terminated and `buf` is writable for `buf.len()` u16s.
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])))
}

#[cfg(not(windows))]
fn short_path(_: &Path) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude Code's own format: 2-space indent, no trailing newline.
    const SETTINGS: &str = "{\n  \"model\": \"opus\",\n  \"permissions\": {\n    \"allow\": []\n  },\n  \"theme\": \"dark\"\n}";
    const CMD: &str = "C:/Users/me/AppData/Local/Burnrate/burnrate-statusline.exe";

    fn dirs(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("burnrate-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (claude, data) = (root.join("claude"), root.join("data"));
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        (claude, data)
    }

    fn read(claude: &Path) -> String {
        std::fs::read_to_string(settings_path(claude)).unwrap()
    }

    #[test]
    fn round_trip_keeps_everything_else() {
        let (claude, data) = dirs("roundtrip");
        std::fs::write(settings_path(&claude), SETTINGS).unwrap();

        install(&claude, &data, CMD).unwrap();
        let installed = read(&claude);
        assert!(installed.starts_with("{\n  \"model\": \"opus\",\n  \"permissions\""), "order kept:\n{installed}");
        assert!(installed.contains("\"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"C:/Users/me"));
        assert_eq!(current(&claude), Current::Ours(CMD.into()));
        assert_eq!(std::fs::read_to_string(claude.join("settings.json.burnrate-backup")).unwrap(), SETTINGS);

        install(&claude, &data, CMD).unwrap();
        assert_eq!(read(&claude), installed, "installing twice changes nothing");

        assert!(uninstall(&claude, &data).unwrap());
        assert_eq!(read(&claude), SETTINGS, "restored byte for byte");
        assert_eq!(current(&claude), Current::None);
    }

    #[test]
    fn chains_and_restores_an_existing_statusline() {
        let (claude, data) = dirs("chain");
        let mine = "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"~/.claude/statusline.sh\",\n    \"padding\": 2\n  },\n  \"theme\": \"dark\"\n}\n";
        std::fs::write(settings_path(&claude), mine).unwrap();

        install(&claude, &data, CMD).unwrap();
        assert_eq!(crate::relay::chained_command(&data).as_deref(), Some("~/.claude/statusline.sh"));
        let installed = read(&claude);
        assert!(installed.contains("\"padding\": 2") && installed.contains(CMD), "{installed}");
        assert!(installed.ends_with("}\n"), "trailing newline kept");

        assert!(uninstall(&claude, &data).unwrap());
        assert_eq!(read(&claude), mine);
        assert!(crate::relay::chained_command(&data).is_none());
    }

    #[test]
    fn leaves_a_replaced_statusline_alone() {
        let (claude, data) = dirs("replaced");
        install(&claude, &data, CMD).unwrap();
        let theirs = "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"ccstatusline\"\n  }\n}";
        std::fs::write(settings_path(&claude), theirs).unwrap();
        assert_eq!(current(&claude), Current::Other);
        assert!(!uninstall(&claude, &data).unwrap());
        assert_eq!(read(&claude), theirs);
    }

    #[test]
    fn refuses_invalid_json() {
        let (claude, data) = dirs("invalid");
        std::fs::write(settings_path(&claude), "{ not json").unwrap();
        assert!(install(&claude, &data, CMD).is_err());
        assert_eq!(read(&claude), "{ not json");
    }

    #[test]
    fn relay_command_avoids_spaces() {
        let exe = Path::new(r"C:\Users\me\AppData\Local\Burnrate\burnrate-statusline.exe");
        assert_eq!(relay_command(exe, None).unwrap(), CMD);
        let spaced = Path::new(r"C:\Users\Jo Doe\AppData\Local\Burnrate\burnrate-statusline.exe");
        assert_eq!(
            relay_command(spaced, Some(Path::new(r"C:\Users\Jo Doe"))).unwrap(),
            "~/AppData/Local/Burnrate/burnrate-statusline.exe"
        );
    }
}
