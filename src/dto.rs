//! Jellyfin wire-compatible JSON DTOs and canonical Suyori contract mappers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use suyori_contracts::suyori::api::v1::{CanonicalMedia, LibraryEntry, ResolvePlaybackResponse};
use suyori_contracts::suyori::common::v1::{AnimeFormat, DeliveryMode, MediaDomain, WatchStatus};
use suyori_contracts::suyori::plugin::v1::{EpisodeMetadata, MediaStreamDescriptor, SubtitleTrack};

/// Synthetic Jellyfin collection folder ID for the `Anime` domain.
pub const DOMAIN_VIEW_ANIME: &str = "domain-anime";

/// Synthetic Jellyfin collection folder ID for the `Shows` domain.
pub const DOMAIN_VIEW_SHOW: &str = "domain-show";

/// Synthetic Jellyfin collection folder ID for the `Movies` domain.
pub const DOMAIN_VIEW_MOVIE: &str = "domain-movie";

/// Separator used to encode `(canonical_media_id, canonical_episode_id)` into a Jellyfin `ItemId`.
pub const EPISODE_ITEM_SEPARATOR: &str = "__ep__";

/// Number of Jellyfin 100-nanosecond ticks in one second.
pub const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// Response for `GET /System/Info/Public`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct PublicSystemInfo {
    /// Local server URL hint.
    pub local_address: String,
    /// Human-readable server display name.
    pub server_name: String,
    /// Advertised Jellyfin protocol compatibility version.
    pub version: String,
    /// Product identifier.
    pub product_name: String,
    /// Host operating system label.
    pub operating_system: String,
    /// Stable server identifier.
    pub id: String,
    /// Always true for a declaratively configured bridge.
    pub startup_wizard_completed: bool,
}

/// Paginated Jellyfin query wrapper (`Items`, `TotalRecordCount`, `StartIndex`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct QueryResult<T> {
    /// Result records for this page.
    pub items: Vec<T>,
    /// Total matching record count.
    pub total_record_count: usize,
    /// Zero-based starting index.
    pub start_index: usize,
}

/// Per-user playback/watch state attached to a Jellyfin `BaseItemDto`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct UserItemDataDto {
    /// Last recorded playback position in 100ns ticks.
    pub playback_position_ticks: u64,
    /// Number of times played/rewatched.
    pub play_count: u32,
    /// Whether the item is marked favorite.
    pub is_favorite: bool,
    /// Whether the item is marked fully watched.
    pub played: bool,
    /// Optional completion percentage (`0.0..=100.0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_percentage: Option<f64>,
    /// Optional count of remaining unwatched episodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unplayed_item_count: Option<u32>,
}

/// Jellyfin `BaseItemDto` representing a domain collection folder, series, movie, or episode.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct BaseItemDto {
    /// Display name.
    pub name: String,
    /// Stable bridge server ID.
    pub server_id: String,
    /// Item identifier (domain view ID, canonical media ID, or encoded episode ID).
    pub id: String,
    /// Jellyfin item type (`CollectionFolder`, `Series`, `Movie`, `Episode`).
    #[serde(rename = "Type")]
    pub item_type: String,
    /// Whether this item contains child items.
    pub is_folder: bool,
    /// Jellyfin collection type (`tvshows` or `movies`) for domain folders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_type: Option<String>,
    /// Jellyfin media type (`Video` for playable items).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Synopsis text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    /// Release year.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_year: Option<u32>,
    /// Community score (0.0–10.0 scale).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub community_rating: Option<f32>,
    /// Runtime in 100ns Jellyfin ticks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_time_ticks: Option<u64>,
    /// Genre labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    /// Parent series ID for episodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_id: Option<String>,
    /// Parent series display name for episodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_name: Option<String>,
    /// Episode number within season or entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_number: Option<u32>,
    /// Season number (when applicable).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_index_number: Option<u32>,
    /// Canonical Suyori domain label (`anime`, `show`, `movie`) as a provider hint.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provider_ids: BTreeMap<String, String>,
    /// Per-profile watch state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_data: Option<UserItemDataDto>,
}

/// Response for `GET` / `POST /Items/{item_id}/PlaybackInfo`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct PlaybackInfoResponse {
    /// Available media sources mapped from Suyori's resolved stream descriptor.
    pub media_sources: Vec<MediaSourceInfo>,
    /// Playback session identifier.
    pub play_session_id: String,
}

/// Jellyfin `MediaSourceInfo` entry describing a direct-play stream.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct MediaSourceInfo {
    /// Media source identifier.
    pub id: String,
    /// Human-readable source label.
    pub name: String,
    /// Protocol (`Http`).
    pub protocol: String,
    /// Source type (`Default`).
    #[serde(rename = "Type")]
    pub source_type: String,
    /// Container format (e.g. `mkv`, `mp4`).
    pub container: String,
    /// Resolved direct/CDN stream URL.
    pub path: String,
    /// Relative bridge direct stream URL issuing HTTP 307 redirect.
    pub direct_stream_url: String,
    /// Total file size in bytes (when known).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Whether the source supports direct play.
    pub supports_direct_play: bool,
    /// Whether the source supports direct stream.
    pub supports_direct_stream: bool,
    /// Whether server transcoding is advertised by this stateless bridge (always false).
    pub supports_transcoding: bool,
    /// Whether the source is served from a remote origin/CDN.
    pub is_remote: bool,
    /// Optional HTTP headers required when fetching the media stream.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub required_http_headers: BTreeMap<String, String>,
    /// Video, audio, and subtitle stream metadata.
    pub media_streams: Vec<MediaStreamDto>,
}

/// Individual track entry inside [`MediaSourceInfo::media_streams`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct MediaStreamDto {
    /// Track type (`Video`, `Audio`, `Subtitle`).
    #[serde(rename = "Type")]
    pub stream_type: String,
    /// Codec or subtitle format name.
    pub codec: String,
    /// Zero-based stream index.
    pub index: u32,
    /// Video width in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Video height in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Track language tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Human-readable track title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_title: Option<String>,
    /// Whether the track is external (e.g. sidecar subtitle).
    pub is_external: bool,
    /// Whether the track is forced.
    pub is_forced: bool,
}

/// Request payload for `POST /Sessions/Playing/Progress`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaybackProgressPayload {
    /// Jellyfin item ID (canonical media ID or `<media_id>__ep__<episode_id>`).
    #[serde(rename = "ItemId", alias = "itemId", alias = "item_id")]
    pub item_id: String,
    /// Optional explicit episode ID override.
    #[serde(
        default,
        rename = "EpisodeId",
        alias = "episodeId",
        alias = "episode_id"
    )]
    pub episode_id: Option<String>,
    /// Current playback position in Jellyfin 100ns ticks.
    #[serde(
        default,
        rename = "PositionTicks",
        alias = "positionTicks",
        alias = "position_ticks"
    )]
    pub position_ticks: Option<u64>,
    /// Total duration in Jellyfin 100ns ticks (if supplied).
    #[serde(
        default,
        rename = "RunTimeTicks",
        alias = "runTimeTicks",
        alias = "run_time_ticks"
    )]
    pub run_time_ticks: Option<u64>,
    /// Whether playback is currently paused.
    #[serde(default, rename = "IsPaused", alias = "isPaused", alias = "is_paused")]
    pub is_paused: bool,
    /// Playback session identifier returned by `PlaybackInfo`.
    #[serde(
        default,
        rename = "PlaySessionId",
        alias = "playSessionId",
        alias = "play_session_id"
    )]
    pub play_session_id: Option<String>,
    /// Optional user/profile ID override.
    #[serde(default, rename = "UserId", alias = "userId", alias = "user_id")]
    pub user_id: Option<String>,
}

/// Build the static 3-domain Jellyfin collection folders (`Anime`, `Shows`, `Movies`).
pub fn domain_views(server_id: &str) -> Vec<BaseItemDto> {
    vec![
        BaseItemDto {
            name: "Anime".to_owned(),
            server_id: server_id.to_owned(),
            id: DOMAIN_VIEW_ANIME.to_owned(),
            item_type: "CollectionFolder".to_owned(),
            is_folder: true,
            collection_type: Some("tvshows".to_owned()),
            media_type: None,
            overview: Some("Canonical Anime library domain".to_owned()),
            production_year: None,
            community_rating: None,
            run_time_ticks: None,
            genres: Vec::new(),
            series_id: None,
            series_name: None,
            index_number: None,
            parent_index_number: None,
            provider_ids: BTreeMap::from([("SuyoriDomain".to_owned(), "anime".to_owned())]),
            user_data: None,
        },
        BaseItemDto {
            name: "Shows".to_owned(),
            server_id: server_id.to_owned(),
            id: DOMAIN_VIEW_SHOW.to_owned(),
            item_type: "CollectionFolder".to_owned(),
            is_folder: true,
            collection_type: Some("tvshows".to_owned()),
            media_type: None,
            overview: Some("Canonical Shows library domain".to_owned()),
            production_year: None,
            community_rating: None,
            run_time_ticks: None,
            genres: Vec::new(),
            series_id: None,
            series_name: None,
            index_number: None,
            parent_index_number: None,
            provider_ids: BTreeMap::from([("SuyoriDomain".to_owned(), "show".to_owned())]),
            user_data: None,
        },
        BaseItemDto {
            name: "Movies".to_owned(),
            server_id: server_id.to_owned(),
            id: DOMAIN_VIEW_MOVIE.to_owned(),
            item_type: "CollectionFolder".to_owned(),
            is_folder: true,
            collection_type: Some("movies".to_owned()),
            media_type: None,
            overview: Some("Canonical Movies library domain".to_owned()),
            production_year: None,
            community_rating: None,
            run_time_ticks: None,
            genres: Vec::new(),
            series_id: None,
            series_name: None,
            index_number: None,
            parent_index_number: None,
            provider_ids: BTreeMap::from([("SuyoriDomain".to_owned(), "movie".to_owned())]),
            user_data: None,
        },
    ]
}

/// Resolve a synthetic domain view ID (`domain-anime`, `domain-show`, `domain-movie`) to a [`MediaDomain`].
pub fn parse_domain_view_id(raw: &str) -> Option<MediaDomain> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "domain-anime" | "anime" => Some(MediaDomain::MEDIA_DOMAIN_ANIME),
        "domain-show" | "domain-shows" | "show" | "shows" => Some(MediaDomain::MEDIA_DOMAIN_SHOW),
        "domain-movie" | "domain-movies" | "movie" | "movies" => {
            Some(MediaDomain::MEDIA_DOMAIN_MOVIE)
        }
        _ => None,
    }
}

/// Encode `(canonical_media_id, canonical_episode_id)` into a round-trippable Jellyfin `ItemId`.
pub fn encode_episode_item_id(canonical_media_id: &str, canonical_episode_id: &str) -> String {
    format!("{canonical_media_id}{EPISODE_ITEM_SEPARATOR}{canonical_episode_id}")
}

/// Split a Jellyfin `ItemId` into `(canonical_media_id, Option<canonical_episode_id>)`.
pub fn parse_item_id(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    if let Some((media_id, ep_id)) = trimmed.split_once(EPISODE_ITEM_SEPARATOR)
        && !media_id.is_empty()
        && !ep_id.is_empty()
    {
        return (media_id.to_owned(), Some(ep_id.to_owned()));
    }
    (trimmed.to_owned(), None)
}

/// Convert Jellyfin 100ns ticks into floating-point seconds.
pub fn ticks_to_seconds(ticks: u64) -> f64 {
    (ticks as f64) / TICKS_PER_SECOND
}

/// Convert duration in seconds into Jellyfin 100ns ticks.
pub fn seconds_to_ticks(seconds: u32) -> u64 {
    u64::from(seconds).saturating_mul(10_000_000)
}

/// Map a Suyori [`CanonicalMedia`] message into a Jellyfin [`BaseItemDto`].
pub fn canonical_media_to_dto(
    media: &CanonicalMedia,
    library_override: Option<&LibraryEntry>,
    server_id: &str,
) -> BaseItemDto {
    let cref = media.r#ref.as_option();
    let meta = media.metadata.as_option();
    let entry = library_override.or_else(|| media.profile_entry.as_option());

    let canonical_id = cref.map(|r| r.canonical_id.clone()).unwrap_or_default();
    let domain = cref
        .and_then(|r| r.domain.as_known())
        .or_else(|| meta.and_then(|m| m.domain.as_known()))
        .unwrap_or(MediaDomain::MEDIA_DOMAIN_UNSPECIFIED);

    let is_movie = domain == MediaDomain::MEDIA_DOMAIN_MOVIE
        || meta
            .and_then(|m| m.anime_format.as_known())
            .is_some_and(|f| f == AnimeFormat::ANIME_FORMAT_MOVIE);

    let name = meta
        .and_then(|m| pick_localized(&m.titles))
        .unwrap_or_else(|| canonical_id.clone());
    let overview = meta.and_then(|m| pick_localized(&m.synopses));
    let production_year = meta.and_then(|m| m.release_year);
    let community_rating = meta.and_then(|m| m.community_score);
    let run_time_ticks = meta.and_then(|m| m.runtime_seconds).map(seconds_to_ticks);
    let genres = meta.map(|m| m.genres.clone()).unwrap_or_default();

    let mut provider_ids = BTreeMap::new();
    provider_ids.insert("Suyori".to_owned(), canonical_id.clone());
    if let Some(label) = domain_label(domain) {
        provider_ids.insert("SuyoriDomain".to_owned(), label.to_owned());
    }
    if let Some(r) = cref {
        for ext in &r.external_ids {
            if !ext.provider.is_empty() && !ext.value.is_empty() {
                provider_ids.insert(ext.provider.clone(), ext.value.clone());
            }
        }
    }

    let total_episodes = meta.and_then(|m| m.total_episodes);
    let user_data = entry.map(|e| library_entry_to_user_data(e, total_episodes));

    BaseItemDto {
        name,
        server_id: server_id.to_owned(),
        id: canonical_id,
        item_type: if is_movie {
            "Movie".to_owned()
        } else {
            "Series".to_owned()
        },
        is_folder: !is_movie,
        collection_type: None,
        media_type: if is_movie {
            Some("Video".to_owned())
        } else {
            None
        },
        overview,
        production_year,
        community_rating,
        run_time_ticks,
        genres,
        series_id: None,
        series_name: None,
        index_number: None,
        parent_index_number: None,
        provider_ids,
        user_data,
    }
}

/// Map a [`LibraryEntry`] with no fetched metadata into a minimal Jellyfin [`BaseItemDto`].
pub fn library_entry_fallback_dto(entry: &LibraryEntry, server_id: &str) -> BaseItemDto {
    let cref = entry.media.as_option();
    let canonical_id = cref.map(|r| r.canonical_id.clone()).unwrap_or_default();
    let domain = cref
        .and_then(|r| r.domain.as_known())
        .unwrap_or(MediaDomain::MEDIA_DOMAIN_UNSPECIFIED);
    let is_movie = domain == MediaDomain::MEDIA_DOMAIN_MOVIE;

    let mut provider_ids = BTreeMap::new();
    provider_ids.insert("Suyori".to_owned(), canonical_id.clone());
    if let Some(label) = domain_label(domain) {
        provider_ids.insert("SuyoriDomain".to_owned(), label.to_owned());
    }

    BaseItemDto {
        name: canonical_id.clone(),
        server_id: server_id.to_owned(),
        id: canonical_id,
        item_type: if is_movie {
            "Movie".to_owned()
        } else {
            "Series".to_owned()
        },
        is_folder: !is_movie,
        collection_type: None,
        media_type: if is_movie {
            Some("Video".to_owned())
        } else {
            None
        },
        overview: None,
        production_year: None,
        community_rating: None,
        run_time_ticks: None,
        genres: Vec::new(),
        series_id: None,
        series_name: None,
        index_number: None,
        parent_index_number: None,
        provider_ids,
        user_data: Some(library_entry_to_user_data(entry, None)),
    }
}

/// Map a Suyori [`EpisodeMetadata`] into a Jellyfin `Episode` [`BaseItemDto`].
pub fn episode_to_dto(
    series_id: &str,
    series_name: &str,
    episode: &EpisodeMetadata,
    watched_episode_ids: &[String],
    server_id: &str,
) -> BaseItemDto {
    let ep_ref = episode.episode_ref.as_option();
    let canonical_episode_id = ep_ref
        .map(|r| r.canonical_episode_id.clone())
        .unwrap_or_default();
    let ep_number = ep_ref.map(|r| r.episode_number).unwrap_or(0);
    let season_number = ep_ref.and_then(|r| r.season_number);

    let title = pick_localized(&episode.titles).unwrap_or_else(|| format!("Episode {ep_number}"));
    let overview = pick_localized(&episode.synopses);
    let played = watched_episode_ids
        .iter()
        .any(|id| id == &canonical_episode_id);

    BaseItemDto {
        name: title,
        server_id: server_id.to_owned(),
        id: encode_episode_item_id(series_id, &canonical_episode_id),
        item_type: "Episode".to_owned(),
        is_folder: false,
        collection_type: None,
        media_type: Some("Video".to_owned()),
        overview,
        production_year: None,
        community_rating: None,
        run_time_ticks: episode.runtime_seconds.map(seconds_to_ticks),
        genres: Vec::new(),
        series_id: Some(series_id.to_owned()),
        series_name: Some(series_name.to_owned()),
        index_number: Some(ep_number),
        parent_index_number: season_number,
        provider_ids: BTreeMap::from([("SuyoriEpisode".to_owned(), canonical_episode_id.clone())]),
        user_data: Some(UserItemDataDto {
            playback_position_ticks: 0,
            play_count: u32::from(played),
            is_favorite: false,
            played,
            played_percentage: if played { Some(100.0) } else { None },
            unplayed_item_count: None,
        }),
    }
}

/// Map a Suyori [`ResolvePlaybackResponse`] into a Jellyfin [`PlaybackInfoResponse`].
pub fn resolve_playback_to_info(
    item_id: &str,
    resolved: &ResolvePlaybackResponse,
) -> Option<PlaybackInfoResponse> {
    let stream = resolved.primary_stream.as_option()?;
    let source = stream_descriptor_to_media_source(item_id, stream, &resolved.subtitles);
    let play_session_id = if stream.session_id.is_empty() {
        format!("suyori-{item_id}")
    } else {
        stream.session_id.clone()
    };

    Some(PlaybackInfoResponse {
        media_sources: vec![source],
        play_session_id,
    })
}

fn stream_descriptor_to_media_source(
    item_id: &str,
    stream: &MediaStreamDescriptor,
    subtitles: &[SubtitleTrack],
) -> MediaSourceInfo {
    let container = if stream.container.trim().is_empty() {
        "mkv".to_owned()
    } else {
        stream.container.clone()
    };

    let mut media_streams = Vec::new();
    let mut index: u32 = 0;

    if !stream.video_codec.trim().is_empty() {
        media_streams.push(MediaStreamDto {
            stream_type: "Video".to_owned(),
            codec: stream.video_codec.clone(),
            index,
            width: (stream.width > 0).then_some(stream.width),
            height: (stream.height > 0).then_some(stream.height),
            language: None,
            display_title: Some(format!(
                "{} {}p",
                stream.video_codec.to_ascii_uppercase(),
                stream.height
            )),
            is_external: false,
            is_forced: false,
        });
        index += 1;
    }

    if !stream.audio_codec.trim().is_empty() {
        media_streams.push(MediaStreamDto {
            stream_type: "Audio".to_owned(),
            codec: stream.audio_codec.clone(),
            index,
            width: None,
            height: None,
            language: None,
            display_title: Some(stream.audio_codec.to_ascii_uppercase()),
            is_external: false,
            is_forced: false,
        });
        index += 1;
    }

    for sub in subtitles {
        media_streams.push(MediaStreamDto {
            stream_type: "Subtitle".to_owned(),
            codec: if sub.format.is_empty() {
                "srt".to_owned()
            } else {
                sub.format.clone()
            },
            index,
            width: None,
            height: None,
            language: (!sub.language.is_empty()).then(|| sub.language.clone()),
            display_title: (!sub.label.is_empty()).then(|| sub.label.clone()),
            is_external: true,
            is_forced: sub.forced,
        });
        index += 1;
    }

    let delivery_mode = stream
        .delivery_mode
        .as_known()
        .unwrap_or(DeliveryMode::DELIVERY_MODE_DIRECT_REDIRECT);
    let direct_capable = matches!(
        delivery_mode,
        DeliveryMode::DELIVERY_MODE_DIRECT_REDIRECT
            | DeliveryMode::DELIVERY_MODE_DIRECT_STREAM
            | DeliveryMode::DELIVERY_MODE_UNSPECIFIED
    );

    let required_http_headers: BTreeMap<String, String> = stream
        .required_headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    MediaSourceInfo {
        id: item_id.to_owned(),
        name: format!("Suyori Direct ({container})"),
        protocol: "Http".to_owned(),
        source_type: "Default".to_owned(),
        container,
        path: stream.stream_url.clone(),
        direct_stream_url: format!("/Videos/{item_id}/stream?Static=true&MediaSourceId={item_id}"),
        size: (stream.size_bytes > 0).then_some(stream.size_bytes),
        supports_direct_play: direct_capable,
        supports_direct_stream: true,
        supports_transcoding: false,
        is_remote: true,
        required_http_headers,
        media_streams,
    }
}

fn library_entry_to_user_data(
    entry: &LibraryEntry,
    total_episodes: Option<u32>,
) -> UserItemDataDto {
    let status = entry
        .status
        .as_known()
        .unwrap_or(WatchStatus::WATCH_STATUS_UNSPECIFIED);
    let played = status == WatchStatus::WATCH_STATUS_COMPLETED;

    let played_percentage = match (played, total_episodes) {
        (true, _) => Some(100.0),
        (false, Some(total)) if total > 0 => {
            Some((f64::from(entry.progress_count) / f64::from(total) * 100.0).min(100.0))
        }
        _ => None,
    };

    let unplayed_item_count =
        total_episodes.map(|total| total.saturating_sub(entry.progress_count));

    UserItemDataDto {
        playback_position_ticks: 0,
        play_count: entry.rewatch_count.saturating_add(u32::from(played)),
        is_favorite: false,
        played,
        played_percentage,
        unplayed_item_count,
    }
}

pub(crate) fn pick_localized(
    items: &[suyori_contracts::suyori::common::v1::LocalizedText],
) -> Option<String> {
    if let Some(en) = items
        .iter()
        .find(|t| t.language.eq_ignore_ascii_case("en") && !t.value.trim().is_empty())
    {
        return Some(en.value.clone());
    }
    items
        .iter()
        .find(|t| !t.value.trim().is_empty())
        .map(|t| t.value.clone())
}

fn domain_label(domain: MediaDomain) -> Option<&'static str> {
    match domain {
        MediaDomain::MEDIA_DOMAIN_ANIME => Some("anime"),
        MediaDomain::MEDIA_DOMAIN_SHOW => Some("show"),
        MediaDomain::MEDIA_DOMAIN_MOVIE => Some("movie"),
        MediaDomain::MEDIA_DOMAIN_UNSPECIFIED => None,
    }
}
