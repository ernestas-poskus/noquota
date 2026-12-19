#![cfg(feature = "claude")]

mod support;

use noquota::{Client, ErrorKind, Provider};
use std::time::Duration;
use support::{client_for, serve, write_file};

const CLAUDE_CREDENTIALS: &str =
    r#"{"claudeAiOauth":{"accessToken":"secret-token","expiresAt":4102444800000}}"#;

fn claude_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(home.path(), ".credentials.json", CLAUDE_CREDENTIALS);
    home
}

async fn kind_for_status(status: u16, headers: &'static str) -> ErrorKind {
    let home = claude_home();
    let server = serve(status, headers, "{\"error\":\"secret-token\"}").await;
    let client = client_for(Provider::Claude, home.path(), server.url.clone());

    client
        .fetch(Provider::Claude)
        .await
        .expect_err("fetch should fail")
        .kind()
}

#[tokio::test]
async fn unauthorized_response_maps_to_unauthorized() {
    let kind = kind_for_status(401, "").await;

    assert_eq!(
        kind,
        ErrorKind::Unauthorized,
        "a 401 should read as an expired or rejected login"
    );
}

#[tokio::test]
async fn forbidden_response_maps_to_unauthorized() {
    let kind = kind_for_status(403, "").await;

    assert_eq!(
        kind,
        ErrorKind::Unauthorized,
        "a 403 should read as a rejected login"
    );
}

#[tokio::test]
async fn rate_limit_response_maps_to_rate_limited_with_retry_after() {
    let kind = kind_for_status(429, "Retry-After: 120\r\n").await;

    assert_eq!(
        kind,
        ErrorKind::RateLimited {
            retry_after: Some(Duration::from_secs(120))
        },
        "a 429 with Retry-After should carry the delay"
    );
}

#[tokio::test]
async fn error_message_never_contains_the_response_body() {
    let home = claude_home();
    let server = serve(500, "", "{\"error\":\"secret-token\"}").await;
    let client = client_for(Provider::Claude, home.path(), server.url.clone());

    let message = client
        .fetch(Provider::Claude)
        .await
        .expect_err("fetch should fail")
        .to_string();

    assert!(
        !message.contains("secret-token"),
        "error text leaked the body: {message}"
    );
    assert!(
        message.contains("body_length="),
        "error should report body length: {message}"
    );
}

#[tokio::test]
async fn missing_claude_login_maps_to_not_signed_in() {
    let home = tempfile::tempdir().expect("tempdir");
    let client = Client::builder()
        .home(Provider::Claude, home.path())
        .build()
        .expect("build client");

    let kind = client
        .fetch(Provider::Claude)
        .await
        .expect_err("no login")
        .kind();

    assert_eq!(
        kind,
        ErrorKind::NotSignedIn,
        "an empty home should be not signed in"
    );
}
