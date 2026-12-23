//! Explicit container test runner. The Python side owns the images and temporary mounts.
use super::support::{EPISODE, Fixture, PROFILE, SERIES};
use axum_server::tls_rustls::RustlsConfig;
use std::path::PathBuf;
use std::process::Command;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker or Podman, run python3 tests/container.py"]
async fn jellyfin_client() {
    let folder =
        PathBuf::from(std::env::var_os("JELLYFIN_TEST_DIR").expect("run tests/container.py"));
    let fixture = Fixture::new();
    std::fs::write(folder.join("session"), &fixture.credential).unwrap();
    let _ = suyori_plugin_sdk::rustls::crypto::aws_lc_rs::default_provider().install_default();
    let tls = RustlsConfig::from_pem_file(folder.join("server.crt"), folder.join("server.key"))
        .await
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    fixture.set_relay_origin(format!("https://{addr}"));
    let service = fixture.router().into_make_service();
    let server = tokio::spawn(async move {
        axum_server::from_tcp_rustls(listener, tls)
            .unwrap()
            .serve(service)
            .await
            .unwrap();
    });
    let result = tokio::task::spawn_blocking(move || {
        Command::new("python3")
            .args([
                "-B",
                "tests/container.py",
                "probe",
                &format!("https://{addr}"),
            ])
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    server.abort();
    assert!(result.success());
    let trace = fixture.trace.lock().unwrap();
    assert_eq!(trace.opens.len(), 1);
    assert_eq!(trace.opens[0].canonical_media_id, SERIES);
    assert_eq!(
        trace.opens[0].canonical_episode_id.as_deref(),
        Some(EPISODE)
    );
    assert_eq!(trace.opens[0].profile_id, PROFILE);
    assert_eq!(
        trace.opens[0].preferred_option_id.as_deref(),
        Some("edition-1")
    );
    assert_eq!(trace.reports.len(), 3);
    assert_eq!(trace.reports[1].position_seconds, 12.5);
    assert!(trace.reports[1].paused);
    assert_eq!(trace.subtitles.len(), 1);
    assert_eq!(trace.stops.len(), 1);
    assert_eq!(
        trace.stops[0].playback_session_id,
        trace.reports[2].playback_session_id
    );
}
