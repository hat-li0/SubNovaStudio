use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use std::fs;
use subnova_core::{AppConfig, Project, SubtitleCue};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tempfile::TempDir;
use tower::ServiceExt;

fn setup_app() -> (TempDir, axum::Router, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let config = AppConfig::for_test(dir.path(), Some("m4-tok".to_string()));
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
async fn test_carryover_delete_project_clears_session_cache_and_batch_qa_routes() {
    let (dir, app, state) = setup_app();

    let proj = Project {
        id: "proj-del-cache".to_string(),
        name: "Cache Clear Test".to_string(),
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
            start_ms: 1000,
            end_ms: 2000,
            text: "Hello".to_string(),
            translated_text: "".to_string(),
            ..Default::default()
        }],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.create_project(&proj).unwrap();
    state
        .session_cache
        .put(&proj.id, "Arabic", "qwen", "Hello", "Hello", "مرحباً")
        .await;
    assert_eq!(state.session_cache.count_session(&proj.id).await, 1);

    // QA lint & sync shift routes
    let res_lint = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/qa-sync/lint/proj-del-cache")
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_lint.status(), StatusCode::OK);
    let lint_json = json_body(res_lint).await;
    assert_eq!(lint_json["total_warnings"], 1);

    let res_shift = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/qa-sync/shift")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "project_id": "proj-del-cache", "delta_ms": 500 })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_shift.status(), StatusCode::OK);
    let shift_json = json_body(res_shift).await;
    assert_eq!(shift_json["cues"][0]["start_ms"], 1500);

    // Delete project -> must clear session_cache for proj-del-cache
    let res_del = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/projects/proj-del-cache")
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_del.status(), StatusCode::OK);
    assert_eq!(state.session_cache.count_session("proj-del-cache").await, 0);

    // Batch scan-folder + create-job + PATCH config + list + delete
    let folder = dir.path().join("batch_folder");
    fs::create_dir_all(&folder).unwrap();
    let sub_file = folder.join("Show E01.srt");
    fs::write(&sub_file, "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();

    let res_scan = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/batch/scan-folder")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "folder_path": folder.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_scan.status(), StatusCode::OK);
    let scan_json = json_body(res_scan).await;
    assert_eq!(scan_json["total_subtitles"], 1);

    let res_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/batch/create-job")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "folder_path": folder.to_string_lossy(),
                        "config": {
                            "provider": "ollama",
                            "model": "qwen2.5:7b",
                            "batch_size": 5
                        },
                        "output_mode": "subtitle_only",
                        "sub_format": "srt",
                        "continue_on_error": true,
                        "run_qa_gate": true,
                        "auto_fix_before_export": true,
                        "pause_export_on_errors": false,
                        "episodes": [{
                            "file_path": sub_file.to_string_lossy(),
                            "filename": "Show E01.srt",
                            "file_type": "subtitle"
                        }]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_create.status(), StatusCode::OK);
    let created = json_body(res_create).await;
    assert_eq!(created["run_qa_gate"], true);
    assert_eq!(created["auto_fix_before_export"], true);
    assert_eq!(created["pause_export_on_errors"], false);
    assert!(created["episodes"][0]["qa_summary"].is_null());
    let batch_id = created["id"].as_str().unwrap().to_string();

    let res_patch = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PATCH)
                .uri(format!("/api/batch/{batch_id}/config"))
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "output_suffix": ".ar", "pause_export_on_errors": true }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_patch.status(), StatusCode::OK);
    let patched = json_body(res_patch).await;
    assert_eq!(patched["output_suffix"], ".ar");
    assert_eq!(patched["pause_export_on_errors"], true);

    let res_del_batch = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/batch/{batch_id}"))
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_del_batch.status(), StatusCode::OK);

    // /api/qa-sync/condense/:project_id skips locked cues and returns 200 without calling LLM
    let condense_proj = Project {
        id: "proj-condense-locked".to_string(),
        name: "Condense Locked".to_string(),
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
            translated_text: "سطر مقفل طويل جداً".to_string(),
            review_status: subnova_core::CueReviewStatus::Locked,
            ..Default::default()
        }],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.create_project(&condense_proj).unwrap();

    let res_condense = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/qa-sync/condense/proj-condense-locked")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "cue_ids": [1],
                        "cps_limit": 20.0,
                        "cpl_limit": 42
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_condense.status(), StatusCode::OK);
    let condense_json = json_body(res_condense).await;
    assert_eq!(condense_json["updated_cues"], 0);
    assert_eq!(condense_json["skipped_locked_ids"], serde_json::json!([1]));
    assert_eq!(condense_json["cues"][0]["translated_text"], "سطر مقفل طويل جداً");

    // Snapshot CRUD + lock-safe restore route smoke test
    let res_snap_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/projects/proj-condense-locked/snapshots")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "label": "Route Snap", "trigger_type": "manual" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_snap_create.status(), StatusCode::OK);
    let snap_created = json_body(res_snap_create).await;
    let snap_id = snap_created["snapshot"]["id"].as_str().unwrap().to_string();

    let res_snap_list = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/projects/proj-condense-locked/snapshots")
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_snap_list.status(), StatusCode::OK);
    let snap_list = json_body(res_snap_list).await;
    assert_eq!(snap_list["snapshots"].as_array().unwrap().len(), 1);

    let res_snap_get = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/projects/proj-condense-locked/snapshots/{snap_id}"))
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_snap_get.status(), StatusCode::OK);

    let res_snap_restore = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/projects/proj-condense-locked/snapshots/{snap_id}/restore"))
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_snap_restore.status(), StatusCode::OK);
    let restored = json_body(res_snap_restore).await;
    assert_eq!(restored["restored_count"], 0);
    assert_eq!(restored["skipped_locked_ids"], serde_json::json!([1]));

    let res_snap_del = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/projects/proj-condense-locked/snapshots/{snap_id}"))
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_snap_del.status(), StatusCode::OK);

    // Work TM search, Glossary Harvest, and Promote routes smoke test
    let res_work = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/works")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "canonical_title": "TM Test Work", "media_type": "anime" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_work.status(), StatusCode::OK);
    let work_json = json_body(res_work).await;
    let work_id = work_json["id"].as_str().unwrap().to_string();

    let tm_proj = Project {
        id: "proj-tm-1".to_string(),
        name: "Ep 01".to_string(),
        work_id: Some(work_id.clone()),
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
                text: "Join the Survey Corps".to_string(),
                translated_text: "انضم إلى فيلق الاستطلاع".to_string(),
                review_status: subnova_core::CueReviewStatus::Reviewed,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                text: "The Survey Corps moves".to_string(),
                translated_text: "فيلق الاستطلاع يتحرك".to_string(),
                review_status: subnova_core::CueReviewStatus::Locked,
                ..Default::default()
            },
        ],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.save_project(&tm_proj).unwrap();

    let res_tm = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/works/{work_id}/tm?q=Survey&approved_only=true"))
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_tm.status(), StatusCode::OK);
    let tm_json = json_body(res_tm).await;
    assert_eq!(tm_json["total"], 2);

    let res_harvest = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri(format!("/api/works/{work_id}/harvest?approved_only=true&min_occurrences=2"))
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_harvest.status(), StatusCode::OK);
    let harvest_json = json_body(res_harvest).await;
    assert_eq!(harvest_json["episodes_scanned"], 1);
    assert!(harvest_json["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["term"] == "Survey Corps"));

    let res_promote = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/works/{work_id}/harvest/promote"))
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "terms": [
                            { "term": "Survey Corps", "target": "فيلق الاستطلاع", "category": "organization", "is_locked": true },
                            { "term": "survey corps", "target": "مكرر", "category": "organization" }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_promote.status(), StatusCode::OK);
    let promote_json = json_body(res_promote).await;
    assert_eq!(promote_json["added"], 1);
    assert_eq!(promote_json["skipped_duplicates"], 1);
}

#[tokio::test]
async fn test_phase3_series_bible_auto_qc_and_season_status_routes() {
    use subnova_core::CueReviewStatus;

    let (_dir, app, state) = setup_app();

    // 1. Create Series Bible + Character Card
    let res_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/series-bibles")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "title": "Chronicle S1",
                        "arabic_title": "السجل",
                        "default_formality": "formal"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_create.status(), StatusCode::OK);
    let created = json_body(res_create).await;
    let bible_id = created["bible"]["id"].as_str().unwrap().to_string();

    let res_char = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/series-bibles/{bible_id}/characters"))
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Elena",
                        "arabic_name": "إيلينا",
                        "gender": "female",
                        "pronoun_lock": "هي/تاء التأنيث",
                        "speech_register": "formal",
                        "is_locked": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_char.status(), StatusCode::OK);

    // 2. Bind project to Series Bible
    let proj = Project {
        id: "proj-p3".to_string(),
        name: "P3 Ep 1".to_string(),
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
                end_ms: 2000,
                text: r"{\an8}Are you ready?".to_string(),
                translated_text: "\u{200F}\u{200F}{\\an8}هل أنت مستعد?".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2500,
                end_ms: 4000,
                text: "Locked?".to_string(),
                translated_text: "\u{200F}\u{200F}مقفل?".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            },
        ],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.save_project(&proj).unwrap();

    let res_bind = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/series-bibles/bind-project")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": "proj-p3",
                        "series_bible_id": bible_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_bind.status(), StatusCode::OK);
    assert_eq!(
        state.db.get_project("proj-p3").unwrap().unwrap().series_bible_id.as_deref(),
        Some(bible_id.as_str())
    );

    // 3. QC Scan + Auto-Fix emits monotonic cue_delta on ws_manager
    let mut rx = state.ws_manager.subscribe();
    let res_scan = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/qa/proj-p3/qc-scan")
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_scan.status(), StatusCode::OK);
    let scan_json = json_body(res_scan).await;
    assert!(scan_json["total_issues"].as_u64().unwrap_or(0) >= 1);

    let res_fix = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/qa-sync/auto-fix/proj-p3")
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_fix.status(), StatusCode::OK);
    let fix_json = json_body(res_fix).await;
    assert_eq!(fix_json["status"], "fixed");
    assert_eq!(fix_json["skipped_locked_cues"], 1);
    assert!(fix_json["fixed_cues"].as_u64().unwrap_or(0) >= 1);

    let ws_msg = rx.try_recv().expect("expected cue_delta broadcast");
    let ws_json: serde_json::Value = serde_json::from_str(&ws_msg).unwrap();
    assert_eq!(ws_json["event"], "cue_delta");
    assert_eq!(ws_json["data"]["project_id"], "proj-p3");
    assert_eq!(ws_json["data"]["source"], "auto_qc_fix");
    assert!(ws_json["data"]["seq"].as_u64().unwrap_or(0) >= 1);

    // 4. Clean delete clears project.series_bible_id
    let res_del = app
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/series-bibles/{bible_id}"))
                .header("X-SubNova-Token", "m4-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_del.status(), StatusCode::OK);
    assert!(
        state
            .db
            .get_project("proj-p3")
            .unwrap()
            .unwrap()
            .series_bible_id
            .is_none()
    );
}

#[tokio::test]
async fn test_import_series_bible_from_work_route_idempotent_and_404() {
    use subnova_core::{
        CharacterGender, CharacterRole, EntryOrigin, MediaWorkType, SpeechFormality,
        WorkArchiveItem, WorkCharacter,
    };

    let (_dir, app, state) = setup_app();

    let work = WorkArchiveItem {
        id: "w-route-1".to_string(),
        canonical_title: "Route Archive".to_string(),
        arabic_title: "أرشيف المسار".to_string(),
        media_type: MediaWorkType::Series,
        aliases: vec![],
        synopsis: "Synopsis".to_string(),
        world_rules: "World rules".to_string(),
        default_style_preset: Some("formal".to_string()),
        cover_url: String::new(),
        sources: vec![],
        origin: EntryOrigin::Manual,
        characters: vec![WorkCharacter {
            id: "wc-r1".to_string(),
            work_id: "w-route-1".to_string(),
            source_name: "Elena".to_string(),
            arabic_name: "إيلينا".to_string(),
            aliases: vec!["Captain".to_string()],
            gender: CharacterGender::Female,
            role: CharacterRole::Main,
            is_pinned: true,
            personality: String::new(),
            speech_style: String::new(),
            formality: SpeechFormality::Formal,
            address_rules: "تخاطب الفريق برسمية".to_string(),
            relationships: vec![],
            catchphrases: vec![],
            notes: "قائدة".to_string(),
            origin: EntryOrigin::Manual,
            is_locked: true,
            created_at: 1.0,
            updated_at: 1.0,
        }],
        terms: vec![],
        created_at: 1.0,
        updated_at: 1.0,
        last_researched_at: None,
    };
    state.db.save_work(&work).unwrap();

    // Missing work -> 404
    let res_404 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/series-bibles/import-from-work")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "work_id": "missing" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_404.status(), StatusCode::NOT_FOUND);

    // First import -> creates bible & imports 1 char
    let res_1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/series-bibles/import-from-work")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "work_id": "w-route-1" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_1.status(), StatusCode::OK);
    let body_1 = json_body(res_1).await;
    assert_eq!(body_1["created_bible"], true);
    assert_eq!(body_1["characters_imported"], 1);
    let bible_id = body_1["bible"]["id"].as_str().unwrap().to_string();

    // Second sync -> strictly idempotent
    let res_2 = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/series-bibles/import-from-work")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "work_id": "w-route-1",
                        "target_bible_id": bible_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_2.status(), StatusCode::OK);
    let body_2 = json_body(res_2).await;
    assert_eq!(body_2["created_bible"], false);
    assert_eq!(body_2["characters_imported"], 0);
    assert_eq!(body_2["characters_updated"], 0);
    assert_eq!(body_2["characters_preserved"], 1);
}

#[tokio::test]
async fn test_scene_cuts_invalid_path_and_snap_scenes_route() {
    use subnova_core::CueReviewStatus;

    let (_dir, app, state) = setup_app();

    // 1. Empty media_path -> 400
    let res_empty = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/scene-cuts")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "media_path": "   " }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_empty.status(), StatusCode::BAD_REQUEST);

    // 2. Non-existent media_path -> 400
    let res_missing = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/scene-cuts")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "media_path": "C:/does/not/exist/movie.mkv" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_missing.status(), StatusCode::BAD_REQUEST);

    // 3. Snap scenes snaps unlocked cue and preserves Locked & Reviewed cues
    let proj = Project {
        id: "proj-snap-scenes".to_string(),
        name: "Snap Test".to_string(),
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
                start_ms: 920,
                end_ms: 1940,
                text: "Draft cue".to_string(),
                translated_text: "سطر مسودة".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 3050,
                end_ms: 4050,
                text: "Locked cue".to_string(),
                translated_text: "سطر مقفل".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                start_ms: 5050,
                end_ms: 6050,
                text: "Reviewed cue".to_string(),
                translated_text: "سطر مراجع".to_string(),
                review_status: CueReviewStatus::Reviewed,
                ..Default::default()
            },
        ],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    state.db.save_project(&proj).unwrap();

    let mut rx = state.ws_manager.subscribe();
    let res_snap = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/qa-sync/snap-scenes")
                .header("X-SubNova-Token", "m4-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": "proj-snap-scenes",
                        "cuts_ms": [1000, 2000, 3000, 4000, 5000, 6000],
                        "max_snap_ms": 180,
                        "lead_in_ms": 20,
                        "lead_out_ms": 40,
                        "respect_locked": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_snap.status(), StatusCode::OK);
    let snap_json = json_body(res_snap).await;
    assert_eq!(snap_json["status"], "snapped");
    assert_eq!(snap_json["snapped_cues"], 1);
    assert_eq!(snap_json["cues"][0]["start_ms"], 1020);
    assert_eq!(snap_json["cues"][0]["end_ms"], 1960);
    assert_eq!(snap_json["cues"][1]["start_ms"], 3050);
    assert_eq!(snap_json["cues"][1]["end_ms"], 4050);
    assert_eq!(snap_json["cues"][2]["start_ms"], 5050);
    assert_eq!(snap_json["cues"][2]["end_ms"], 6050);

    let ws_msg = rx.try_recv().expect("expected cue_delta broadcast");
    let ws_json: serde_json::Value = serde_json::from_str(&ws_msg).unwrap();
    assert_eq!(ws_json["event"], "cue_delta");
    assert_eq!(ws_json["data"]["project_id"], "proj-snap-scenes");
    assert_eq!(ws_json["data"]["source"], "scene_snap");
    assert_eq!(ws_json["data"]["patches"].as_array().unwrap().len(), 1);
}
