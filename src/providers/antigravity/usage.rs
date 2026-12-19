//! Antigravity quota: Google Code Assist's quota summary, normalized into the
//! shared model. An expired token is refreshed in memory for one call only and
//! never written back.

use super::credentials::Credentials;
use crate::clock;
use crate::error::{Error, ErrorKind};
use crate::model::{Percent, Provider, Usage, Window, WindowKind};
use crate::providers::{status_error, transport_error, Ctx};
use serde_json::{json, Value};
use time::OffsetDateTime;

const GOOGLE_TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";

fn oauth_client_id() -> Option<String> {
    std::env::var("NOQUOTA_ANTIGRAVITY_CLIENT_ID")
        .ok()
        .filter(|v| !v.is_empty())
}

fn oauth_client_secret() -> Option<String> {
    std::env::var("NOQUOTA_ANTIGRAVITY_CLIENT_SECRET")
        .ok()
        .filter(|v| !v.is_empty())
}

const LOAD_ENDPOINT: &str = "v1internal:loadCodeAssist";
const FETCH_MODELS_ENDPOINT: &str = "v1internal:fetchAvailableModels";
const RETRIEVE_QUOTA_ENDPOINT: &str = "v1internal:retrieveUserQuotaSummary";

const IDE_VERSION: &str = "1.20.5";
const GOOGLE_API_NODEJS_CLIENT_VERSION: &str = "10.3.0";
/// Google only returns the Gemini quota group to the Antigravity CLI's user agent.
const CLI_VERSION: &str = "1.4.10";
const X_GOOG_API_CLIENT: &str = "gl-node/22.21.1";

/// Which shared pool a window belongs to. The group display name decides,
/// because bucket ids have been renamed between releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pool {
    Gemini,
    ThirdParty,
    Argon,
}

struct WindowSpec {
    label: &'static str,
    pool: Pool,
    weekly: bool,
}

/// The two shared pools, Gemini first.
const WINDOWS: [WindowSpec; 4] = [
    WindowSpec {
        label: "5h",
        pool: Pool::Gemini,
        weekly: false,
    },
    WindowSpec {
        label: "Wk",
        pool: Pool::Gemini,
        weekly: true,
    },
    WindowSpec {
        label: "Claude/GPT 5h",
        pool: Pool::ThirdParty,
        weekly: false,
    },
    WindowSpec {
        label: "Claude/GPT Wk",
        pool: Pool::ThirdParty,
        weekly: true,
    },
];

/// Antigravity's separate Argon allowance. Only appended when the account reports it.
const ARGON_WINDOWS: [WindowSpec; 2] = [
    WindowSpec {
        label: "Argon 5h",
        pool: Pool::Argon,
        weekly: false,
    },
    WindowSpec {
        label: "Argon Wk",
        pool: Pool::Argon,
        weekly: true,
    },
];

struct BucketRef<'a> {
    bucket: &'a Value,
    pool: Pool,
    weekly: bool,
}

/// Convert the quota summary into windows. Antigravity reports
/// `remainingFraction`, which is already remaining, so nothing is inverted.
pub(crate) fn parse(raw: &Value, account: Option<String>, fetched_at: OffsetDateTime) -> Usage {
    let buckets = collect_buckets(raw);
    let mut windows: Vec<Window> = WINDOWS
        .iter()
        .map(|spec| window_from(locate(&buckets, spec), spec))
        .collect();
    windows.extend(
        ARGON_WINDOWS.iter().filter_map(|spec| {
            locate(&buckets, spec).map(|bucket| window_from(Some(bucket), spec))
        }),
    );

    Usage {
        provider: Provider::Antigravity,
        account,
        plan: None,
        windows,
        note: None,
        fetched_at,
    }
}

/// Flatten the groups into classified buckets, first seen wins per pool/window.
fn collect_buckets(raw: &Value) -> Vec<BucketRef<'_>> {
    let mut buckets: Vec<BucketRef<'_>> = Vec::new();
    let Some(groups) = raw.get("groups").and_then(Value::as_array) else {
        return buckets;
    };
    for group in groups {
        let group_name = group
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(group_buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for bucket in group_buckets {
            let Some((pool, weekly)) = classify_bucket(bucket, group_name) else {
                continue;
            };
            if buckets
                .iter()
                .any(|existing| existing.pool == pool && existing.weekly == weekly)
            {
                continue;
            }
            buckets.push(BucketRef {
                bucket,
                pool,
                weekly,
            });
        }
    }
    buckets
}

/// Which pool and window a bucket describes. The group name is checked before
/// the bucket id, since `gemini-argon-wtu-weekly` starts with `gemini` but
/// belongs to Argon.
fn classify_bucket(bucket: &Value, group_name: &str) -> Option<(Pool, bool)> {
    let id = bucket
        .get("bucketId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let weekly = match bucket.get("window").and_then(Value::as_str) {
        Some("weekly") => true,
        Some("5h") => false,
        _ if id.ends_with("weekly") => true,
        _ if id.ends_with("5h") => false,
        _ => return None,
    };

    let group = group_name.to_ascii_lowercase();
    let pool = if group.contains("argon") {
        Pool::Argon
    } else if group.contains("claude") || group.contains("gpt") {
        Pool::ThirdParty
    } else if group.contains("gemini") {
        Pool::Gemini
    } else if id.contains("argon") {
        Pool::Argon
    } else if id.starts_with("gemini") {
        Pool::Gemini
    } else if id.starts_with("3p") || id.starts_with("claude") || id.starts_with("gpt") {
        Pool::ThirdParty
    } else {
        return None;
    };
    Some((pool, weekly))
}

fn locate<'a>(buckets: &'a [BucketRef<'a>], spec: &WindowSpec) -> Option<&'a Value> {
    buckets
        .iter()
        .find(|candidate| candidate.pool == spec.pool && candidate.weekly == spec.weekly)
        .map(|candidate| candidate.bucket)
}

fn kind_for(spec: &WindowSpec) -> WindowKind {
    match (spec.pool, spec.weekly) {
        (Pool::Gemini, false) => WindowKind::Session,
        (Pool::Gemini, true) => WindowKind::Weekly,
        _ => WindowKind::Pool {
            name: spec.label.to_string(),
        },
    }
}

fn window_from(bucket: Option<&Value>, spec: &WindowSpec) -> Window {
    // A disabled bucket is not usable quota, even when its fraction still reads 1.
    let remaining = bucket.and_then(|item| {
        let disabled = item
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if disabled {
            return Some(Percent::clamped(0));
        }
        item.get("remainingFraction")
            .and_then(as_number)
            .map(|fraction| Percent::clamped((fraction * 100.0).round() as i64))
    });
    let resets_at = bucket
        .and_then(|item| item.get("resetTime"))
        .and_then(parse_reset_at)
        .and_then(clock::from_secs);

    Window {
        kind: kind_for(spec),
        label: spec.label.to_string(),
        remaining,
        resets_at,
    }
}

/// Numbers sometimes arrive as strings in this API.
fn as_number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| {
            value
                .as_str()
                .and_then(|item| item.trim().parse::<f64>().ok())
        })
        .filter(|item| item.is_finite())
}

/// Reset times arrive as epoch seconds or milliseconds, numeric strings, or RFC 3339.
fn parse_reset_at(value: &Value) -> Option<i64> {
    if let Some(number) = value.as_i64() {
        return normalize_epoch(number);
    }
    let raw = value.as_str()?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(number) = raw.parse::<i64>() {
        return normalize_epoch(number);
    }
    clock::rfc3339_secs(raw)
}

fn normalize_epoch(number: i64) -> Option<i64> {
    if number <= 0 {
        return None;
    }
    Some(if number > 10_000_000_000 {
        number / 1000
    } else {
        number
    })
}

/// Refuse credentials issued to a client we do not hold. CLI-owned tokens
/// without an id token default to Antigravity's client.
fn check_issuer(creds: &Credentials) -> Result<(), Error> {
    let provider = Provider::Antigravity;
    let expected = oauth_client_id();
    match (creds.issued_to_client_id.as_deref(), expected.as_deref()) {
        (Some(id), Some(expected_id)) if id == expected_id => Ok(()),
        (Some(id), Some(_)) => Err(Error::new(
            provider,
            ErrorKind::Unsupported,
            format!(
                "these credentials were issued to OAuth client {id}, which is not Antigravity's; sign in through Antigravity itself"
            ),
        )),
        (Some(_), None) => Ok(()),
        (None, _) if creds.cli_owned => Ok(()),
        (None, _) => Err(Error::new(
            provider,
            ErrorKind::Unsupported,
            "these credentials do not say which OAuth client issued them; sign in through Antigravity again",
        )),
    }
}

/// Fetch live usage. `base` is the Code Assist host from the client's endpoint.
pub(crate) async fn fetch(ctx: &Ctx<'_>, creds: &Credentials) -> Result<Usage, Error> {
    let provider = Provider::Antigravity;
    check_issuer(creds)?;
    let access_token = resolve_access_token(ctx, creds).await?;
    let base = ctx.endpoint.as_str().trim_end_matches('/').to_string();

    let load_payload = json!({
        "mode": "FULL_ELIGIBILITY_CHECK",
        "metadata": {
            "ideName": "antigravity",
            "ideType": "ANTIGRAVITY",
            "ideVersion": IDE_VERSION,
            "pluginVersion": env!("CARGO_PKG_NAME"),
            "platform": platform_name(),
            "updateChannel": "stable",
            "pluginType": "GEMINI"
        }
    });
    let load = post(ctx, &base, &access_token, LOAD_ENDPOINT, &load_payload).await?;
    let project = project_id(&load).ok_or_else(|| {
        Error::new(
            provider,
            ErrorKind::Schema,
            "Antigravity did not report a project to query usage for",
        )
    })?;

    // The quota endpoint answers with empty buckets unless the models call has run first.
    let project_payload = json!({ "project": project });
    post(
        ctx,
        &base,
        &access_token,
        FETCH_MODELS_ENDPOINT,
        &project_payload,
    )
    .await?;
    let quota = post(
        ctx,
        &base,
        &access_token,
        RETRIEVE_QUOTA_ENDPOINT,
        &project_payload,
    )
    .await?;

    let account = creds.email.clone().or_else(|| tier_name(&load));
    Ok(parse(&quota, account, OffsetDateTime::now_utc()))
}

/// Use the stored token while it is good. Otherwise exchange the refresh token
/// for a short-lived access token that is held only for this call.
async fn resolve_access_token(ctx: &Ctx<'_>, creds: &Credentials) -> Result<String, Error> {
    let provider = Provider::Antigravity;
    if !creds.needs_refresh_at_ms(clock::now_ms()) {
        return Ok(creds.access_token.clone());
    }
    let refresh_token = creds.refresh_token.as_deref().ok_or_else(|| {
        Error::new(
            provider,
            ErrorKind::Expired,
            "stored Antigravity token has expired and there is no refresh token; sign in to Antigravity again",
        )
    })?;

    let (Some(client_id), Some(client_secret)) = (oauth_client_id(), oauth_client_secret()) else {
        return Err(Error::new(
            provider,
            ErrorKind::Expired,
            "stored Antigravity token has expired and NOQUOTA_ANTIGRAVITY_CLIENT_ID / NOQUOTA_ANTIGRAVITY_CLIENT_SECRET are not set",
        ));
    };

    let response = ctx
        .http
        .post(GOOGLE_TOKEN_ENDPOINT)
        .timeout(ctx.timeout)
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|err| transport_error(provider, err))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|err| transport_error(provider, err))?;

    // The body of a failed exchange can echo credential material, so only its length is kept.
    if status == 400 || status == 401 {
        return Err(Error::new(
            provider,
            ErrorKind::Expired,
            "Google rejected the stored Antigravity refresh token; sign in to Antigravity again",
        ));
    }
    if !(200..300).contains(&status) {
        return Err(status_error(provider, status, None, text.len()));
    }
    let parsed: Value = serde_json::from_str(&text).map_err(|_| {
        Error::new(
            provider,
            ErrorKind::Schema,
            "token refresh returned unreadable JSON",
        )
    })?;
    parsed
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            Error::new(
                provider,
                ErrorKind::Expired,
                "token refresh returned no access token",
            )
        })
}

async fn post(
    ctx: &Ctx<'_>,
    base: &str,
    access_token: &str,
    endpoint: &str,
    payload: &Value,
) -> Result<Value, Error> {
    let provider = Provider::Antigravity;
    let url = format!("{base}/{endpoint}");
    let response = ctx
        .http
        .post(url.as_str())
        .timeout(ctx.timeout)
        .bearer_auth(access_token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "*/*")
        .header(reqwest::header::USER_AGENT, user_agent(endpoint))
        .header("x-goog-api-client", X_GOOG_API_CLIENT)
        .json(payload)
        .send()
        .await
        .map_err(|err| transport_error(provider, err))?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let text = response
        .text()
        .await
        .map_err(|err| transport_error(provider, err))?;

    if !(200..300).contains(&status) {
        return Err(status_error(
            provider,
            status,
            retry_after.as_deref(),
            text.len(),
        ));
    }
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&text).map_err(|_| {
        Error::new(
            provider,
            ErrorKind::Schema,
            format!("{endpoint} returned unreadable JSON"),
        )
    })
}

/// The project id arrives as a bare string or as an object.
fn project_id(load: &Value) -> Option<String> {
    let field = load.get("cloudaicompanionProject")?;
    field
        .as_str()
        .or_else(|| field.get("id").and_then(Value::as_str))
        .or_else(|| field.get("projectId").and_then(Value::as_str))
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

/// A display label when no signed-in address is known.
fn tier_name(load: &Value) -> Option<String> {
    ["paidTier", "currentTier"]
        .iter()
        .filter_map(|key| load.get(*key)?.get("name")?.as_str())
        .map(str::trim)
        .find(|item| !item.is_empty())
        .map(str::to_string)
}

/// Google checks this user agent, so it is Antigravity's rather than noquota's.
fn user_agent(endpoint: &str) -> String {
    if endpoint == RETRIEVE_QUOTA_ENDPOINT {
        return format!(
            "antigravity/cli/{CLI_VERSION} {}/{}",
            os_name(),
            arch_name()
        );
    }
    let base = format!("antigravity/{IDE_VERSION} {}/{}", os_name(), arch_name());
    if endpoint == LOAD_ENDPOINT {
        format!("{base} google-api-nodejs-client/{GOOGLE_API_NODEJS_CLIENT_VERSION}")
    } else {
        base
    }
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        _ => "windows",
    }
}

fn arch_name() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "amd64",
    }
}

fn platform_name() -> &'static str {
    match (os_name(), arch_name()) {
        ("darwin", "amd64") => "DARWIN_AMD64",
        ("darwin", "arm64") => "DARWIN_ARM64",
        ("linux", "amd64") => "LINUX_AMD64",
        ("linux", "arm64") => "LINUX_ARM64",
        ("windows", "amd64") => "WINDOWS_AMD64",
        _ => "PLATFORM_UNSPECIFIED",
    }
}
