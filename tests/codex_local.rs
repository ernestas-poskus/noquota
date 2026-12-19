#![cfg(feature = "codex")]

mod support;

use noquota::{Provider, WindowKind};
use support::{client_for, serve, write_file};

const USAGE_BODY: &str = r#"{"rate_limit":{"primary_window":{"used_percent":30,"limit_window_seconds":18000,"reset_after_seconds":3600},"secondary_window":{"used_percent":100,"limit_window_seconds":604800,"reset_after_seconds":100}}}"#;

fn codex_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(
        home.path(),
        "auth.json",
        r#"{"tokens":{"access_token":"tok","account_id":"acc-1"}}"#,
    );
    home
}

#[tokio::test]
async fn codex_usage_inverts_used_percent_and_labels_windows_by_length() {
    let home = codex_home();
    let server = serve(200, "", USAGE_BODY).await;
    let client = client_for(Provider::Codex, home.path(), server.url.clone());

    let usage = client
        .fetch(Provider::Codex)
        .await
        .expect("usage should parse");

    assert_eq!(
        usage.windows[0].label, "5h",
        "18000 seconds should read as 5h"
    );
    assert_eq!(
        usage.windows[0].remaining.map(|p| p.get()),
        Some(70),
        "30% used should leave 70%"
    );
    assert_eq!(
        usage.windows[1].label, "Wk",
        "604800 seconds should read as Wk"
    );
    assert_eq!(
        usage.windows[1].remaining.map(|p| p.get()),
        Some(0),
        "100% used should leave 0%"
    );
}

#[tokio::test]
async fn codex_session_and_weekly_windows_map_to_kinds() {
    let home = codex_home();
    let server = serve(200, "", USAGE_BODY).await;
    let client = client_for(Provider::Codex, home.path(), server.url.clone());

    let usage = client
        .fetch(Provider::Codex)
        .await
        .expect("usage should parse");

    assert_eq!(
        usage.windows[0].kind,
        WindowKind::Session,
        "the 5h window should be a session window"
    );
    assert_eq!(
        usage.windows[1].kind,
        WindowKind::Weekly,
        "the 7 day window should be a weekly window"
    );
}

#[tokio::test]
async fn api_key_only_codex_login_reports_unsupported() {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(home.path(), "auth.json", r#"{"OPENAI_API_KEY":"sk-test"}"#);
    let server = serve(200, "", USAGE_BODY).await;
    let client = client_for(Provider::Codex, home.path(), server.url.clone());

    let kind = client
        .fetch(Provider::Codex)
        .await
        .expect_err("API key login has no usage")
        .kind();

    assert_eq!(
        kind,
        noquota::ErrorKind::Unsupported,
        "an API-key-only login should be unsupported"
    );
    assert_eq!(
        server.hits(),
        0,
        "no usage request should be sent for an API-key login"
    );
}
