//! Direct-play formats supported by the bridge's external-player profile.

use suyori_contracts::buffa::EnumValue;
use suyori_contracts::suyori::common::v1::{ClientCapabilities, HdrProfile};

pub(crate) fn capabilities() -> ClientCapabilities {
    use HdrProfile::*;
    ClientCapabilities {
        client_id: "bridge-jellyfin".into(),
        platform: "Jellyfin".into(),
        player_engine: "external".into(),
        direct_containers: ["mkv", "mp4", "webm"].into_iter().map(Into::into).collect(),
        video_codecs: ["h264", "hevc", "av1", "vp9"]
            .into_iter()
            .map(Into::into)
            .collect(),
        audio_codecs: ["aac", "flac", "opus", "eac3", "ac3", "truehd", "dts-hd"]
            .into_iter()
            .map(Into::into)
            .collect(),
        subtitle_formats: ["ass", "ssa", "srt", "webvtt"]
            .into_iter()
            .map(Into::into)
            .collect(),
        hdr_profiles: [
            HDR_PROFILE_SDR,
            HDR_PROFILE_HDR10,
            HDR_PROFILE_HDR10_PLUS,
            HDR_PROFILE_DOLBY_VISION,
            HDR_PROFILE_HLG,
        ]
        .into_iter()
        .map(EnumValue::from)
        .collect(),
        max_height: 2160,
        max_audio_channels: 8,
        max_bit_depth: 10,
        supports_embedded_fonts: true,
        supports_chapters: true,
        supports_direct_redirect: false,
        supports_custom_headers: false,
        ..Default::default()
    }
}
