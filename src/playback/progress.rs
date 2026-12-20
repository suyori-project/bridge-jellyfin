//! Session events carry a signed playback reference issued for the same item.

use axum::{Extension, body::Bytes};
use http::StatusCode;
use serde::Deserialize;
use suyori_contracts::suyori::api::v1::ReportPlaybackProgressRequest;

use super::{Session, release, session, source};
use crate::auth::{Caller, Context};
use crate::error::{Failure, Result};
use crate::{dto, ids};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Event {
    #[serde(alias = "itemId")]
    item_id: String,
    #[serde(alias = "userId")]
    user_id: Option<String>,
    #[serde(alias = "playSessionId")]
    play_session_id: String,
    #[serde(alias = "mediaSourceId")]
    media_source_id: Option<String>,
    #[serde(alias = "positionTicks")]
    position_ticks: Option<u64>,
    #[serde(alias = "runTimeTicks")]
    run_time_ticks: Option<u64>,
    #[serde(default, alias = "isPaused")]
    is_paused: bool,
    #[serde(default, alias = "failed")]
    failed: bool,
    #[serde(alias = "item")]
    item: Option<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "RunTimeTicks", alias = "runTimeTicks")]
    duration: Option<u64>,
}

async fn send(ctx: &Context, session: &Session, event: &Event) -> Result<()> {
    let Some(position) = event.position_ticks else {
        return Ok(());
    };
    let duration = event
        .run_time_ticks
        .or_else(|| event.item.as_ref().and_then(|i| i.duration))
        .or_else(|| session.runtime.map(|n| u64::from(n) * dto::TICKS))
        .filter(|n| *n > 0)
        .ok_or(Failure::BadRequest)?;
    if position > duration.saturating_add(dto::TICKS) || duration > 7 * 86400 * dto::TICKS {
        return Err(Failure::BadRequest);
    }
    let key = format!(
        "{}:{position}:{duration}:{}",
        session.session, event.is_paused
    );
    ctx.api
        .report_playback_progress(ReportPlaybackProgressRequest {
            profile_id: ctx.profile(),
            canonical_media_id: session.media.to_string(),
            canonical_episode_id: session.episode.clone(),
            position_seconds: position as f64 / dto::TICKS as f64,
            duration_seconds: duration as f64 / dto::TICKS as f64,
            paused: event.is_paused,
            playback_session_id: session.session.clone(),
            idempotency_key: ids::stable(key.as_bytes()).to_string(),
            ..Default::default()
        })
        .await?;
    Ok(())
}

async fn handle(ctx: &Context, body: Bytes, stop: bool) -> Result<StatusCode> {
    let event: Event = serde_json::from_slice(&body).map_err(|_| Failure::BadRequest)?;
    ctx.check_user(event.user_id.as_deref())?;
    let item = ids::parse(&event.item_id)?;
    let session = session(ctx, item, &event.play_session_id)?;
    if !stop
        && let Some(id) = event.media_source_id.as_deref()
        && source(ctx, item, id)?.session != session.session
    {
        return Err(Failure::Forbidden);
    }
    let result = if event.failed {
        Ok(())
    } else {
        send(ctx, &session, &event).await
    };
    if stop {
        release(ctx, &session.session).await?;
    }
    result?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn progress(Extension(ctx): Extension<Caller>, body: Bytes) -> Result<StatusCode> {
    handle(&ctx, body, false).await
}

pub(crate) async fn stopped(Extension(ctx): Extension<Caller>, body: Bytes) -> Result<StatusCode> {
    handle(&ctx, body, true).await
}
