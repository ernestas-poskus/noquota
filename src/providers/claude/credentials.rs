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

/// Read `<home>/.credentials.json`, falling back to the macOS Keychain when
/// the file is absent or has no `claudeAiOauth` block (e.g. only `mcpOAuth`),
/// unless `home_overridden` is true.
pub(crate) fn read_at(
    home: &Path,
    home_overridden: bool,
) -> Result<Credentials, (ErrorKind, String)> {
    read_at_with_fallback(home, || {
        if home_overridden {
            return Err((
                ErrorKind::NotSignedIn,
                "no Claude Code credentials found".into(),
            ));
        }
        read_keychain()
    })
}

fn read_at_with_fallback(
    home: &Path,
    fallback: impl FnOnce() -> Result<Credentials, (ErrorKind, String)>,
) -> Result<Credentials, (ErrorKind, String)> {
    let path = home.join(".credentials.json");
    if path.exists() {
        let raw = std::fs::read_to_string(&path).map_err(|err| {
            (
                ErrorKind::Schema,
                format!("could not read credentials: {err}"),
            )
        })?;
        match parse(&raw) {
            Ok(creds) => return Ok(creds),
            Err((ErrorKind::Schema, _)) => {
                if let Ok(creds) = fallback() {
                    return Ok(creds);
                }
            }
            Err(err) => return Err(err),
        }
        return parse(&raw);
    }
    fallback()
}

#[cfg(target_os = "macos")]
fn read_keychain() -> Result<Credentials, (ErrorKind, String)> {
    let output = std::process::Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            "Claude Code-credentials",
            "-w",
        ])
        .output()
        .map_err(|_| {
            (
                ErrorKind::NotSignedIn,
                "could not run the macOS keychain tool".to_string(),
            )
        })?;
    if output.status.code() == Some(44) {
        return Err((
            ErrorKind::NotSignedIn,
            "no Claude Code credentials found".into(),
        ));
    }
    if !output.status.success() {
        return Err((
            ErrorKind::NotSignedIn,
            "could not read Claude Code keychain entry".to_string(),
        ));
    }
    let secret = String::from_utf8(output.stdout)
        .map(|text| text.trim_end_matches(['\r', '\n']).to_string())
        .map_err(|_| {
            (
                ErrorKind::Schema,
                "keychain secret was not UTF-8".to_string(),
            )
        })?;
    parse(&secret)
}

#[cfg(not(target_os = "macos"))]
fn read_keychain() -> Result<Credentials, (ErrorKind, String)> {
    Err((
        ErrorKind::NotSignedIn,
        "no Claude Code credentials found".into(),
    ))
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

    #[test]
    fn read_at_falls_back_when_credentials_file_lacks_oauth_block() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(".credentials.json"), r#"{"mcpOAuth":{}}"#)
            .expect("write fixture");

        let creds = read_at_with_fallback(dir.path(), || {
            parse(r#"{"claudeAiOauth":{"accessToken":"sk-keychain-123","subscriptionType":"pro"}}"#)
        })
        .expect("fallback should succeed");

        assert_eq!(creds.access_token, "sk-keychain-123");
        assert_eq!(creds.subscription_type.as_deref(), Some("pro"));
    }

    #[test]
    fn read_at_falls_back_when_credentials_file_is_missing() {
        let dir = tempfile::tempdir().expect("tempdir");

        let creds = read_at_with_fallback(dir.path(), || {
            parse(r#"{"claudeAiOauth":{"accessToken":"sk-keychain-456"}}"#)
        })
        .expect("fallback should succeed");

        assert_eq!(creds.access_token, "sk-keychain-456");
    }
}
