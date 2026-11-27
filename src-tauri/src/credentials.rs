//! Reads the Claude Code sign-in that already exists on this machine.
//!
//! Only `claudeAiOauth.accessToken`, `expiresAt`, `subscriptionType` and `rateLimitTier` are read.
//! Nothing is ever written back, logged, or sent anywhere except api.anthropic.com.

use serde_json::Value;

/// Claude Code's config directory (`CLAUDE_CONFIG_DIR`, or `~/.claude`).
pub use burnrate_statusline::claude_dir;

pub struct Creds {
    pub access_token: String,
    pub expires_at_ms: Option<i64>,
    pub plan: Option<String>,
    /// e.g. `default_claude_max_5x`; tells Max 5x from Max 20x.
    pub rate_limit_tier: Option<String>,
}

impl Creds {
    pub fn is_expired(&self, now_ms: i64) -> bool {
        matches!(self.expires_at_ms, Some(exp) if exp <= now_ms)
    }
}

pub enum CredError {
    /// Not signed in to Claude Code with a Claude.ai account.
    Missing,
    /// The file exists but couldn't be read or parsed (often mid-write; retried next tick).
    Unreadable,
}

pub fn read() -> Result<Creds, CredError> {
    let path = claude_dir().join(".credentials.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(CredError::Missing),
        Err(_) => return Err(CredError::Unreadable),
    };
    let file: Value = serde_json::from_str(&text).map_err(|_| CredError::Unreadable)?;
    let oauth = file.get("claudeAiOauth").ok_or(CredError::Missing)?;
    let access_token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or(CredError::Missing)?
        .to_owned();
    let expires_at_ms = oauth.get("expiresAt").and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
    let plan = oauth.get("subscriptionType").and_then(Value::as_str).map(str::to_owned);
    let rate_limit_tier = oauth.get("rateLimitTier").and_then(Value::as_str).map(str::to_owned);
    Ok(Creds { access_token, expires_at_ms, plan, rate_limit_tier })
}
