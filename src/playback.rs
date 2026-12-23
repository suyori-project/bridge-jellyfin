//! Open a direct session once. The client returns bounded, authenticated
//! descriptors on later requests so any bridge replica can handle them.

mod capabilities;
mod progress;
mod subtitles;

use axum::{
    Extension, Json,
    body::{Body, Bytes},
    response::{IntoResponse, Response},
};
use http::{
    HeaderValue, Method, StatusCode,
    header::{CONTENT_LENGTH, LOCATION},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use suyori_contracts::buffa::MessageField;
use suyori_contracts::suyori::{
    api::v1::{ResolvePlaybackRequest, ResolvePlaybackResponse, StopPlaybackSessionRequest},
    plugin::v1::MediaStreamDescriptor,
};
use url::Url;
use uuid::Uuid;

use crate::auth::{Caller, Context};
use crate::error::{Failure, Result};
use crate::tickets::Scope;
use crate::{catalog, dto, ids};

pub(crate) use capabilities::capabilities;
pub(crate) use progress::{progress, stopped};
pub(crate) use subtitles::subtitle;

#[derive(Serialize, Deserialize)]
struct Source {
    #[serde(rename = "s")]
    session: String,
    #[serde(rename = "u")]
    url: String,
    #[serde(rename = "t", skip_serializing_if = "Vec::is_empty", default)]
    tracks: Vec<subtitles::Track>,
}

#[derive(Serialize, Deserialize)]
struct Session {
    session: String,
    media: Uuid,
    episode: Option<String>,
    runtime: Option<u32>,
}

#[derive(Default, Deserialize)]
struct Options {
    #[serde(rename = "UserId", alias = "userId")]
    user: Option<String>,
    #[serde(rename = "MediaSourceId", alias = "mediaSourceId")]
    source: Option<String>,
    #[serde(rename = "IsPlayback", alias = "isPlayback")]
    playback: Option<bool>,
    #[serde(rename = "EnableDirectPlay", alias = "enableDirectPlay")]
    direct_play: Option<bool>,
    #[serde(rename = "EnableDirectStream", alias = "enableDirectStream")]
    direct_stream: Option<bool>,
}

fn safe_location(raw: &str) -> Result<HeaderValue> {
    let url = Url::parse(raw).map_err(|_| Failure::Upstream)?;
    if raw.len() > 8192
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        || !url.has_host()
        || !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(Failure::Upstream);
    }
    let mut header = HeaderValue::from_str(url.as_str()).map_err(|_| Failure::Upstream)?;
    header.set_sensitive(true);
    Ok(header)
}

pub(crate) fn redirect(url: &str) -> Result<Response> {
    let mut response = StatusCode::TEMPORARY_REDIRECT.into_response();
    response.headers_mut().insert(LOCATION, safe_location(url)?);
    Ok(response)
}

pub(crate) fn relay_redirect(ctx: &Context, url: &str) -> Result<Response> {
    let mut response = StatusCode::TEMPORARY_REDIRECT.into_response();
    response
        .headers_mut()
        .insert(LOCATION, ctx.bridge.relay.location_header(url)?);
    Ok(response)
}

async fn release(ctx: &Context, session: &str) -> Result<()> {
    let response = ctx
        .api
        .stop_playback_session(StopPlaybackSessionRequest {
            profile_id: ctx.profile(),
            playback_session_id: session.to_owned(),
            ..Default::default()
        })
        .await?;
    if !response.released {
        return Err(Failure::Upstream);
    }
    Ok(())
}

struct Opened {
    info: Value,
    play: String,
    url: String,
}

fn describe(
    ctx: &Context,
    item: Uuid,
    session: &Session,
    stream: &MediaStreamDescriptor,
    resolved: &ResolvePlaybackResponse,
) -> Result<Opened> {
    let stream_url = ctx.bridge.relay.authorize_stream(stream)?;
    let profile = ctx.user.id;
    let expiry = stream.expires_at.as_option().map(|t| t.seconds);
    let play = ctx
        .bridge
        .tickets
        .issue(Scope::Playback(profile, item), session, None)?;
    let mut streams = Vec::new();
    if !stream.video_codec.is_empty() {
        let mut video =
            json!({"Type":"Video","Codec":stream.video_codec,"Index":0,"IsExternal":false});
        if stream.width > 0 {
            video["Width"] = json!(stream.width);
        }
        if stream.height > 0 {
            video["Height"] = json!(stream.height);
        }
        streams.push(video);
    }
    if !stream.audio_codec.is_empty() {
        streams.push(json!({"Type":"Audio","Codec":stream.audio_codec,"Index":streams.len(),"IsExternal":false}));
    }
    let available = subtitles::supported(&resolved.subtitles);
    let tracks = subtitles::references(&ctx.bridge.relay, &available, streams.len())?;
    let source = Source {
        session: session.session.clone(),
        url: stream_url,
        tracks,
    };
    let id = ctx
        .bridge
        .tickets
        .issue(Scope::Source(profile, item), &source, expiry)?;
    subtitles::append(&mut streams, &available, item, &id);
    let route = format!(
        "/Videos/{}/stream?MediaSourceId={id}&PlaySessionId={play}",
        item.simple()
    );
    let mut info = json!({
        "Id":id,"Protocol":"Http","Type":"Default","IsRemote":true,"VideoType":"VideoFile",
        "Container":stream.container,"SupportsDirectPlay":true,"SupportsDirectStream":true,
        "SupportsTranscoding":false,"Path":format!("{}{route}",ctx.bridge.public_url),
        "DirectStreamUrl":route,"MediaStreams":streams,"RequiredHttpHeaders":{}
    });
    if stream.size_bytes > 0 {
        info["Size"] = json!(stream.size_bytes);
    }
    if let Some(d) = session.runtime {
        info["RunTimeTicks"] = json!(u64::from(d) * dto::TICKS);
    }
    Ok(Opened {
        info,
        play,
        url: source.url,
    })
}

async fn open(ctx: &Context, item: Uuid, selected: Option<&str>) -> Result<Opened> {
    let selected = selected
        .filter(|s| !s.is_empty())
        .map(ids::parse)
        .transpose()
        .map_err(|_| Failure::Forbidden)?
        .filter(|id| *id != item);
    let title = catalog::lookup(ctx, item, selected.is_some()).await?;
    let (episode, runtime) = title.target(item)?;
    let preferred_option_id = selected
        .map(|id| title.file(item, Some(id)).map(|f| f.option_id.clone()))
        .transpose()?;
    let resolved = ctx
        .api
        .resolve_playback(ResolvePlaybackRequest {
            profile_id: ctx.profile(),
            canonical_media_id: title.id.to_string(),
            canonical_episode_id: episode.clone(),
            preferred_option_id,
            client: MessageField::some(capabilities()),
            ..Default::default()
        })
        .await?;
    let stream = resolved
        .primary_stream
        .as_option()
        .ok_or(Failure::Upstream)?;
    if stream.session_id.is_empty() {
        return Err(Failure::Upstream);
    }
    let session = Session {
        session: stream.session_id.clone(),
        media: title.id,
        episode,
        runtime,
    };
    let result = describe(ctx, item, &session, stream, &resolved);
    if result.is_err() {
        release(ctx, &session.session).await?;
    }
    result
}

pub(crate) async fn info(
    Extension(ctx): Extension<Caller>,
    method: Method,
    body: Bytes,
) -> Result<Json<Value>> {
    let options = if body.is_empty() {
        Options::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| Failure::BadRequest)?
    };
    ctx.check_user(options.user.as_deref())?;
    let item = ctx.item()?;
    if method == Method::HEAD
        || options.playback == Some(false)
        || ctx
            .param("isplayback")
            .is_some_and(|v| v.eq_ignore_ascii_case("false"))
    {
        let title = catalog::lookup(&ctx, item, true).await?;
        let details = dto::item(&ctx, &title, title.part(item)?)?;
        let sources = details.get("MediaSources").ok_or(Failure::Unsupported)?;
        return Ok(Json(json!({"MediaSources":sources})));
    }
    let disabled = |value: Option<bool>, key: &str| {
        value == Some(false)
            || ctx
                .param(key)
                .is_some_and(|v| v.eq_ignore_ascii_case("false"))
    };
    if disabled(options.direct_play, "enabledirectplay")
        && disabled(options.direct_stream, "enabledirectstream")
    {
        return Err(Failure::Unsupported);
    }
    if let (Some(body), Some(query)) = (options.source.as_deref(), ctx.param("mediasourceid"))
        && body != query
    {
        return Err(Failure::BadRequest);
    }
    let requested = options
        .source
        .as_deref()
        .or_else(|| ctx.param("mediasourceid"));
    let opened = open(&ctx, item, requested).await?;
    Ok(Json(
        json!({"MediaSources":[opened.info],"PlaySessionId":opened.play}),
    ))
}

fn source(ctx: &Context, item: Uuid, token: &str) -> Result<Source> {
    ctx.bridge
        .tickets
        .read(Scope::Source(ctx.user.id, item), token)
}

fn session(ctx: &Context, item: Uuid, token: &str) -> Result<Session> {
    ctx.bridge
        .tickets
        .read(Scope::Playback(ctx.user.id, item), token)
}

pub(crate) async fn stream(Extension(ctx): Extension<Caller>, method: Method) -> Result<Response> {
    let route = ctx
        .route
        .get("stream")
        .ok_or(Failure::BadRequest)?
        .to_ascii_lowercase();
    if route != "stream" && !route.starts_with("stream.") {
        return Err(Failure::NotFound);
    }
    let item = ctx.item()?;
    let requested = ctx.param("mediasourceid");
    if let Some(token) = requested
        && ids::parse(token).is_err()
    {
        let descriptor = source(&ctx, item, token)?;
        if let Some(play) = ctx.param("playsessionid")
            && session(&ctx, item, play)?.session != descriptor.session
        {
            return Err(Failure::Forbidden);
        }
        return relay_redirect(&ctx, &descriptor.url);
    }
    if ctx.param("playsessionid").is_some() {
        return Err(Failure::BadRequest);
    }
    if method == Method::HEAD {
        let title = catalog::lookup(&ctx, item, true).await?;
        let selected = requested
            .map(ids::parse)
            .transpose()?
            .filter(|id| *id != item);
        let file = title.file(item, selected)?;
        let mut response = Response::new(Body::empty());
        response
            .headers_mut()
            .insert(CONTENT_LENGTH, file.size_bytes.into());
        return Ok(response);
    }
    let opened = open(&ctx, item, requested).await?;
    let mut response = relay_redirect(&ctx, &opened.url)?;
    let mut play = HeaderValue::from_str(&opened.play).map_err(|_| Failure::Upstream)?;
    play.set_sensitive(true);
    response
        .headers_mut()
        .insert("x-suyori-play-session-id", play);
    Ok(response)
}
