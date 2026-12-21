use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use subnova_core::AppConfig;
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tempfile::TempDir;
use tower::ServiceExt;

fn setup_app() -> (TempDir, axum::Router, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let config = AppConfig::for_test(dir.path(), Some("m5-tok".to_string()));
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
async fn test_works_archive_crud_auto_link_recognize_and_csv_bom() {
    let (_dir, app, _state) = setup_app();

    // Create work
    let res_w = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/works")
                .header("X-SubNova-Token", "m5-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "canonical_title": "Vinland Saga",
                        "arabic_title": "ملحمة فينلاند",
                        "media_type": "anime",
                        "aliases": ["Vinland"],
                        "world_rules": "Historical epic"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_w.status(), StatusCode::OK);
    let created_work = json_body(res_w).await;
    let work_id = created_work["id"].as_str().unwrap().to_string();

    // Add character & term (with auto_forbidden=true)
    let res_ch = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/works/{work_id}/characters"))
                .header("X-SubNova-Token", "m5-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "source_name": "Thorfinn",
                        "arabic_name": "ثورفين",
                        "gender": "male",
                        "role": "main",
                        "is_locked": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_ch.status(), StatusCode::OK);

    let res_tm = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/works/{work_id}/terms"))
                .header("X-SubNova-Token", "m5-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "term": "Warrior",
                        "target": "محارب",
                        "auto_forbidden": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_tm.status(), StatusCode::OK);
    let term_json = json_body(res_tm).await;
    assert!(!term_json["forbidden_alternatives"]
        .as_array()
        .unwrap()
        .is_empty());

    // POST /api/projects auto-links work_id from cleaned filename
    let res_proj = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/projects")
                .header("X-SubNova-Token", "m5-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Vinland Saga Ep 1",
                        "original_filename": "[Subs] Vinland Saga - S01E01 [1080p].mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_proj.status(), StatusCode::OK);
    let proj_json = json_body(res_proj).await;
    assert_eq!(proj_json["work_id"], work_id);
    let project_id = proj_json["id"].as_str().unwrap().to_string();

    // POST /api/media/recognize populates project glossary from archive
    let res_rec = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/recognize")
                .header("X-SubNova-Token", "m5-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "filename": "[Subs] Vinland Saga - 01.mkv",
                        "project_id": project_id
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_rec.status(), StatusCode::OK);
    let rec_json = json_body(res_rec).await;
    assert_eq!(rec_json["work_title"], "Vinland Saga");
    assert_eq!(rec_json["source"], "archive");
    assert_eq!(rec_json["saved_count"], 2);

    // Export CSV has UTF-8 BOM \xEF\xBB\xBF
    let res_csv = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/works/{work_id}/export?format=csv"))
                .header("X-SubNova-Token", "m5-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_csv.status(), StatusCode::OK);
    let csv_bytes = res_csv.into_body().collect().await.unwrap().to_bytes();
    assert!(csv_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
}
