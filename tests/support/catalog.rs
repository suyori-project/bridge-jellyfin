use super::*;
use suyori_contracts::suyori::common::v1::{
    AnimeFormat, Artwork, CanonicalRef, EpisodeRef, LocalizedText,
    MediaDomain::{self, *},
    PageResponse, WatchStatus,
};
use suyori_contracts::suyori::plugin::v1::{EpisodeMetadata, MediaMetadata};

fn translated(title: &str) -> Vec<LocalizedText> {
    vec![LocalizedText {
        language: "en".into(),
        value: title.into(),
        ..Default::default()
    }]
}

fn media(profile: &str, id: &str, domain: MediaDomain, title: &str) -> CanonicalMedia {
    let reference = MessageField::some(CanonicalRef {
        canonical_id: id.into(),
        domain: domain.into(),
        ..Default::default()
    });
    let mut metadata = MediaMetadata {
        domain: domain.into(),
        titles: translated(title),
        artwork: vec![Artwork {
            kind: "poster".into(),
            url: ART.into(),
            ..Default::default()
        }],
        runtime_seconds: Some(1800),
        release_year: Some(2015),
        ..Default::default()
    };
    if domain == MEDIA_DOMAIN_ANIME {
        metadata.anime_format = AnimeFormat::ANIME_FORMAT_MOVIE.into();
    }
    let mut value = CanonicalMedia {
        r#ref: reference.clone(),
        metadata: MessageField::some(metadata),
        ..Default::default()
    };
    if profile == PROFILE {
        value.profile_entry = MessageField::some(LibraryEntry {
            profile_id: profile.into(),
            media: reference,
            status: if domain == MEDIA_DOMAIN_SHOW {
                WatchStatus::WATCH_STATUS_WATCHING.into()
            } else {
                WatchStatus::WATCH_STATUS_COMPLETED.into()
            },
            ..Default::default()
        });
    }
    value
}

fn titles(profile: &str) -> Vec<CanonicalMedia> {
    let mut titles = vec![
        media(profile, SERIES, MEDIA_DOMAIN_SHOW, "Flight"),
        media(profile, ANIME, MEDIA_DOMAIN_ANIME, "The Drawing"),
    ];
    for index in 1..=201 {
        titles.push(media(
            profile,
            &format!("01950000-0000-7000-8000-1{index:011}"),
            MEDIA_DOMAIN_MOVIE,
            &format!("Movie {index:03}"),
        ));
    }
    titles
}

fn episodes() -> Vec<EpisodeMetadata> {
    [(2, EPISODE, "Return"), (1, "special-case-id", "Arrival")]
        .into_iter()
        .map(|(number, id, title)| EpisodeMetadata {
            episode_ref: MessageField::some(EpisodeRef {
                canonical_media_id: SERIES.into(),
                canonical_episode_id: id.into(),
                season_number: Some(number),
                episode_number: Some(1),
                ..Default::default()
            }),
            titles: translated(title),
            runtime_seconds: Some(1500),
            ..Default::default()
        })
        .collect()
}

impl MediaService for Fixture {
    async fn get_media<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetMediaRequest>,
    ) -> ServiceResult<impl Encodable<GetMediaResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.check(&ctx, &req.profile_id)?;
        let title = titles(&req.profile_id)
            .into_iter()
            .find(|m| m.r#ref.canonical_id == req.canonical_media_id)
            .ok_or_else(|| ConnectError::not_found("unknown title"))?;
        let series = req.canonical_media_id == SERIES;
        let mut response = GetMediaResponse {
            media: MessageField::some(title),
            episodes: if series { episodes() } else { Vec::new() },
            ..Default::default()
        };
        if req.file_client.is_set() && self.fault() != Fault::NoInventory {
            assert!(!req.file_client.supports_custom_headers);
            response.file_inventory = MessageField::some(MediaFileInventory {
                files: vec![MediaFile {
                    option_id: "edition-1".into(),
                    canonical_episode_id: series.then(|| EPISODE.to_owned()),
                    container: "mkv".into(),
                    size_bytes: 987654,
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        Ok(Response::new(response))
    }
    unsupported!(
        get_airing_schedule,
        GetAiringScheduleRequest,
        GetAiringScheduleResponse
    );
    unsupported!(search_media, SearchMediaRequest, SearchMediaResponse);
}

impl LibraryService for Fixture {
    async fn list_library_entries<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ListLibraryEntriesRequest>,
    ) -> ServiceResult<impl Encodable<ListLibraryEntriesResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.check(&ctx, &req.profile_id)?;
        assert_eq!(req.page.page_size, 200);
        let offset = match req.page.page_token.as_str() {
            "" => 0,
            "opaque+next/page==" => 200,
            _ => return Err(ConnectError::invalid_argument("cursor")),
        };
        let mut list = titles(&req.profile_id);
        list.retain(|m| m.profile_entry.is_set() && req.domain.is_none_or(|d| d == m.r#ref.domain));
        let next = self.fault() == Fault::RepeatedCursor || list.len() > offset + 200;
        let data: Vec<_> = list.into_iter().skip(offset).take(200).collect();
        let mut entries: Vec<_> = data
            .iter()
            .map(|m| m.profile_entry.as_option().unwrap().clone())
            .collect();
        if self.fault() == Fault::WrongOwner {
            entries[0].profile_id = FOREIGN.into();
        }
        Ok(Response::new(ListLibraryEntriesResponse {
            entries,
            media: if req.include_media && self.fault() != Fault::NoProjection {
                data
            } else {
                Vec::new()
            },
            page: MessageField::some(PageResponse {
                next_page_token: if next {
                    "opaque+next/page==".into()
                } else {
                    String::new()
                },
                ..Default::default()
            }),
            ..Default::default()
        }))
    }
    unsupported!(
        get_library_entry,
        GetLibraryEntryRequest,
        GetLibraryEntryResponse
    );
    unsupported!(
        update_library_entry,
        UpdateLibraryEntryRequest,
        UpdateLibraryEntryResponse
    );
    unsupported!(
        delete_library_entry,
        DeleteLibraryEntryRequest,
        DeleteLibraryEntryResponse
    );
    unsupported!(
        mark_episode_watched,
        MarkEpisodeWatchedRequest,
        MarkEpisodeWatchedResponse
    );
    unsupported!(
        list_sync_conflicts,
        ListSyncConflictsRequest,
        ListSyncConflictsResponse
    );
    unsupported!(
        resolve_sync_conflict,
        ResolveSyncConflictRequest,
        ResolveSyncConflictResponse
    );
    unsupported!(
        trigger_library_sync,
        TriggerLibrarySyncRequest,
        TriggerLibrarySyncResponse
    );
}

impl ViewService for Fixture {
    async fn get_layout<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetLayoutRequest>,
    ) -> ServiceResult<impl Encodable<GetLayoutResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.check(&ctx, &req.profile_id)?;
        Ok(Response::new(GetLayoutResponse {
            shelves: vec![RenderedShelf {
                placement: req.placement,
                items: vec![
                    media(&req.profile_id, SERIES, MEDIA_DOMAIN_SHOW, "Flight"),
                    media(SIBLING, ANIME, MEDIA_DOMAIN_ANIME, "The Drawing"),
                ],
                ..Default::default()
            }],
            ..Default::default()
        }))
    }
    unsupported!(
        evaluate_smart_view,
        EvaluateSmartViewRequest,
        EvaluateSmartViewResponse
    );
}
