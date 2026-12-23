//! Test-only generated Public API services. The bridge always makes actual ConnectRPC requests.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use axum::{
    extract::{Path, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE},
    },
    response::{IntoResponse, Response as HttpResponse},
    routing::get,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use suyori_contracts::buffa::MessageField;
use suyori_contracts::connectrpc::{
    ConnectError, Encodable, RequestContext, Response, Router, ServiceRequest, ServiceResult,
};
use suyori_contracts::suyori::api::v1::*;

macro_rules! unsupported {
    ($method:ident, $request:ident, $response:ident) => {
        async fn $method<'a>(
            &'a self,
            _: RequestContext,
            _: ServiceRequest<'_, $request>,
        ) -> ServiceResult<impl Encodable<$response> + Send + use<'a>> {
            Err::<Response<$response>, _>(ConnectError::unimplemented(stringify!($method)))
        }
    };
}

mod catalog;
mod playback;

pub const PROFILE: &str = "01950000-0000-7000-8000-000000000001";
pub const SIBLING: &str = "01950000-0000-7000-8000-000000000002";
pub const FOREIGN: &str = "01950000-0000-7000-8000-000000000003";
pub const SERIES: &str = "01950000-0000-7000-8000-000000000111";
pub const ANIME: &str = "01950000-0000-7000-8000-000000000222";
pub const EPISODE: &str = "01950000-0000-7000-8000-000000000333";
pub const ART: &str = "https://images.example.test/cover.jpg";
pub const UPSTREAM_CDN: &str = "https://video.example.test/watch.mkv?source=sample";
pub const RELAY_SUBTITLE_PATH: &str = "/media/assets/ticket-sub-fr";
pub const RELAY_PAYLOAD: &[u8] = b"0123456789abcdefSUYORI_RELAY_TEST_PAYLOAD";

#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub enum Fault {
    #[default]
    None,
    Headers,
    BadLocation,
    LongLocation,
    DeprecatedRedirect,
    ExternalUrl,
    ForeignOrigin,
    Traversal,
    RelativeRelay,
    BadSubtitleUrl,
    NoProjection,
    WrongOwner,
    RepeatedCursor,
    NoInventory,
    Progress,
    Offline,
}

#[derive(Default)]
pub struct Trace {
    pub opens: Vec<ResolvePlaybackRequest>,
    pub reports: Vec<ReportPlaybackProgressRequest>,
    pub stops: Vec<StopPlaybackSessionRequest>,
    pub subtitles: Vec<FetchSubtitleRequest>,
}

pub struct Fixture {
    pub credential: String,
    pub trace: Mutex<Trace>,
    relay_origin: Mutex<String>,
    revoked_sessions: Mutex<HashSet<String>>,
    fault: Mutex<Fault>,
    revoked: AtomicBool,
}

impl Fixture {
    pub fn new() -> Arc<Self> {
        let mut bytes = [0u8; 32];
        aws_lc_rs::rand::fill(&mut bytes).unwrap();
        Arc::new(Self {
            credential: URL_SAFE_NO_PAD.encode(bytes),
            trace: Mutex::default(),
            relay_origin: Mutex::default(),
            revoked_sessions: Mutex::default(),
            fault: Mutex::default(),
            revoked: AtomicBool::default(),
        })
    }

    pub fn set_relay_origin(&self, origin: String) {
        *self.relay_origin.lock().unwrap() = origin;
    }

    pub fn relay_origin(&self) -> String {
        self.relay_origin.lock().unwrap().clone()
    }

    pub fn relay_subtitle_url(&self) -> String {
        format!("{}{RELAY_SUBTITLE_PATH}", self.relay_origin())
    }

    pub fn router(self: &Arc<Self>) -> axum::Router {
        let router = AuthServiceExt::register(self.clone(), Router::new());
        let router = ProfileServiceExt::register(self.clone(), router);
        let router = MediaServiceExt::register(self.clone(), router);
        let router = LibraryServiceExt::register(self.clone(), router);
        let router = ViewServiceExt::register(self.clone(), router);
        let relay = axum::Router::new()
            .route(
                "/media/streams/{ticket}",
                get(relay_stream).head(relay_stream),
            )
            .route("/media/assets/{ticket}", get(relay_asset).head(relay_asset))
            .with_state(self.clone());
        PlaybackServiceExt::register(self.clone(), router)
            .into_axum_router()
            .merge(relay)
    }

    pub fn fail(&self, fault: Fault) {
        *self.fault.lock().unwrap() = fault;
    }

    fn fault(&self) -> Fault {
        *self.fault.lock().unwrap()
    }

    fn check(&self, ctx: &RequestContext, profile: &str) -> Result<(), ConnectError> {
        let supplied = ctx.header("authorization").and_then(|v| v.to_str().ok());
        if self.revoked.load(Relaxed)
            || supplied != Some(format!("Bearer {}", self.credential).as_str())
        {
            return Err(ConnectError::unauthenticated("invalid session"));
        }
        if !matches!(profile, PROFILE | SIBLING) {
            return Err(ConnectError::permission_denied("wrong profile"));
        }
        Ok(())
    }
}

impl AuthService for Fixture {
    async fn list_auth_providers<'a>(
        &'a self,
        ctx: RequestContext,
        _: ServiceRequest<'_, ListAuthProvidersRequest>,
    ) -> ServiceResult<impl Encodable<ListAuthProvidersResponse> + Send + use<'a>> {
        assert!(ctx.header("authorization").is_none());
        if self.fault() == Fault::Offline {
            return Err(ConnectError::unavailable("private upstream detail"));
        }
        Ok(Response::new(ListAuthProvidersResponse::default()))
    }

    async fn logout<'a>(
        &'a self,
        ctx: RequestContext,
        _: ServiceRequest<'_, LogoutRequest>,
    ) -> ServiceResult<impl Encodable<LogoutResponse> + Send + use<'a>> {
        self.check(&ctx, PROFILE)?;
        self.revoked.store(true, Relaxed);
        Ok(Response::new(LogoutResponse::default()))
    }

    unsupported!(begin_login, BeginLoginRequest, BeginLoginResponse);
    unsupported!(finish_login, FinishLoginRequest, FinishLoginResponse);
    unsupported!(
        begin_device_login,
        BeginDeviceLoginRequest,
        BeginDeviceLoginResponse
    );
    unsupported!(
        poll_device_login,
        PollDeviceLoginRequest,
        PollDeviceLoginResponse
    );
    unsupported!(
        refresh_session,
        RefreshSessionRequest,
        RefreshSessionResponse
    );
    unsupported!(
        get_current_user,
        GetCurrentUserRequest,
        GetCurrentUserResponse
    );
}

impl ProfileService for Fixture {
    async fn list_profiles<'a>(
        &'a self,
        ctx: RequestContext,
        _: ServiceRequest<'_, ListProfilesRequest>,
    ) -> ServiceResult<impl Encodable<ListProfilesResponse> + Send + use<'a>> {
        self.check(&ctx, PROFILE)?;
        Ok(Response::new(ListProfilesResponse {
            profiles: [(SIBLING, "Secondary"), (PROFILE, "Default profile")]
                .into_iter()
                .map(|(id, name)| Profile {
                    profile_id: id.to_owned(),
                    name: name.to_owned(),
                    is_default: id == PROFILE,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }))
    }

    unsupported!(create_profile, CreateProfileRequest, CreateProfileResponse);
    unsupported!(update_profile, UpdateProfileRequest, UpdateProfileResponse);
    unsupported!(delete_profile, DeleteProfileRequest, DeleteProfileResponse);
    unsupported!(
        update_playback_preferences,
        UpdatePlaybackPreferencesRequest,
        UpdatePlaybackPreferencesResponse
    );
    unsupported!(
        start_profile_tracker_o_auth,
        StartProfileTrackerOAuthRequest,
        StartProfileTrackerOAuthResponse
    );
    unsupported!(
        complete_profile_tracker_o_auth,
        CompleteProfileTrackerOAuthRequest,
        CompleteProfileTrackerOAuthResponse
    );
    unsupported!(
        unlink_profile_tracker,
        UnlinkProfileTrackerRequest,
        UnlinkProfileTrackerResponse
    );
}

fn parse_range(raw: &str, total: usize) -> Option<(usize, usize)> {
    let spec = raw.strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split_once('-')?;
    let start: usize = start_s.parse().ok()?;
    let end: usize = if end_s.is_empty() {
        total.checked_sub(1)?
    } else {
        end_s.parse::<usize>().ok()?.min(total.checked_sub(1)?)
    };
    (start <= end && start < total).then_some((start, end))
}

async fn relay_stream(
    State(fixture): State<Arc<Fixture>>,
    Path(ticket): Path<String>,
    headers: HeaderMap,
) -> HttpResponse {
    let Some(session_id) = ticket.strip_prefix("ticket-") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if fixture
        .revoked_sessions
        .lock()
        .unwrap()
        .contains(session_id)
    {
        return StatusCode::GONE.into_response();
    }
    let total = RELAY_PAYLOAD.len();
    if let Some(range) = headers.get(RANGE).and_then(|v| v.to_str().ok()) {
        let Some((start, end)) = parse_range(range, total) else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(CONTENT_RANGE, format!("bytes */{total}"))],
            )
                .into_response();
        };
        let slice = RELAY_PAYLOAD[start..=end].to_vec();
        let mut resp = (StatusCode::PARTIAL_CONTENT, slice).into_response();
        let h = resp.headers_mut();
        h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        h.insert(
            CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")).unwrap(),
        );
        h.insert(
            CONTENT_LENGTH,
            HeaderValue::from_str(&(end - start + 1).to_string()).unwrap(),
        );
        h.insert(CONTENT_TYPE, HeaderValue::from_static("video/x-matroska"));
        return resp;
    }
    let mut resp = (StatusCode::OK, RELAY_PAYLOAD.to_vec()).into_response();
    let h = resp.headers_mut();
    h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(
        CONTENT_LENGTH,
        HeaderValue::from_str(&total.to_string()).unwrap(),
    );
    h.insert(CONTENT_TYPE, HeaderValue::from_static("video/x-matroska"));
    resp
}

async fn relay_asset(Path(ticket): Path<String>) -> HttpResponse {
    if ticket != "ticket-sub-fr" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = "1\n00:00:00,000 --> 00:00:01,000\nBonjour\n";
    let mut resp = (StatusCode::OK, body).into_response();
    resp.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-subrip"),
    );
    resp
}
