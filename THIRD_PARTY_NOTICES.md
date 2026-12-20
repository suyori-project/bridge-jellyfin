# Third-party notices

The bridge is licensed under `AGPL-3.0-or-later`. The lockfile records the exact Rust dependency versions and sources. The following are the principal direct dependencies.

| Packages | License |
| --- | --- |
| `suyori-contracts`, `suyori-plugin-sdk` | MIT OR Apache-2.0 |
| `axum`, `tokio`, `tracing`, `tracing-subscriber` | MIT |
| `base64`, `http`, `serde`, `serde_json`, `thiserror`, `time`, `url`, `uuid`, `zeroize` | MIT OR Apache-2.0 |
| `aws-lc-rs` | ISC AND (Apache-2.0 OR ISC) |

TLS and authenticated encryption use AWS-LC. See the pinned `aws-lc-sys` package for the bundled ISC, Apache, MIT and BSD notices. Other dependencies include `rustls-webpki` and `untrusted` (ISC), `ring` (Apache-2.0 AND ISC) and `webpki-roots` certificate data (CDLA-Permissive-2.0). The runtime image is based on [Distroless](https://github.com/GoogleContainerTools/distroless) and retains the base image's Debian package notices.

The Rust tests also use `axum-server` (MIT) and `reqwest` (MIT OR Apache-2.0). A separate test image installs [jellyfin-apiclient-python](https://github.com/jellyfin/jellyfin-apiclient-python) (GPL-3.0), `requests` and `websocket-client` (Apache-2.0), `charset-normalizer` and `urllib3` (MIT), `idna` (BSD-3-Clause) and `certifi` (MPL-2.0) from [pinned wheels](tests/requirements.txt). These tools and the test fixtures are excluded from the runtime image.
