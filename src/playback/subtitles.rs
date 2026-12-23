//! External tracks are authorized by a profile and item-bound media source.

use axum::{
    Extension,
    response::{IntoResponse, Response},
};
use http::{
    HeaderValue,
    header::{CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use suyori_contracts::suyori::{api::v1::FetchSubtitleRequest, plugin::v1::SubtitleTrack};
use uuid::Uuid;

use super::{relay_redirect, source};
use crate::auth::Caller;
use crate::error::{Failure, Result};
use crate::relay::RelayPolicy;

#[derive(Serialize, Deserialize)]
pub(super) struct Track(usize, String, String, String, Option<String>);

fn format(raw: &str) -> Result<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "webvtt" | "vtt" => Ok("vtt"),
        "srt" | "subrip" => Ok("srt"),
        "ass" => Ok("ass"),
        "ssa" => Ok("ssa"),
        _ => Err(Failure::Unsupported),
    }
}

pub(super) fn supported(tracks: &[SubtitleTrack]) -> Vec<&SubtitleTrack> {
    tracks
        .iter()
        .filter(|t| format(&t.format).is_ok())
        .collect()
}

pub(super) fn references(
    relay: &RelayPolicy,
    tracks: &[&SubtitleTrack],
    offset: usize,
) -> Result<Vec<Track>> {
    tracks
        .iter()
        .enumerate()
        .map(|(n, track)| {
            let url = if let Some(raw) = &track.url {
                Some(relay.authorize_url(raw)?)
            } else {
                if track.track_id.is_empty() || track.source_plugin_id.is_empty() {
                    return Err(Failure::Upstream);
                }
                None
            };
            Ok(Track(
                offset + n,
                if url.is_some() {
                    String::new()
                } else {
                    track.source_plugin_id.clone()
                },
                if url.is_some() {
                    String::new()
                } else {
                    track.track_id.clone()
                },
                format(&track.format)?.to_owned(),
                url,
            ))
        })
        .collect()
}

pub(super) fn append(
    streams: &mut Vec<Value>,
    tracks: &[&SubtitleTrack],
    item: Uuid,
    source: &str,
) {
    for track in tracks {
        let Ok(codec) = format(&track.format) else {
            continue;
        };
        let index = streams.len();
        streams.push(json!({
            "Index":index, "Type":"Subtitle","Codec":codec,
            "Language":track.language,"DisplayTitle":track.label,
            "IsExternal":true, "IsTextSubtitleStream":true,"SupportsExternalStream":true,
            "IsForced":track.forced,"IsHearingImpaired":track.hearing_impaired,
            "DeliveryMethod":"External",
            "DeliveryUrl":format!("/Videos/{}/{source}/Subtitles/{index}/Stream.{codec}",item.simple())
        }));
    }
}

pub(crate) async fn subtitle(Extension(ctx): Extension<Caller>) -> Result<Response> {
    let item = ctx.item()?;
    let path = |key: &str| {
        ctx.route
            .get(key)
            .map(String::as_str)
            .ok_or(Failure::BadRequest)
    };
    let tracks = source(&ctx, item, path("source")?)?.tracks;
    let index = path("index")?
        .parse::<usize>()
        .map_err(|_| Failure::BadRequest)?;
    let Track(_, plugin, id, codec, url) = tracks
        .into_iter()
        .find(|v| v.0 == index)
        .ok_or(Failure::NotFound)?;
    let (name, ext) = path("stream")?.split_once('.').ok_or(Failure::BadRequest)?;
    if !name.eq_ignore_ascii_case("stream")
        || format(ext)? != codec
        || ctx.route.get("start").is_some_and(|s| s != "0")
    {
        return Err(Failure::Unsupported);
    }
    if let Some(url) = url {
        return relay_redirect(&ctx, &url);
    }
    let content = ctx
        .api
        .fetch_subtitle(FetchSubtitleRequest {
            profile_id: ctx.profile(),
            source_plugin_id: plugin,
            track_id: id,
            ..Default::default()
        })
        .await?;
    if content.payload.is_empty()
        || content.payload.len() > 8 * 1024 * 1024
        || format(&content.format)? != codec
    {
        return Err(Failure::Upstream);
    }
    let mime = match codec.as_str() {
        "vtt" => "text/vtt; charset=utf-8",
        "srt" => "application/x-subrip",
        _ => "text/x-ssa; charset=utf-8",
    };
    let mut response = content.payload.to_vec().into_response();
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    response
        .headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(response)
}
