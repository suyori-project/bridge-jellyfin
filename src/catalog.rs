//! Public API projections, ownership checks and resolution of synthetic child IDs.

pub(crate) mod images;
mod list;

use std::collections::{BTreeSet, HashSet};

use axum::{Extension, Json};
use serde_json::Value;
use suyori_contracts::buffa::MessageField;
use suyori_contracts::suyori::{
    api::v1::{
        CanonicalMedia, GetMediaRequest, LibraryEntry, ListLibraryEntriesRequest, MediaFile,
        MediaFileInventory,
    },
    common::v1::{AnimeFormat, EpisodeKind, MediaDomain, PageRequest},
    plugin::v1::{EpisodeMetadata, MediaMetadata},
};
use uuid::Uuid;

use crate::auth::{Caller, Context};
use crate::error::{Failure, Result};
use crate::{dto, ids, playback};

pub(crate) use images::{image, image_info};
pub(crate) use list::{episodes, items, resume, seasons, views};

pub(crate) struct Title {
    pub id: Uuid,
    pub domain: MediaDomain,
    pub metadata: MediaMetadata,
    pub entry: LibraryEntry,
    pub episodes: Vec<EpisodeMetadata>,
    pub inventory: Option<MediaFileInventory>,
}

#[derive(Clone, Copy)]
pub(crate) enum Part<'a> {
    Title,
    Season(u32),
    Episode(&'a EpisodeMetadata),
}

impl Title {
    fn owned(ctx: &Context, media: CanonicalMedia) -> Result<Self> {
        let reference = media.r#ref.into_option().ok_or(Failure::Upstream)?;
        let id = upstream_id(&reference.canonical_id)?;
        let domain = reference
            .domain
            .as_known()
            .filter(|d| ids::DOMAINS.iter().any(|v| v.0 == *d))
            .ok_or(Failure::Upstream)?;
        let entry = media.profile_entry.into_option().ok_or(Failure::NotFound)?;
        let (entry_id, entry_domain) = check_entry(ctx, &entry)?;
        let metadata = media.metadata.into_option().ok_or(Failure::Upstream)?;
        if entry_id != id || entry_domain != domain || metadata.domain.as_known() != Some(domain) {
            return Err(Failure::Upstream);
        }
        Ok(Self {
            id,
            domain,
            entry,
            metadata,
            episodes: Vec::new(),
            inventory: None,
        })
    }

    pub fn series(&self) -> bool {
        self.domain != MediaDomain::MEDIA_DOMAIN_MOVIE
            && !(self.domain == MediaDomain::MEDIA_DOMAIN_ANIME
                && self.metadata.anime_format.as_known() == Some(AnimeFormat::ANIME_FORMAT_MOVIE))
    }

    pub fn seasons(&self) -> BTreeSet<u32> {
        self.episodes.iter().map(season_number).collect()
    }

    pub fn part(&self, item: Uuid) -> Result<Part<'_>> {
        if item == self.id {
            return Ok(Part::Title);
        }
        if !self.series() {
            return Err(Failure::NotFound);
        }
        for number in self.seasons() {
            if ids::season(self.id, number) == item {
                return Ok(Part::Season(number));
            }
        }
        self.episodes
            .iter()
            .find(|e| self.episode_id(e) == item)
            .map(Part::Episode)
            .ok_or(Failure::NotFound)
    }

    pub fn episode_id(&self, episode: &EpisodeMetadata) -> Uuid {
        ids::episode(self.id, &episode.episode_ref.canonical_episode_id)
    }

    // Only the current inventory for this profile and episode can authorize a
    // client edition ID. Upstream option identifiers never leave the bridge.
    pub fn files(&self, item: Uuid) -> Result<Vec<(Uuid, &MediaFile)>> {
        let (episode, _) = self.target(item)?;
        let inventory = self.inventory.as_ref().ok_or(Failure::Unsupported)?;
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        for file in &inventory.files {
            if file.canonical_episode_id != episode
                || file.option_id.is_empty()
                || file.size_bytes == 0
                || file.container.is_empty()
            {
                continue;
            }
            let id = ids::stable(format!("edition:{item}:{}", file.option_id).as_bytes());
            if !seen.insert(id) {
                return Err(Failure::Upstream);
            }
            files.push((id, file));
        }
        Ok(files)
    }

    pub fn file(&self, item: Uuid, selected: Option<Uuid>) -> Result<&MediaFile> {
        self.files(item)?
            .into_iter()
            .find(|(id, _)| selected.is_none_or(|wanted| wanted == *id))
            .map(|(_, file)| file)
            .ok_or(if selected.is_some() {
                Failure::Forbidden
            } else {
                Failure::NotFound
            })
    }

    pub fn target(&self, item: Uuid) -> Result<(Option<String>, Option<u32>)> {
        match self.part(item)? {
            Part::Title if !self.series() => Ok((None, self.metadata.runtime_seconds)),
            Part::Episode(e) => Ok((
                Some(e.episode_ref.canonical_episode_id.clone()),
                e.runtime_seconds.or(self.metadata.runtime_seconds),
            )),
            _ => Err(Failure::BadRequest),
        }
    }
}

pub(crate) fn season_number(episode: &EpisodeMetadata) -> u32 {
    let reference = &episode.episode_ref;
    reference.season_number.unwrap_or_else(|| {
        if reference.kind.as_known() == Some(EpisodeKind::EPISODE_KIND_SPECIAL) {
            0
        } else {
            1
        }
    })
}

fn upstream_id(text: &str) -> Result<Uuid> {
    ids::parse(text).map_err(|_| Failure::Upstream)
}

fn check_entry(ctx: &Context, entry: &LibraryEntry) -> Result<(Uuid, MediaDomain)> {
    if upstream_id(&entry.profile_id)? != ctx.user.id {
        return Err(Failure::Forbidden);
    }
    let media = &entry.media;
    Ok((
        upstream_id(&media.canonical_id)?,
        media.domain.as_known().ok_or(Failure::Upstream)?,
    ))
}

// Cursor values belong to Core. Never synthesize an offset, silently truncate
// at the first page, or continue after a repeated cursor or inconsistent reply.
async fn pages(
    ctx: &Context,
    domain: Option<MediaDomain>,
    summaries: bool,
    mut emit: impl FnMut(Uuid, Option<CanonicalMedia>) -> Result<()>,
) -> Result<()> {
    let mut cursor = String::new();
    let mut seen = HashSet::new();
    let mut ids = HashSet::new();
    loop {
        let result = ctx
            .api
            .list_library_entries(ListLibraryEntriesRequest {
                profile_id: ctx.profile(),
                domain: domain.map(Into::into),
                page: MessageField::some(PageRequest {
                    page_size: 200,
                    page_token: cursor,
                    ..Default::default()
                }),
                include_media: summaries,
                ..Default::default()
            })
            .await?;
        if summaries && result.entries.len() != result.media.len() {
            // An older server may omit the projection. It cannot safely be
            // guessed from an unrelated catalog or a bare library reference.
            return Err(Failure::Unsupported);
        }
        let empty = result.entries.is_empty();
        let mut media = result.media.into_iter();
        for entry in result.entries {
            let (id, actual) = check_entry(ctx, &entry)?;
            if domain.is_some_and(|expected| expected != actual) || !ids.insert(id) {
                return Err(Failure::Upstream);
            }
            if ids.len() > 50_000 {
                return Err(Failure::Busy);
            }
            emit(id, media.next())?;
        }
        cursor = result.page.next_page_token.clone();
        if cursor.is_empty() {
            break;
        }
        if empty || cursor.len() > 4096 || !seen.insert(cursor.clone()) {
            return Err(Failure::Upstream);
        }
    }
    Ok(())
}

async fn parent(ctx: &Context, item: Uuid) -> Result<Uuid> {
    if !ids::is_child(item) {
        return Ok(item);
    }
    let mut found = None;
    pages(ctx, None, false, |candidate, _| {
        if ids::may_contain(candidate, item) && found.replace(candidate).is_some() {
            return Err(Failure::Upstream);
        }
        Ok(())
    })
    .await?;
    found.ok_or(Failure::NotFound)
}

pub(crate) async fn lookup(ctx: &Context, item: Uuid, files: bool) -> Result<Title> {
    let id = parent(ctx, item).await?;
    let result = ctx
        .api
        .get_media(GetMediaRequest {
            profile_id: ctx.profile(),
            canonical_media_id: id.to_string(),
            file_client: files.then(playback::capabilities).into(),
            ..Default::default()
        })
        .await?;
    let mut title = Title::owned(ctx, result.media.into_option().ok_or(Failure::NotFound)?)?;
    if title.id != id {
        return Err(Failure::Upstream);
    }
    let mut seen = HashSet::new();
    for ep in &result.episodes {
        let reference = &ep.episode_ref;
        if upstream_id(&reference.canonical_media_id)? != id
            || reference.canonical_episode_id.trim().is_empty()
            || !seen.insert(title.episode_id(ep))
        {
            return Err(Failure::Upstream);
        }
    }
    if title.series() {
        title.episodes = result.episodes;
        title.episodes.sort_by_key(|ep| {
            (
                season_number(ep),
                ep.episode_ref.episode_number.unwrap_or(u32::MAX),
            )
        });
    }
    title.inventory = result.file_inventory.into_option();
    title.part(item)?;
    Ok(title)
}

pub(crate) async fn detail(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    let id = ctx.item()?;
    if let Some(domain) = ids::domain(id) {
        return Ok(Json(dto::folder(&ctx, domain)?));
    }
    let title = lookup(&ctx, id, true).await?;
    Ok(Json(dto::item(&ctx, &title, title.part(id)?)?))
}
