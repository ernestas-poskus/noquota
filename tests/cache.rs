#![cfg(feature = "codex")]

mod support;

use noquota::{CachedClient, Provider};
use std::time::Duration;
use support::{client_for, serve, write_file};

const USAGE_BODY: &str =
    r#"{"rate_limit":{"primary_window":{"used_percent":10,"limit_window_seconds":18000}}}"#;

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
async fn cached_result_is_served_within_the_ttl_without_a_second_request() {
    let home = codex_home();
    let server = serve(200, "", USAGE_BODY).await;
    let cached = CachedClient::new(
        client_for(Provider::Codex, home.path(), server.url.clone()),
        Duration::from_secs(60),
    );

    let first = cached.fetch(Provider::Codex).await.expect("first fetch");
    let second = cached.fetch(Provider::Codex).await.expect("second fetch");

    assert_eq!(
        server.hits(),
        1,
        "the second read should come from the cache"
    );
    assert_eq!(
        first.windows[0].remaining, second.windows[0].remaining,
        "cached value should match"
    );
}

#[tokio::test]
async fn expired_entry_is_refetched_after_the_ttl() {
    let home = codex_home();
    let server = serve(200, "", USAGE_BODY).await;
    let cached = CachedClient::new(
        client_for(Provider::Codex, home.path(), server.url.clone()),
        Duration::ZERO,
    );

    let _ = cached.fetch(Provider::Codex).await.expect("first fetch");
    let _ = cached.fetch(Provider::Codex).await.expect("second fetch");

    assert_eq!(
        server.hits(),
        2,
        "a zero TTL should send a request every time"
    );
}
