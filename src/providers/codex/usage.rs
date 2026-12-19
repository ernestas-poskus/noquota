//! Codex usage: the ChatGPT backend usage endpoint and its normalization.

use crate::error::{Error, ErrorKind};
use crate::model::{Percent, Provider, Usage, Window, WindowKind};
use serde_json::Value;
use time::OffsetDateTime;

/// Convert the payload into primary and secondary windows. Codex reports
/// `used_percent`, so the value is inverted into remaining.
pub(crate) fn parse(raw: &Value, account: Option<String>, fetched_at: OffsetDateTime) -> Usage {
    let rate_limit = raw.get("rate_limit");
    let primary = rate_limit.and_then(|limit| limit.get("primary_window"));
    let secondary = rate_limit.and_then(|limit| limit.get("secondary_window"));
    let plan = raw
        .get("plan_type")
        .and_then(Value::as_str)
        .map(str::to_string);

    Usage {
        provider: Provider::Codex,
        account: account.or_else(|| plan.clone()),
        plan,
        windows: vec![window_from(primary, "5h"), window_from(secondary, "Wk")],
        note: None,
        fetched_at,
    }
}

/// Label from the window's own length when it is a clean hour or day count,
/// otherwise the fallback. The kind follows the label.
fn window_from(block: Option<&Value>, fallback_label: &str) -> Window {
    let minutes = block
        .and_then(|item| item.get("limit_window_seconds"))
        .and_then(Value::as_i64)
        .filter(|seconds| *seconds > 0)
        .map(|seconds| (seconds + 59) / 60);
    let label = minutes
        .and_then(label_for_minutes)
        .unwrap_or_else(|| fallback_label.to_string());
    let kind = match label.as_str() {
        "5h" => WindowKind::Session,
        "Wk" => WindowKind::Weekly,
        other => WindowKind::Pool {
            name: other.to_string(),
        },
    };

    Window {
        kind,
        label,
        remaining: block
            .and_then(|item| item.get("used_percent"))
            .and_then(Value::as_f64)
            .filter(|used| used.is_finite())
            .map(|used| Percent::clamped(100 - used.round() as i64)),
        resets_at: reset_at(block),
    }
}

/// Render a window length as a short label, or None for odd lengths.
fn label_for_minutes(minutes: i64) -> Option<String> {
    if minutes % 1440 == 0 {
        return Some(match minutes / 1440 {
            1 => "1d".to_string(),
            7 => "Wk".to_string(),
            other => format!("{other}d"),
        });
    }
    if minutes % 60 == 0 {
        return Some(format!("{}h", minutes / 60));
    }
    None
}

/// Codex sends an absolute reset timestamp or seconds from now.
fn reset_at(block: Option<&Value>) -> Option<OffsetDateTime> {
    let block = block?;
    if let Some(epoch) = block.get("reset_at").and_then(Value::as_i64) {
        return crate::clock::from_secs(epoch);
    }
    let seconds = block.get("reset_after_seconds").and_then(Value::as_i64)?;
    if seconds < 0 {
        return None;
    }
    OffsetDateTime::now_utc().checked_add(time::Duration::seconds(seconds))
}

/// Fetch usage with the given token and optional account header.
pub(crate) async fn fetch(
    http: &reqwest::Client,
    endpoint: &url::Url,
    access_token: &str,
    account_id: Option<&str>,
    account: Option<String>,
    user_agent: &str,
    timeout: std::time::Duration,
) -> Result<Usage, Error> {
    let provider = Provider::Codex;
    let mut request = http
        .get(endpoint.clone())
        .timeout(timeout)
        .header(reqwest::header::ACCEPT, "application/json")
        .bearer_auth(access_token)
        .header(reqwest::header::USER_AGENT, user_agent);
    if let Some(id) = account_id {
        request = request.header("ChatGPT-Account-Id", id);
    }

    let response = request
        .send()
        .await
        .map_err(|err| crate::providers::transport_error(provider, err))?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = response
        .text()
        .await
        .map_err(|err| crate::providers::transport_error(provider, err))?;

    if !(200..300).contains(&status) {
        return Err(crate::providers::status_error(
            provider,
            status,
            retry_after.as_deref(),
            body.len(),
        ));
    }
    let raw: Value = serde_json::from_str(&body)
        .map_err(|_| Error::new(provider, ErrorKind::Schema, "usage response was not JSON"))?;
    Ok(parse(&raw, account, OffsetDateTime::now_utc()))
}
