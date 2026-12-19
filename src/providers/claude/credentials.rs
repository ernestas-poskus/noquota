//! Read-only access to the credentials the Claude Code CLI stores locally.
//! Nothing here refreshes or rewrites the file.

use crate::error::ErrorKind;
use serde::Deserialize;
use std::fmt;
use std::path::Path;

/// Claude Code's OAuth login, read from `<home>/.credentials.json`.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) access_token: String,
    pub(crate) expires_at_ms: Option<i64>,
    pub(crate) subscription_type: Option<String>,
}

impl Credentials {
    /// True when the stored expiry is at or before `now_ms`. An unknown expiry
    /// counts as usable, because the endpoint is the real authority.
    pub(crate) fn is_expired_at_ms(&self, now_ms: i64) -> bool {
        self.expires_at_ms.is_some_and(|expiry| expiry <= now_ms)
    }
}

/// Hand-written so a token can never reach Debug output.
impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("access_token", &"<redacted>")
            .field("expires_at_ms", &self.expires_at_ms)
            .field("subscription_type", &self.subscription_type)
            .finish()
    }
}

#[derive(Deserialize)]
struct CredentialsFile {
    #[serde(rename = "claudeAiOauth")]
    oauth: Option<OauthBlock>,
}

#[derive(Deserialize)]
struct OauthBlock {
    #[serde(rename = "accessToken")]
    access_token: Option<String>,
    #[serde(rename = "expiresAt")]
    expires_at: Option<i64>,
    #[serde(rename = "subscriptionType")]
    subscription_type: Option<String>,
}

/// Read `<home>/.credentials.json`. Returns `NotSignedIn` when it is absent.
pub(crate) fn read_at(home: &Path) -> Result<Credentials, (ErrorKind, String)> {
    let path = home.join(".credentials.json");
    if !path.exists() {
        return Err((
            ErrorKind::NotSignedIn,
            "no Claude Code credentials found".into(),
        ));
    }
    let raw = std::fs::read_to_string(&path).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("could not read credentials: {err}"),
        )
    })?;
    parse(&raw)
}

/// Parse the credentials JSON. Only serde's line and column are reported,
/// since its message can quote the input, which may hold a token.
pub(crate) fn parse(raw: &str) -> Result<Credentials, (ErrorKind, String)> {
    let parsed: CredentialsFile = serde_json::from_str(raw).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("JSON error at line {} column {}", err.line(), err.column()),
        )
    })?;
    let oauth = parsed
        .oauth
        .ok_or((ErrorKind::Schema, "no claudeAiOauth block".to_string()))?;
    let access_token = oauth
        .access_token
        .filter(|token| !token.is_empty())
        .ok_or((ErrorKind::Schema, "no access token".to_string()))?;
    Ok(Credentials {
        access_token,
        expires_at_ms: oauth.expires_at,
        subscription_type: oauth.subscription_type,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_the_access_token() {
        let creds =
            parse(r#"{"claudeAiOauth":{"accessToken":"sk-secret-123"}}"#).expect("fixture parses");

        let rendered = format!("{creds:?}");

        assert!(
            !rendered.contains("sk-secret-123"),
            "token leaked into Debug: {rendered}"
        );
    }
}
