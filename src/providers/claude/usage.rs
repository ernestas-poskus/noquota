//! Claude usage: the OAuth usage endpoint and its normalization.

use crate::error::{Error, ErrorKind};
use crate::model::{Percent, Provider, Usage, Window, WindowKind};
use serde_json::Value;
use time::OffsetDateTime;

/// Convert the usage payload into the session and weekly windows. Model-specific
/// blocks are ignored.
pub(crate) fn parse(raw: &Value, account: Option<String>, fetched_at: OffsetDateTime) -> Usage {
    Usage {
        provider: Provider::Claude,
        account,
        plan: None,
        windows: vec![
            window_from(raw.get("five_hour"), WindowKind::Session, "5h"),
            window_from(raw.get("seven_day"), WindowKind::Weekly, "Wk"),
        ],
        note: None,
        fetched_at,
    }
}

fn window_from(block: Option<&Value>, kind: WindowKind, label: &str) -> Window {
    Window {
        kind,
        label: label.to_string(),
        remaining: block
            .and_then(|item| item.get("utilization"))
            .and_then(Value::as_f64)
            .filter(|used| used.is_finite())
            .map(|used| Percent::clamped(100 - used.round() as i64)),
        resets_at: block
            .and_then(|item| item.get("resets_at"))
            .and_then(Value::as_str)
            .and_then(|text| {
                time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
                    .ok()
            }),
    }
}

/// Fetch usage with the given token. The response body is parsed only on success.
pub(crate) async fn fetch(
    http: &reqwest::Client,
    endpoint: &url::Url,
    access_token: &str,
    account: Option<String>,
    user_agent: &str,
    timeout: std::time::Duration,
) -> Result<Usage, Error> {
    let provider = Provider::Claude;
    let response = http
        .get(endpoint.clone())
        .timeout(timeout)
        .bearer_auth(access_token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header(reqwest::header::USER_AGENT, user_agent)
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
