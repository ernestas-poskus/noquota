mod support;

use noquota::{ErrorKind, Provider};
use support::{client_for, serve, write_file};

#[tokio::test]
async fn a_gemini_token_without_an_issuer_is_refused_before_any_request() {
    let home = tempfile::tempdir().expect("tempdir");
    write_file(
        home.path(),
        "oauth_creds.json",
        r#"{"access_token":"gemini-tok"}"#,
    );
    let server = serve(200, "", "{}").await;
    let client = client_for(Provider::Antigravity, home.path(), server.url.clone());

    let kind = client
        .fetch(Provider::Antigravity)
        .await
        .expect_err("no CLI token and no keyring")
        .kind();

    assert_eq!(
        kind,
        ErrorKind::Unsupported,
        "a foreign Gemini token must be refused, not used silently"
    );
    assert_eq!(
        server.hits(),
        0,
        "a refused token must not be sent to any endpoint"
    );
}
