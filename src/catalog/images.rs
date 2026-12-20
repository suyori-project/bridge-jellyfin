//! Redirect to artwork published for the selected profile and item.

use axum::{Extension, Json, response::Response};
use serde_json::{Value, json};
use suyori_contracts::suyori::common::v1::Artwork;

use super::{Part, Title, lookup};
use crate::auth::{Caller, Context};
use crate::error::{Failure, Result};
use crate::{ids, playback};

pub(crate) fn kind(image: &Artwork) -> Option<&'static str> {
    match image.kind.to_ascii_lowercase().as_str() {
        "poster" | "primary" | "cover" => Some("Primary"),
        "fanart" | "background" | "backdrop" => Some("Backdrop"),
        "thumb" | "still" | "thumbnail" => Some("Thumb"),
        "logo" => Some("Logo"),
        "banner" => Some("Banner"),
        _ => None,
    }
}

pub(crate) fn tag(image: &Artwork) -> String {
    ids::stable(image.url.as_bytes()).simple().to_string()
}

pub(crate) fn all<'a>(title: &'a Title, part: Part<'a>) -> &'a [Artwork] {
    match part {
        Part::Episode(episode) if !episode.artwork.is_empty() => &episode.artwork,
        _ => &title.metadata.artwork,
    }
}

async fn selected(ctx: &Context) -> Result<Vec<Artwork>> {
    let id = ctx.item()?;
    let title = lookup(ctx, id, false).await?;
    Ok(all(&title, title.part(id)?).to_vec())
}

pub(crate) async fn image_info(Extension(ctx): Extension<Caller>) -> Result<Json<Value>> {
    let mut images = Vec::new();
    let mut indexes = std::collections::HashMap::new();
    for image in selected(&ctx).await? {
        if let Some(kind) = kind(&image) {
            let index = indexes.entry(kind).or_insert(0);
            images.push(
                json!({"ImageType":kind,"ImageIndex":*index,"ImageTag":tag(&image),
                "Width":image.width,"Height":image.height}),
            );
            *index += 1;
        }
    }
    Ok(Json(Value::Array(images)))
}

pub(crate) async fn image(Extension(ctx): Extension<Caller>) -> Result<Response> {
    let wanted = ctx.route.get("kind").ok_or(Failure::BadRequest)?;
    let index = ctx
        .route
        .get("index")
        .map(|s| s.parse::<usize>())
        .transpose()
        .map_err(|_| Failure::BadRequest)?
        .unwrap_or(0);
    let images = selected(&ctx).await?;
    let image = images
        .iter()
        .filter(|i| kind(i).is_some_and(|k| k.eq_ignore_ascii_case(wanted)))
        .nth(index)
        .ok_or(Failure::NotFound)?;
    playback::redirect(&image.url)
}
