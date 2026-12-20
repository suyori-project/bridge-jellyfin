//! Test-only generated Public API services. The bridge always makes actual ConnectRPC requests.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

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
pub const DIRECT: &str = "https://video.example.test/watch.mkv?source=sample";

#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub enum Fault {
    #[default]
    None,
    Headers,
    BadLocation,
    LongLocation,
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
            fault: Mutex::default(),
            revoked: AtomicBool::default(),
        })
    }

    pub fn router(self: &Arc<Self>) -> axum::Router {
        let router = AuthServiceExt::register(self.clone(), Router::new());
        let router = ProfileServiceExt::register(self.clone(), router);
        let router = MediaServiceExt::register(self.clone(), router);
        let router = LibraryServiceExt::register(self.clone(), router);
        let router = ViewServiceExt::register(self.clone(), router);
        PlaybackServiceExt::register(self.clone(), router).into_axum_router()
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
