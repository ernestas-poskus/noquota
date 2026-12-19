//! The typed usage model shared by every provider.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use time::{Duration, OffsetDateTime};

/// A provider whose local login can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// Claude Code.
    Claude,
    /// Codex CLI.
    Codex,
    /// Antigravity (`agy`).
    Antigravity,
}

impl Provider {
    /// Every provider this crate knows about. Providers whose feature is off
    /// still appear here, and fetching them returns [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported).
    pub const ALL: [Provider; 3] = [Provider::Claude, Provider::Codex, Provider::Antigravity];

    /// The canonical lowercase name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::Codex => "codex",
            Provider::Antigravity => "antigravity",
        }
    }

    /// Whether the feature that implements this provider is compiled in.
    pub const fn is_enabled(self) -> bool {
        match self {
            Provider::Claude => cfg!(feature = "claude"),
            Provider::Codex => cfg!(feature = "codex"),
            Provider::Antigravity => cfg!(feature = "antigravity"),
        }
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Error for a provider name that is not recognized.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown provider {0:?}; expected one of claude, codex, antigravity (agy)")]
pub struct UnknownProvider(String);

impl FromStr for Provider {
    type Err = UnknownProvider;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" => Ok(Provider::Claude),
            "codex" => Ok(Provider::Codex),
            "antigravity" | "agy" => Ok(Provider::Antigravity),
            _ => Err(UnknownProvider(raw.to_string())),
        }
    }
}

/// A whole percentage clamped to 0..=100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Percent(u8);

impl Percent {
    /// Clamp any integer into the valid range.
    pub fn clamped(value: i64) -> Self {
        Percent(value.clamp(0, 100) as u8)
    }

    /// The value, 0..=100.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The complement: how much has been used.
    pub const fn used(self) -> u8 {
        100 - self.0
    }
}

impl TryFrom<u8> for Percent {
    type Error = PercentOutOfRange;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value <= 100 {
            Ok(Percent(value))
        } else {
            Err(PercentOutOfRange(value))
        }
    }
}

impl From<Percent> for u8 {
    fn from(value: Percent) -> u8 {
        value.0
    }
}

/// A serialized percentage above 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("percent {0} is outside 0..=100")]
pub struct PercentOutOfRange(u8);

/// What a window measures.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowKind {
    /// The rolling five-hour session limit.
    Session,
    /// The rolling seven-day limit.
    Weekly,
    /// A limit scoped to a single model.
    Model {
        /// Model or bucket name as the provider reports it.
        name: String,
    },
    /// A shared pool that is not the session or weekly limit.
    Pool {
        /// Pool name as the provider reports it.
        name: String,
    },
}

impl WindowKind {
    /// The window length the provider's limit is nominally based on, when it
    /// is one of the well-known fixed lengths.
    pub fn nominal_length(&self) -> Option<Duration> {
        match self {
            WindowKind::Session => Some(Duration::hours(5)),
            WindowKind::Weekly => Some(Duration::days(7)),
            WindowKind::Model { .. } | WindowKind::Pool { .. } => None,
        }
    }
}

/// One limit reported by a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    /// What the window measures.
    pub kind: WindowKind,
    /// The provider's short human label, such as `5h` or `Wk`.
    pub label: String,
    /// Percent of the limit still available, when the provider reports it.
    pub remaining: Option<Percent>,
    /// When the window rolls over, when known.
    #[serde(
        with = "time::serde::rfc3339::option",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub resets_at: Option<OffsetDateTime>,
}

impl Window {
    /// Where an evenly spent window would sit at `now`, as a remaining percent.
    ///
    /// The window is assumed to run from `resets_at - nominal_length` to
    /// `resets_at`, with spend spread evenly across it. Returns `None` when
    /// either the length or the reset time is unknown.
    pub fn expected_remaining_at(&self, now: OffsetDateTime) -> Option<Percent> {
        let length = self.kind.nominal_length()?;
        let resets_at = self.resets_at?;
        let start = resets_at - length;
        let total = length.whole_seconds() as f64;
        let elapsed = (now - start).whole_seconds() as f64;
        let fraction_elapsed = (elapsed / total).clamp(0.0, 1.0);
        let remaining = (100.0 * (1.0 - fraction_elapsed)).round() as i64;
        Some(Percent::clamped(remaining))
    }
}

/// The usage a provider reported at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Which provider reported this.
    pub provider: Provider,
    /// The signed-in account, as a display label.
    pub account: Option<String>,
    /// The plan or tier, when reported.
    pub plan: Option<String>,
    /// The reported windows, shortest first.
    pub windows: Vec<Window>,
    /// A note from the provider, such as a degraded-data warning.
    pub note: Option<String>,
    /// When this snapshot was taken.
    #[serde(with = "time::serde::rfc3339")]
    pub fetched_at: OffsetDateTime,
}

impl Usage {
    /// The five-hour session window, if reported.
    pub fn session(&self) -> Option<&Window> {
        self.windows
            .iter()
            .find(|window| matches!(window.kind, WindowKind::Session))
    }

    /// The seven-day window, if reported.
    pub fn weekly(&self) -> Option<&Window> {
        self.windows
            .iter()
            .find(|window| matches!(window.kind, WindowKind::Weekly))
    }

    /// The window with the least remaining, ignoring windows with no number.
    pub fn tightest(&self) -> Option<&Window> {
        self.windows
            .iter()
            .filter(|window| window.remaining.is_some())
            .min_by_key(|window| window.remaining)
    }

    /// True when any window reports nothing left.
    pub fn is_exhausted(&self) -> bool {
        self.windows
            .iter()
            .any(|window| window.remaining.map(Percent::get) == Some(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_names_parse_case_insensitively_and_agy_is_antigravity() {
        let parsed: Result<Provider, _> = " AGY ".parse();

        assert_eq!(
            parsed,
            Ok(Provider::Antigravity),
            "agy should name Antigravity"
        );
    }

    #[test]
    fn unknown_provider_name_is_rejected_with_the_input_echoed() {
        let parsed: Result<Provider, _> = "cursor".parse();

        assert_eq!(
            parsed.map_err(|err| err.to_string()),
            Err(
                "unknown provider \"cursor\"; expected one of claude, codex, antigravity (agy)"
                    .to_string()
            ),
            "unsupported providers must be rejected"
        );
    }

    #[test]
    fn percent_clamps_out_of_range_values() {
        let high = Percent::clamped(140);
        let low = Percent::clamped(-3);

        assert_eq!(
            (high.get(), low.get()),
            (100, 0),
            "values outside 0..=100 are clamped"
        );
    }

    #[test]
    fn used_is_the_complement_of_remaining() {
        let used = Percent::clamped(91).used();

        assert_eq!(used, 9, "91 remaining leaves 9 used");
    }
}
