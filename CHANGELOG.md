# Changelog

## 0.1.0

- Initial release: typed usage API for Claude, Codex and Antigravity.
- Read-only local credential readers; no credential file or keyring entry is written.
- `Client` with builder for timeout, user agent, home and endpoint overrides.
- `CachedClient` (feature `cache`) with success and error TTLs.
- `Pace` projection of remaining quota against window time.
- `noquota` command line tool (feature `cli`) with JSON output and `--watch`.
