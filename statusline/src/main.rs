//! `burnrate-statusline.exe`: Claude Code runs this as its statusline after every reply.
//!
//! It saves the session's plan limits and context usage for the Burnrate widget, then
//! prints your own statusline (if you had one) or a compact Burnrate line. It always
//! exits 0 so Claude Code keeps showing the output.
//!
//! `burnrate-statusline.exe --uninstall` (run by Burnrate's uninstaller) puts your
//! original statusline back.

use burnrate_statusline::{claude_dir, data_dir, live, live_dir, relay, settings, RESTORED_MARKER};
use std::io::{Read, Write};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--uninstall") {
        if let Ok(true) = settings::uninstall(&claude_dir(), &data_dir()) {
            // During an update the new version sees this and turns the live feed back on.
            let _ = std::fs::write(data_dir().join(RESTORED_MARKER), b"");
        }
        return;
    }

    let mut input = Vec::new();
    let _ = std::io::stdin().take(1 << 20).read_to_end(&mut input);
    let now_ms = chrono::Utc::now().timestamp_millis();
    let record = serde_json::from_slice(&input).ok().and_then(|v| live::parse(&v, now_ms));
    if let Some(r) = &record {
        let _ = live::write(&live_dir(), r);
    }

    let chained = relay::chained_command(&data_dir()).and_then(|cmd| relay::run_chained(&cmd, &input));
    let mut out = std::io::stdout().lock();
    match (chained, &record) {
        (Some(bytes), _) => {
            let _ = out.write_all(&bytes);
        }
        (None, Some(r)) => {
            let _ = writeln!(out, "{}", relay::format_line(r, now_ms / 1000));
        }
        (None, None) => {}
    }
    let _ = out.flush();
}
