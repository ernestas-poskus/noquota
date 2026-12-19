//! The one error type every fetch returns. It carries the provider and a
//! coarse kind, never a token or a response body.

use crate::model::Provider;
use serde::Serialize;
use std::time::Duration;

/// Why a provider could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[non_exhaustive]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ErrorKind {
    /// No local login was found for the provider.
    NotSignedIn,
    /// The stored token has expired and cannot be renewed here.
    Expired,
    /// The provider rejected the stored token (HTTP 401 or 403).
    Unauthorized,
    /// The provider is rate limiting usage requests (HTTP 429).
    RateLimited {
        /// Parsed from the `Retry-After` header, when given as seconds.
        #[serde(serialize_with = "serialize_opt_duration")]
        retry_after: Option<Duration>,
    },
    /// The request failed on the network or returned another error status.
    Network,
    /// The response or a local file did not have the expected shape.
    Schema,
    /// The provider is known but its feature is not compiled in.
    Unsupported,
}

fn serialize_opt_duration<S: serde::Serializer>(
    value: &Option<Duration>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&value.map(|d| d.as_secs()), serializer)
}

/// A failed fetch for one provider.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{provider}: {message}")]
#[non_exhaustive]
pub struct Error {
    provider: Provider,
    kind: ErrorKind,
    message: String,
}

impl Error {
    pub(crate) fn new(provider: Provider, kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            provider,
            kind,
            message: message.into(),
        }
    }

    /// The provider that failed.
    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// The coarse reason, for matching and for JSON output.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("Error", 3)?;
        state.serialize_field("provider", &self.provider)?;
        state.serialize_field("kind", &self.kind)?;
        state.serialize_field("message", &self.message)?;
        state.end()
    }
}
