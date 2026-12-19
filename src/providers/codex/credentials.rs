//! Read-only access to the Codex CLI's `auth.json`. Nothing is refreshed or written.

use crate::error::ErrorKind;
use base64::Engine;
use serde::Deserialize;
use std::fmt;
use std::path::Path;

/// Codex's OAuth login. The account id comes from the id token claims.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) access_token: String,
    /// Sent as `ChatGPT-Account-Id` when present.
    pub(crate) account_id: Option<String>,
    pub(crate) email: Option<String>,
    pub(crate) plan: Option<String>,
}

/// Hand-written so a token can never reach Debug output.
impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("access_token", &"<redacted>")
            .field("account_id", &self.account_id)
            .field("email", &self.email)
            .field("plan", &self.plan)
            .finish()
    }
}

#[derive(Deserialize)]
struct AuthFile {
    #[serde(rename = "OPENAI_API_KEY")]
    openai_api_key: Option<serde_json::Value>,
    tokens: Option<AuthTokens>,
}

#[derive(Deserialize)]
struct AuthTokens {
    id_token: Option<String>,
    access_token: Option<String>,
    account_id: Option<String>,
}

#[derive(Deserialize)]
struct JwtPayload {
    email: Option<String>,
    #[serde(rename = "https://api.openai.com/auth")]
    auth_data: Option<JwtAuthData>,
    #[serde(rename = "https://api.openai.com/profile")]
    profile_data: Option<JwtProfileData>,
}

#[derive(Deserialize)]
struct JwtProfileData {
    email: Option<String>,
}

#[derive(Deserialize)]
struct JwtAuthData {
    chatgpt_plan_type: Option<String>,
    account_id: Option<String>,
    chatgpt_account_id: Option<String>,
}

/// Read `<home>/auth.json`. An API-key-only file yields `Unsupported`, since
/// the usage endpoint only answers OAuth sessions.
pub(crate) fn read_at(home: &Path) -> Result<Credentials, (ErrorKind, String)> {
    let path = home.join("auth.json");
    if !path.exists() {
        return Err((ErrorKind::NotSignedIn, "no Codex credentials found".into()));
    }
    let raw = std::fs::read_to_string(&path).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("could not read credentials: {err}"),
        )
    })?;
    parse(&raw)
}

/// Parse `auth.json`. Only serde's position is reported, never its message.
pub(crate) fn parse(raw: &str) -> Result<Credentials, (ErrorKind, String)> {
    let parsed: AuthFile = serde_json::from_str(raw).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("JSON error at line {} column {}", err.line(), err.column()),
        )
    })?;

    let tokens = match parsed.tokens {
        Some(tokens) => tokens,
        None if has_api_key(parsed.openai_api_key.as_ref()) => {
            return Err((
                ErrorKind::Unsupported,
                "Codex is signed in with an API key, which has no usage window to report".into(),
            ))
        }
        None => return Err((ErrorKind::Schema, "no tokens block".into())),
    };

    let access_token =
        normalize(tokens.access_token).ok_or((ErrorKind::Schema, "no access token".to_string()))?;

    // A id token that does not decode is not fatal, since the header is optional.
    let claims = tokens
        .id_token
        .as_deref()
        .and_then(|token| decode_jwt_claims(token).ok());
    let auth_data = claims.as_ref().and_then(|claims| claims.auth_data.as_ref());

    let account_id = auth_data
        .and_then(|data| {
            normalize(data.account_id.clone())
                .or_else(|| normalize(data.chatgpt_account_id.clone()))
        })
        .or_else(|| normalize(tokens.account_id));

    let email = claims.as_ref().and_then(|claims| {
        normalize(claims.email.clone()).or_else(|| {
            claims
                .profile_data
                .as_ref()
                .and_then(|profile| normalize(profile.email.clone()))
        })
    });

    let plan = auth_data.and_then(|data| normalize(data.chatgpt_plan_type.clone()));

    Ok(Credentials {
        access_token,
        account_id,
        email,
        plan,
    })
}

fn has_api_key(value: Option<&serde_json::Value>) -> bool {
    value
        .and_then(serde_json::Value::as_str)
        .is_some_and(|key| !key.trim().is_empty())
}

fn decode_jwt_claims(token: &str) -> Result<JwtPayload, ()> {
    let part = token.split('.').nth(1).ok_or(())?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part)
        .map_err(|_| ())?;
    serde_json::from_slice(&bytes).map_err(|_| ())
}

fn normalize(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_only_file_is_unsupported_not_a_schema_error() {
        let result = parse(r#"{"OPENAI_API_KEY":"sk-test-key"}"#);

        assert_eq!(
            result.err().map(|(kind, _)| kind),
            Some(ErrorKind::Unsupported),
            "an API-key login has no usage window"
        );
    }

    #[test]
    fn debug_output_hides_the_access_token() {
        let creds = parse(r#"{"tokens":{"access_token":"tok-secret-9"}}"#).expect("fixture parses");

        let rendered = format!("{creds:?}");

        assert!(
            !rendered.contains("tok-secret-9"),
            "token leaked into Debug: {rendered}"
        );
    }
}
