//! Jellyfin item projections. Preserve domain boundaries and actual file observations.

use serde_json::{Value, json};
use suyori_contracts::suyori::common::v1::{LocalizedText, MediaDomain, WatchStatus};
use uuid::Uuid;

use crate::auth::Context;
use crate::catalog::{Part, Title, images, season_number};
use crate::error::{Failure, Result};
use crate::ids;

pub(crate) const TICKS: u64 = 10_000_000;

pub(crate) fn folder(ctx: &Context, domain: MediaDomain) -> Result<Value> {
    let (_, name, kind) = ids::DOMAINS
        .into_iter()
        .find(|d| d.0 == domain)
        .ok_or(Failure::NotFound)?;
    Ok(json!({
        "ServerId":ctx.bridge.server_id,"Name":name,"Id":ids::folder(domain).simple().to_string(),
        "Type":"CollectionFolder","CollectionType":kind,"IsFolder":true,"ImageTags":{}
    }))
}

fn pick(entries: &[LocalizedText]) -> Option<&str> {
    entries
        .iter()
        .find(|e| e.language.eq_ignore_ascii_case("en") && !e.value.trim().is_empty())
        .or_else(|| entries.iter().find(|e| !e.value.trim().is_empty()))
        .map(|e| e.value.as_str())
}

fn season_name(index: u32) -> String {
    if index == 0 {
        "Specials".into()
    } else {
        format!("Season {index}")
    }
}

fn artwork(item: &mut Value, title: &Title, part: Part<'_>) {
    let mut tags = serde_json::Map::new();
    let mut backdrops = Vec::new();
    for image in images::all(title, part) {
        match images::kind(image) {
            Some("Backdrop") => backdrops.push(images::tag(image)),
            Some(kind) => {
                tags.entry(kind)
                    .or_insert_with(|| Value::String(images::tag(image)));
            }
            None => (),
        }
    }
    item["ImageTags"] = Value::Object(tags);
    item["BackdropImageTags"] = json!(backdrops);
}

fn media_sources(item: &mut Value, title: &Title, id: Uuid) -> Result<()> {
    if title.inventory.is_none() {
        return Ok(());
    }
    let files = title.files(id)?.into_iter()
        .map(|(edition, f)| {
            json!({
                "Id":edition.simple().to_string(),"Name":f.container,"Container":f.container,"Size":f.size_bytes,
                "Type":"Default","Protocol":"Http","IsRemote":true,"SupportsTranscoding":false,
            })
        })
        .collect::<Vec<_>>();
    if let Some(first) = files.first() {
        item["Container"] = first["Container"].clone();
    }
    item["MediaSourceCount"] = json!(files.len());
    item["MediaSources"] = Value::Array(files);
    Ok(())
}

pub(crate) fn item(ctx: &Context, title: &Title, part: Part<'_>) -> Result<Value> {
    let metadata = &title.metadata;
    let parent = title.id;
    let series = pick(&metadata.titles).unwrap_or(&title.entry.media.canonical_id);
    let mut synopsis = pick(&metadata.synopses);
    let mut duration = metadata.runtime_seconds;
    let mut played = title.entry.status.as_known() == Some(WatchStatus::WATCH_STATUS_COMPLETED);
    let mut dto = json!({
        "ServerId":ctx.bridge.server_id,
        "ProductionYear":metadata.release_year,
        "Genres":metadata.genres, "Tags":metadata.tags,
        "CommunityRating":metadata.community_score,
        "CanDelete":false, "CanDownload":false,
    });
    let (id, parent_id, kind, name) = match part {
        Part::Title => {
            let kind = if title.series() { "Series" } else { "Movie" };
            if title.series() {
                if let Some(total) = metadata.total_episodes {
                    dto["RecursiveItemCount"] = json!(total);
                }
                if !title.episodes.is_empty() {
                    dto["ChildCount"] = json!(title.seasons().len());
                }
            }
            (parent, ids::folder(title.domain), kind, series.to_owned())
        }
        Part::Season(number) => {
            dto["IndexNumber"] = json!(number);
            dto["ChildCount"] = json!(
                title
                    .episodes
                    .iter()
                    .filter(|ep| season_number(ep) == number)
                    .count()
            );
            (
                ids::season(parent, number),
                parent,
                "Season",
                season_name(number),
            )
        }
        Part::Episode(episode) => {
            let group = season_number(episode);
            let season = ids::season(parent, group);
            let reference = &episode.episode_ref;
            if let Some(num) = reference.episode_number {
                dto["IndexNumber"] = json!(num);
            }
            dto["ParentIndexNumber"] = json!(group);
            dto["SeasonId"] = json!(season.simple().to_string());
            dto["SeasonName"] = json!(season_name(group));
            played = title
                .entry
                .watched_episode_ids
                .contains(&reference.canonical_episode_id);
            synopsis = pick(&episode.synopses);
            duration = episode.runtime_seconds.or(duration);
            let name = pick(&episode.titles)
                .map(str::to_owned)
                .unwrap_or_else(|| match reference.episode_number {
                    Some(num) => format!("Episode {num}"),
                    None => "Episode".to_owned(),
                });
            (title.episode_id(episode), season, "Episode", name)
        }
    };
    if !matches!(part, Part::Title) {
        dto["SeriesName"] = json!(series);
        dto["SeriesId"] = json!(parent.simple().to_string());
    }
    let is_folder = matches!(kind, "Season" | "Series");
    let key = id.simple().to_string();
    dto["Id"] = json!(key);
    dto["ParentId"] = json!(parent_id.simple().to_string());
    dto["Type"] = json!(kind);
    dto["IsFolder"] = json!(is_folder);
    dto["Name"] = json!(name);
    dto["SortName"] = json!(name);
    dto["Overview"] = json!(synopsis);
    dto["UserData"] = json!({"Key":key,"ItemId":key,"Played":played});
    if !is_folder {
        dto["MediaType"] = json!("Video");
        dto["VideoType"] = json!("VideoFile");
        if let Some(seconds) = duration {
            dto["RunTimeTicks"] = json!(u64::from(seconds) * TICKS);
        }
        media_sources(&mut dto, title, id)?;
    }
    artwork(&mut dto, title, part);
    Ok(dto)
}
