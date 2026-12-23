//! Environment configuration and origin validation.

use std::env;
use std::time::Duration;

use http::Uri;
use suyori_plugin_sdk::{SecretString, read_secret_file};
use thiserror::Error;
use url::{Host, Url};

/// Local configuration failure without credentials or endpoint details.
#[derive(Debug, Error)]
pub enum BridgeError {
    /// Expected a valid HTTPS origin, or a loopback IP for local HTTP.
    #[error("expected an HTTPS origin or loopback HTTP origin")]
    Endpoint,
    /// Invalid authorized `/media/` relay base URL.
    #[error("expected an HTTPS or loopback HTTP /media/ relay URL")]
    RelayUrl,
    /// The TLS CA bundle could not be installed.
    #[error("invalid Core TLS trust configuration")]
    Trust,
    /// A private key or trust file was missing or unreadable.
    #[error("expected a readable file:/// mount for {0}")]
    Mount(&'static str),
    /// The configured ticket key has an invalid encoding or size.
    #[error("expected a base64-encoded 32-byte ticket key")]
    TicketKey,
    /// Failed to derive a runtime key.
    #[error("cannot initialize the ticket provider")]
    Provider,
    /// Caller-supplied deadline outside the supported range.
    #[error("SUYORI_CORE_TIMEOUT_SECS must be between 1 and 300")]
    Deadline,
    /// The server identity must be valid.
    #[error("invalid server identity")]
    Identity,
}

/// Standalone or embedded Jellyfin bridge settings.
#[derive(Clone)]
pub struct JellyfinBridgeConfig {
    /// Core Public ConnectRPC API origin.
    pub core_api_url: String,
    /// Optional authorized `/media/` relay base URL (defaults to `{core_api_url}/media/`).
    pub media_relay_url: Option<String>,
    /// URL published in server discovery.
    pub public_base_url: String,
    /// Optional stable server ID. The default derives from the public origin.
    pub server_id: Option<String>,
    /// Display name in Jellyfin clients.
    pub server_name: String,
    /// Optional PEM CA bundle used exclusively for the configured Core origin.
    pub core_ca: Option<SecretString>,
    /// Optional base64-encoded application key for stateless client tickets.
    pub ticket_key: Option<SecretString>,
    /// Per-RPC deadline.
    pub request_timeout: Duration,
}

impl Default for JellyfinBridgeConfig {
    fn default() -> Self {
        Self {
            core_api_url: "http://127.0.0.1:8080".to_owned(),
            media_relay_url: None,
            public_base_url: "http://127.0.0.1:8081".to_owned(),
            server_id: None,
            server_name: "Suyori".to_owned(),
            core_ca: None,
            ticket_key: None,
            request_timeout: Duration::from_secs(15),
        }
    }
}

impl JellyfinBridgeConfig {
    /// Read operator settings. No server-wide user credential is supported.
    pub fn from_env() -> Result<Self, BridgeError> {
        let mut config = Self::default();
        if let Some(url) = setting("SUYORI_CORE_API_URL")? {
            config.core_api_url = url;
        }
        config.media_relay_url = setting("SUYORI_MEDIA_RELAY_URL")?;
        if let Some(url) = setting("SUYORI_BRIDGE_PUBLIC_URL")? {
            config.public_base_url = url;
        }
        config.server_id = setting("SUYORI_BRIDGE_SERVER_ID")?;
        if let Some(name) = setting("SUYORI_BRIDGE_SERVER_NAME")? {
            config.server_name = name;
        }
        config.core_ca = mounted("SUYORI_CORE_CA_FILE")?;
        config.ticket_key = mounted("SUYORI_JELLYFIN_KEY_FILE")?;
        if let Some(raw) = setting("SUYORI_CORE_TIMEOUT_SECS")? {
            config.request_timeout =
                Duration::from_secs(raw.parse().map_err(|_| BridgeError::Deadline)?);
        }
        Ok(config)
    }
}

fn setting(name: &'static str) -> Result<Option<String>, BridgeError> {
    match env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value.trim().to_owned())),
        Err(env::VarError::NotPresent) => Ok(None),
        _ => Err(BridgeError::Identity),
    }
}

fn mounted(name: &'static str) -> Result<Option<SecretString>, BridgeError> {
    let Some(uri) = setting(name)? else {
        return Ok(None);
    };
    if !uri.starts_with("file:///") {
        return Err(BridgeError::Mount(name));
    }
    read_secret_file(&uri)
        .map(Some)
        .map_err(|_| BridgeError::Mount(name))
}

pub(crate) fn origin(raw: &str) -> Result<Uri, BridgeError> {
    let url = Url::parse(raw).map_err(|_| BridgeError::Endpoint)?;
    let local = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return Err(BridgeError::Endpoint);
    }
    url.origin()
        .ascii_serialization()
        .parse()
        .map_err(|_| BridgeError::Endpoint)
}
