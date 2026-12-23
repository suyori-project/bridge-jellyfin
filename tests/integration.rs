mod conformance;
mod sessions;
mod support;

use reqwest::{Client, RequestBuilder, Response, redirect::Policy};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use support::*;
use suyori_bridge_jellyfin::{JellyfinBridgeConfig, build_router};
use tokio::net::TcpListener;

struct App {
    api: Arc<Fixture>,
    origin: String,
    client: Client,
    token: String,
}

async fn serve(router: axum::Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

async fn response(req: RequestBuilder, code: u16) -> Response {
    let response = req.send().await.map_err(|e| e.without_url()).unwrap();
    assert_eq!(response.status().as_u16(), code);
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    assert_eq!(response.headers()["referrer-policy"], "no-referrer");
    response
}

async fn data(req: RequestBuilder) -> Value {
    serde_json::from_slice(&response(req, 200).await.bytes().await.unwrap()).unwrap()
}

impl App {
    async fn start() -> Self {
        let api = Fixture::new();
        let core_api_url = serve(api.router()).await;
        api.set_relay_origin(core_api_url.clone());
        let origin = serve(
            build_router(JellyfinBridgeConfig {
                core_api_url,
                ..Default::default()
            })
            .unwrap(),
        )
        .await;
        let mut app = Self {
            api,
            origin,
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(10))
                .redirect(Policy::none())
                .build()
                .unwrap(),
            token: String::new(),
        };
        let auth = data(app.login("default")).await;
        assert_eq!(auth["User"]["Id"], PROFILE.replace('-', ""));
        assert!(!auth.to_string().contains(&app.api.credential));
        app.token = auth["AccessToken"].as_str().unwrap().to_owned();
        app
    }
    fn raw(&self, path: &str) -> RequestBuilder {
        self.client.get(format!("{}{path}", self.origin))
    }
    fn get(&self, path: &str) -> RequestBuilder {
        self.raw(path).header("x-emby-token", &self.token)
    }
    fn post(&self, path: &str) -> RequestBuilder {
        self.client.post(format!("{}{path}", self.origin)).header(
            "authorization",
            format!("MediaBrowser Client=\"Test\", Token=\"{}\"", self.token),
        )
    }
    fn login(&self, name: &str) -> RequestBuilder {
        self.client
            .post(format!("{}/Users/AuthenticateByName", self.origin))
            .json(&json!({"Username":name,"Pw":self.api.credential}))
    }
    async fn episode(&self) -> String {
        let seasons = data(self.get(&format!("/Shows/{SERIES}/Seasons"))).await;
        assert_eq!(seasons["TotalRecordCount"], 2);
        assert_eq!(seasons["Items"][0]["IndexNumber"], 1);
        let season = seasons["Items"][1]["Id"].as_str().unwrap();
        let eps = data(self.get(&format!("/Shows/{SERIES}/Episodes?SeasonId={season}"))).await;
        assert_eq!(eps["TotalRecordCount"], 1);
        let ep = &eps["Items"][0];
        assert_eq!(ep["Name"], "Return");
        assert_eq!(ep["ParentId"], season);
        assert_eq!(ep["ParentIndexNumber"], 2);
        assert_eq!(ep["Type"], "Episode");
        ep["Id"].as_str().unwrap().to_owned()
    }
}

#[test]
fn refuses_insecure_core_and_advertised_nonlocal_http() {
    for url in [
        "http://example.test",
        "https://user@example.test",
        "https://example.test/?x=1",
        "https://example.test/path",
        "ftp://example.test",
    ] {
        assert!(
            build_router(JellyfinBridgeConfig {
                core_api_url: url.into(),
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            build_router(JellyfinBridgeConfig {
                public_base_url: url.into(),
                ..Default::default()
            })
            .is_err()
        );
    }
}

#[tokio::test]
async fn verifies_active_session_and_selected_profile_on_every_route() {
    let app = App::start().await;
    response(app.raw("/healthz"), 200).await;
    app.api.fail(Fault::Offline);
    response(app.raw("/healthz"), 503).await;
    app.api.fail(Fault::None);
    response(app.raw("/healthz"), 200).await;
    response(app.raw("/Items"), 401).await;
    response(app.login(FOREIGN), 401).await;
    response(app.raw("/Users/Me").bearer_auth("not-authorized"), 401).await;
    response(app.get(&format!("/Users/{SIBLING}/Items")), 403).await;
    response(app.get(&format!("/Items?userId={FOREIGN}")), 403).await;
    response(
        app.get(&format!("/Items?userId={FOREIGN}&UserID={PROFILE}")),
        400,
    )
    .await;
    response(
        app.get("/Users/Me").header("X-MediaBrowser-Token", "other"),
        401,
    )
    .await;
    response(app.raw("/Users/Me").bearer_auth(&app.api.credential), 200).await;
    let alternate = data(app.login(SIBLING)).await;
    let second = alternate["AccessToken"].as_str().unwrap();
    let sibling = data(app.raw("/Users/Me").query(&[("api_key", second)])).await;
    assert_eq!(sibling["Id"], SIBLING.replace('-', ""));
    response(
        app.raw(&format!("/Items/{ANIME}"))
            .header("X-Emby-Token", second),
        404,
    )
    .await;
    response(app.post("/Sessions/Logout"), 204).await;
    response(app.get("/Users/Me"), 401).await;
}

#[tokio::test]
async fn pages_by_opaque_cursor_and_fails_closed_on_incomplete_projections() {
    let app = App::start().await;
    let views = data(app.get("/UserViews")).await;
    assert_eq!(views["TotalRecordCount"], 3);
    let parent = views["Items"][2]["Id"].as_str().unwrap();
    let movies = data(app.get(&format!(
        "/Users/{PROFILE}/Items?ParentId={parent}&StartIndex=200&Limit=1"
    )))
    .await;
    assert_eq!(movies["TotalRecordCount"], 201);
    assert_eq!(movies["Items"][0]["Name"], "Movie 201");
    let anime = data(app.get(&format!("/Items/{ANIME}"))).await;
    assert_eq!(anime["Type"], "Movie");
    assert_eq!(anime["ParentId"], views["Items"][0]["Id"]);
    let layout = data(app.get("/Items?Placement=home")).await;
    assert_eq!(layout["TotalRecordCount"], 1);
    assert_eq!(
        data(app.get("/UserItems/Resume")).await["TotalRecordCount"],
        1
    );
    let search = data(app.get("/Items?SearchTerm=MOVIE%20201")).await;
    assert_eq!(search["TotalRecordCount"], 1);
    for (fault, status) in [
        (Fault::WrongOwner, 403),
        (Fault::RepeatedCursor, 502),
        (Fault::NoProjection, 412),
    ] {
        app.api.fail(fault);
        response(app.get("/Items"), status).await;
    }
    app.api.fail(Fault::NoInventory);
    let old = data(app.get(&format!("/Items/{ANIME}"))).await;
    assert!(old.get("MediaSources").is_none());
    response(
        app.get(&format!("/Items/{ANIME}/PlaybackInfo?IsPlayback=false")),
        412,
    )
    .await;
    assert!(app.api.trace.lock().unwrap().opens.is_empty());
}

#[tokio::test]
async fn supports_detail_artwork_and_inventory_without_starting_playback() {
    let app = App::start().await;
    let ep = app.episode().await;
    let details = data(app.get(&format!("/Users/{PROFILE}/Items/{ep}"))).await;
    assert_eq!(details["RunTimeTicks"], 15_000_000_000u64);
    assert_eq!(details["MediaSources"][0]["Size"], 987654);
    let selected = details["MediaSources"][0]["Id"].as_str().unwrap();
    let read_only = app
        .client
        .head(format!("{}/Items/{ep}/PlaybackInfo", app.origin))
        .header("X-Emby-Token", &app.token);
    response(read_only, 200).await;
    response(
        app.post(&format!("/Items/{ep}/PlaybackInfo"))
            .json(&json!({"EnableDirectPlay":false,"EnableDirectStream":false})),
        412,
    )
    .await;
    response(
        app.get(&format!("/Videos/{ANIME}/stream?MediaSourceId={selected}")),
        403,
    )
    .await;
    let head = app
        .client
        .head(format!(
            "{}/Videos/{ep}/stream?MediaSourceId={selected}",
            app.origin
        ))
        .header("X-Emby-Token", &app.token);
    assert_eq!(
        response(head, 200).await.headers()["content-length"],
        "987654"
    );
    let images = data(app.get(&format!("/Items/{ep}/Images"))).await;
    assert_eq!(images[0]["ImageTag"], details["ImageTags"]["Primary"]);
    let art = response(app.get(&format!("/Items/{ep}/Images/Primary/0")), 307).await;
    assert_eq!(art.headers()["location"], ART);
    response(app.get(&format!("/Items/{ep}/Images/Primary/1")), 404).await;
    response(
        app.post(&format!("/Items/{ep}/PlaybackInfo"))
            .json(&json!({"MediaSourceId":"unlisted"})),
        403,
    )
    .await;
    assert!(app.api.trace.lock().unwrap().opens.is_empty());
}

#[tokio::test]
async fn releases_header_dependent_unsafe_and_non_relay_sources() {
    let app = App::start().await;
    let cases = [
        (Fault::Headers, 412),
        (Fault::BadLocation, 502),
        (Fault::LongLocation, 502),
        (Fault::DeprecatedRedirect, 502),
        (Fault::ExternalUrl, 502),
        (Fault::ForeignOrigin, 502),
        (Fault::Traversal, 502),
        (Fault::BadSubtitleUrl, 502),
    ];
    for (fault, status) in cases {
        app.api.fail(fault);
        let bad = response(app.get(&format!("/Videos/{ANIME}/stream")), status).await;
        assert!(!bad.headers().contains_key("location"));
        assert!(!bad.text().await.unwrap().contains("upstream detail"));
    }
    let trace = app.api.trace.lock().unwrap();
    assert_eq!(trace.opens.len(), cases.len());
    assert_eq!(trace.stops.len(), cases.len());
    for (idx, stop) in trace.stops.iter().enumerate() {
        assert_eq!(stop.playback_session_id, format!("session-{}", idx + 1));
        assert_eq!(stop.profile_id, PROFILE);
    }
}

#[test]
fn refuses_insecure_media_relay_url() {
    for bad in [
        "http://example.test/media",
        "https://user@example.test/media",
        "https://example.test/media?x=1",
        "https://example.test/media/../other",
        "https://example.test/media/%2e%2e",
        "ftp://example.test/media",
    ] {
        assert!(
            build_router(JellyfinBridgeConfig {
                media_relay_url: Some(bad.into()),
                ..Default::default()
            })
            .is_err()
        );
    }
}
