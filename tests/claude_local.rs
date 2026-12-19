#![cfg(feature = "claude")]

mod support;

use noquota::{Provider, WindowKind};
use support::{client_for, serve, write_file, FAR_FUTURE_MS};

const USAGE_BODY: &str = r#"{"five_hour":{"utilization":25.0,"resets_at":"2030-01-01T00:00:00Z"},"seven_day":{"utilization":40.0,"resets_at":null}}"#;

#[tokio::test]
async fn claude_usage_inverts_utilization_into_remaining_percent() {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(
        home.path(),
        ".credentials.json",
        &format!(
            r#"{{"claudeAiOauth":{{"accessToken":"tok","expiresAt":{FAR_FUTURE_MS},"subscriptionType":"pro"}}}}"#
        ),
    );
    let server = serve(200, "", USAGE_BODY).await;
    let client = client_for(Provider::Claude, home.path(), server.url.clone());

    let usage = client
        .fetch(Provider::Claude)
        .await
        .expect("usage should parse");

    assert_eq!(
        usage.windows.len(),
        2,
        "Claude reports a 5h and a weekly window"
    );
    assert_eq!(usage.windows[0].label, "5h");
    assert_eq!(
        usage.windows[0].remaining.map(|p| p.get()),
        Some(75),
        "25% used should leave 75%"
    );
    assert_eq!(
        usage.windows[1].remaining.map(|p| p.get()),
        Some(60),
        "40% used should leave 60%"
    );
    assert_eq!(
        usage.plan.as_deref(),
        Some("pro"),
        "subscription type should become the plan"
    );
}

#[tokio::test]
async fn claude_windows_map_to_session_and_weekly_kinds() {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(
        home.path(),
        ".credentials.json",
        &format!(r#"{{"claudeAiOauth":{{"accessToken":"tok","expiresAt":{FAR_FUTURE_MS}}}}}"#),
    );
    let server = serve(200, "", USAGE_BODY).await;
    let client = client_for(Provider::Claude, home.path(), server.url.clone());

    let usage = client
        .fetch(Provider::Claude)
        .await
        .expect("usage should parse");

    assert_eq!(
        usage.windows[0].kind,
        WindowKind::Session,
        "five_hour should be the session window"
    );
    assert_eq!(
        usage.windows[1].kind,
        WindowKind::Weekly,
        "seven_day should be the weekly window"
    );
}

#[tokio::test]
async fn claude_usage_is_never_written_back_to_the_credentials_file() {
    let home = tempfile::tempdir().expect("tempdir");
    let original =
        format!(r#"{{"claudeAiOauth":{{"accessToken":"tok","expiresAt":{FAR_FUTURE_MS}}}}}"#);
    write_file(home.path(), ".credentials.json", &original);
    let server = serve(200, "", USAGE_BODY).await;
    let client = client_for(Provider::Claude, home.path(), server.url.clone());

    let _ = client
        .fetch(Provider::Claude)
        .await
        .expect("usage should parse");
    let after = std::fs::read_to_string(home.path().join(".credentials.json")).expect("read back");

    assert_eq!(
        after, original,
        "a read must never rewrite the credentials file"
    );
}
