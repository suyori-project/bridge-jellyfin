use super::*;
use suyori_contracts::suyori::common::v1::DeliveryMode;
use suyori_contracts::suyori::plugin::v1::{MediaStreamDescriptor, SubtitleTrack};

impl PlaybackService for Fixture {
    unsupported!(
        list_playback_options,
        ListPlaybackOptionsRequest,
        ListPlaybackOptionsResponse
    );
    unsupported!(
        report_playback_failure,
        ReportPlaybackFailureRequest,
        ReportPlaybackFailureResponse
    );

    async fn resolve_playback<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ResolvePlaybackRequest>,
    ) -> ServiceResult<impl Encodable<ResolvePlaybackResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        assert!(!req.acquire_uncached && req.acquisition_session_id.is_none());
        assert!(req.exclude_option_ids.is_empty());

        self.check(&ctx, &req.profile_id)?;
        assert!(!req.client.supports_direct_redirect && !req.client.supports_custom_headers);
        let mut trace = self.trace.lock().unwrap();
        trace.opens.push(req);
        let session_id = format!("session-{}", trace.opens.len());
        let mut stream = MediaStreamDescriptor {
            session_id: session_id.clone(),
            stream_url: format!("{}/media/streams/ticket-{session_id}", self.relay_origin()),
            delivery_mode: DeliveryMode::DELIVERY_MODE_DIRECT_STREAM.into(),
            container: "mkv".into(),
            video_codec: "h264".into(),
            audio_codec: "aac".into(),
            size_bytes: 987654,
            supports_byte_range: true,
            ..Default::default()
        };
        let mut subtitle_url = self.relay_subtitle_url();
        match self.fault() {
            Fault::Headers => {
                stream
                    .required_headers
                    .insert("X-Private".into(), "sensitive upstream detail".into());
            }
            Fault::BadLocation => stream.stream_url = "file:///restricted".into(),
            Fault::LongLocation => stream.stream_url.push_str(&"x".repeat(8200)),
            Fault::DeprecatedRedirect => {
                stream.delivery_mode = DeliveryMode::DELIVERY_MODE_DIRECT_REDIRECT.into();
            }
            Fault::ExternalUrl => stream.stream_url = UPSTREAM_CDN.into(),
            Fault::ForeignOrigin => {
                stream.stream_url = "https://other.example.test/media/streams/ticket-1".into();
            }
            Fault::Traversal => {
                stream.stream_url = format!("{}/media/streams/%2e%2e/secret", self.relay_origin());
            }
            Fault::RelativeRelay => {
                stream.stream_url = format!("/media/streams/ticket-{session_id}");
            }
            Fault::BadSubtitleUrl => {
                subtitle_url = "https://images.example.test/fr.srt".into();
            }
            _ => (),
        }
        Ok(Response::new(ResolvePlaybackResponse {
            primary_stream: MessageField::some(stream),
            subtitles: vec![
                SubtitleTrack {
                    format: "pgs".into(),
                    ..Default::default()
                },
                SubtitleTrack {
                    language: "en".into(),
                    label: "English".into(),
                    format: "webvtt".into(),
                    track_id: "en-1".into(),
                    source_plugin_id: "subtitles".into(),
                    ..Default::default()
                },
                SubtitleTrack {
                    language: "fr".into(),
                    label: "French".into(),
                    format: "srt".into(),
                    url: Some(subtitle_url),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }))
    }
    async fn report_playback_progress<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ReportPlaybackProgressRequest>,
    ) -> ServiceResult<impl Encodable<ReportPlaybackProgressResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.check(&ctx, &req.profile_id)?;
        self.trace.lock().unwrap().reports.push(req);
        if self.fault() == Fault::Progress {
            return Err(ConnectError::unavailable("private progress detail"));
        }
        Ok(Response::new(ReportPlaybackProgressResponse::default()))
    }
    async fn stop_playback_session<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, StopPlaybackSessionRequest>,
    ) -> ServiceResult<impl Encodable<StopPlaybackSessionResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.check(&ctx, &req.profile_id)?;
        self.revoked_sessions
            .lock()
            .unwrap()
            .insert(req.playback_session_id.clone());
        self.trace.lock().unwrap().stops.push(req);
        Ok(Response::new(StopPlaybackSessionResponse {
            released: true,
            ..Default::default()
        }))
    }
    async fn fetch_subtitle<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, FetchSubtitleRequest>,
    ) -> ServiceResult<impl Encodable<FetchSubtitleResponse> + Send + use<'a>> {
        let req = request.to_owned_message();
        self.check(&ctx, &req.profile_id)?;
        self.trace.lock().unwrap().subtitles.push(req);
        Ok(Response::new(FetchSubtitleResponse {
            format: "webvtt".into(),
            payload: b"WEBVTT\n\n00:00.000 --> 00:01.000\nHello\n".to_vec(),
            ..Default::default()
        }))
    }
}
