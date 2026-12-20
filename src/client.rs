//! Typed public ConnectRPC calls. Only authenticated clones carry a bearer.

use std::sync::Arc;

use http::{HeaderMap, HeaderValue, header::AUTHORIZATION};
use suyori_contracts::connectrpc::{
    Protocol,
    client::{ClientConfig, HttpClient},
};
use suyori_contracts::suyori::api::v1::*;
use suyori_plugin_sdk::{SecretString, build_http_client, build_http_client_with_tls, rustls};

use crate::config::origin;
use crate::error::Failure;
use crate::{BridgeError, JellyfinBridgeConfig};

#[derive(Clone)]
pub(crate) struct Api {
    transport: HttpClient,
    config: ClientConfig,
}

fn trusted_client(ca: &SecretString) -> Result<HttpClient, BridgeError> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    let mut roots = rustls::RootCertStore::empty();
    for entry in CertificateDer::pem_slice_iter(ca.expose().as_bytes()) {
        roots
            .add(entry.map_err(|_| BridgeError::Trust)?)
            .map_err(|_| BridgeError::Trust)?;
    }
    if roots.is_empty() {
        return Err(BridgeError::Trust);
    }
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| BridgeError::Trust)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(build_http_client_with_tls(Arc::new(tls)))
}

macro_rules! call {
    ($service:ident,$method:ident,$request:ident,$response:ident) => {
        pub(crate) async fn $method(&self, request: $request) -> Result<$response, Failure> {
            let client = $service::new(self.transport.clone(), self.config.clone());
            Ok(client
                .$method(request)
                .await?
                .into_view()
                .to_owned_message())
        }
    };
}

impl Api {
    pub(crate) fn connect(settings: &JellyfinBridgeConfig) -> Result<Self, BridgeError> {
        let uri = origin(&settings.core_api_url)?;
        if !(1..=300).contains(&settings.request_timeout.as_secs()) {
            return Err(BridgeError::Deadline);
        }
        let transport = match &settings.core_ca {
            Some(ca) if uri.scheme_str() == Some("https") => trusted_client(ca)?,
            Some(_) => return Err(BridgeError::Trust),
            None => build_http_client(&uri).map_err(|_| BridgeError::Trust)?,
        };
        let config = ClientConfig::new(uri)
            .with_protocol(Protocol::Connect)
            .with_default_timeout(settings.request_timeout);
        Ok(Self { transport, config })
    }

    pub(crate) fn authenticated(&self, token: &str) -> Result<Self, Failure> {
        if token.is_empty() || token.len() > 3072 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Failure::Unauthorized);
        }
        let mut value =
            HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| Failure::Unauthorized)?;
        value.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, value);
        Ok(Self {
            transport: self.transport.clone(),
            config: self.config.clone().with_default_headers(headers),
        })
    }

    pub(crate) async fn healthy(&self) -> bool {
        AuthServiceClient::new(self.transport.clone(), self.config.clone())
            .list_auth_providers(ListAuthProvidersRequest::default())
            .await
            .is_ok()
    }

    call!(
        ProfileServiceClient,
        list_profiles,
        ListProfilesRequest,
        ListProfilesResponse
    );
    call!(AuthServiceClient, logout, LogoutRequest, LogoutResponse);
    call!(
        LibraryServiceClient,
        list_library_entries,
        ListLibraryEntriesRequest,
        ListLibraryEntriesResponse
    );
    call!(
        MediaServiceClient,
        get_media,
        GetMediaRequest,
        GetMediaResponse
    );
    call!(
        ViewServiceClient,
        get_layout,
        GetLayoutRequest,
        GetLayoutResponse
    );
    call!(
        PlaybackServiceClient,
        resolve_playback,
        ResolvePlaybackRequest,
        ResolvePlaybackResponse
    );
    call!(
        PlaybackServiceClient,
        report_playback_progress,
        ReportPlaybackProgressRequest,
        ReportPlaybackProgressResponse
    );
    call!(
        PlaybackServiceClient,
        stop_playback_session,
        StopPlaybackSessionRequest,
        StopPlaybackSessionResponse
    );
    call!(
        PlaybackServiceClient,
        fetch_subtitle,
        FetchSubtitleRequest,
        FetchSubtitleResponse
    );
}
