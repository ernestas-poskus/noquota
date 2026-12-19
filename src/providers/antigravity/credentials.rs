//! Read-only access to Antigravity's Google credentials. Three sources are
//! tried in order: the CLI token file, the OS keyring, and the shared Gemini
//! file. Nothing is written back to any of them.

use crate::error::ErrorKind;
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::fmt;
use std::path::Path;

/// Milliseconds of margin before expiry at which a token counts as stale.
const REFRESH_MARGIN_MS: i64 = 60_000;

/// Antigravity's Google login. Tokens are redacted in Debug output.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) access_token: String,
    pub(crate) refresh_token: Option<String>,
    /// Epoch milliseconds, matching what Google writes.
    pub(crate) expiry_date_ms: Option<i64>,
    pub(crate) email: Option<String>,
    /// The OAuth client named by the id token's `aud` claim.
    pub(crate) issued_to_client_id: Option<String>,
    /// True when the token came from the Antigravity CLI rather than the Gemini file.
    pub(crate) cli_owned: bool,
}

impl Credentials {
    /// True when the token expires within the refresh margin of `now_ms`.
    pub(crate) fn needs_refresh_at_ms(&self, now_ms: i64) -> bool {
        self.expiry_date_ms
            .is_some_and(|expiry| expiry <= now_ms + REFRESH_MARGIN_MS)
    }
}

/// Hand-written so no token can reach Debug output.
impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("expiry_date_ms", &self.expiry_date_ms)
            .field("email", &self.email)
            .field("issued_to_client_id", &self.issued_to_client_id)
            .field("cli_owned", &self.cli_owned)
            .finish()
    }
}

/// A source error: its kind and a message that never contains token material.
pub(crate) type SourceError = (ErrorKind, String);

#[derive(Deserialize)]
struct OauthCreds {
    access_token: Option<String>,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expiry_date: Option<i64>,
}

/// Read `<gemini_home>/oauth_creds.json` (the shared Gemini file).
pub(crate) fn read_gemini_file(gemini_home: &Path) -> Result<Credentials, SourceError> {
    let path = gemini_home.join("oauth_creds.json");
    if !path.exists() {
        return Err((
            ErrorKind::NotSignedIn,
            "no Antigravity credentials found".into(),
        ));
    }
    let raw = std::fs::read_to_string(&path).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("could not read credentials: {err}"),
        )
    })?;
    let creds: OauthCreds = serde_json::from_str(&raw).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("JSON error at line {} column {}", err.line(), err.column()),
        )
    })?;
    let access_token =
        normalize(creds.access_token).ok_or((ErrorKind::Schema, "no access token".to_string()))?;
    Ok(Credentials {
        access_token,
        refresh_token: normalize(creds.refresh_token),
        expiry_date_ms: creds.expiry_date,
        email: read_active_email(gemini_home),
        issued_to_client_id: creds
            .id_token
            .as_deref()
            .and_then(|t| id_token_claim(t, "aud")),
        cli_owned: false,
    })
}

/// Read `<gemini_home>/antigravity-cli/antigravity-oauth-token`.
pub(crate) fn read_cli_file(gemini_home: &Path) -> Result<Credentials, SourceError> {
    let path = gemini_home
        .join("antigravity-cli")
        .join("antigravity-oauth-token");
    if !path.exists() {
        return Err((
            ErrorKind::NotSignedIn,
            "no Antigravity CLI token file".into(),
        ));
    }
    let raw = std::fs::read_to_string(&path).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("could not read CLI token: {err}"),
        )
    })?;
    parse_cli_secret(&raw)
}

/// The account email, used only as a display label. Missing or unreadable
/// files are not errors.
pub(crate) fn read_active_email(gemini_home: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(gemini_home.join("google_accounts.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    ["active", "activeEmail", "current"]
        .iter()
        .filter_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|item| !item.is_empty())
        .map(str::to_string)
}

#[derive(Deserialize)]
struct KeyringSecret {
    id_token: Option<String>,
    id_token_email: Option<String>,
    token: Option<KeyringToken>,
}

#[derive(Deserialize)]
struct KeyringToken {
    access_token: Option<String>,
    refresh_token: Option<String>,
    /// RFC 3339, unlike the file's epoch milliseconds.
    expiry: Option<String>,
}

/// Parse a keyring or CLI-file payload. The `go-keyring-base64:` prefix is
/// stripped and decoded first when present.
pub(crate) fn parse_cli_secret(raw: &str) -> Result<Credentials, SourceError> {
    let decoded: String;
    let json = match raw.strip_prefix("go-keyring-base64:") {
        Some(encoded) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded.trim())
                .map_err(|_| {
                    (
                        ErrorKind::Schema,
                        "invalid base64 in keyring secret".to_string(),
                    )
                })?;
            decoded = String::from_utf8(bytes).map_err(|_| {
                (
                    ErrorKind::Schema,
                    "keyring secret was not UTF-8".to_string(),
                )
            })?;
            decoded.as_str()
        }
        None => raw,
    };

    let secret: KeyringSecret = serde_json::from_str(json).map_err(|err| {
        (
            ErrorKind::Schema,
            format!("JSON error at line {} column {}", err.line(), err.column()),
        )
    })?;
    let token = secret
        .token
        .ok_or((ErrorKind::Schema, "no token block".to_string()))?;
    let access_token =
        normalize(token.access_token).ok_or((ErrorKind::Schema, "no access token".to_string()))?;

    let email = secret
        .id_token
        .as_deref()
        .and_then(|t| id_token_claim(t, "email"))
        .or_else(|| normalize(secret.id_token_email));

    Ok(Credentials {
        access_token,
        refresh_token: normalize(token.refresh_token),
        expiry_date_ms: token.expiry.as_deref().and_then(crate::clock::rfc3339_ms),
        email,
        issued_to_client_id: secret
            .id_token
            .as_deref()
            .and_then(|t| id_token_claim(t, "aud")),
        cli_owned: true,
    })
}

/// Read the OS keyring entry the Antigravity CLI writes. Any failure to reach
/// the entry is reported as not signed in, so the next source is tried.
pub(crate) fn read_keyring() -> Result<Credentials, SourceError> {
    parse_cli_secret(&read_keyring_secret()?)
}

#[cfg(target_os = "macos")]
fn read_keyring_secret() -> Result<String, SourceError> {
    let output = std::process::Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            "gemini",
            "-a",
            "antigravity",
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
            "no Antigravity keychain entry".to_string(),
        ));
    }
    if !output.status.success() {
        return Err((
            ErrorKind::NotSignedIn,
            "could not read the Antigravity keychain entry".to_string(),
        ));
    }
    String::from_utf8(output.stdout)
        .map(|text| text.trim_end_matches(['\r', '\n']).to_string())
        .map_err(|_| {
            (
                ErrorKind::Schema,
                "keychain secret was not UTF-8".to_string(),
            )
        })
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
fn read_keyring_secret() -> Result<String, SourceError> {
    keyring::Entry::new("gemini", "antigravity")
        .and_then(|entry| entry.get_password())
        .map_err(|_| {
            (
                ErrorKind::NotSignedIn,
                "no Antigravity keyring entry".to_string(),
            )
        })
}

#[cfg(windows)]
fn read_keyring_secret() -> Result<String, SourceError> {
    let modifiers = std::collections::HashMap::from([("target", "gemini:antigravity")]);
    let entry = keyring_core::Entry::new_with_modifiers("gemini", "antigravity", &modifiers)
        .map_err(|_| {
            (
                ErrorKind::NotSignedIn,
                "no Antigravity keyring entry".to_string(),
            )
        })?;
    let bytes = entry.get_secret().map_err(|_| {
        (
            ErrorKind::NotSignedIn,
            "no Antigravity keyring entry".to_string(),
        )
    })?;
    String::from_utf8(bytes).map_err(|_| {
        (
            ErrorKind::Schema,
            "keyring secret was not UTF-8".to_string(),
        )
    })
}

/// Read one string claim from an id token. An undecodable token yields None.
pub(crate) fn id_token_claim(token: &str, claim: &str) -> Option<String> {
    let part = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part)
        .ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    claims
        .get(claim)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
}

fn normalize(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
}

/// Pick the best source. A fresh CLI file wins. Otherwise try the keyring, then
/// the CLI file, then the Gemini file. A broken CLI file is reported over a
/// keyring miss so it is not hidden behind a "not found".
pub(crate) fn choose(
    cli: Result<Credentials, SourceError>,
    keyring: impl FnOnce() -> Result<Credentials, SourceError>,
    gemini_file: impl FnOnce() -> Result<Credentials, SourceError>,
    now_ms: i64,
) -> Result<Credentials, SourceError> {
    if let Ok(creds) = &cli {
        if !creds.needs_refresh_at_ms(now_ms) {
            return cli;
        }
    }
    let keyring_result = keyring();
    if keyring_result.is_ok() {
        return keyring_result;
    }
    if cli.is_ok() {
        return cli;
    }
    if let Ok(creds) = gemini_file() {
        return Ok(creds);
    }
    match cli {
        Err((ErrorKind::NotSignedIn, _)) => keyring_result,
        broken => broken,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_cli_token_wins_over_keyring() {
        let fresh = parse_cli_secret(r#"{"token":{"access_token":"cli-fresh"}}"#);
        let keyring = || parse_cli_secret(r#"{"token":{"access_token":"keyring"}}"#);

        let chosen = choose(
            fresh,
            keyring,
            || Err((ErrorKind::NotSignedIn, String::new())),
            i64::MIN + 1,
        )
        .expect("a fresh CLI token is usable");

        assert_eq!(
            chosen.access_token, "cli-fresh",
            "a fresh CLI file should be preferred"
        );
    }

    #[test]
    fn debug_output_hides_access_and_refresh_tokens() {
        let creds = parse_cli_secret(
            r#"{"token":{"access_token":"at-secret","refresh_token":"rt-secret"}}"#,
        )
        .expect("fixture parses");

        let rendered = format!("{creds:?}");

        assert!(
            !rendered.contains("at-secret") && !rendered.contains("rt-secret"),
            "tokens leaked into Debug: {rendered}"
        );
    }
}
