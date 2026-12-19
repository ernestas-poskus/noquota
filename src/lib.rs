//! Typed session and weekly usage for Claude Code, Codex and Antigravity, read
//! from local credentials without writing them.
#![forbid(unsafe_code)]
#![deny(missing_docs, missing_debug_implementations)]

mod client;
mod clock;
mod error;
mod local_paths;
mod model;
mod pace;
mod providers;

#[cfg(feature = "cache")]
mod cache;

pub use client::{fetch, fetch_all, Client, ClientBuilder};
pub use error::{Error, ErrorKind};
pub use model::{Percent, PercentOutOfRange, Provider, UnknownProvider, Usage, Window, WindowKind};
pub use pace::Pace;

#[cfg(feature = "cache")]
pub use cache::CachedClient;
