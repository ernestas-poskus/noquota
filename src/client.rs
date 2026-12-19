//! The entry point for reading usage. A `Client` holds the HTTP client and the
//! per-provider overrides; every read goes through it.

use crate::error::{Error, ErrorKind};
use crate::model::{Provider, Usage};
use crate::providers::Ctx;
use std::path::PathBuf;
use std::time::Duration;
use url::Url;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const CODEX_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const ANTIGRAVITY_CODE_ASSIST_URL: &str = "https://daily-cloudcode-pa.googleapis.com";

/// Reads usage for each provider from its local login. Cheap to clone; clones
/// share one connection pool.
#[derive(Clone, Debug)]
pub struct Client {
    http: reqwest::Client,
    timeout: Duration,
    user_agent: String,
    homes: Vec<(Provider, PathBuf)>,
    endpoints: Vec<(Provider, Url)>,
}

/// Builds a [`Client`]. Overrides exist mainly so tests can point at tempdirs
/// and local servers.
#[derive(Debug)]
#[must_use]
pub struct ClientBuilder {
    timeout: Duration,
    user_agent: String,
    http: Option<reqwest::Client>,
    homes: Vec<(Provider, PathBuf)>,
    endpoints: Vec<(Provider, Url)>,
}

impl Default for ClientBuilder {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            user_agent: default_user_agent(),
            http: None,
            homes: Vec::new(),
            endpoints: Vec::new(),
        }
    }
}

fn default_user_agent() -> String {
    format!("noquota/{}", env!("CARGO_PKG_VERSION"))
}

impl ClientBuilder {
    /// Per-request timeout. Defaults to 15 seconds.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// User agent for usage requests. Defaults to `noquota/<version>`.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Use a preconfigured HTTP client. Its timeout is still applied per request.
    pub fn http(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Read a provider's credentials from `home` instead of its default
    /// directory. Setting a home also turns off the macOS Keychain and OS
    /// keyring lookups for that provider.
    pub fn home(mut self, provider: Provider, home: impl Into<PathBuf>) -> Self {
        self.homes.retain(|(existing, _)| *existing != provider);
        self.homes.push((provider, home.into()));
        self
    }

    /// Send a provider's usage requests to `endpoint` instead of the live host.
    /// For Antigravity this is the Code Assist base URL.
    pub fn endpoint(mut self, provider: Provider, endpoint: Url) -> Self {
        self.endpoints.retain(|(existing, _)| *existing != provider);
        self.endpoints.push((provider, endpoint));
        self
    }

    /// Finish the client. Fails only if the HTTP client cannot be constructed.
    pub fn build(self) -> Result<Client, reqwest::Error> {
        let http = match self.http {
            Some(http) => http,
            None => reqwest::Client::builder().build()?,
        };
        Ok(Client {
            http,
            timeout: self.timeout,
            user_agent: self.user_agent,
            homes: self.homes,
            endpoints: self.endpoints,
        })
    }
}

impl Client {
    /// Start building a client with the defaults.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// Read one provider's current usage over the network.
    pub async fn fetch(&self, provider: Provider) -> Result<Usage, Error> {
        let home = self.home_for(provider);
        let endpoint = self.endpoint_for(provider);
        let ctx = Ctx {
            http: &self.http,
            home,
            home_overridden: self.homes.iter().any(|(item, _)| *item == provider),
            endpoint: &endpoint,
            user_agent: &self.user_agent,
            timeout: self.timeout,
        };
        match provider {
            #[cfg(feature = "claude")]
            Provider::Claude => crate::providers::claude::fetch(&ctx).await,
            #[cfg(feature = "codex")]
            Provider::Codex => crate::providers::codex::fetch(&ctx).await,
            #[cfg(feature = "antigravity")]
            Provider::Antigravity => crate::providers::antigravity::fetch(&ctx).await,
            #[allow(unreachable_patterns)]
            _ => Err(Error::new(
                provider,
                ErrorKind::Unsupported,
                "this provider is not enabled in this build",
            )),
        }
    }

    /// Read every provider concurrently. Results come back in `Provider::ALL` order.
    pub async fn fetch_all(&self) -> Vec<Result<Usage, Error>> {
        futures::future::join_all(Provider::ALL.iter().map(|provider| self.fetch(*provider))).await
    }

    /// Whether a usable local login exists for `provider`. Reads only local
    /// files (and the keyring when no home is overridden); no network.
    pub fn available(&self, provider: Provider) -> bool {
        let home = self.home_for(provider);
        let endpoint = self.endpoint_for(provider);
        let ctx = Ctx {
            http: &self.http,
            home,
            home_overridden: self.homes.iter().any(|(item, _)| *item == provider),
            endpoint: &endpoint,
            user_agent: &self.user_agent,
            timeout: self.timeout,
        };
        match provider {
            #[cfg(feature = "claude")]
            Provider::Claude => crate::providers::claude::available(&ctx),
            #[cfg(feature = "codex")]
            Provider::Codex => crate::providers::codex::available(&ctx),
            #[cfg(feature = "antigravity")]
            Provider::Antigravity => crate::providers::antigravity::available(&ctx),
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }

    fn home_for(&self, provider: Provider) -> PathBuf {
        self.homes
            .iter()
            .find(|(item, _)| *item == provider)
            .map(|(_, home)| home.clone())
            .unwrap_or_else(|| default_home(provider))
    }

    fn endpoint_for(&self, provider: Provider) -> Url {
        self.endpoints
            .iter()
            .find(|(item, _)| *item == provider)
            .map(|(_, url)| url.clone())
            .unwrap_or_else(|| default_endpoint(provider))
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::builder().build().unwrap_or_else(|_| Self {
            http: reqwest::Client::new(),
            timeout: DEFAULT_TIMEOUT,
            user_agent: default_user_agent(),
            homes: Vec::new(),
            endpoints: Vec::new(),
        })
    }
}

fn default_home(provider: Provider) -> PathBuf {
    match provider {
        Provider::Claude => dir_under_home(".claude"),
        Provider::Codex => crate::local_paths::provider_home("CODEX_HOME", ".codex")
            .unwrap_or_else(|| PathBuf::from(".codex")),
        Provider::Antigravity => dir_under_home(".gemini"),
    }
}

fn dir_under_home(name: &str) -> PathBuf {
    dirs::home_dir()
        .map(|home| home.join(name))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn default_endpoint(provider: Provider) -> Url {
    let raw = match provider {
        Provider::Claude => CLAUDE_USAGE_URL,
        Provider::Codex => CODEX_USAGE_URL,
        Provider::Antigravity => ANTIGRAVITY_CODE_ASSIST_URL,
    };
    Url::parse(raw).expect("built-in endpoint URLs are valid")
}

/// Read one provider's usage with default settings.
pub async fn fetch(provider: Provider) -> Result<Usage, Error> {
    Client::default().fetch(provider).await
}

/// Read every provider's usage with default settings.
pub async fn fetch_all() -> Vec<Result<Usage, Error>> {
    Client::default().fetch_all().await
}
