//! Apply Jellyfin library queries to the authenticated owner's entries.

use axum::{Extension, Json};
use serde_json::{Value, json};
use std::collections::HashSet;
use suyori_contracts::suyori::api::v1::GetLayoutRequest;
use suyori_contracts::suyori::common::v1::WatchStatus;

use super::{Part, Title, lookup, pages, season_number};
use crate::auth::{Caller, Context};
use crate::error::{Failure, Result};
use crate::{dto, ids};

fn integer(ctx: &Context, key: &str) -> Result<Option<usize>> {
    ctx.param(key)
        .map(|s| s.parse::<usize>().map_err(|_| Failure::BadRequest))
        .transpose()
}

fn filter(ctx: &Context, key: &str, term: &str) -> bool {
    ctx.param(key)
        .is_some_and(|list| list.split(',').any(|s| s.trim().eq_ignore_ascii_case(term)))
}

fn response(ctx: &Context, mut items: Vec<Value>) -> Result<Json<Value>> {
    let start = integer(ctx, "startindex")?.unwrap_or(0);
    let limit = integer(ctx, "limit")?.unwrap_or(1000).min(5000);
    let search = ctx.param("searchterm").map(str::to_lowercase);
    let mut include = HashSet::new();
    if let Some(list) = ctx.param("ids") {
        for value in list.split(',') {
            include.insert(ids::parse(value.trim())?.simple().to_string());
        }
    }
    items.retain(|item| {
        let ty = item["Type"].as_str().unwrap_or_default();
        let played = item["UserData"]["Played"].as_bool().unwrap_or_default();
        (ctx.param("includeitemtypes").is_none() || filter(ctx, "includeitemtypes", ty))
            && !filter(ctx, "excludeitemtypes", ty)
            && (include.is_empty() || item["Id"].as_str().is_some_and(|id| include.contains(id)))
            && (!filter(ctx, "filters", "IsPlayed") || played)
            && (!filter(ctx, "filters", "IsUnplayed") || !played)
            && search.as_ref().is_none_or(|s| {
                item["Name"]
                    .as_str()
                    .is_some_and(|name| name.to_lowercase().contains(s))
            })
    });
    if filter(ctx, "sortby", "SortName") || filter(ctx, "sortby", "Name") {
        items.sort_by_cached_key(|entry| entry["Name"].as_str().unwrap_or_default().to_lowercase());
    } else if filter(ctx, "sortby", "ProductionYear") {
        items.sort_by_key(|entry| entry["ProductionYear"].as_u64());
    }
    if filter(ctx, "sortorder", "Descending") {
        items.reverse();
    }
    if let Some(raw) = ctx.param("startitemid") {
        let id = ids::parse(raw)?.simple().to_string();
        let position = items
            .iter()
            .position(|i| i["Id"] == id)
            .ok_or(Failure::NotFound)?;
        items.drain(..position);
    }
    let total = items.len();
    let page: Vec<_> = items.into_iter().skip(start).take(limit).collect();
    Ok(Json(
        json!({"Items":page,"TotalRecordCount":total,"StartIndex":start}),
    ))
}

pub(crate) async fn views(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    let folders = ids::DOMAINS
        .into_iter()
        .map(|d| dto::folder(&ctx, d.0))
        .collect::<Result<Vec<_>>>()?;
    response(&ctx, folders)
}

fn groups(ctx: &Context, title: &Title) -> Result<Vec<Value>> {
    title
        .seasons()
        .into_iter()
        .map(|n| dto::item(ctx, title, Part::Season(n)))
        .collect()
}

fn children(ctx: &Context, title: &Title, season: Option<u32>) -> Result<Vec<Value>> {
    let mut group = season;
    if let Some(raw) = ctx.param("seasonid") {
        let Part::Season(number) = title.part(ids::parse(raw)?)? else {
            return Err(Failure::BadRequest);
        };
        if group.is_some_and(|n| n != number) {
            return Err(Failure::BadRequest);
        }
        group = Some(number);
    }
    if let Some(input) = integer(ctx, "season")? {
        let number = u32::try_from(input).map_err(|_| Failure::BadRequest)?;
        if group.is_some_and(|n| n != number) {
            return Err(Failure::BadRequest);
        }
        group = Some(number);
    }
    title
        .episodes
        .iter()
        .filter(|e| group.is_none_or(|number| season_number(e) == number))
        .map(|e| dto::item(ctx, title, Part::Episode(e)))
        .collect()
}

pub(crate) async fn seasons(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    let id = ctx.item()?;
    let title = lookup(&ctx, id, false).await?;
    if title.id != id || !title.series() {
        return Err(Failure::NotFound);
    }
    response(&ctx, groups(&ctx, &title)?)
}

pub(crate) async fn episodes(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    let id = ctx.item()?;
    let title = lookup(&ctx, id, false).await?;
    if title.id != id || !title.series() {
        return Err(Failure::NotFound);
    }
    response(&ctx, children(&ctx, &title, None)?)
}

async fn browse(ctx: &Context, resume: bool) -> Result<Json<Value>> {
    let parent = ctx.param("parentid").map(ids::parse).transpose()?;
    if let Some(id) = parent
        && ids::domain(id).is_none()
    {
        let title = lookup(ctx, id, false).await?;
        if !title.series() {
            return Err(Failure::NotFound);
        }
        let entries = match title.part(id)? {
            Part::Season(n) => children(ctx, &title, Some(n))?,
            Part::Title if filter(ctx, "includeitemtypes", "Episode") => {
                children(ctx, &title, None)?
            }
            Part::Title => groups(ctx, &title)?,
            Part::Episode(_) => return Err(Failure::NotFound),
        };
        return response(ctx, entries);
    }

    let domain = parent.and_then(ids::domain);
    let mut entries = Vec::new();
    let mut project = |title: Title| -> Result<()> {
        if domain.is_some_and(|actual| actual != title.domain) {
            return Err(Failure::Upstream);
        }
        if !resume
            || matches!(
                title.entry.status.as_known(),
                Some(
                    WatchStatus::WATCH_STATUS_WATCHING
                        | WatchStatus::WATCH_STATUS_REWATCHING
                        | WatchStatus::WATCH_STATUS_PAUSED
                )
            )
        {
            entries.push(dto::item(ctx, &title, Part::Title)?);
        }
        Ok(())
    };
    if let Some(placement) = ctx.param("placement") {
        let layout = ctx
            .api
            .get_layout(GetLayoutRequest {
                profile_id: ctx.profile(),
                placement: placement.to_owned(),
                items_per_shelf: 200,
                ..Default::default()
            })
            .await?;
        let mut seen = HashSet::new();
        for entry in layout.shelves.into_iter().flat_map(|s| s.items) {
            if !entry.profile_entry.is_set() {
                continue;
            }
            let title = Title::owned(ctx, entry)?;
            if domain.is_none_or(|d| d == title.domain) && seen.insert(title.id) {
                project(title)?;
            }
        }
    } else {
        pages(ctx, domain, true, |id, summary| {
            let title = Title::owned(ctx, summary.ok_or(Failure::Unsupported)?)?;
            if title.id != id {
                return Err(Failure::Upstream);
            }
            project(title)
        })
        .await?;
    }
    response(ctx, entries)
}

pub(crate) async fn items(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    browse(&ctx, filter(&ctx, "filters", "IsResumable")).await
}

pub(crate) async fn resume(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    browse(&ctx, true).await
}
