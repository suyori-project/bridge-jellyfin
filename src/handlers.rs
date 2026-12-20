//! Jellyfin route registration and response privacy.

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    middleware::{from_fn_with_state, map_response},
    response::Response,
    routing::{get, post},
};
use http::{
    HeaderValue, StatusCode,
    header::{CACHE_CONTROL, REFERRER_POLICY},
};
use serde_json::{Value, json};

use crate::auth::{self, Caller};
use crate::{Shared, catalog, playback};

pub(crate) fn routes(bridge: Shared) -> Router {
    let protected = Router::new()
        .route("/System/Info", get(info))
        .route("/system/info", get(info))
        .route("/Users/Me", get(user))
        .route("/Users/{user}", get(user))
        .route("/Users", get(users))
        .route("/UserViews", get(catalog::views))
        .route("/Users/{user}/Views", get(catalog::views))
        .route("/Items", get(catalog::items))
        .route("/Users/{user}/Items", get(catalog::items))
        .route("/UserItems/Resume", get(catalog::resume))
        .route("/Items/Resume", get(catalog::resume))
        .route("/Users/{user}/Items/Resume", get(catalog::resume))
        .route("/Items/{item}", get(catalog::detail))
        .route("/Users/{user}/Items/{item}", get(catalog::detail))
        .route("/Shows/{item}/Seasons", get(catalog::seasons))
        .route("/Shows/{item}/Episodes", get(catalog::episodes))
        .route("/Items/{item}/Images", get(catalog::image_info))
        .route("/Items/{item}/Images/{kind}", get(catalog::image))
        .route("/Items/{item}/Images/{kind}/{index}", get(catalog::image))
        .route(
            "/Items/{item}/PlaybackInfo",
            get(playback::info).post(playback::info),
        )
        .route("/Videos/{item}/{stream}", get(playback::stream))
        .route(
            "/Videos/{item}/{source}/Subtitles/{index}/{stream}",
            get(playback::subtitle),
        )
        .route(
            "/Videos/{item}/{source}/Subtitles/{index}/{start}/{stream}",
            get(playback::subtitle),
        )
        .route("/Sessions/Playing", post(playback::progress))
        .route("/Sessions/Playing/Progress", post(playback::progress))
        .route("/Sessions/Playing/Stopped", post(playback::stopped))
        .route("/Sessions/Logout", post(auth::logout))
        .route_layer(from_fn_with_state(bridge.clone(), auth::guard));
    Router::new()
        .route("/healthz", get(health))
        .route("/System/Info/Public", get(info))
        .route("/system/info/public", get(info))
        .route("/Users/Public", get(|| async { Json(json!([])) }))
        .route("/System/Ping", get(ping).post(ping))
        .route("/Users/AuthenticateByName", post(auth::login))
        .merge(protected)
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(map_response(privacy))
        .with_state(bridge)
}

async fn privacy(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    response
        .headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response
}

async fn health(State(bridge): State<Shared>) -> StatusCode {
    if bridge.api.healthy().await {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

async fn ping() -> &'static str {
    "Jellyfin Server"
}

async fn info(State(bridge): State<Shared>) -> Json<Value> {
    Json(json!({
        "LocalAddress":bridge.public_url,
        "Id":bridge.server_id,
        "ServerName":bridge.server_name,
        "Version":env!("CARGO_PKG_VERSION"),
        "ProductName":"Suyori Jellyfin Bridge",
        "StartupWizardCompleted":true
    }))
}

async fn user(Extension(ctx): Extension<Caller>) -> Json<Value> {
    Json(ctx.user.dto(&ctx.bridge))
}
async fn users(Extension(ctx): Extension<Caller>) -> Json<Value> {
    Json(json!([ctx.user.dto(&ctx.bridge)]))
}
