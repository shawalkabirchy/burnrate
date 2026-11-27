//! Plan-limit data from the same endpoint Claude Code's `/usage` screen uses.
//!
//! The endpoint is undocumented, so parsing is deliberately lenient: unknown
//! fields are ignored and missing ones become `None` instead of failing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Window {
    pub utilization: Option<f64>,
    pub resets_at: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Share {
    pub label: String,
    pub pct: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct UsageData {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    pub seven_day_opus: Option<Window>,
    pub seven_day_sonnet: Option<Window>,
    /// Start of the weekly window, when the API reports it.
    pub week_started_at: Option<String>,
    /// How this week's usage splits across Claude Code, Chats, etc.
    pub surfaces: Vec<Share>,
}

#[derive(Debug)]
pub enum FetchError {
    Unauthorized,
    RateLimited(Option<u64>),
    Status(u16),
    Network,
    Parse,
}

pub async fn fetch(client: &reqwest::Client, token: &str) -> Result<UsageData, FetchError> {
    let resp = client
        .get(USAGE_URL)
        .bearer_auth(token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .send()
        .await
        .map_err(|_| FetchError::Network)?;
    match resp.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(FetchError::Unauthorized),
        429 => {
            let retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok());
            return Err(FetchError::RateLimited(retry_after));
        }
        status => return Err(FetchError::Status(status)),
    }
    let body: Value = resp.json().await.map_err(|_| FetchError::Parse)?;
    Ok(parse(&body))
}

pub fn parse(v: &Value) -> UsageData {
    let breakdown = v.get("seven_day_breakdown");
    let surfaces = breakdown
        .and_then(|b| b.get("rows"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let label = r.get("display_name").and_then(Value::as_str)?.to_owned();
                    let pct = r.get("percent").and_then(Value::as_f64)?;
                    Some(Share { label, pct })
                })
                .collect()
        })
        .unwrap_or_default();
    UsageData {
        five_hour: window(v, "five_hour"),
        seven_day: window(v, "seven_day"),
        seven_day_opus: window(v, "seven_day_opus"),
        seven_day_sonnet: window(v, "seven_day_sonnet"),
        week_started_at: breakdown
            .and_then(|b| b.get("window_started_at"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        surfaces,
    }
}

fn window(v: &Value, key: &str) -> Option<Window> {
    let w = v.get(key).filter(|w| w.is_object())?;
    Some(Window {
        utilization: w.get("utilization").and_then(Value::as_f64),
        resets_at: w.get("resets_at").and_then(Value::as_str).map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_shape_and_ignores_unknown_fields() {
        let body: Value = serde_json::from_str(
            r#"{"five_hour":{"utilization":27.0,"resets_at":"2026-11-27T10:39:59.991440+00:00","limit_dollars":null},
                "seven_day":{"utilization":4,"resets_at":"2026-12-04T00:59:59.991465+00:00"},
                "seven_day_opus":null,"some_new_field":{"x":1},
                "seven_day_breakdown":{"window_started_at":"2026-11-27T00:59:59.991465+00:00",
                  "rows":[{"key":"claude_code","display_name":"Claude Code","percent":100},
                          {"key":"chat","display_name":"Chats","percent":0}]}}"#,
        )
        .unwrap();
        let d = parse(&body);
        assert_eq!(d.five_hour.unwrap().utilization, Some(27.0));
        assert_eq!(d.seven_day.unwrap().utilization, Some(4.0));
        assert!(d.seven_day_opus.is_none());
        assert_eq!(d.surfaces.len(), 2);
        assert_eq!(d.surfaces[0].label, "Claude Code");
        assert!(d.week_started_at.is_some());
    }
}
