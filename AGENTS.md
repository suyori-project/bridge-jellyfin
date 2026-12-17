# Repository Instructions (`bridge-jellyfin`)

## Scope
Optional public stateless Jellyfin HTTP compatibility bridge for Suyori (`AGPL-3.0-or-later`).

## Architectural Rules
- Strict ADR-0009 boundary: consume **only** `suyori-contracts` Public ConnectRPC API (`suyori.api.v1.*`). Never add PostgreSQL (`sqlx`, `postgres`) dependencies or access core state directly.
- Never proxy media stream bytes: `GET /Videos/{item_id}/stream` must issue HTTP `307 Temporary Redirect` directly to the stream URL resolved by `PlaybackService.ResolvePlayback`.
- Keep `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]` on `src/lib.rs`, with zero `.unwrap()` or `.expect()` in production paths.
- Load optional service API tokens strictly from `file://` paths via `suyori_plugin_sdk::read_secret_file` and `SecretString`; never log secret or client bearer tokens.
- Keep `reqwest` (dev-dependencies) strictly on `rustls` with zero OpenSSL dependencies.

## Validation
Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`, and `cargo-deny check`. Sign commits with `git commit -S`.
