use std::sync::Arc;

use reqwest::StatusCode;
use suyori_bridge_jellyfin::dto::{
    BaseItemDto, DOMAIN_VIEW_ANIME, DOMAIN_VIEW_MOVIE, DOMAIN_VIEW_SHOW, PlaybackInfoResponse,
    PublicSystemInfo, QueryResult, encode_episode_item_id,
};
use suyori_bridge_jellyfin::{JellyfinBridgeConfig, build_router};
use suyori_contracts::buffa::{EnumValue, MessageField};
use suyori_contracts::connectrpc::{
    ConnectError, Encodable, RequestContext, Response, Router as ConnectRouter, Server,
    ServiceRequest, ServiceResult,
};
use suyori_contracts::suyori::api::v1::{
    CanonicalMedia, EvaluateSmartViewRequest, EvaluateSmartViewResponse, GetLayoutRequest,
    GetLayoutResponse, GetLibraryEntryRequest, GetLibraryEntryResponse, GetMediaRequest,
    GetMediaResponse, LibraryEntry, LibraryService, LibraryServiceExt, ListLibraryEntriesRequest,
    ListLibraryEntriesResponse, MarkEpisodeWatchedRequest, MarkEpisodeWatchedResponse,
    MediaService, MediaServiceExt, PlaybackService, PlaybackServiceExt, RenderedShelf,
    ReportPlaybackProgressRequest, ReportPlaybackProgressResponse, ResolvePlaybackRequest,
    ResolvePlaybackResponse, ResolveSyncConflictRequest, ResolveSyncConflictResponse,
    SearchMediaRequest, SearchMediaResponse, UpdateLibraryEntryRequest, UpdateLibraryEntryResponse,
    ViewService, ViewServiceExt,
};
use suyori_contracts::suyori::common::v1::{
    CanonicalRef, DeliveryMode, EpisodeKind, EpisodeRef, HdrProfile, LocalizedText, MediaDomain,
    WatchStatus,
};
use suyori_contracts::suyori::plugin::v1::{
    EpisodeMetadata, MediaMetadata, MediaStreamDescriptor, SubtitleTrack,
};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};

const ANIME_ID: &str = "01950000-0000-7000-8000-000000000001";
const ANIME_EP1_ID: &str = "01950000-0000-7000-8000-000000000101";
const MOVIE_ID: &str = "01950000-0000-7000-8000-000000000002";
const DIRECT_CDN_URL: &str = "https://cdn.example.test/streams/anime-ep01.mkv?sig=direct";

#[derive(Default)]
struct MockCoreState {
    recorded_progress: Mutex<Vec<ReportPlaybackProgressRequest>>,
    resolved_requests: Mutex<Vec<ResolvePlaybackRequest>>,
}

#[derive(Clone)]
struct MockCoreApi {
    state: Arc<MockCoreState>,
}

impl MockCoreApi {
    fn sample_anime() -> CanonicalMedia {
        CanonicalMedia {
            r#ref: MessageField::some(CanonicalRef {
                canonical_id: ANIME_ID.into(),
                domain: EnumValue::from(MediaDomain::MEDIA_DOMAIN_ANIME),
                ..Default::default()
            }),
            metadata: MessageField::some(MediaMetadata {
                domain: EnumValue::from(MediaDomain::MEDIA_DOMAIN_ANIME),
                titles: vec![LocalizedText {
                    language: "en".into(),
                    value: "Frieren: Beyond Journey's End".into(),
                    ..Default::default()
                }],
                synopses: vec![LocalizedText {
                    language: "en".into(),
                    value: "An elf mage reflects on mortality after a ten-year quest.".into(),
                    ..Default::default()
                }],
                release_year: Some(2023),
                total_episodes: Some(28),
                runtime_seconds: Some(1440),
                genres: vec!["Adventure".into(), "Fantasy".into()],
                community_score: Some(9.1),
                ..Default::default()
            }),
            profile_entry: MessageField::some(LibraryEntry {
                profile_id: "profile-1".into(),
                media: MessageField::some(CanonicalRef {
                    canonical_id: ANIME_ID.into(),
                    domain: EnumValue::from(MediaDomain::MEDIA_DOMAIN_ANIME),
                    ..Default::default()
                }),
                status: EnumValue::from(WatchStatus::WATCH_STATUS_WATCHING),
                progress_count: 1,
                watched_episode_ids: vec![ANIME_EP1_ID.into()],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn sample_movie() -> CanonicalMedia {
        CanonicalMedia {
            r#ref: MessageField::some(CanonicalRef {
                canonical_id: MOVIE_ID.into(),
                domain: EnumValue::from(MediaDomain::MEDIA_DOMAIN_MOVIE),
                ..Default::default()
            }),
            metadata: MessageField::some(MediaMetadata {
                domain: EnumValue::from(MediaDomain::MEDIA_DOMAIN_MOVIE),
                titles: vec![LocalizedText {
                    language: "en".into(),
                    value: "Arrival".into(),
                    ..Default::default()
                }],
                release_year: Some(2016),
                runtime_seconds: Some(6960),
                genres: vec!["Sci-Fi".into()],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn sample_episode() -> EpisodeMetadata {
        EpisodeMetadata {
            episode_ref: MessageField::some(EpisodeRef {
                canonical_episode_id: ANIME_EP1_ID.into(),
                canonical_media_id: ANIME_ID.into(),
                kind: EnumValue::from(EpisodeKind::EPISODE_KIND_REGULAR),
                season_number: None,
                episode_number: 1,
                absolute_number: Some(1),
                ..Default::default()
            }),
            titles: vec![LocalizedText {
                language: "en".into(),
                value: "The Journey's End".into(),
                ..Default::default()
            }],
            runtime_seconds: Some(1440),
            ..Default::default()
        }
    }
}

// Keep unused methods explicit when extending the public API exercised by this fixture.
macro_rules! unsupported_rpc {
    ($method:ident, $request:ident, $response:ident) => {
        async fn $method<'a>(
            &'a self,
            _ctx: RequestContext,
            _request: ServiceRequest<'_, suyori_contracts::suyori::api::v1::$request>,
        ) -> ServiceResult<
            impl Encodable<suyori_contracts::suyori::api::v1::$response> + Send + use<'a>,
        > {
            Err::<Response<suyori_contracts::suyori::api::v1::$response>, _>(
                ConnectError::unimplemented(stringify!($method)),
            )
        }
    };
}

impl MediaService for MockCoreApi {
    async fn get_media<'a>(
        &'a self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetMediaRequest>,
    ) -> ServiceResult<impl Encodable<GetMediaResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        match req.canonical_media_id.as_str() {
            ANIME_ID => Ok(Response::new(GetMediaResponse {
                media: MessageField::some(Self::sample_anime()),
                episodes: vec![Self::sample_episode()],
                ..Default::default()
            })),
            MOVIE_ID => Ok(Response::new(GetMediaResponse {
                media: MessageField::some(Self::sample_movie()),
                episodes: Vec::new(),
                ..Default::default()
            })),
            _ => Err(ConnectError::not_found("media not found")),
        }
    }

    async fn search_media<'a>(
        &'a self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, SearchMediaRequest>,
    ) -> ServiceResult<impl Encodable<SearchMediaResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        let all = vec![Self::sample_anime(), Self::sample_movie()];
        let q = req.query.trim().to_ascii_lowercase();
        let items: Vec<CanonicalMedia> = all
            .into_iter()
            .filter(|m| {
                let domain_ok = match req.domain {
                    Some(d) => m.r#ref.as_option().is_some_and(|r| r.domain == d),
                    None => true,
                };
                let query_ok = q.is_empty()
                    || m.metadata.as_option().is_some_and(|meta| {
                        meta.titles
                            .iter()
                            .any(|t| t.value.to_ascii_lowercase().contains(&q))
                    });
                domain_ok && query_ok
            })
            .collect();

        Ok(Response::new(SearchMediaResponse {
            items,
            ..Default::default()
        }))
    }
}

impl LibraryService for MockCoreApi {
    unsupported_rpc!(
        delete_library_entry,
        DeleteLibraryEntryRequest,
        DeleteLibraryEntryResponse
    );
    unsupported_rpc!(
        list_sync_conflicts,
        ListSyncConflictsRequest,
        ListSyncConflictsResponse
    );
    unsupported_rpc!(
        trigger_library_sync,
        TriggerLibrarySyncRequest,
        TriggerLibrarySyncResponse
    );

    async fn get_library_entry<'a>(
        &'a self,
        _ctx: RequestContext,
        _request: ServiceRequest<'_, GetLibraryEntryRequest>,
    ) -> ServiceResult<impl Encodable<GetLibraryEntryResponse> + Send + use<'a>> {
        Ok(Response::new(GetLibraryEntryResponse::default()))
    }

    async fn list_library_entries<'a>(
        &'a self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, ListLibraryEntriesRequest>,
    ) -> ServiceResult<impl Encodable<ListLibraryEntriesResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        let mut entries = Vec::new();
        if (req.domain.is_none()
            || req.domain == Some(EnumValue::from(MediaDomain::MEDIA_DOMAIN_ANIME)))
            && let Some(entry) = Self::sample_anime().profile_entry.into_option()
        {
            entries.push(entry);
        }
        Ok(Response::new(ListLibraryEntriesResponse {
            entries,
            ..Default::default()
        }))
    }

    async fn update_library_entry<'a>(
        &'a self,
        _ctx: RequestContext,
        _request: ServiceRequest<'_, UpdateLibraryEntryRequest>,
    ) -> ServiceResult<impl Encodable<UpdateLibraryEntryResponse> + Send + use<'a>> {
        Err::<Response<UpdateLibraryEntryResponse>, _>(ConnectError::unimplemented(
            "not used in bridge test",
        ))
    }

    async fn mark_episode_watched<'a>(
        &'a self,
        _ctx: RequestContext,
        _request: ServiceRequest<'_, MarkEpisodeWatchedRequest>,
    ) -> ServiceResult<impl Encodable<MarkEpisodeWatchedResponse> + Send + use<'a>> {
        Err::<Response<MarkEpisodeWatchedResponse>, _>(ConnectError::unimplemented(
            "not used in bridge test",
        ))
    }

    async fn resolve_sync_conflict<'a>(
        &'a self,
        _ctx: RequestContext,
        _request: ServiceRequest<'_, ResolveSyncConflictRequest>,
    ) -> ServiceResult<impl Encodable<ResolveSyncConflictResponse> + Send + use<'a>> {
        Err::<Response<ResolveSyncConflictResponse>, _>(ConnectError::unimplemented(
            "not used in bridge test",
        ))
    }
}

impl ViewService for MockCoreApi {
    async fn get_layout<'a>(
        &'a self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetLayoutRequest>,
    ) -> ServiceResult<impl Encodable<GetLayoutResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        Ok(Response::new(GetLayoutResponse {
            shelves: vec![RenderedShelf {
                shelf_id: "continue-watching".into(),
                title: "Continue Watching".into(),
                placement: req.placement,
                items: vec![Self::sample_anime()],
                ..Default::default()
            }],
            profile_customization_allowed: true,
            ..Default::default()
        }))
    }

    async fn evaluate_smart_view<'a>(
        &'a self,
        _ctx: RequestContext,
        _request: ServiceRequest<'_, EvaluateSmartViewRequest>,
    ) -> ServiceResult<impl Encodable<EvaluateSmartViewResponse> + Send + use<'a>> {
        Err::<Response<EvaluateSmartViewResponse>, _>(ConnectError::unimplemented(
            "not used in bridge test",
        ))
    }
}

impl PlaybackService for MockCoreApi {
    unsupported_rpc!(fetch_subtitle, FetchSubtitleRequest, FetchSubtitleResponse);
    unsupported_rpc!(
        stop_playback_session,
        StopPlaybackSessionRequest,
        StopPlaybackSessionResponse
    );

    async fn resolve_playback<'a>(
        &'a self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, ResolvePlaybackRequest>,
    ) -> ServiceResult<impl Encodable<ResolvePlaybackResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.state.resolved_requests.lock().await.push(req.clone());

        if req.canonical_media_id != ANIME_ID && req.canonical_media_id != MOVIE_ID {
            return Err(ConnectError::not_found("unknown media id"));
        }

        Ok(Response::new(ResolvePlaybackResponse {
            primary_stream: MessageField::some(MediaStreamDescriptor {
                session_id: "play-session-42".into(),
                delivery_mode: EnumValue::from(DeliveryMode::DELIVERY_MODE_DIRECT_REDIRECT),
                stream_url: DIRECT_CDN_URL.into(),
                container: "mkv".into(),
                video_codec: "hevc".into(),
                audio_codec: "flac".into(),
                hdr_profile: EnumValue::from(HdrProfile::HDR_PROFILE_HDR10),
                width: 1920,
                height: 1080,
                size_bytes: 1_234_567_890,
                supports_byte_range: true,
                ..Default::default()
            }),
            subtitles: vec![SubtitleTrack {
                track_id: "sub-en-1".into(),
                language: "en".into(),
                label: "English (ASS)".into(),
                format: "ass".into(),
                ..Default::default()
            }],
            ..Default::default()
        }))
    }

    async fn report_playback_progress<'a>(
        &'a self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, ReportPlaybackProgressRequest>,
    ) -> ServiceResult<impl Encodable<ReportPlaybackProgressResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        let auto_marked =
            req.duration_seconds > 0.0 && (req.position_seconds / req.duration_seconds) >= 0.9;
        self.state.recorded_progress.lock().await.push(req);
        Ok(Response::new(ReportPlaybackProgressResponse {
            auto_marked_watched: auto_marked,
            ..Default::default()
        }))
    }
}

#[tokio::test]
async fn end_to_end_jellyfin_bridge_over_loopback_connectrpc() {
    // 1. Spawn mock Suyori Core ConnectRPC Public API server on loopback TCP.
    let core_state = Arc::new(MockCoreState::default());
    let mock_api = Arc::new(MockCoreApi {
        state: core_state.clone(),
    });
    let connect_router = MediaServiceExt::register(mock_api.clone(), ConnectRouter::new());
    let connect_router = LibraryServiceExt::register(mock_api.clone(), connect_router);
    let connect_router = ViewServiceExt::register(mock_api.clone(), connect_router);
    let connect_router = PlaybackServiceExt::register(mock_api, connect_router);

    let bound_core = Server::bind("127.0.0.1:0").await.expect("bind mock core");
    let core_addr = bound_core.local_addr().expect("core local addr");
    let (core_shutdown_tx, core_shutdown_rx) = oneshot::channel::<()>();
    let core_task = tokio::spawn(async move {
        let _ = bound_core
            .serve_with_graceful_shutdown(connect_router, async move {
                let _ = core_shutdown_rx.await;
            })
            .await;
    });

    // 2. Spawn stateless bridge-jellyfin HTTP server on loopback TCP.
    let bridge_cfg = JellyfinBridgeConfig {
        core_api_url: format!("http://{core_addr}"),
        server_id: "suyori-test-jf".into(),
        server_name: "Suyori Test".into(),
        default_profile_id: "profile-1".into(),
        ..JellyfinBridgeConfig::default()
    };
    let app = build_router(bridge_cfg).expect("build bridge router");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind bridge listener");
    let bridge_addr = listener.local_addr().expect("bridge local addr");
    let (bridge_shutdown_tx, bridge_shutdown_rx) = oneshot::channel::<()>();
    let bridge_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = bridge_shutdown_rx.await;
            })
            .await;
    });

    let base_url = format!("http://{bridge_addr}");
    // Disable redirect following so we can explicitly assert HTTP 307 + Location header!
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("build reqwest client");

    // 3. GET /System/Info/Public
    let sys_resp = http
        .get(format!("{base_url}/System/Info/Public"))
        .send()
        .await
        .expect("GET /System/Info/Public");
    assert_eq!(sys_resp.status(), StatusCode::OK);
    let sys_info: PublicSystemInfo = sys_resp.json().await.expect("parse PublicSystemInfo");
    assert_eq!(sys_info.id, "suyori-test-jf");
    assert_eq!(sys_info.server_name, "Suyori Test");
    assert!(sys_info.startup_wizard_completed);

    // 4. GET /Users/{user_id}/Views -> strict 3-domain collection folders
    let views_resp = http
        .get(format!("{base_url}/Users/profile-1/Views"))
        .send()
        .await
        .expect("GET /Users/profile-1/Views");
    assert_eq!(views_resp.status(), StatusCode::OK);
    let views: QueryResult<BaseItemDto> = views_resp.json().await.expect("parse Views");
    assert_eq!(views.total_record_count, 3);
    let view_ids: Vec<&str> = views.items.iter().map(|i| i.id.as_str()).collect();
    let view_names: Vec<&str> = views.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        view_ids,
        vec![DOMAIN_VIEW_ANIME, DOMAIN_VIEW_SHOW, DOMAIN_VIEW_MOVIE]
    );
    assert_eq!(view_names, vec!["Anime", "Shows", "Movies"]);

    // 5. GET /Users/{user_id}/Items?ParentId=domain-anime -> Library + Media metadata
    let anime_items_resp = http
        .get(format!(
            "{base_url}/Users/profile-1/Items?ParentId={DOMAIN_VIEW_ANIME}"
        ))
        .send()
        .await
        .expect("GET Anime Items");
    assert_eq!(anime_items_resp.status(), StatusCode::OK);
    let anime_items: QueryResult<BaseItemDto> =
        anime_items_resp.json().await.expect("parse Anime Items");
    assert_eq!(anime_items.total_record_count, 1);
    assert_eq!(anime_items.items[0].id, ANIME_ID);
    assert_eq!(anime_items.items[0].name, "Frieren: Beyond Journey's End");
    assert_eq!(anime_items.items[0].item_type, "Series");
    assert_eq!(anime_items.items[0].production_year, Some(2023));

    // 6. GET /Users/{user_id}/Items?SearchTerm=Arrival -> MediaService.SearchMedia
    let search_resp = http
        .get(format!(
            "{base_url}/Users/profile-1/Items?SearchTerm=Arrival"
        ))
        .send()
        .await
        .expect("GET Search Items");
    assert_eq!(search_resp.status(), StatusCode::OK);
    let search_items: QueryResult<BaseItemDto> =
        search_resp.json().await.expect("parse search items");
    assert_eq!(search_items.total_record_count, 1);
    assert_eq!(search_items.items[0].id, MOVIE_ID);
    assert_eq!(search_items.items[0].item_type, "Movie");

    // 7. GET /Users/{user_id}/Items?Filters=IsResumable -> ViewService.GetLayout
    let layout_resp = http
        .get(format!(
            "{base_url}/Users/profile-1/Items?Filters=IsResumable"
        ))
        .send()
        .await
        .expect("GET Resumable Items");
    assert_eq!(layout_resp.status(), StatusCode::OK);
    let layout_items: QueryResult<BaseItemDto> =
        layout_resp.json().await.expect("parse layout items");
    assert_eq!(layout_items.total_record_count, 1);
    assert_eq!(layout_items.items[0].id, ANIME_ID);

    // 8. GET /Users/{user_id}/Items?ParentId={ANIME_ID} -> Episode list
    let ep_resp = http
        .get(format!(
            "{base_url}/Users/profile-1/Items?ParentId={ANIME_ID}"
        ))
        .send()
        .await
        .expect("GET Episodes");
    assert_eq!(ep_resp.status(), StatusCode::OK);
    let episodes: QueryResult<BaseItemDto> = ep_resp.json().await.expect("parse episodes");
    assert_eq!(episodes.total_record_count, 1);
    let encoded_ep_id = encode_episode_item_id(ANIME_ID, ANIME_EP1_ID);
    assert_eq!(episodes.items[0].id, encoded_ep_id);
    assert_eq!(episodes.items[0].item_type, "Episode");
    assert_eq!(episodes.items[0].index_number, Some(1));

    // 9. GET /Items/{item_id}/PlaybackInfo -> PlaybackService.ResolvePlayback
    let info_resp = http
        .get(format!(
            "{base_url}/Items/{encoded_ep_id}/PlaybackInfo?UserId=profile-1"
        ))
        .send()
        .await
        .expect("GET PlaybackInfo");
    assert_eq!(info_resp.status(), StatusCode::OK);
    let playback_info: PlaybackInfoResponse = info_resp.json().await.expect("parse PlaybackInfo");
    assert_eq!(playback_info.play_session_id, "play-session-42");
    assert_eq!(playback_info.media_sources.len(), 1);
    let src = &playback_info.media_sources[0];
    assert_eq!(src.path, DIRECT_CDN_URL);
    assert_eq!(src.container, "mkv");
    assert!(src.supports_direct_play);
    assert!(!src.supports_transcoding);
    assert_eq!(src.media_streams.len(), 3);

    // 10. GET /Videos/{item_id}/stream -> HTTP 307 Temporary Redirect with exact Location header!
    let stream_resp = http
        .get(format!(
            "{base_url}/Videos/{encoded_ep_id}/stream?UserId=profile-1"
        ))
        .send()
        .await
        .expect("GET /Videos/{id}/stream");
    assert_eq!(stream_resp.status(), StatusCode::TEMPORARY_REDIRECT);
    let location = stream_resp
        .headers()
        .get(reqwest::header::LOCATION)
        .expect("Location header must be set")
        .to_str()
        .expect("Location ASCII");
    assert_eq!(location, DIRECT_CDN_URL);

    // Verify ConnectRPC received both canonical_media_id and canonical_episode_id
    {
        let resolved_reqs = core_state.resolved_requests.lock().await;
        assert!(resolved_reqs.len() >= 2);
        let last = resolved_reqs.last().expect("at least one resolve request");
        assert_eq!(last.canonical_media_id, ANIME_ID);
        assert_eq!(last.canonical_episode_id.as_deref(), Some(ANIME_EP1_ID));
    }

    // 11. POST /Sessions/Playing/Progress -> PlaybackService.ReportPlaybackProgress
    let progress_resp = http
        .post(format!("{base_url}/Sessions/Playing/Progress"))
        .json(&serde_json::json!({
            "ItemId": encoded_ep_id,
            "UserId": "profile-1",
            "PositionTicks": 6_000_000_000_u64, // 600.0 seconds
            "RunTimeTicks": 14_400_000_000_u64, // 1440.0 seconds
            "IsPaused": true,
            "PlaySessionId": "play-session-42"
        }))
        .send()
        .await
        .expect("POST /Sessions/Playing/Progress");
    assert_eq!(progress_resp.status(), StatusCode::NO_CONTENT);

    // 12. HEAD /Videos/{id}/stream also issues 307 redirect, and unknown ID returns 404
    let head_resp = http
        .head(format!("{base_url}/Videos/{MOVIE_ID}/stream"))
        .send()
        .await
        .expect("HEAD /Videos/{id}/stream");
    assert_eq!(head_resp.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(
        head_resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some(DIRECT_CDN_URL)
    );

    let not_found_resp = http
        .get(format!("{base_url}/Videos/nonexistent-id/stream"))
        .send()
        .await
        .expect("GET unknown stream");
    assert_eq!(not_found_resp.status(), StatusCode::NOT_FOUND);

    {
        let recorded = core_state.recorded_progress.lock().await;
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].profile_id, "profile-1");
        assert_eq!(recorded[0].canonical_media_id, ANIME_ID);
        assert_eq!(
            recorded[0].canonical_episode_id.as_deref(),
            Some(ANIME_EP1_ID)
        );
        assert!((recorded[0].position_seconds - 600.0).abs() < 0.001);
        assert!((recorded[0].duration_seconds - 1440.0).abs() < 0.001);
        assert!(recorded[0].paused);
        assert_eq!(recorded[0].playback_session_id, "play-session-42");
    }

    let _ = bridge_shutdown_tx.send(());
    let _ = core_shutdown_tx.send(());
    let _ = bridge_task.await;
    let _ = core_task.await;
}

#[test]
fn dto_item_id_roundtrip_and_ticks_conversion() {
    let encoded = encode_episode_item_id(ANIME_ID, ANIME_EP1_ID);
    let (media_id, ep_id) = suyori_bridge_jellyfin::dto::parse_item_id(&encoded);
    assert_eq!(media_id, ANIME_ID);
    assert_eq!(ep_id.as_deref(), Some(ANIME_EP1_ID));

    let (plain_media, none_ep) = suyori_bridge_jellyfin::dto::parse_item_id(MOVIE_ID);
    assert_eq!(plain_media, MOVIE_ID);
    assert_eq!(none_ep, None);

    assert!((suyori_bridge_jellyfin::dto::ticks_to_seconds(10_000_000) - 1.0).abs() < 1e-9);
    assert_eq!(
        suyori_bridge_jellyfin::dto::seconds_to_ticks(1440),
        14_400_000_000
    );
}

#[test]
fn bearer_token_file_loads_and_redacts_debug() {
    let tmp = tempfile::NamedTempFile::new().expect("create temp secret file");
    std::fs::write(tmp.path(), "super-secret-bridge-token\n").expect("write token");
    let uri = format!("file://{}", tmp.path().display());
    let secret = suyori_plugin_sdk::read_secret_file(&uri).expect("read file:// token");
    let cfg = JellyfinBridgeConfig {
        bearer_token: Some(secret),
        ..JellyfinBridgeConfig::default()
    };
    let debug_repr = format!("{cfg:?}");
    assert!(!debug_repr.contains("super-secret-bridge-token"));
    assert!(debug_repr.contains("REDACTED"));
}
