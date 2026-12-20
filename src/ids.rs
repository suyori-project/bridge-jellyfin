//! Jellyfin requires UUIDs even for virtual seasons. A child UUID carries a
//! parent fingerprint so only the matching owned series needs a detail lookup.

use aws_lc_rs::digest::{SHA256, digest};
use suyori_contracts::suyori::common::v1::MediaDomain;
use uuid::Uuid;

use crate::error::{Failure, Result};

pub(crate) fn parse(text: &str) -> Result<Uuid> {
    if !matches!(text.len(), 32 | 36) {
        return Err(Failure::BadRequest);
    }
    Uuid::parse_str(text)
        .ok()
        .filter(|id| !id.is_nil())
        .ok_or(Failure::BadRequest)
}

pub(crate) fn stable(bytes: &[u8]) -> Uuid {
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest(&SHA256, bytes).as_ref()[..16]);
    Uuid::new_v8(id)
}

pub(crate) const DOMAINS: [(MediaDomain, &str, &str); 3] = [
    (MediaDomain::MEDIA_DOMAIN_ANIME, "Anime", "tvshows"),
    (MediaDomain::MEDIA_DOMAIN_SHOW, "Shows", "tvshows"),
    (MediaDomain::MEDIA_DOMAIN_MOVIE, "Movies", "movies"),
];

pub(crate) fn folder(domain: MediaDomain) -> Uuid {
    stable(format!("suyori:domain:{}", domain as i32).as_bytes())
}

pub(crate) fn domain(id: Uuid) -> Option<MediaDomain> {
    DOMAINS.iter().map(|x| x.0).find(|d| folder(*d) == id)
}

fn child(parent: Uuid, kind: u8, key: &[u8]) -> Uuid {
    let mut digest = *stable(parent.as_bytes()).as_bytes();
    digest[8] = kind;
    digest[9..].copy_from_slice(&stable(key).as_bytes()[9..]);
    Uuid::new_v8(digest)
}

pub(crate) fn season(parent: Uuid, number: u32) -> Uuid {
    child(parent, 1, &number.to_be_bytes())
}

pub(crate) fn episode(parent: Uuid, episode: &str) -> Uuid {
    child(parent, 2, episode.as_bytes())
}

pub(crate) fn is_child(id: Uuid) -> bool {
    id.get_version_num() == 8 && matches!(id.as_bytes()[8], 0x81 | 0x82)
}

pub(crate) fn may_contain(parent: Uuid, child: Uuid) -> bool {
    stable(parent.as_bytes()).as_bytes()[..8] == child.as_bytes()[..8]
}
