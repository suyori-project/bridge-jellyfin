//! A stateless Jellyfin compatibility bridge for the Suyori Public API.
//!
//! Only the authenticated caller's profile is exposed. Playback streams are
//! redirected exclusively to Suyori's authorized `/media/` relay.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod auth;
mod catalog;
mod client;
mod config;
mod dto;
mod error;
mod handlers;
mod ids;
mod playback;
mod relay;
mod tickets;

use std::sync::Arc;

use axum::Router;
pub use config::{BridgeError, JellyfinBridgeConfig};

use client::Api;
use relay::RelayPolicy;
use tickets::Tickets;

struct Bridge {
    api: Api,
    relay: RelayPolicy,
    public_url: String,
    server_name: String,
    server_id: String,
    tickets: Tickets,
}

type Shared = Arc<Bridge>;

/// Build an HTTP router bound exclusively to the configured Public API origin.
pub fn build_router(config: JellyfinBridgeConfig) -> Result<Router, BridgeError> {
    let public_url = config::origin(&config.public_base_url)?.to_string();
    let relay = RelayPolicy::from_config(&config.core_api_url, config.media_relay_url.as_deref())?;
    let api = Api::connect(&config)?;
    let server_id = config
        .server_id
        .unwrap_or_else(|| ids::stable(public_url.as_bytes()).simple().to_string());
    if server_id.trim().is_empty() || config.server_name.trim().is_empty() {
        return Err(BridgeError::Identity);
    }
    let tickets = Tickets::new(
        config.ticket_key.as_ref(),
        &format!("{}|{}|{}", config.core_api_url, public_url, server_id),
    )?;
    Ok(handlers::routes(Arc::new(Bridge {
        api,
        relay,
        public_url: public_url.trim_end_matches('/').to_owned(),
        server_name: config.server_name,
        server_id,
        tickets,
    })))
}
