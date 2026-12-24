use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::routing::{get, patch, post};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::time::UNIX_EPOCH;
use subnova_core::{AppConfig, Project, SubtitleCue, WaveformPeaksResponse};
use subnova_db::Database;
use subnova_media::waveform_peaks::{waveform_cache_key, DEFAULT_PEAKS_PER_SECOND, SAMPLE_RATE_HZ};
use subnova_server::routes::phase4_media;
use subnova_server::state::AppState;
use tower::ServiceExt;

fn build_phase4_test_app() -> (tempfile::TempDir, AppState, Router) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let config = AppConfig::for_test(tmp.path(), None);
    config.ensure_dirs().expect("ensure dirs");
    let db = Database::open(&config.db_path()).expect("open db");
    let state = AppState::new(config, db, Some(true), false);

    let router = Router::new()
        .route(
            "/api/media/waveform/peaks",
            post(phase4_media::post_waveform_peaks).get(phase4_media::get_waveform_peaks),
        )
        .route(
            "/api/projects/:project_id/preview.ass",
            get(phase4_media::get_live_ass_preview),
        )
        .route(
            "/api/projects/:project_id/cues/:cue_id/timing",
            patch(phase4_media::patch_cue_timing),
        )
        .route(
            "/api/media/whisper/status",
            get(phase4_media::get_whisper_status),
        )
        .route(
            "/api/media/whisper/download",
            post(phase4_media::download_whisper_asset),
        )
        .route(
            "/api/media/whisper/transcribe",
            post(phase4_media::transcribe_with_whisper),
        )
        .with_state(state.clone());

    (tmp, state, router)
}

async fn send_json(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder().method(method).uri(uri);
    let req = if let Some(b) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string()))
            .expect("build json request")
    } else {
        builder.body(Body::empty()).expect("build empty request")
    };

    let resp = app.clone().oneshot(req).await.expect("router oneshot");
    let status = resp.status();
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

fn make_project(id: &str, original_filename: &str, raw_ass_header: Option<&str>, cues: Vec<SubtitleCue>) -> Project {
    Project {
        id: id.to_string(),
        name: "Phase 4 Test".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: Some(original_filename.to_string()),
        raw_ass_header: raw_ass_header.map(ToOwned::to_owned),
        source_lang: "en".to_string(),
        target_lang: "ar".to_string(),
        style_preset: "modern_standard_arabic".to_string(),
        created_at: 0.0,
        updated_at: 0.0,
        cues,
        glossary: Vec::new(),
        speaker_map: Default::default(),
    }
}

#[tokio::test]
async fn live_ass_preview_for_srt_and_ass_projects() {
    let (_tmp, state, app) = build_phase4_test_app();

    let srt_proj = make_project(
        "proj-srt",
        "episode1.srt",
        None,
        vec![SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 3500,
            text: "Hello world".to_string(),
            translated_text: "مرحبا بالعالم".to_string(),
            ..Default::default()
        }],
    );

    let custom_header = "[Script Info]\nTitle: My Anime\nPlayResX: 1920\nPlayResY: 1080\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Signs,CustomFont,40,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,8,20,20,20,1";
    let ass_proj = make_project(
        "proj-ass",
        "episode2.ass",
        Some(custom_header),
        vec![SubtitleCue {
            id: 1,
            start_ms: 500,
            end_ms: 2500,
            text: "Sign text".to_string(),
            translated_text: "نص اللافتة".to_string(),
            style: Some("Signs".to_string()),
            ..Default::default()
        }],
    );

    state
        .db
        .run_blocking(move |db| {
            db.save_project(&srt_proj)?;
            db.save_project(&ass_proj)?;
            Ok(())
        })
        .await
        .expect("seed projects");

    let (status, body) = send_json(&app, "GET", "/api/projects/proj-srt/preview.ass", None).await;
    assert_eq!(status, StatusCode::OK);
    let ass_srt = body["ass_content"].as_str().expect("ass_content");
    assert!(ass_srt.contains("PlayResX: 1920"));
    assert!(ass_srt.contains("مرحبا بالعالم"));
    assert_eq!(body["cue_count"], 1);

    let (status, body) = send_json(&app, "GET", "/api/projects/proj-ass/preview.ass", None).await;
    assert_eq!(status, StatusCode::OK);
    let ass_custom = body["ass_content"].as_str().expect("ass_content");
    assert!(ass_custom.contains("Title: My Anime"));
    assert!(ass_custom.contains("PlayResX: 1920"));
    assert!(ass_custom.contains("نص اللافتة"));

    let (missing_status, _) =
        send_json(&app, "GET", "/api/projects/does-not-exist/preview.ass", None).await;
    assert_eq!(missing_status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn cue_timing_drag_persists_clamps_overlap_and_broadcasts_cue_delta() {
    let (_tmp, state, app) = build_phase4_test_app();
    let mut rx = state.ws_manager.subscribe();

    let proj = make_project(
        "proj-drag",
        "episode.srt",
        None,
        vec![
            SubtitleCue {
                id: 1,
                start_ms: 1000,
                end_ms: 2000,
                text: "First".to_string(),
                translated_text: "الأول".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2500,
                end_ms: 4000,
                text: "Second".to_string(),
                translated_text: "الثاني".to_string(),
                ..Default::default()
            },
        ],
    );

    state
        .db
        .run_blocking(move |db| db.save_project(&proj))
        .await
        .expect("seed project");

    // Attempt to drag cue 2 earlier than cue 1's end (2000ms) with prevent_overlap=true
    let (status, body) = send_json(
        &app,
        "PATCH",
        "/api/projects/proj-drag/cues/2/timing",
        Some(json!({
            "start_ms": 1500,
            "end_ms": 4200,
            "prevent_overlap": true
        })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let updated_start = body["cue"]["start_ms"].as_i64().expect("start_ms");
    let updated_end = body["cue"]["end_ms"].as_i64().expect("end_ms");
    assert_eq!(updated_start, 2000);
    assert_eq!(updated_end, 4200);

    // Verify DB persistence
    let reloaded = state
        .db
        .run_blocking(|db| db.get_project("proj-drag"))
        .await
        .expect("db get")
        .expect("project exists");
    let cue2 = reloaded.cues.iter().find(|c| c.id == 2).expect("cue 2");
    assert_eq!(cue2.start_ms, 2000);
    assert_eq!(cue2.end_ms, 4200);

    // Verify WS cue_delta broadcast
    let raw_msg = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
        .await
        .expect("ws timeout")
        .expect("ws msg");
    let msg: Value = serde_json::from_str(&raw_msg).expect("parse ws json");
    assert_eq!(msg["event"], "cue_delta");
    assert_eq!(msg["data"]["project_id"], "proj-drag");
    assert_eq!(msg["data"]["source"], "timing_drag");
    let patch = &msg["data"]["patches"][0];
    assert_eq!(patch["cue_id"], 2);
    assert_eq!(patch["start_ms"], 2000);
    assert_eq!(patch["end_ms"], 4200);
}

#[tokio::test]
async fn whisper_status_and_invalid_download_target_diagnostics() {
    let (_tmp, _state, app) = build_phase4_test_app();

    let (status, body) = send_json(&app, "GET", "/api/media/whisper/status", None).await;
    assert_eq!(status, StatusCode::OK);
    let models = body["models"].as_array().expect("models array");
    assert_eq!(models.len(), 4);

    let (bad_status, _bad_body) = send_json(
        &app,
        "POST",
        "/api/media/whisper/download",
        Some(json!({ "target": "invalid_target" })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn waveform_peaks_rejects_missing_file_and_returns_cached_hit() {
    let (tmp, state, app) = build_phase4_test_app();

    let missing_path = tmp.path().join("definitely_missing.mkv");
    let (bad_status, _) = send_json(
        &app,
        "POST",
        "/api/media/waveform/peaks",
        Some(json!({ "media_path": missing_path.to_string_lossy() })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);

    // Pre-seed cache file for a real dummy file
    let media_file = tmp.path().join("cached_episode.mkv");
    std::fs::write(&media_file, b"dummy-media-payload").expect("write media");
    let meta = std::fs::metadata(&media_file).expect("metadata");
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let key = waveform_cache_key(&media_file, meta.len(), mtime_ns, DEFAULT_PEAKS_PER_SECOND);
    let waveforms_dir = state.config.waveforms_dir();
    std::fs::create_dir_all(&waveforms_dir).expect("create waveforms dir");
    let cache_path = waveforms_dir.join(format!("{key}.peaks.json"));

    let seeded = WaveformPeaksResponse {
        media_path: media_file.to_string_lossy().into_owned(),
        duration_ms: 3200,
        sample_rate_hz: SAMPLE_RATE_HZ,
        peaks_per_second: DEFAULT_PEAKS_PER_SECOND,
        peaks: vec![10, 50, 200, 120],
        cached: false,
    };
    let bytes = serde_json::to_vec(&seeded).expect("serialize seeded");
    std::fs::write(&cache_path, bytes).expect("write cache");

    let (ok_status, body) = send_json(
        &app,
        "POST",
        "/api/media/waveform/peaks",
        Some(json!({ "media_path": media_file.to_string_lossy() })),
    )
    .await;
    assert_eq!(ok_status, StatusCode::OK);
    assert_eq!(body["cached"], true);
    assert_eq!(body["duration_ms"], 3200);
    assert_eq!(body["peaks"], json!([10, 50, 200, 120]));
}
