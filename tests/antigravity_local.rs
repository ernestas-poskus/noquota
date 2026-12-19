mod support;

use noquota::{ErrorKind, Provider};
use support::{client_for, serve, write_file};

#[tokio::test]
async fn antigravity_without_local_files_reports_not_signed_in() {
    let home = tempfile::tempdir().expect("tempdir");
    let server = serve(200, "", "{}").await;
    let client = client_for(Provider::Antigravity, home.path(), server.url.clone());

    let kind = client
        .fetch(Provider::Antigravity)
        .await
        .expect_err("no login exists")
        .kind();

    assert_eq!(
        kind,
        ErrorKind::NotSignedIn,
        "an empty home should not reach the keyring or the network"
    );
    assert_eq!(
        server.hits(),
        0,
        "no request should be sent without credentials"
    );
}

#[tokio::test]
async fn broken_cli_token_file_is_reported_as_an_error_not_as_not_signed_in() {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(
        home.path(),
        "antigravity-cli/antigravity-oauth-token",
        "{ not json",
    );
    let server = serve(200, "", "{}").await;
    let client = client_for(Provider::Antigravity, home.path(), server.url.clone());

    let kind = client
        .fetch(Provider::Antigravity)
        .await
        .expect_err("token file is broken")
        .kind();

    assert_ne!(
        kind,
        ErrorKind::NotSignedIn,
        "a present but broken token file must not look like a missing login"
    );
    assert_eq!(
        server.hits(),
        0,
        "no request should be sent with a broken token file"
    );
}

#[tokio::test]
async fn antigravity_error_text_never_quotes_the_token_file() {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(
        home.path(),
        "antigravity-cli/antigravity-oauth-token",
        r#"{"token":"leak-me"#,
    );
    let server = serve(200, "", "{}").await;
    let client = client_for(Provider::Antigravity, home.path(), server.url.clone());

    let message = client
        .fetch(Provider::Antigravity)
        .await
        .expect_err("token file is broken")
        .to_string();

    assert!(
        !message.contains("leak-me"),
        "error text quoted the token file: {message}"
    );
}
