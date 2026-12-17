//! Stateless Jellyfin-compatible HTTP bridge for Suyori.
//!
//! Consumes **only** `suyori-contracts` Public ConnectRPC API (`suyori.api.v1.*`)
//! with zero PostgreSQL dependencies and issues HTTP `307 Temporary Redirect`
//! directly to resolved media stream URLs without proxying media bytes.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod client;
pub mod dto;
pub mod handlers;

use std::time::Duration;

use axum::Router;
use suyori_plugin_sdk::{SdkError, SecretString, read_secret_file};
use thiserror::Error;

pub use client::SuyoriPublicClient;
pub use handlers::build_app;

/// Default Suyori core Public ConnectRPC API URL.
pub const DEFAULT_CORE_API_URL: &str = "http://127.0.0.1:8080";

/// Default public base URL advertised in `/System/Info/Public`.
pub const DEFAULT_PUBLIC_BASE_URL: &str = "http://127.0.0.1:8081";

/// Default stable Jellyfin server identifier.
pub const DEFAULT_SERVER_ID: &str = "suyori-bridge-jellyfin";

/// Default server display name advertised in `/System/Info/Public`.
pub const DEFAULT_SERVER_NAME: &str = "Suyori";

/// Default fallback profile ID when omitted by a Jellyfin client.
pub const DEFAULT_PROFILE_ID: &str = "default";

/// Default upstream ConnectRPC timeout in seconds.
pub const DEFAULT_CORE_TIMEOUT_SECS: u64 = 15;

/// Errors returned while loading configuration or building the Jellyfin bridge.
#[derive(Debug, Error)]
pub enum BridgeError {
    /// Failed reading a `file://` authentication secret.
    #[error("secret load error: {0}")]
    Secret(#[from] SdkError),

    /// Invalid configuration value.
    #[error("invalid configuration: {0}")]
    Config(String),
}

/// Runtime configuration for `suyori-bridge-jellyfin`.
#[derive(Debug, Clone)]
pub struct JellyfinBridgeConfig {
    /// Base URL of Suyori core's Public ConnectRPC API (`SUYORI_CORE_API_URL`).
    pub core_api_url: String,
    /// Public address advertised in `/System/Info/Public` (`SUYORI_BRIDGE_PUBLIC_URL`).
    pub public_base_url: String,
    /// Stable Jellyfin server identifier (`SUYORI_BRIDGE_SERVER_ID`).
    pub server_id: String,
    /// Human-readable server name (`SUYORI_BRIDGE_SERVER_NAME`).
    pub server_name: String,
    /// Fallback profile ID (`SUYORI_DEFAULT_PROFILE_ID`).
    pub default_profile_id: String,
    /// Optional default bearer token loaded strictly from a `file://` path.
    pub bearer_token: Option<SecretString>,
    /// Upstream ConnectRPC call timeout.
    pub request_timeout: Duration,
}

impl Default for JellyfinBridgeConfig {
    fn default() -> Self {
        Self {
            core_api_url: DEFAULT_CORE_API_URL.to_owned(),
            public_base_url: DEFAULT_PUBLIC_BASE_URL.to_owned(),
            server_id: DEFAULT_SERVER_ID.to_owned(),
            server_name: DEFAULT_SERVER_NAME.to_owned(),
            default_profile_id: DEFAULT_PROFILE_ID.to_owned(),
            bearer_token: None,
            request_timeout: Duration::from_secs(DEFAULT_CORE_TIMEOUT_SECS),
        }
    }
}

impl JellyfinBridgeConfig {
    /// Load configuration from environment variables.
    ///
    /// Optional service tokens are loaded exclusively from `file://` paths via
    /// [`suyori_plugin_sdk::read_secret_file`].
    pub fn from_env() -> Result<Self, BridgeError> {
        let mut cfg = Self::default();

        if let Ok(url) = std::env::var("SUYORI_CORE_API_URL") {
            let trimmed = url.trim().trim_end_matches('/');
            client::parse_base_uri(trimmed)?;
            cfg.core_api_url = trimmed.to_owned();
        }

        if let Ok(url) = std::env::var("SUYORI_BRIDGE_PUBLIC_URL") {
            let trimmed = url.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                cfg.public_base_url = trimmed.to_owned();
            }
        }

        if let Ok(id) = std::env::var("SUYORI_BRIDGE_SERVER_ID") {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                cfg.server_id = trimmed.to_owned();
            }
        }

        if let Ok(name) = std::env::var("SUYORI_BRIDGE_SERVER_NAME") {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                cfg.server_name = trimmed.to_owned();
            }
        }

        if let Ok(profile) = std::env::var("SUYORI_DEFAULT_PROFILE_ID") {
            let trimmed = profile.trim();
            if !trimmed.is_empty() {
                cfg.default_profile_id = trimmed.to_owned();
            }
        }

        if let Ok(raw_timeout) = std::env::var("SUYORI_CORE_TIMEOUT_SECS") {
            let secs: u64 = raw_timeout.trim().parse().map_err(|_| {
                BridgeError::Config("SUYORI_CORE_TIMEOUT_SECS must be a positive integer".into())
            })?;
            if secs == 0 {
                return Err(BridgeError::Config(
                    "SUYORI_CORE_TIMEOUT_SECS must be at least 1".into(),
                ));
            }
            cfg.request_timeout = Duration::from_secs(secs);
        }

        if let Ok(token_uri) = std::env::var("SUYORI_API_TOKEN_FILE") {
            if !token_uri.starts_with("file://") {
                return Err(BridgeError::Config(
                    "SUYORI_API_TOKEN_FILE must be a file:// secret path".into(),
                ));
            }
            cfg.bearer_token = Some(read_secret_file(&token_uri)?);
        }

        Ok(cfg)
    }
}

/// Build an [`axum::Router`] connected to Suyori core over plaintext HTTP ConnectRPC.
pub fn build_router(config: JellyfinBridgeConfig) -> Result<Router, BridgeError> {
    let client = SuyoriPublicClient::connect_plaintext(
        &config.core_api_url,
        config.bearer_token.as_ref(),
        config.request_timeout,
    )?;
    Ok(build_app(client, config))
}
