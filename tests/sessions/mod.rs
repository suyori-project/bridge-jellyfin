use super::*;

#[tokio::test]
async fn direct_stream_reuses_session_and_binds_subtitles_and_progress_to_item() {
    let app = App::start().await;
    let ep = app.episode().await;
    let inventory = data(app.get(&format!("/Items/{ep}/PlaybackInfo?IsPlayback=false"))).await;
    let option = inventory["MediaSources"][0]["Id"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(option).is_ok());
    assert!(!inventory.to_string().contains("edition-1"));
    let info = data(
        app.post(&format!("/Items/{ep}/PlaybackInfo"))
            .json(&json!({"MediaSourceId":option,"IsPlayback":true})),
    )
    .await;
    assert!(!info.to_string().contains(UPSTREAM_CDN));
    assert!(!info.to_string().contains(&app.api.credential));
    let source = &info["MediaSources"][0];
    let path = source["DirectStreamUrl"].as_str().unwrap();
    let play = &info["PlaySessionId"];
    assert_eq!(source["Protocol"], "Http");
    assert_eq!(source["SupportsTranscoding"], false);
    let expected_relay = format!("{}/media/streams/ticket-session-1", app.api.relay_origin());
    for _ in 0..2 {
        let stream = response(app.get(path), 307).await;
        let loc = stream.headers()["location"].to_str().unwrap();
        assert_eq!(loc, expected_relay);
        assert!(stream.bytes().await.unwrap().is_empty());
    }
    // Follow the relay URL with a real byte-range request.
    let ranged = app
        .client
        .get(&expected_relay)
        .header("range", "bytes=0-15")
        .send()
        .await
        .unwrap();
    assert_eq!(ranged.status(), 206);
    assert_eq!(
        ranged.headers()["content-range"],
        format!("bytes 0-15/{}", RELAY_PAYLOAD.len())
    );
    assert_eq!(ranged.bytes().await.unwrap().as_ref(), &RELAY_PAYLOAD[..16]);
    let sibling = data(app.login(SIBLING)).await;
    response(
        app.raw(path)
            .header("x-emby-token", sibling["AccessToken"].as_str().unwrap()),
        401,
    )
    .await;
    response(app.get(&path.replacen(&ep, ANIME, 1)), 401).await;
    let english = &source["MediaStreams"][2];
    assert_eq!(english["Type"], "Subtitle");
    assert_eq!(english["Codec"], "vtt");
    assert_eq!(source["MediaStreams"].as_array().unwrap().len(), 4);
    let track = english["DeliveryUrl"].as_str().unwrap();
    let file = response(app.get(track), 200).await;
    assert_eq!(file.headers()["content-type"], "text/vtt; charset=utf-8");
    assert!(file.text().await.unwrap().contains("Hello"));
    response(app.get(&track.replace(".vtt", ".srt")), 412).await;
    response(app.get(&track.replace("/2/", "/77/")), 404).await;
    let french = &source["MediaStreams"][3];
    let direct = response(app.get(french["DeliveryUrl"].as_str().unwrap()), 307).await;
    assert_eq!(direct.headers()["location"], app.api.relay_subtitle_url());

    let mut event = json!({"PlaySessionId":play,"ItemId":ANIME,"PositionTicks":12_500_000,
        "MediaSourceId":source["Id"], "IsPaused":true});
    let progress = || app.post("/Sessions/Playing/Progress");
    response(progress().json(&event), 401).await;
    event["ItemId"] = json!(ep);
    for _ in 0..2 {
        response(progress().json(&event), 204).await;
    }
    app.api.fail(Fault::Progress);
    let result = response(app.post("/Sessions/Playing/Stopped").json(&event), 502).await;
    assert!(
        !result
            .text()
            .await
            .unwrap()
            .contains("private progress detail")
    );

    let trace = app.api.trace.lock().unwrap();
    assert_eq!(trace.opens.len(), 1);
    assert_eq!(trace.opens[0].canonical_media_id, SERIES);
    assert_eq!(
        trace.opens[0].canonical_episode_id.as_deref(),
        Some(EPISODE)
    );
    assert_eq!(
        trace.opens[0].preferred_option_id.as_deref(),
        Some("edition-1")
    );
    assert_eq!(trace.opens[0].profile_id, PROFILE);
    assert_eq!(trace.subtitles.len(), 1);
    assert_eq!(trace.subtitles[0].track_id, "en-1");
    assert_eq!(trace.subtitles[0].source_plugin_id, "subtitles");
    assert_eq!(trace.reports.len(), 3);
    let first = &trace.reports[0];
    assert!(first.paused);
    assert_eq!(first.duration_seconds, 1500.);
    assert_eq!(first.position_seconds, 1.25);
    assert_eq!(first.canonical_episode_id.as_deref(), Some(EPISODE));
    assert_eq!(first.idempotency_key, trace.reports[1].idempotency_key);
    assert_eq!(trace.stops.len(), 1);
    assert_eq!(
        trace.stops[0].playback_session_id,
        first.playback_session_id
    );
}

#[tokio::test]
async fn naked_stream_has_a_stop_reference_and_mismatched_sessions_fail() {
    let app = App::start().await;
    let stream = response(app.get(&format!("/Videos/{ANIME}/stream.mkv")), 307).await;
    let id = stream.headers()["x-suyori-play-session-id"]
        .to_str()
        .unwrap();
    let info = data(app.get(&format!("/Items/{ANIME}/PlaybackInfo"))).await;
    let source = info["MediaSources"][0]["Id"].as_str().unwrap();
    response(
        app.get(&format!(
            "/Videos/{ANIME}/stream?MediaSourceId={source}&PlaySessionId={id}"
        )),
        403,
    )
    .await;
    let stop = || app.post("/Sessions/Playing/Stopped");
    response(
        stop().json(&json!({"ItemId":ANIME,"PlaySessionId":id,"Failed":true})),
        204,
    )
    .await;
    response(
        stop().json(
            &json!({"ItemId":ANIME,"PlaySessionId":info["PlaySessionId"],"PositionTicks":u64::MAX}),
        ),
        400,
    )
    .await;
    let trace = app.api.trace.lock().unwrap();
    assert_eq!(trace.opens.len(), 2);
    assert_eq!(trace.stops.len(), 2);
    assert!(trace.reports.is_empty());
}

#[tokio::test]
async fn root_relative_relay_url_resolves_and_stop_revokes_relay_ticket() {
    let app = App::start().await;
    app.api.fail(Fault::RelativeRelay);
    let stream = response(app.get(&format!("/Videos/{ANIME}/stream.mkv")), 307).await;
    let location = stream.headers()["location"].to_str().unwrap().to_owned();
    assert_eq!(
        location,
        format!("{}/media/streams/ticket-session-1", app.api.relay_origin())
    );
    let play = stream.headers()["x-suyori-play-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let full = app.client.get(&location).send().await.unwrap();
    assert_eq!(full.status(), 200);
    assert_eq!(full.bytes().await.unwrap().as_ref(), RELAY_PAYLOAD);
    response(
        app.post("/Sessions/Playing/Stopped")
            .json(&json!({"ItemId":ANIME,"PlaySessionId":play,"Failed":true})),
        204,
    )
    .await;
    let revoked = app.client.get(&location).send().await.unwrap();
    assert_eq!(revoked.status(), 410);
}
