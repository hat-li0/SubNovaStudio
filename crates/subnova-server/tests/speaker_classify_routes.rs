use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::time::Duration;
use subnova_core::{
    AppConfig, CueReviewStatus, GenderLabel, LabelSource, Project, SubtitleCue,
};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use subnova_subtitles::factory::serialize_subtitles;
use subnova_subtitles::{ExportMode, SerializeOptions, SubtitleFormat};
use tempfile::TempDir;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn make_state(tmp: &TempDir) -> AppState {
    let db_path = tmp.path().join("test.db");
    let db = Database::open(&db_path).expect("open temp db");
    let mut config = AppConfig::load(None);
    config.session_token = None;
    AppState::new(config, db, None, false)
}

fn make_cue(id: i64, start_ms: i64, end_ms: i64, text: &str, status: CueReviewStatus) -> SubtitleCue {
    SubtitleCue {
        id,
        start_ms,
        end_ms,
        text: text.to_string(),
        translated_text: String::new(),
        speaker: None,
        style: Some("Default".to_string()),
        review_status: status,
        ..Default::default()
    }
}

fn seed_project(state: &AppState, project_id: &str, cues: Vec<SubtitleCue>) {
    let project = Project {
        id: project_id.to_string(),
        name: "Classify Test Project".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: None,
        raw_ass_header: None,
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: "modern_standard_arabic".to_string(),
        created_at: 0.0,
        updated_at: 0.0,
        cues,
        glossary: Vec::new(),
        speaker_map: std::collections::HashMap::new(),
    };
    state
        .db
        .create_project(&project)
        .expect("seed project in db");
}

async fn send_json(
    app: &axum::Router,
    method_str: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method_str)
        .uri(uri)
        .header("content-type", "application/json");
    let req = match body {
        Some(v) => builder
            .body(Body::from(serde_json::to_vec(&v).expect("serialize req")))
            .expect("build req"),
        None => builder.body(Body::empty()).expect("build req"),
    };
    let resp = app.clone().oneshot(req).await.expect("oneshot request");
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("read body")
        .to_bytes();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

#[tokio::test]
async fn full_speaker_classify_lifecycle_patch_and_delete() {
    let mock = MockServer::start().await;
    let model_json = json!({
        "labels": [
            {"id": 1, "s": "Alice", "sg": "female", "a": "Bob", "ag": "male", "c": 0.91},
            {"id": 2, "s": "Bob", "sg": "male", "a": "Alice", "ag": "female", "c": 0.88}
        ]
    });
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "message": {
                "role": "assistant",
                "content": model_json.to_string()
            },
            "done": true
        })))
        .mount(&mock)
        .await;

    let tmp = TempDir::new().expect("tempdir");
    let state = make_state(&tmp);
    let project_id = "proj-lifecycle";
    let mut locked_cue = make_cue(3, 5000, 6500, "Stay locked!", CueReviewStatus::Locked);
    locked_cue.classified_speaker = Some("LockedOriginal".to_string());
    locked_cue.speaker_gender = Some(GenderLabel::Female);
    locked_cue.label_source = Some(LabelSource::Manual);

    seed_project(
        &state,
        project_id,
        vec![
            make_cue(1, 0, 2000, "Hello Bob!", CueReviewStatus::Draft),
            make_cue(2, 2100, 4000, "Hi Alice!", CueReviewStatus::Draft),
            locked_cue,
        ],
    );

    let mut rx = state.ws_manager.subscribe();
    let app = build_router(state.clone());

    let (start_status, start_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/start"),
        Some(json!({
            "model_override": {
                "provider": "ollama",
                "model": "qwen2.5:7b",
                "endpoint_url": mock.uri()
            }
        })),
    )
    .await;
    assert_eq!(start_status, StatusCode::ACCEPTED, "body={start_body}");
    assert_eq!(start_body["status"], "started");
    assert_eq!(start_body["eligible_cues"], 2);
    assert!(start_body["snapshot_id"].is_string());

    // Snapshot created before mutation.
    let snapshots = state
        .db
        .list_project_snapshots(project_id)
        .expect("list snapshots");
    assert!(
        snapshots
            .iter()
            .any(|s| s.label == "Before speaker classification"),
        "expected automatic pre-mutation snapshot"
    );

    // Wait for cue_delta (speaker_classify) and speaker_classify_progress (completed).
    let mut saw_classify_delta = false;
    let mut saw_completed = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && (!saw_classify_delta || !saw_completed) {
        let msg = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("ws timeout")
            .expect("ws recv");
        let evt: Value = serde_json::from_str(&msg).expect("ws json");
        if evt["event"] == "cue_delta" && evt["data"]["source"] == "speaker_classify" {
            saw_classify_delta = true;
            let patches = evt["data"]["patches"].as_array().expect("patches array");
            assert_eq!(patches.len(), 2);
        }
        if evt["event"] == "speaker_classify_progress" && evt["data"]["status"] == "completed" {
            saw_completed = true;
        }
    }
    assert!(saw_classify_delta, "expected speaker_classify cue_delta event");
    assert!(saw_completed, "expected completed progress event");

    // Verify DB state: cues 1 & 2 classified, cue 3 untouched.
    let proj = state
        .db
        .get_project(project_id)
        .expect("get project")
        .expect("project exists");
    let c1 = proj.cues.iter().find(|c| c.id == 1).expect("cue 1");
    let c2 = proj.cues.iter().find(|c| c.id == 2).expect("cue 2");
    let c3 = proj.cues.iter().find(|c| c.id == 3).expect("cue 3");
    assert_eq!(c1.classified_speaker.as_deref(), Some("Alice"));
    assert_eq!(c1.speaker_gender, Some(GenderLabel::Female));
    assert_eq!(c1.label_source, Some(LabelSource::AiPrepass));
    assert_eq!(c2.classified_speaker.as_deref(), Some("Bob"));
    assert_eq!(c2.speaker_gender, Some(GenderLabel::Male));
    assert_eq!(c3.classified_speaker.as_deref(), Some("LockedOriginal"));
    assert_eq!(c3.label_source, Some(LabelSource::Manual));

    // PATCH /cue-labels: update cue 1 (becomes Manual) and attempt cue 3 (skipped as Locked).
    let (patch_status, patch_body) = send_json(
        &app,
        "PATCH",
        &format!("/api/projects/{project_id}/cue-labels"),
        Some(json!({
            "patches": [
                {
                    "cue_id": 1,
                    "classified_speaker": "AliceRenamed",
                    "addressee": "Charlie"
                },
                {
                    "cue_id": 3,
                    "classified_speaker": "ShouldNotOverwrite"
                }
            ]
        })),
    )
    .await;
    assert_eq!(patch_status, StatusCode::OK, "body={patch_body}");
    assert_eq!(patch_body["updated_count"], 1);
    assert_eq!(patch_body["skipped_locked_ids"], json!([3]));

    let mut saw_review_delta = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && !saw_review_delta {
        let msg = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("ws timeout")
            .expect("ws recv");
        let evt: Value = serde_json::from_str(&msg).expect("ws json");
        if evt["event"] == "cue_delta" && evt["data"]["source"] == "label_review" {
            saw_review_delta = true;
            let patches = evt["data"]["patches"].as_array().expect("patches");
            assert_eq!(patches.len(), 1);
            assert_eq!(patches[0]["cue_id"], 1);
            assert_eq!(patches[0]["clear_classification"], true);
            assert_eq!(patches[0]["classified_speaker"], "AliceRenamed");
            assert_eq!(patches[0]["label_source"], "manual");
        }
    }
    assert!(saw_review_delta, "expected label_review cue_delta");

    // DELETE /cue-labels with ai_only=true: clears cue 2 (AiPrepass), preserves cue 1 (Manual), skips cue 3 (Locked).
    let (del_ai_status, del_ai_body) = send_json(
        &app,
        "DELETE",
        &format!("/api/projects/{project_id}/cue-labels"),
        Some(json!({ "ai_only": true })),
    )
    .await;
    assert_eq!(del_ai_status, StatusCode::OK, "body={del_ai_body}");
    assert_eq!(del_ai_body["updated_count"], 1);
    assert_eq!(del_ai_body["skipped_locked_ids"], json!([3]));

    let proj_after_ai = state
        .db
        .get_project(project_id)
        .expect("get project")
        .expect("exists");
    let c1_after = proj_after_ai.cues.iter().find(|c| c.id == 1).expect("c1");
    let c2_after = proj_after_ai.cues.iter().find(|c| c.id == 2).expect("c2");
    let c3_after = proj_after_ai.cues.iter().find(|c| c.id == 3).expect("c3");
    assert_eq!(c1_after.classified_speaker.as_deref(), Some("AliceRenamed"));
    assert_eq!(c1_after.label_source, Some(LabelSource::Manual));
    assert!(c2_after.classified_speaker.is_none());
    assert!(c2_after.label_source.is_none());
    assert_eq!(c3_after.classified_speaker.as_deref(), Some("LockedOriginal"));

    // DELETE /cue-labels with ai_only=false: clears cue 1 (Manual), skips cue 3 (Locked).
    let (del_all_status, del_all_body) = send_json(
        &app,
        "DELETE",
        &format!("/api/projects/{project_id}/cue-labels"),
        Some(json!({ "ai_only": false })),
    )
    .await;
    assert_eq!(del_all_status, StatusCode::OK, "body={del_all_body}");
    assert_eq!(del_all_body["updated_count"], 1);
    assert_eq!(del_all_body["skipped_locked_ids"], json!([3]));

    let mut saw_clear_delta = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && !saw_clear_delta {
        let msg = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("ws timeout")
            .expect("ws recv");
        let evt: Value = serde_json::from_str(&msg).expect("ws json");
        if evt["event"] == "cue_delta"
            && evt["data"]["source"] == "label_clear"
            && evt["data"]["patches"][0]["cue_id"] == 1
        {
            saw_clear_delta = true;
            assert_eq!(evt["data"]["patches"][0]["clear_classification"], true);
        }
    }
    assert!(saw_clear_delta, "expected label_clear cue_delta for cue 1");

    let proj_final = state
        .db
        .get_project(project_id)
        .expect("get project")
        .expect("exists");
    let c1_final = proj_final.cues.iter().find(|c| c.id == 1).expect("c1");
    let c3_final = proj_final.cues.iter().find(|c| c.id == 3).expect("c3");
    assert!(c1_final.classified_speaker.is_none());
    assert!(c1_final.label_source.is_none());
    assert_eq!(c3_final.classified_speaker.as_deref(), Some("LockedOriginal"));
}

#[tokio::test]
async fn duplicate_start_returns_409_and_cancel_stops_job() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(800))
                .set_body_json(json!({
                    "message": {
                        "role": "assistant",
                        "content": "{\"labels\":[{\"id\":1,\"s\":\"Alice\",\"sg\":\"female\",\"a\":\"Bob\",\"ag\":\"male\",\"c\":0.9}]}"
                    },
                    "done": true
                })),
        )
        .mount(&mock)
        .await;

    let tmp = TempDir::new().expect("tempdir");
    let state = make_state(&tmp);
    let project_id = "proj-conflict";
    seed_project(
        &state,
        project_id,
        vec![make_cue(1, 0, 2000, "Hello there!", CueReviewStatus::Draft)],
    );

    let mut rx = state.ws_manager.subscribe();
    let app = build_router(state.clone());

    let start_payload = json!({
        "task_id": "task-conflict-1",
        "model_override": {
            "provider": "ollama",
            "model": "qwen2.5:7b",
            "endpoint_url": mock.uri()
        }
    });

    let (first_status, first_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/start"),
        Some(start_payload.clone()),
    )
    .await;
    assert_eq!(first_status, StatusCode::ACCEPTED, "body={first_body}");

    // Second start while first is in-flight must return 409 Conflict.
    let (second_status, second_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/start"),
        Some(start_payload),
    )
    .await;
    assert_eq!(second_status, StatusCode::CONFLICT, "body={second_body}");
    assert_eq!(
        second_body["detail"]["code"],
        "speaker_classify_in_progress"
    );

    // Cancel the running job.
    let (cancel_status, cancel_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/cancel"),
        Some(json!({ "task_id": "task-conflict-1" })),
    )
    .await;
    assert_eq!(cancel_status, StatusCode::OK, "body={cancel_body}");
    assert_eq!(cancel_body["cancelled"], true);

    let mut saw_cancelled = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline && !saw_cancelled {
        let msg = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("ws timeout")
            .expect("ws recv");
        let evt: Value = serde_json::from_str(&msg).expect("ws json");
        if evt["event"] == "speaker_classify_progress" && evt["data"]["status"] == "cancelled" {
            saw_cancelled = true;
        }
    }
    assert!(saw_cancelled, "expected cancelled progress event");
}

#[tokio::test]
async fn inflight_cancel_aborts_promptly_and_allows_immediate_restart() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(10))
                .set_body_json(json!({
                    "message": {
                        "role": "assistant",
                        "content": "{\"labels\":[{\"id\":1,\"s\":\"Alice\",\"sg\":\"female\",\"a\":\"Bob\",\"ag\":\"male\",\"c\":0.9}]}"
                    },
                    "done": true
                })),
        )
        .mount(&mock)
        .await;

    let tmp = TempDir::new().expect("tempdir");
    let state = make_state(&tmp);
    let project_id = "proj-cancel-restart";
    seed_project(
        &state,
        project_id,
        vec![make_cue(1, 0, 2000, "Slow line!", CueReviewStatus::Draft)],
    );

    let mut rx = state.ws_manager.subscribe();
    let app = build_router(state.clone());

    let start_payload_1 = json!({
        "task_id": "task-slow-1",
        "model_override": {
            "provider": "ollama",
            "model": "qwen2.5:7b",
            "endpoint_url": mock.uri()
        }
    });

    let (first_status, first_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/start"),
        Some(start_payload_1),
    )
    .await;
    assert_eq!(first_status, StatusCode::ACCEPTED, "body={first_body}");

    let cancel_started = tokio::time::Instant::now();
    let (cancel_status, cancel_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/cancel"),
        Some(json!({ "task_id": "task-slow-1" })),
    )
    .await;
    assert_eq!(cancel_status, StatusCode::OK, "body={cancel_body}");
    assert_eq!(cancel_body["cancelled"], true);

    let mut saw_cancelled_count = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && saw_cancelled_count == 0 {
        let msg = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("ws timeout waiting for cancelled")
            .expect("ws recv");
        let evt: Value = serde_json::from_str(&msg).expect("ws json");
        if evt["event"] == "speaker_classify_progress" && evt["data"]["status"] == "cancelled" {
            saw_cancelled_count += 1;
        }
    }
    assert_eq!(saw_cancelled_count, 1, "expected authoritative cancelled event");
    assert!(
        cancel_started.elapsed() < Duration::from_secs(2),
        "cancellation took too long: {:?}",
        cancel_started.elapsed()
    );

    // Restart immediately; ActiveClassifyGuard must already be dropped (no 409 Conflict).
    let start_payload_2 = json!({
        "task_id": "task-slow-2",
        "model_override": {
            "provider": "ollama",
            "model": "qwen2.5:7b",
            "endpoint_url": mock.uri()
        }
    });
    let (restart_status, restart_body) = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/start"),
        Some(start_payload_2),
    )
    .await;
    assert_eq!(restart_status, StatusCode::ACCEPTED, "body={restart_body}");

    // Clean up second task.
    let _ = send_json(
        &app,
        "POST",
        &format!("/api/projects/{project_id}/classify-speakers/cancel"),
        Some(json!({ "task_id": "task-slow-2" })),
    )
    .await;
}

#[test]
fn zero_leak_export_all_five_formats() {
    let cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 2500,
            text: "{\\an8\\i1}Hello{\\i0}".to_string(),
            translated_text: "{\\an8\\i1}مرحباً{\\i0}".to_string(),
            speaker: Some("OrigAssName".to_string()),
            style: Some("Default".to_string()),
            classified_speaker: Some("SENTINEL_CLF_SPK".to_string()),
            speaker_gender: Some(GenderLabel::Female),
            addressee: Some("SENTINEL_ADDRESSEE".to_string()),
            addressee_gender: Some(GenderLabel::Male),
            label_confidence: Some(0.93),
            label_source: Some(LabelSource::AiPrepass),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 3000,
            end_ms: 5000,
            text: "{\\p1}m 0 0 l 10 0 10 10{\\p0}".to_string(),
            translated_text: "{\\p1}m 0 0 l 10 0 10 10{\\p0}".to_string(),
            speaker: Some("OrigAssName".to_string()),
            style: Some("Default".to_string()),
            classified_speaker: Some("SENTINEL_CLF_SPK".to_string()),
            speaker_gender: Some(GenderLabel::Female),
            addressee: Some("SENTINEL_ADDRESSEE".to_string()),
            addressee_gender: Some(GenderLabel::Male),
            label_confidence: Some(0.93),
            label_source: Some(LabelSource::AiPrepass),
            ..Default::default()
        },
    ];

    let sentinels = [
        "SENTINEL_CLF_SPK",
        "SENTINEL_ADDRESSEE",
        "female",
        "male",
        "0.93",
        "ai_prepass",
    ];

    let formats = [
        SubtitleFormat::Ass,
        SubtitleFormat::Srt,
        SubtitleFormat::Vtt,
        SubtitleFormat::Sbv,
        SubtitleFormat::Sub,
    ];

    for fmt in formats {
        let opts = SerializeOptions {
            mode: ExportMode::Translated,
            ..Default::default()
        };
        let output = serialize_subtitles(fmt, &cues, &opts);
        let lower = output.to_ascii_lowercase();
        for sentinel in sentinels {
            assert!(
                !lower.contains(&sentinel.to_ascii_lowercase()),
                "format {fmt:?} leaked sentinel '{sentinel}' in output:\n{output}"
            );
        }

        if fmt == SubtitleFormat::Ass {
            assert!(
                output.contains("OrigAssName"),
                "ASS export lost original speaker name:\n{output}"
            );
            assert!(
                output.contains("{\\an8\\i1}"),
                "ASS export lost override tags:\n{output}"
            );
            assert!(
                output.contains("{\\p1}m 0 0 l 10 0 10 10{\\p0}"),
                "ASS export lost vector drawing cue:\n{output}"
            );
        }
    }
}
