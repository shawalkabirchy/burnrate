//! Reopening a Claude Code session when its limit resets.

use std::path::Path;
use std::process::Command;

/// Claude Code session ids are UUIDs.
pub fn valid_session_id(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// Open a new terminal in `dir` running `claude --resume <id>` (or `claude --continue`).
/// It only reopens the session; nothing is sent to Claude until you type.
pub fn launch(dir: &Path, session_id: Option<&str>) -> std::io::Result<()> {
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/k", "claude"]);
    match session_id.filter(|id| valid_session_id(id)) {
        Some(id) => cmd.args(["--resume", id]),
        None => cmd.arg("--continue"),
    };
    cmd.current_dir(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // A console of its own, which Windows 11 opens in Windows Terminal.
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    }
    cmd.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_must_be_uuids() {
        assert!(valid_session_id("3699e9b8-bc89-45ca-a8e8-c2e01463acd9"));
        assert!(!valid_session_id("3699e9b8-bc89-45ca-a8e8-c2e01463acd9 & calc"));
        assert!(!valid_session_id("abc"));
    }
}
