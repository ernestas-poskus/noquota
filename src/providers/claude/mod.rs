//! Claude Code: read `~/.claude/.credentials.json` (or `$HOME`-relative home
//! override) and query the OAuth usage endpoint.

use crate::clock;
use crate::error::{Error, ErrorKind};
use crate::model::{Provider, Usage};
use crate::providers::Ctx;

pub(crate) mod credentials;
pub(crate) mod usage;

pub(crate) async fn fetch(ctx: &Ctx<'_>) -> Result<Usage, Error> {
    let provider = Provider::Claude;
    let creds = credentials::read_at(&ctx.home, ctx.home_overridden)
        .map_err(|(kind, message)| Error::new(provider, kind, message))?;
    if creds.is_expired_at_ms(clock::now_ms()) {
        return Err(Error::new(
            provider,
            ErrorKind::Expired,
            "stored Claude token has expired; run the Claude Code CLI to refresh it",
        ));
    }
    let mut usage = usage::fetch(
        ctx.http,
        ctx.endpoint,
        &creds.access_token,
        None,
        ctx.user_agent,
        ctx.timeout,
    )
    .await?;
    usage.plan = creds.subscription_type;
    Ok(usage)
}

pub(crate) fn available(ctx: &Ctx<'_>) -> bool {
    credentials::read_at(&ctx.home, ctx.home_overridden).is_ok()
}
