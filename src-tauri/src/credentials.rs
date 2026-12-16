//! Reads the Claude Code sign-in that already exists on this machine.
//!
//! Only `claudeAiOauth.accessToken`, `expiresAt`, `subscriptionType` and `rateLimitTier` are read,
//! plus the signed-in account's email from Claude Code's profile (`oauthAccount.emailAddress`
//! in `.claude.json`), to show which account the limits belong to.
//! Nothing is ever written back, logged, or sent anywhere except api.anthropic.com.

use serde_json::Value;
use std::path::PathBuf;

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

/// The email of the account Claude Code is signed in to, from its profile in `.claude.json`.
/// `None` when it can't be read; that never stops the rest of the widget.
pub fn account_email() -> Option<String> {
    let path = profile_paths().into_iter().find(|p| p.exists())?;
    let text = std::fs::read_to_string(path).ok()?;
    email_from(&serde_json::from_str(&text).ok()?)
}

/// `$CLAUDE_CONFIG_DIR/.claude.json` when that's set, else `~/.claude.json`;
/// then `.claude.json` inside the config directory, which older versions used.
fn profile_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => paths.push(PathBuf::from(dir).join(".claude.json")),
        _ => paths.extend(dirs::home_dir().map(|h| h.join(".claude.json"))),
    }
    paths.push(claude_dir().join(".claude.json"));
    paths
}

fn email_from(profile: &Value) -> Option<String> {
    let email = profile.get("oauthAccount")?.get("emailAddress")?.as_str()?.trim();
    (!email.is_empty()).then(|| email.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn email_comes_from_oauth_account() {
        let v = json!({ "oauthAccount": { "emailAddress": "me@example.com", "displayName": "Me" } });
        assert_eq!(email_from(&v).as_deref(), Some("me@example.com"));
    }

    #[test]
    fn no_email_when_missing_or_empty() {
        assert_eq!(email_from(&json!({})), None);
        assert_eq!(email_from(&json!({ "oauthAccount": null })), None);
        assert_eq!(email_from(&json!({ "oauthAccount": { "emailAddress": "  " } })), None);
    }
}
