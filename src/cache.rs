//! A client that reuses recent results, so a status bar or watch loop does not
//! hit the provider on every tick.

use crate::client::Client;
use crate::error::{Error, ErrorKind};
use crate::model::{Provider, Usage};
use futures::future::join_all;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const DEFAULT_ERROR_TTL: Duration = Duration::from_secs(15);

#[derive(Debug)]
struct Entry {
    stored_at: Instant,
    valid_for: Duration,
    result: Result<Usage, Error>,
}

/// Wraps a [`Client`] and keeps each provider's last result. Successful reads
/// are reused for `ttl`. Failures are reused for `error_ttl`, or until
/// `retry_after` when the provider asked for a delay.
#[derive(Debug, Clone)]
#[must_use]
pub struct CachedClient {
    client: Client,
    ttl: Duration,
    error_ttl: Duration,
    entries: Arc<Mutex<HashMap<Provider, Entry>>>,
}

impl CachedClient {
    /// Cache `client`'s successful results for `ttl`. Failures are cached for 15 seconds unless overridden.
    pub fn new(client: Client, ttl: Duration) -> Self {
        Self {
            client,
            ttl,
            error_ttl: DEFAULT_ERROR_TTL,
            entries: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// How long a failed read is reused. Rate-limit responses with a
    /// `Retry-After` override this.
    pub fn error_ttl(mut self, error_ttl: Duration) -> Self {
        self.error_ttl = error_ttl;
        self
    }

    /// Read one provider, reusing a cached result while it is fresh.
    pub async fn fetch(&self, provider: Provider) -> Result<Usage, Error> {
        if let Some(cached) = self.fresh(provider).await {
            return cached;
        }
        let result = self.client.fetch(provider).await;
        let valid_for = match &result {
            Ok(_) => self.ttl,
            Err(err) => self.error_valid_for(err),
        };
        self.entries.lock().await.insert(
            provider,
            Entry {
                stored_at: Instant::now(),
                valid_for,
                result: result.clone(),
            },
        );
        result
    }

    /// Read every provider, reusing fresh results, in `Provider::ALL` order.
    pub async fn fetch_all(&self) -> Vec<Result<Usage, Error>> {
        join_all(Provider::ALL.iter().map(|provider| self.fetch(*provider))).await
    }

    async fn fresh(&self, provider: Provider) -> Option<Result<Usage, Error>> {
        let entries = self.entries.lock().await;
        entries
            .get(&provider)
            .filter(|entry| entry.stored_at.elapsed() < entry.valid_for)
            .map(|entry| entry.result.clone())
    }

    fn error_valid_for(&self, err: &Error) -> Duration {
        match err.kind() {
            ErrorKind::RateLimited {
                retry_after: Some(delay),
            } => delay,
            _ => self.error_ttl,
        }
    }
}
