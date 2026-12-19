//! Codex CLI: read `$CODEX_HOME/auth.json` (default `~/.codex`) and query the
//! ChatGPT usage endpoint.

use crate::error::Error;
use crate::model::{Provider, Usage};
use crate::providers::Ctx;

pub(crate) mod credentials;
pub(crate) mod usage;

pub(crate) async fn fetch(ctx: &Ctx<'_>) -> Result<Usage, Error> {
    let provider = Provider::Codex;
    let creds = credentials::read_at(&ctx.home)
        .map_err(|(kind, message)| Error::new(provider, kind, message))?;
    usage::fetch(
        ctx.http,
        ctx.endpoint,
        &creds.access_token,
        creds.account_id.as_deref(),
        creds.email.or(creds.plan),
        ctx.user_agent,
        ctx.timeout,
    )
    .await
}

pub(crate) fn available(ctx: &Ctx<'_>) -> bool {
    credentials::read_at(&ctx.home).is_ok()
}
