# Suyori Jellyfin Compatibility Bridge

> **Status:** Pre-alpha compatibility shim — paused pending Milestone 1. Tested only against mocked backends; not yet compatible with real Jellyfin clients (missing auth, images, seasons/episodes, subtitle delivery, UUID profile defaults, upstream header handling on 307 redirects, and TLS to `core`). See [issue #1](https://github.com/suyori-project/bridge-jellyfin/issues/1) and the [Suyori Roadmap](https://github.com/orgs/suyori-project/projects/1).

Optional stateless Jellyfin-compatible HTTP bridge for [Suyori](https://github.com/suyori-project), licensed under `AGPL-3.0-or-later`.

`suyori-bridge-jellyfin` allows existing Jellyfin-compatible players (such as Infuse or Kodi) to browse Suyori's `Anime`, `Shows`, and `Movies` libraries, inspect playback sources, stream directly from resolved URLs, and report playback progress without adding legacy protocol handling to `suyori-core`.

## Architecture

- **Stateless Public API consumer:** Communicates exclusively with `suyori-core` over the `suyori.api.v1.*` ConnectRPC Public API (`MediaService`, `LibraryService`, `ViewService`, `PlaybackService`). Holds no database credentials and has zero PostgreSQL dependencies.
- **Direct-play HTTP 307 redirects:** `GET /Videos/{item_id}/stream` resolves playback via `PlaybackService.ResolvePlayback` and returns HTTP `307 Temporary Redirect` directly to the stream or CDN URL with zero media proxying.

## Implemented Endpoints

- `GET /System/Info/Public` — Bridge server identification JSON
- `GET /Users/{user_id}/Views` — Maps Suyori's three domains (`Anime`, `Shows`, `Movies`) to Jellyfin collection folders
- `GET /Users/{user_id}/Items` — Lists domain libraries, canonical series/movies, episodes, search results, and layout shelves via `MediaService`, `LibraryService`, and `ViewService`
- `GET` / `POST /Items/{item_id}/PlaybackInfo` — Resolves direct-play stream and subtitle descriptors via `PlaybackService.ResolvePlayback`
- `GET` / `HEAD /Videos/{item_id}/stream` — Issues HTTP `307 Temporary Redirect` to the resolved stream URL
- `POST /Sessions/Playing/Progress` — Converts Jellyfin playback ticks into seconds and forwards progress to `PlaybackService.ReportPlaybackProgress`

## Configuration

| Environment Variable | Required | Default | Description |
| --- | --- | --- | --- |
| `SUYORI_LISTEN_ADDR` | No | `0.0.0.0:8081` | HTTP listen address for Jellyfin clients |
| `SUYORI_CORE_API_URL` | No | `http://127.0.0.1:8080` | Suyori core ConnectRPC Public API base URL |
| `SUYORI_API_TOKEN_FILE` | No | — | Optional `file://` path to a default bearer token for `suyori-core` |
| `SUYORI_DEFAULT_PROFILE_ID` | No | `default` | Fallback profile ID when not supplied by the client |
| `SUYORI_BRIDGE_SERVER_ID` | No | `suyori-bridge-jellyfin` | Stable Jellyfin `ServerId` advertised to clients |
| `SUYORI_BRIDGE_SERVER_NAME` | No | `Suyori` | Display name advertised in `/System/Info/Public` |
| `SUYORI_CORE_TIMEOUT_SECS` | No | `15` | Per-RPC timeout in seconds when calling `suyori-core` |

## Related Documentation

- Architecture and stateless bridges: [`suyori-project/docs`](https://github.com/suyori-project/docs)
- Public API wire contracts (`public.proto`): [`suyori-project/contracts`](https://github.com/suyori-project/contracts)
- Contribution guidelines: [`CONTRIBUTING.md`](https://github.com/suyori-project/.github/blob/main/CONTRIBUTING.md)

## Building and Testing

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
```
