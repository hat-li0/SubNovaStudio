use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use subnova_core::{AppConfig, Project, SubtitleCue};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tempfile::TempDir;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn setup_app() -> (TempDir, axum::Router, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let config = AppConfig::for_test(dir.path(), Some("ai-tok".to_string()));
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

#[tokio::test]
async fn test_oracle_41_43_translation_job_isolated_retry_and_session_cache_routes() {
    let (_dir, app, state) = setup_app();
    let mock_llm = MockServer::start().await;

    // First batch returns cue 1 valid Arabic, cue 2 untranslated English ("World")
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": {
                    "content": "[{\"id\": 1, \"translation\": \"مرحباً\"}, {\"id\": 2, \"translation\": \"World\"}]"
                },
                "finish_reason": "stop"
            }]
        })))
        .up_to_n_times(1)
        .mount(&mock_llm)
        .await;

    // Isolated retry for cue 2 still fails (returns English) -> must clear stale translated_text in SQLite
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[{\"id\": 2, \"translation\": \"World\"}]" },
                "finish_reason": "stop"
            }]
        })))
        .mount(&mock_llm)
        .await;

    let proj = Project {
        id: "proj-ai-1".to_string(),
        name: "AI Test".to_string(),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "Hello".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 1500,
                end_ms: 2500,
                text: "World".to_string(),
                translated_text: "نص قديم".to_string(),
                ..Default::default()
            },
        ],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.create_project(&proj).unwrap();

    // Estimate tokens
    let res_est = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/translate/estimate")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": "proj-ai-1",
                        "config": {
                            "provider": "lmstudio",
                            "endpoint_url": format!("{}/v1", mock_llm.uri()),
                            "model": "qwen2.5-7b",
                            "batch_size": 5
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_est.status(), StatusCode::OK);
    let est = json_body(res_est).await;
    assert_eq!(est["cues_count"], 2);
    assert_eq!(est["is_free"], true);

    // Start translation
    let res_start = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/translate/start")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": "proj-ai-1",
                        "config": {
                            "provider": "lmstudio",
                            "endpoint_url": format!("{}/v1", mock_llm.uri()),
                            "model": "qwen2.5-7b",
                            "batch_size": 5,
                            "use_translation_cache": true,
                            "bidi_rlm_anchor": false
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_start.status(), StatusCode::OK);

    // Wait for background translation job to finish
    for _ in 0..40 {
        if !state.translation_queue.is_session_running("proj-ai-1").await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    let updated_proj = state.db.get_project("proj-ai-1").unwrap().unwrap();
    assert_eq!(updated_proj.cues[0].translated_text, "مرحباً");
    assert_eq!(
        updated_proj.cues[1].translated_text, "",
        "stale translation must be cleared when isolated retry still fails"
    );

    // Session cache stats & isolated clear
    let res_stats = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/sessions/proj-ai-1/cache")
                .header("X-SubNova-Token", "ai-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_stats.status(), StatusCode::OK);
    let stats = json_body(res_stats).await;
    assert_eq!(stats["entries_count"], 1);

    let res_clear = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/sessions/proj-ai-1/cache")
                .header("X-SubNova-Token", "ai-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_clear.status(), StatusCode::OK);
    let cleared = json_body(res_clear).await;
    assert_eq!(cleared["cleared"], true);
    assert_eq!(cleared["entries_removed"], 1);

    // Settings validation (batch_size 1..=50)
    let res_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/translate/settings")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::json!({ "batch_size": 99 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_bad.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let res_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/translate/settings")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "translation_preset": "anime_context", "batch_size": 8 })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_ok.status(), StatusCode::OK);

    // Provider keys DPAPI CRUD
    let res_k = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/translate/keys")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "provider": "openai", "api_key": "sk-test1234567890" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_k.status(), StatusCode::OK);
    let k_json = json_body(res_k).await;
    assert_eq!(k_json["keys"]["openai"]["configured"], true);

    // /api/translate/alternatives returns locked: true for locked cue and 404 for missing cue
    let locked_proj = Project {
        id: "proj-alt-locked".to_string(),
        name: "Alt Locked".to_string(),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "Locked cue".to_string(),
            translated_text: "مقفل".to_string(),
            review_status: subnova_core::CueReviewStatus::Locked,
            ..Default::default()
        }],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.create_project(&locked_proj).unwrap();

    let res_alt_locked = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/translate/alternatives")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "project_id": "proj-alt-locked", "cue_id": 1 }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_alt_locked.status(), StatusCode::OK);
    let alt_locked_json = json_body(res_alt_locked).await;
    assert_eq!(alt_locked_json["locked"], true);
    assert_eq!(alt_locked_json["alternatives"], serde_json::json!([]));

    let res_alt_missing = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/translate/alternatives")
                .header("X-SubNova-Token", "ai-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "project_id": "proj-alt-locked", "cue_id": 999 }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_alt_missing.status(), StatusCode::NOT_FOUND);
}
