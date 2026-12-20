# Suyori Jellyfin compatibility bridge

This optional service lets Jellyfin-compatible clients browse one Suyori profile and play videos directly from the source chosen by [Core](https://github.com/suyori-project/core). The bridge uses the [Public ConnectRPC API](https://github.com/suyori-project/contracts) and has no database. Players follow HTTP 307 redirects for video bytes.

**Pre-alpha.** The supported surface covers direct playback, library browsing, artwork, external text subtitles and progress. The [compatibility issue](https://github.com/suyori-project/bridge-jellyfin/issues/1) tracks end-to-end validation. Device-specific behavior in Kodi, Infuse and other players remains unverified. Clients that require password accounts, automatic token refresh, transcoding or a full Jellyfin server may be incompatible.

## Connect a player

1. Use the HTTPS address of the bridge as the Jellyfin server. Loopback HTTP is suitable for local testing.
2. Enter `default` or your Suyori profile UUID as the username. Enter a current Suyori **access token** as the password. Never use your identity provider password, refresh token or a server credential. Only use trusted clients that protect stored credentials.
3. Open Anime, Shows or Movies. Each folder contains entries already in that profile's library. Choose a title or episode and a direct-play source.

Core verifies the access token and returns the caller's profiles. The bridge resolves `default` to the caller's actual default UUID. The returned Jellyfin access ticket works only while that Core session and profile remain valid. Sign in again when it expires. Logging out via the bridge ends the underlying Core session.

## Run the service

Build locally with `cargo build --release --locked` or `docker build -t bridge-jellyfin .`. Place the HTTP listener behind a TLS reverse proxy and restrict direct access to it. Advertise the external HTTPS origin. Disable logging of request targets, headers, bodies and redirect locations at the proxy. Some Jellyfin clients put access tickets in URLs. Ensure players can reach and trust Core's media and artwork destinations and strip bridge authorization headers on cross-origin redirects.

| Setting | Default | Purpose |
| --- | --- | --- |
| `SUYORI_LISTEN_ADDR` | `0.0.0.0:8081` | HTTP bind address |
| `SUYORI_BRIDGE_PUBLIC_URL` | `http://127.0.0.1:8081` | HTTPS origin for discovery and player URLs |
| `SUYORI_CORE_API_URL` | `http://127.0.0.1:8080` | Core Public API origin |
| `SUYORI_CORE_CA_FILE` | Standard trust roots | `file:///...` path to a PEM bundle used exclusively to verify Core |
| `SUYORI_JELLYFIN_KEY_FILE` | Random per process | `file:///...` path to a standard base64-encoded 32-byte random ticket key |
| `SUYORI_BRIDGE_SERVER_ID` | Derived from public origin | Stable Jellyfin server identifier |
| `SUYORI_BRIDGE_SERVER_NAME` | `Suyori` | Discovery display name |
| `SUYORI_CORE_TIMEOUT_SECS` | `15` | Per-RPC deadline from 1 to 300 seconds |

Both origins require HTTPS outside literal loopback IP addresses. Mount files read-only for the runtime user (UID 65532 in the image). Share the same key and origins across replicas to preserve tickets after a restart. Rotation invalidates existing tickets. Neither a shared user token nor a default profile setting is used.

`GET /healthz` checks Core's public authentication discovery RPC. It returns 503 when Core is unreachable or TLS verification fails.

## Client API

Use `POST /Users/AuthenticateByName` with JSON fields `Username` and `Pw`. Send the resulting `AccessToken` using `Authorization: MediaBrowser Token="…"` or `X-Emby-Token`. The bridge accepts `ApiKey` or `api_key` URL parameters for clients that require them. A Core token is accepted only at login or in an `Authorization: Bearer` header. Every protected request checks the active Core session. Responses are private and carry `Cache-Control: no-store`.

| Client operation | Routes and limits |
| --- | --- |
| Discover and sign in | `/System/Info/Public`, `/Users/Public` (empty list), `/Users/AuthenticateByName`, `/Users/Me`, `/Sessions/Logout` |
| Browse | `/UserViews`, `/Items`, `/Items/{id}`, `/UserItems/Resume` and corresponding `/Users/{id}/…` routes. Use `ParentId`, `StartIndex`, `Limit` and `SearchTerm`. Search stays within the library. Lists default to 1,000 results and cap at 5,000 per response. The bridge scans up to 50,000 owned entries using Core cursors. |
| Series | `/Shows/{id}/Seasons`, `/Shows/{id}/Episodes?SeasonId=…`. Use the returned UUIDs for child items. Anime movies remain under Anime. |
| Artwork | `/Items/{id}/Images` lists available images. Append `/{kind}` or `/{kind}/{index}` for a redirect to the original image. Resizing is unavailable. |
| Select a file | `/Items/{id}/PlaybackInfo` with `IsPlayback=false` reads Core's inventory without starting playback. A client may submit an available file ID as `MediaSourceId` to choose an edition. |
| Play | `GET` or `POST /Items/{id}/PlaybackInfo` opens a session. Use the returned `DirectStreamUrl` or `/Videos/{id}/stream?MediaSourceId=…&PlaySessionId=…`. A bare stream GET opens its own session and returns a stop reference in `X-Suyori-Play-Session-Id`. Bare HEAD checks inventory. |
| Subtitles | `/Videos/{id}/{source}/Subtitles/{index}/Stream.{format}` also accepts `0/Stream.{format}`. Original SRT, WebVTT, ASS and SSA tracks can be fetched or redirected. Format conversion and time offsets are unavailable. |
| Report playback | `POST /Sessions/Playing`, `/Sessions/Playing/Progress` and `/Sessions/Playing/Stopped` use `ItemId`, `PlaySessionId`, `PositionTicks` and, when metadata lacks duration, `RunTimeTicks`. Report stop to release the Core session. |

Treat login, playback and media source tickets as sensitive opaque strings. Each is authenticated and encrypted, with a maximum lifetime of 15 minutes. Stream expiry can shorten the source lifetime. Maximum encoded lengths are 4,608, 1,024 and 3,072 characters respectively. Older clients with fixed-width source IDs may reject them. Playback requires a redirectable HTTP(S) URL with no extra headers. The bridge tells Core that custom headers are unsupported and releases rejected sessions. Missing library projections, unavailable file inventory for a probe or header-dependent streams return HTTP 412.

## Verification

Run `cargo test --workspace --locked` and `python3 -B tests/container.py` on Linux x86-64 with Rust, Python, OpenSSL and Docker. Set `CONTAINER_RUNTIME=podman` for Podman. The second command builds the release image and runs [Jellyfin's Python client](https://github.com/jellyfin/jellyfin-apiclient-python) 1.21.0 against it, using a test-only TLS server implementing the generated Public API. It checks session reuse across a restart, redirects, progress and logout. The test does not decode video or exercise a deployed Core. Cross-service checks belong to the [deployment suite](https://github.com/suyori-project/deploy).

Licensed under [AGPL-3.0-or-later](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md).
