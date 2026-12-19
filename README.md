# noquota

[![CI](https://github.com/ernestas-poskus/noquota/actions/workflows/ci.yml/badge.svg)](https://github.com/ernestas-poskus/noquota/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/noquota.svg)](https://crates.io/crates/noquota)
[![Docs.rs](https://docs.rs/noquota/badge.svg)](https://docs.rs/noquota)
[![License: MIT OR Apache-2.0](https://img.shields.io/crates/l/noquota.svg)](#license)

noquota reports how much usage you have left on your AI coding subscriptions:
Claude, Codex and Antigravity.

It reads the credentials your provider CLIs already store on this machine and
asks each provider's usage endpoint for the current windows.

## Guarantees

- Read-only. noquota never refreshes, rewrites or rotates a credential file or
  keyring entry. If a token is rejected, it reports that and leaves the file alone.
- Tokens never appear in errors or `Debug` output. Errors carry the status code
  and the body length, not the body.
- No telemetry. The only network requests are the usage calls to each provider.

## Install

```sh
cargo install noquota --features cli
```

## Library

```rust
# async fn run() -> Result<(), noquota::Error> {
use noquota::Provider;

let usage = noquota::fetch(Provider::Claude).await?;
if let Some(session) = usage.session() {
    println!("5h window: {:?} remaining", session.remaining);
}
# Ok(()) }
```

Use `Client::builder()` to set a timeout, user agent, HTTP client, a home
directory per provider, or an endpoint override for testing.

## CLI

```sh
noquota                 # all providers, aligned table
noquota claude codex    # selected providers
noquota --json          # JSON output
noquota --watch 60      # reprint every 60 seconds
```

Exit codes: `0` all providers ok, `2` any provider failed, `3` any window
exhausted. A failure takes precedence over exhaustion.

## Feature flags

- `claude`, `codex`, `antigravity`: providers (all on by default).
- `cache`: `CachedClient` with per-provider TTLs.
- `cli`: the `noquota` binary.
- `antigravity` also enables reading the OS keyring.

Build with only Claude: `cargo build --no-default-features --features claude`.

## Roadmap

- More providers.
- A `watch()` stream API.
- A Prometheus exporter behind a feature flag.
- Multiple accounts per provider.
- C ABI or Python bindings.
- Threshold notifications.

## License

Apache-2.0. See LICENSE and NOTICE.
