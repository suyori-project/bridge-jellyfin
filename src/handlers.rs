//! Axum HTTP handlers translating Jellyfin client calls into `suyori.api.v1.*` ConnectRPC RPCs.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, LOCATION};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use suyori_contracts::buffa::{EnumValue, MessageField};
use suyori_contracts::connectrpc::client::ClientTransport;
use suyori_contracts::connectrpc::{ConnectError, ErrorCode};
use suyori_contracts::suyori::api::v1::{
    GetLayoutRequest, GetMediaRequest, LibraryEntry, ListLibraryEntriesRequest,
    ReportPlaybackProgressRequest, ResolvePlaybackRequest, SearchMediaRequest,
};
use suyori_contracts::suyori::common::v1::{
    ClientCapabilities, HdrProfile, PageRequest, WatchStatus,
};
use url::Url;

use crate::JellyfinBridgeConfig;
use crate::client::SuyoriPublicClient;
use crate::dto::{
    BaseItemDto, PlaybackProgressPayload, PublicSystemInfo, QueryResult, canonical_media_to_dto,
    domain_views, episode_to_dto, library_entry_fallback_dto, parse_domain_view_id, parse_item_id,
    pick_localized, resolve_playback_to_info, ticks_to_seconds,
};

const DEFAULT_PAGE_LIMIT: u32 = 50;
const MAX_PAGE_LIMIT: u32 = 200;

/// Shared state mounted on the Axum Jellyfin bridge router.
#[derive(Clone)]
pub(crate) struct BridgeState<T> {
    pub(crate) client: SuyoriPublicClient<T>,
    pub(crate) config: Arc<JellyfinBridgeConfig>,
}

/// Assemble an [`axum::Router`] implementing the stateless Jellyfin HTTP bridge endpoints.
pub fn build_app<T>(client: SuyoriPublicClient<T>, config: JellyfinBridgeConfig) -> Router
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let state = BridgeState {
        client,
        config: Arc::new(config),
    };

    Router::new()
        .route("/healthz", get(healthz))
        .route("/System/Info/Public", get(system_info_public::<T>))
        .route("/system/info/public", get(system_info_public::<T>))
        .route("/Users/{user_id}/Views", get(user_views::<T>))
        .route("/Users/{user_id}/Items", get(user_items::<T>))
        .route("/Users/{user_id}/Items/Resume", get(user_items_resume::<T>))
        .route(
            "/Items/{item_id}/PlaybackInfo",
            get(item_playback_info::<T>).post(item_playback_info::<T>),
        )
        .route(
            "/Videos/{item_id}/stream",
            get(video_stream_redirect::<T>).head(video_stream_redirect::<T>),
        )
        .route(
            "/Videos/{item_id}/stream.{ext}",
            get(video_stream_redirect_ext::<T>).head(video_stream_redirect_ext::<T>),
        )
        .route(
            "/Sessions/Playing/Progress",
            post(session_playing_progress::<T>),
        )
        .route(
            "/Sessions/Playing/Stopped",
            post(session_playing_progress::<T>),
        )
        .with_state(state)
}

async fn healthz() -> StatusCode {
    StatusCode::OK
}

async fn system_info_public<T>(State(state): State<BridgeState<T>>) -> Json<PublicSystemInfo> {
    Json(PublicSystemInfo {
        local_address: state.config.public_base_url.clone(),
        server_name: state.config.server_name.clone(),
        version: "10.9.0".to_owned(),
        product_name: "Suyori Jellyfin Bridge".to_owned(),
        operating_system: "Linux".to_owned(),
        id: state.config.server_id.clone(),
        startup_wizard_completed: true,
    })
}

async fn user_views<T>(
    State(state): State<BridgeState<T>>,
    Path(_user_id): Path<String>,
) -> Json<QueryResult<BaseItemDto>> {
    let items = domain_views(&state.config.server_id);
    let total = items.len();
    Json(QueryResult {
        items,
        total_record_count: total,
        start_index: 0,
    })
}

#[derive(Debug, Default, Deserialize)]
struct UserItemsQuery {
    #[serde(default, rename = "ParentId", alias = "parentId", alias = "parent_id")]
    parent_id: Option<String>,
    #[serde(
        default,
        rename = "SearchTerm",
        alias = "searchTerm",
        alias = "search_term"
    )]
    search_term: Option<String>,
    #[serde(
        default,
        rename = "IncludeItemTypes",
        alias = "includeItemTypes",
        alias = "include_item_types"
    )]
    include_item_types: Option<String>,
    #[serde(default, rename = "Filters", alias = "filters")]
    filters: Option<String>,
    #[serde(default, rename = "Placement", alias = "placement")]
    placement: Option<String>,
    #[serde(
        default,
        rename = "StartIndex",
        alias = "startIndex",
        alias = "start_index"
    )]
    start_index: Option<usize>,
    #[serde(default, rename = "Limit", alias = "limit")]
    limit: Option<u32>,
    #[serde(default, rename = "api_key", alias = "ApiKey")]
    api_key: Option<String>,
}

async fn user_items_resume<T>(
    State(state): State<BridgeState<T>>,
    Path(user_id): Path<String>,
    headers: HeaderMap,
    Query(mut query): Query<UserItemsQuery>,
) -> Result<Json<QueryResult<BaseItemDto>>, HttpApiError>
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    if query.placement.is_none() {
        query.placement = Some("home".to_owned());
    }
    user_items(State(state), Path(user_id), headers, Query(query)).await
}

async fn user_items<T>(
    State(state): State<BridgeState<T>>,
    Path(user_id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<UserItemsQuery>,
) -> Result<Json<QueryResult<BaseItemDto>>, HttpApiError>
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let client = client_for_request(&state.client, &headers, query.api_key.as_deref())?;
    let profile_id = resolve_profile_id(Some(&user_id), &state.config.default_profile_id);
    let page_size = query
        .limit
        .unwrap_or(DEFAULT_PAGE_LIMIT)
        .clamp(1, MAX_PAGE_LIMIT);
    let start_index = query.start_index.unwrap_or(0);
    let server_id = state.config.server_id.as_str();

    let mut items: Vec<BaseItemDto> = if let Some(term) = query
        .search_term
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let domain = query
            .parent_id
            .as_deref()
            .and_then(parse_domain_view_id)
            .map(EnumValue::from);
        let resp = client
            .search_media(SearchMediaRequest {
                profile_id,
                domain,
                query: term.to_owned(),
                page: MessageField::some(PageRequest {
                    page_size,
                    page_token: String::new(),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .map_err(HttpApiError::from_connect)?;

        resp.items
            .iter()
            .map(|m| canonical_media_to_dto(m, None, server_id))
            .collect()
    } else if let Some(placement) = resolve_layout_placement(&query) {
        let resp = client
            .get_layout(GetLayoutRequest {
                profile_id,
                placement,
                items_per_shelf: page_size,
                ..Default::default()
            })
            .await
            .map_err(HttpApiError::from_connect)?;

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for shelf in &resp.shelves {
            for media in &shelf.items {
                let id = media
                    .r#ref
                    .as_option()
                    .map(|r| r.canonical_id.as_str())
                    .unwrap_or_default();
                if id.is_empty() || seen.insert(id.to_owned()) {
                    out.push(canonical_media_to_dto(media, None, server_id));
                }
            }
        }
        out
    } else if let Some(parent_id) = query
        .parent_id
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty() && parse_domain_view_id(p).is_none())
    {
        let resp = client
            .get_media(GetMediaRequest {
                profile_id,
                canonical_media_id: parent_id.to_owned(),
                ..Default::default()
            })
            .await
            .map_err(HttpApiError::from_connect)?;

        let media = resp.media.as_option();
        let series_name = media
            .and_then(|m| m.metadata.as_option())
            .and_then(|meta| pick_localized(&meta.titles))
            .unwrap_or_else(|| parent_id.to_owned());
        let watched_ids: Vec<String> = media
            .and_then(|m| m.profile_entry.as_option())
            .map(|e| e.watched_episode_ids.clone())
            .unwrap_or_default();

        if resp.episodes.is_empty() {
            media
                .map(|m| vec![canonical_media_to_dto(m, None, server_id)])
                .unwrap_or_default()
        } else {
            resp.episodes
                .iter()
                .map(|ep| episode_to_dto(parent_id, &series_name, ep, &watched_ids, server_id))
                .collect()
        }
    } else {
        let domain = query
            .parent_id
            .as_deref()
            .and_then(parse_domain_view_id)
            .map(EnumValue::from);
        let statuses = parse_status_filters(query.filters.as_deref());

        let lib_resp = client
            .list_library_entries(ListLibraryEntriesRequest {
                profile_id: profile_id.clone(),
                domain,
                statuses,
                page: MessageField::some(PageRequest {
                    page_size,
                    page_token: String::new(),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .map_err(HttpApiError::from_connect)?;

        let search_resp = client
            .search_media(SearchMediaRequest {
                profile_id: profile_id.clone(),
                domain,
                query: String::new(),
                page: MessageField::some(PageRequest {
                    page_size,
                    page_token: String::new(),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .map_err(HttpApiError::from_connect)?;

        let mut lib_by_id: HashMap<String, &LibraryEntry> = HashMap::new();
        for entry in &lib_resp.entries {
            if let Some(cref) = entry.media.as_option()
                && !cref.canonical_id.is_empty()
            {
                lib_by_id.insert(cref.canonical_id.clone(), entry);
            }
        }

        let mut seen = HashSet::new();
        let mut combined = Vec::new();
        for media in &search_resp.items {
            let cid = media
                .r#ref
                .as_option()
                .map(|r| r.canonical_id.clone())
                .unwrap_or_default();
            let entry_override = lib_by_id.get(&cid).copied();
            if !cid.is_empty() {
                seen.insert(cid);
            }
            combined.push(canonical_media_to_dto(media, entry_override, server_id));
        }

        for entry in &lib_resp.entries {
            let cid = entry
                .media
                .as_option()
                .map(|r| r.canonical_id.clone())
                .unwrap_or_default();
            if cid.is_empty() || seen.contains(&cid) {
                continue;
            }
            seen.insert(cid.clone());
            match client
                .get_media(GetMediaRequest {
                    profile_id: profile_id.clone(),
                    canonical_media_id: cid,
                    ..Default::default()
                })
                .await
            {
                Ok(resp) => {
                    if let Some(media) = resp.media.as_option() {
                        combined.push(canonical_media_to_dto(media, Some(entry), server_id));
                    } else {
                        combined.push(library_entry_fallback_dto(entry, server_id));
                    }
                }
                Err(_) => combined.push(library_entry_fallback_dto(entry, server_id)),
            }
        }

        combined
    };

    if let Some(types_filter) = query.include_item_types.as_deref() {
        let allowed: Vec<&str> = types_filter
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !allowed.is_empty() {
            items.retain(|item| {
                allowed
                    .iter()
                    .any(|ty| item.item_type.eq_ignore_ascii_case(ty))
            });
        }
    }

    let total_record_count = items.len();
    let paged: Vec<BaseItemDto> = items
        .into_iter()
        .skip(start_index)
        .take(page_size as usize)
        .collect();

    Ok(Json(QueryResult {
        items: paged,
        total_record_count,
        start_index,
    }))
}

#[derive(Debug, Default, Deserialize)]
struct PlaybackQuery {
    #[serde(default, rename = "UserId", alias = "userId", alias = "user_id")]
    user_id: Option<String>,
    #[serde(
        default,
        rename = "EpisodeId",
        alias = "episodeId",
        alias = "episode_id"
    )]
    episode_id: Option<String>,
    #[serde(default, rename = "api_key", alias = "ApiKey")]
    api_key: Option<String>,
}

async fn item_playback_info<T>(
    State(state): State<BridgeState<T>>,
    Path(item_id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<PlaybackQuery>,
) -> Result<Json<crate::dto::PlaybackInfoResponse>, HttpApiError>
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let client = client_for_request(&state.client, &headers, query.api_key.as_deref())?;
    let profile_id = resolve_profile_id(query.user_id.as_deref(), &state.config.default_profile_id);
    let (canonical_media_id, parsed_ep) = parse_item_id(&item_id);
    let canonical_episode_id = query
        .episode_id
        .filter(|s| !s.trim().is_empty())
        .or(parsed_ep);

    let resolved = client
        .resolve_playback(ResolvePlaybackRequest {
            profile_id,
            canonical_media_id,
            canonical_episode_id,
            client: MessageField::some(jellyfin_bridge_client_capabilities()),
            preferred_option_id: None,
            ..Default::default()
        })
        .await
        .map_err(HttpApiError::from_connect)?;

    let info = resolve_playback_to_info(&item_id, &resolved).ok_or_else(|| {
        HttpApiError::new(
            StatusCode::BAD_GATEWAY,
            "core returned playback resolution without primary stream descriptor",
        )
    })?;

    Ok(Json(info))
}

async fn video_stream_redirect_ext<T>(
    State(state): State<BridgeState<T>>,
    Path((item_id, _ext)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<PlaybackQuery>,
) -> Result<Response, HttpApiError>
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    video_stream_redirect(State(state), Path(item_id), headers, Query(query)).await
}

async fn video_stream_redirect<T>(
    State(state): State<BridgeState<T>>,
    Path(item_id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<PlaybackQuery>,
) -> Result<Response, HttpApiError>
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let client = client_for_request(&state.client, &headers, query.api_key.as_deref())?;
    let profile_id = resolve_profile_id(query.user_id.as_deref(), &state.config.default_profile_id);
    let (canonical_media_id, parsed_ep) = parse_item_id(&item_id);
    let canonical_episode_id = query
        .episode_id
        .filter(|s| !s.trim().is_empty())
        .or(parsed_ep);

    let resolved = client
        .resolve_playback(ResolvePlaybackRequest {
            profile_id,
            canonical_media_id,
            canonical_episode_id,
            client: MessageField::some(jellyfin_bridge_client_capabilities()),
            preferred_option_id: None,
            ..Default::default()
        })
        .await
        .map_err(HttpApiError::from_connect)?;

    let stream = resolved.primary_stream.as_option().ok_or_else(|| {
        HttpApiError::new(
            StatusCode::BAD_GATEWAY,
            "core returned playback resolution without primary stream descriptor",
        )
    })?;

    let redirect_target = validate_redirect_url(&stream.stream_url)?;
    let location = HeaderValue::from_str(&redirect_target).map_err(|_| {
        HttpApiError::new(
            StatusCode::BAD_GATEWAY,
            "resolved stream URL contains invalid HTTP header bytes",
        )
    })?;

    let mut resp = StatusCode::TEMPORARY_REDIRECT.into_response();
    resp.headers_mut().insert(LOCATION, location);
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

#[derive(Debug, Default, Deserialize)]
struct ProgressQuery {
    #[serde(default, rename = "UserId", alias = "userId", alias = "user_id")]
    user_id: Option<String>,
    #[serde(default, rename = "api_key", alias = "ApiKey")]
    api_key: Option<String>,
}

async fn session_playing_progress<T>(
    State(state): State<BridgeState<T>>,
    headers: HeaderMap,
    Query(query): Query<ProgressQuery>,
    Json(payload): Json<PlaybackProgressPayload>,
) -> Result<StatusCode, HttpApiError>
where
    T: ClientTransport + Clone + Send + Sync + 'static,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    if payload.item_id.trim().is_empty() {
        return Err(HttpApiError::new(
            StatusCode::BAD_REQUEST,
            "ItemId is required",
        ));
    }

    let client = client_for_request(&state.client, &headers, query.api_key.as_deref())?;
    let profile_id = resolve_profile_id(
        payload.user_id.as_deref().or(query.user_id.as_deref()),
        &state.config.default_profile_id,
    );
    let (canonical_media_id, parsed_ep) = parse_item_id(&payload.item_id);
    let canonical_episode_id = payload
        .episode_id
        .filter(|s| !s.trim().is_empty())
        .or(parsed_ep);

    let position_seconds = payload.position_ticks.map(ticks_to_seconds).unwrap_or(0.0);
    let duration_seconds = payload.run_time_ticks.map(ticks_to_seconds).unwrap_or(0.0);

    client
        .report_playback_progress(ReportPlaybackProgressRequest {
            profile_id,
            canonical_media_id,
            canonical_episode_id,
            position_seconds,
            duration_seconds,
            paused: payload.is_paused,
            playback_session_id: payload.play_session_id.unwrap_or_default(),
            ..Default::default()
        })
        .await
        .map_err(HttpApiError::from_connect)?;

    Ok(StatusCode::NO_CONTENT)
}

fn resolve_profile_id(candidate: Option<&str>, fallback: &str) -> String {
    candidate
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

fn resolve_layout_placement(query: &UserItemsQuery) -> Option<String> {
    if let Some(p) = query
        .placement
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(p.to_owned());
    }
    if let Some(filters) = query.filters.as_deref()
        && filters
            .split(',')
            .any(|f| f.trim().eq_ignore_ascii_case("IsResumable"))
    {
        return Some("home".to_owned());
    }
    None
}

fn parse_status_filters(filters: Option<&str>) -> Vec<EnumValue<WatchStatus>> {
    let Some(raw) = filters else {
        return Vec::new();
    };
    let mut statuses = Vec::new();
    for tok in raw.split(',').map(str::trim) {
        if tok.eq_ignore_ascii_case("IsPlayed") {
            statuses.push(EnumValue::from(WatchStatus::WATCH_STATUS_COMPLETED));
        } else if tok.eq_ignore_ascii_case("IsUnplayed") {
            statuses.push(EnumValue::from(WatchStatus::WATCH_STATUS_WATCHING));
            statuses.push(EnumValue::from(WatchStatus::WATCH_STATUS_PLAN_TO_WATCH));
        }
    }
    statuses
}

fn jellyfin_bridge_client_capabilities() -> ClientCapabilities {
    ClientCapabilities {
        client_id: "bridge-jellyfin".to_owned(),
        platform: "jellyfin-bridge".to_owned(),
        player_engine: "external".to_owned(),
        direct_containers: vec!["mkv".into(), "mp4".into(), "webm".into()],
        video_codecs: vec!["h264".into(), "hevc".into(), "av1".into()],
        audio_codecs: vec![
            "aac".into(),
            "flac".into(),
            "opus".into(),
            "eac3".into(),
            "ac3".into(),
            "truehd".into(),
            "dts-hd".into(),
        ],
        subtitle_formats: vec!["ass".into(), "srt".into(), "webvtt".into(), "pgs".into()],
        hdr_profiles: vec![
            EnumValue::from(HdrProfile::HDR_PROFILE_SDR),
            EnumValue::from(HdrProfile::HDR_PROFILE_HDR10),
            EnumValue::from(HdrProfile::HDR_PROFILE_HDR10_PLUS),
            EnumValue::from(HdrProfile::HDR_PROFILE_DOLBY_VISION),
            EnumValue::from(HdrProfile::HDR_PROFILE_HLG),
        ],
        max_height: 2160,
        max_audio_channels: 8,
        supports_embedded_fonts: true,
        supports_chapters: true,
        supports_direct_redirect: true,
        ..Default::default()
    }
}

fn client_for_request<T>(
    base: &SuyoriPublicClient<T>,
    headers: &HeaderMap,
    api_key: Option<&str>,
) -> Result<SuyoriPublicClient<T>, HttpApiError>
where
    T: ClientTransport + Clone,
    <T::ResponseBody as suyori_contracts::connectrpc::http_body::Body>::Error:
        Into<Box<dyn std::error::Error + Send + Sync>>,
{
    if let Some(token) = extract_jellyfin_token(headers, api_key) {
        return base
            .with_bearer_token(&token)
            .map_err(|_| HttpApiError::new(StatusCode::BAD_REQUEST, "invalid auth token header"));
    }
    Ok(base.clone())
}

fn extract_jellyfin_token(headers: &HeaderMap, api_key: Option<&str>) -> Option<String> {
    for header_name in ["x-emby-token", "x-mediabrowser-token"] {
        if let Some(val) = headers
            .get(header_name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(val.to_owned());
        }
    }

    if let Some(auth) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        let trimmed = auth.trim();
        if let Some(bearer) = trimmed
            .strip_prefix("Bearer ")
            .or_else(|| trimmed.strip_prefix("bearer "))
        {
            let token = bearer.trim();
            if !token.is_empty() {
                return Some(token.to_owned());
            }
        }
        // Parse Jellyfin `Authorization: MediaBrowser ..., Token="<tok>"`
        for part in trimmed.split(',') {
            let kv = part.trim();
            if let Some(val) = kv
                .strip_prefix("Token=")
                .or_else(|| kv.strip_prefix("token="))
            {
                let unquoted = val.trim().trim_matches('"').trim();
                if !unquoted.is_empty() {
                    return Some(unquoted.to_owned());
                }
            }
        }
    }

    api_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn validate_redirect_url(raw: &str) -> Result<String, HttpApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n', '\0']) {
        return Err(HttpApiError::new(
            StatusCode::BAD_GATEWAY,
            "core returned an invalid redirect stream URL",
        ));
    }
    let parsed = Url::parse(trimmed).map_err(|_| {
        HttpApiError::new(
            StatusCode::BAD_GATEWAY,
            "core returned a malformed redirect stream URL",
        )
    })?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(HttpApiError::new(
            StatusCode::BAD_GATEWAY,
            "resolved stream URL must be an http:// or https:// URL",
        ));
    }
    Ok(parsed.to_string())
}

#[derive(Debug)]
struct HttpApiError {
    status: StatusCode,
    message: String,
}

impl HttpApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn from_connect(err: ConnectError) -> Self {
        let status = match err.code {
            ErrorCode::InvalidArgument => StatusCode::BAD_REQUEST,
            ErrorCode::Unauthenticated => StatusCode::UNAUTHORIZED,
            ErrorCode::PermissionDenied => StatusCode::FORBIDDEN,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::FailedPrecondition => StatusCode::PRECONDITION_FAILED,
            ErrorCode::ResourceExhausted => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::DeadlineExceeded => StatusCode::GATEWAY_TIMEOUT,
            ErrorCode::Unavailable => StatusCode::BAD_GATEWAY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: err
                .message
                .unwrap_or_else(|| format!("upstream core RPC error ({:?})", err.code)),
        }
    }
}

impl IntoResponse for HttpApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({
            "error": self.message,
            "status": self.status.as_u16(),
        });
        (self.status, Json(body)).into_response()
    }
}
