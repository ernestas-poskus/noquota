//! Antigravity: pick the best local Google login, then query Code Assist.

use crate::clock;
use crate::error::{Error, ErrorKind};
use crate::model::{Provider, Usage};
use crate::providers::Ctx;

pub(crate) mod credentials;
pub(crate) mod usage;

/// Read the first usable login. The OS keyring is skipped when the caller
/// pointed Antigravity at a custom home, so tests and tools never reach the
/// real keychain.
fn load(ctx: &Ctx<'_>) -> Result<credentials::Credentials, (ErrorKind, String)> {
    let keyring = || {
        if ctx.home_overridden {
            Err((
                ErrorKind::NotSignedIn,
                "keyring skipped for a custom home".to_string(),
            ))
        } else {
            credentials::read_keyring()
        }
    };
    credentials::choose(
        credentials::read_cli_file(&ctx.home),
        keyring,
        || credentials::read_gemini_file(&ctx.home),
        clock::now_ms(),
    )
}

pub(crate) async fn fetch(ctx: &Ctx<'_>) -> Result<Usage, Error> {
    let creds =
        load(ctx).map_err(|(kind, message)| Error::new(Provider::Antigravity, kind, message))?;
    usage::fetch(ctx, &creds).await
}

pub(crate) fn available(ctx: &Ctx<'_>) -> bool {
    load(ctx).is_ok()
}
