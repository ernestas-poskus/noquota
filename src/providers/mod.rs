//! Per-provider readers. Each provider reads its local login without writing
//! it, then asks the provider's usage endpoint.

use crate::error::{Error, ErrorKind};
use crate::model::Provider;
use std::time::Duration;

#[cfg(feature = "antigravity")]
pub(crate) mod antigravity;
#[cfg(feature = "claude")]
pub(crate) mod claude;
#[cfg(feature = "codex")]
pub(crate) mod codex;

/// Map a non-success HTTP status to a typed error. The body is never copied
/// into the error, only its length.
pub(crate) fn status_error(
    provider: Provider,
    status: u16,
    retry_after: Option<&str>,
    body_len: usize,
) -> Error {
    match status {
        401 | 403 => Error::new(
            provider,
            ErrorKind::Unauthorized,
            "provider rejected the stored token",
        ),
        429 => Error::new(
            provider,
            ErrorKind::RateLimited {
                retry_after: retry_after.and_then(parse_retry_after),
            },
            "provider is rate limiting usage requests",
        ),
        _ => Error::new(
            provider,
            ErrorKind::Network,
            format!("status={status} body_length={body_len}"),
        ),
    }
}

/// `Retry-After` as delay seconds. HTTP-date values are not parsed and yield None.
pub(crate) fn parse_retry_after(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// Turn a transport failure into a network error. The message is the
/// reqwest error text, which names the URL but not the request headers.
pub(crate) fn transport_error(provider: Provider, err: reqwest::Error) -> Error {
    Error::new(
        provider,
        ErrorKind::Network,
        format!("request failed: {}", err.without_url()),
    )
}

/// Everything a provider fetch needs, resolved by the client.
pub(crate) struct Ctx<'a> {
    pub(crate) http: &'a reqwest::Client,
    pub(crate) home: std::path::PathBuf,
    /// True when the caller set a home directory, so OS-level stores are skipped.
    #[cfg_attr(not(feature = "antigravity"), allow(dead_code))]
    pub(crate) home_overridden: bool,
    pub(crate) endpoint: &'a url::Url,
    pub(crate) user_agent: &'a str,
    pub(crate) timeout: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_401_maps_to_unauthorized() {
        let err = status_error(Provider::Claude, 401, None, 0);

        assert_eq!(
            err.kind(),
            ErrorKind::Unauthorized,
            "401 means the stored token was rejected"
        );
    }

    #[test]
    fn status_403_maps_to_unauthorized() {
        let err = status_error(Provider::Codex, 403, None, 0);

        assert_eq!(
            err.kind(),
            ErrorKind::Unauthorized,
            "403 means the stored token was rejected"
        );
    }

    #[test]
    fn status_429_maps_to_rate_limited_with_retry_after() {
        let err = status_error(Provider::Claude, 429, Some("120"), 0);

        assert_eq!(
            err.kind(),
            ErrorKind::RateLimited {
                retry_after: Some(Duration::from_secs(120))
            },
            "429 carries the Retry-After seconds"
        );
    }
}
