use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use subnova_core::{AppConfig, Project};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tempfile::TempDir;
use tower::ServiceExt;

fn setup_app() -> (TempDir, axum::Router, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let config = AppConfig::for_test(dir.path(), Some("media-tok".to_string()));
    config.ensure_dirs().expect("ensure dirs");
    let db = Database::open(&config.db_path()).expect("open db");
    let state = AppState::new(config, db, Some(true), false);
    let router = build_router(state.clone());
    (dir, router, state)
}

async fn json_body(res: axum::response::Response) -> serde_json::Value {
    let bytes = res.into_body().collect().await.expect("body").to_bytes();
    serde_json::from_slice(&bytes).expect("valid json")
}

fn fixture_srt() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("test_sub.srt")
}

fn create_av_sub_mkv(out: &Path) {
    let srt = fixture_srt();
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=160x120:d=5:r=10",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=11025:cl=mono",
            "-i",
            &srt.to_string_lossy(),
            "-t",
            "5",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-c:s",
            "srt",
            &out.to_string_lossy(),
        ])
        .status()
        .expect("ffmpeg av+sub mkv");
    assert!(status.success());
}

#[tokio::test]
async fn test_media_stream_range_206_and_extension_guard_403() {
    let (dir, app, _state) = setup_app();
    let ext_dir = dir.path().join("media_files");
    std::fs::create_dir_all(&ext_dir).unwrap();

    let mp4_path = ext_dir.join("clip.mp4");
    std::fs::write(&mp4_path, b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ").unwrap();

    let txt_path = ext_dir.join("secret.txt");
    std::fs::write(&txt_path, b"not media").unwrap();

    // 403 on disallowed extension
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/media/stream?path={}&token=media-tok",
                    txt_path.to_string_lossy()
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 206 Partial Content on Range request
    let res = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/media/stream?path={}&token=media-tok",
                    mp4_path.to_string_lossy()
                ))
                .header(header::RANGE, "bytes=0-9")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        res.headers().get(header::ACCEPT_RANGES).unwrap(),
        "bytes"
    );
    assert_eq!(
        res.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes 0-9/36"
    );
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], b"0123456789");
}

#[tokio::test]
async fn test_media_upload_inspect_extract_waveform_mux_and_cancel() {
    let (dir, app, state) = setup_app();
    let ext_dir = dir.path().join("ext");
    std::fs::create_dir_all(&ext_dir).unwrap();
    let mkv_path = ext_dir.join("test_ep.mkv");
    create_av_sub_mkv(&mkv_path);

    // Create project
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/projects")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Media Pipeline Test",
                        "media_path": mkv_path.to_string_lossy(),
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let proj: Project = serde_json::from_value(json_body(res).await).unwrap();

    // Inspect
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/inspect")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "media_path": mkv_path.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let inspect_json = json_body(res).await;
    let sub_track = inspect_json["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["track_type"] == "subtitle")
        .expect("subtitle track");
    let stream_idx = sub_track["index"].as_i64().unwrap();

    // Extract track
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/extract-track")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": proj.id,
                        "media_path": mkv_path.to_string_lossy(),
                        "stream_index": stream_idx,
                        "codec_name": "subrip",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let ext_json = json_body(res).await;
    assert_eq!(ext_json["status"], "extracted");
    assert_eq!(ext_json["cues_count"], 2);

    // Extract waveform (first run uncached, second run cached)
    let res1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/extract-waveform")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "media_path": mkv_path.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res1.status(), StatusCode::OK);
    let wav1 = json_body(res1).await;
    assert_eq!(wav1["cached"], false);

    let res2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/extract-waveform")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "media_path": mkv_path.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::OK);
    let wav2 = json_body(res2).await;
    assert_eq!(wav2["cached"], true);

    // Soft-mux video
    let res_mux = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/mux")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": proj.id,
                        "video_path": mkv_path.to_string_lossy(),
                        "mux_type": "soft",
                        "target_format": "mkv",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_mux.status(), StatusCode::OK);
    let mux_json = json_body(res_mux).await;
    assert_eq!(mux_json["status"], "success");
    assert!(Path::new(mux_json["output_path"].as_str().unwrap()).is_file());

    // Upload video with traversal filename sanitization
    let boundary = "----SubNovaTestBoundary";
    let mut multipart_body = Vec::new();
    multipart_body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"../../evil/clip.mp4\"\r\nContent-Type: video/mp4\r\n\r\n").as_bytes(),
    );
    multipart_body.extend_from_slice(b"FAKE_MP4_DATA");
    multipart_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let res_up = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/upload")
                .header("X-SubNova-Token", "media-tok")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(multipart_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_up.status(), StatusCode::OK);
    let up_json = json_body(res_up).await;
    let uploaded_path = PathBuf::from(up_json["media_path"].as_str().unwrap());
    assert!(uploaded_path.starts_with(state.config.media_dir()));
    assert_eq!(up_json["original_filename"], "clip.mp4");

    // Cancel task endpoint
    let res_cancel = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/tasks/cancel")
                .header("X-SubNova-Token", "media-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "task_id": "nonexistent-task" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_cancel.status(), StatusCode::OK);
    let cancel_json = json_body(res_cancel).await;
    assert_eq!(cancel_json["status"], "not_running");
}
