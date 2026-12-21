use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use subnova_core::{AppConfig, Project};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn setup_app() -> (TempDir, axum::Router, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let config = AppConfig::for_test(dir.path(), Some("e2e-tok".to_string()));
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

fn fixture_ass() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("arabic_sub.ass")
}

fn create_synthetic_mkv(out: &Path) {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=160x120:d=3:r=10",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=11025:cl=mono",
            "-t",
            "3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            &out.to_string_lossy(),
        ])
        .status()
        .expect("ffmpeg synthetic mkv");
    assert!(status.success());
}

#[tokio::test]
async fn test_oracle_48_concurrent_ws_broadcast_dead_socket_and_tauri_origin() {
    let (_dir, app, state) = setup_app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Tauri v2 Windows origin accepted
    let mut tauri_req = format!("ws://{addr}/ws?token=e2e-tok")
        .into_client_request()
        .unwrap();
    tauri_req
        .headers_mut()
        .insert("Origin", "http://tauri.localhost".parse().unwrap());
    let (mut ws_alive, _) = tokio_tungstenite::connect_async(tauri_req).await.unwrap();

    // Second client connects and drops abruptly
    let mut req2 = format!("ws://{addr}/ws?token=e2e-tok")
        .into_client_request()
        .unwrap();
    req2.headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    let (ws_dead, _) = tokio_tungstenite::connect_async(req2).await.unwrap();
    drop(ws_dead);

    // Broadcast must reach ws_alive without blocking on dead socket
    state
        .ws_manager
        .broadcast("system_log", &serde_json::json!({ "level": "info", "message": "ok" }));

    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws_alive.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    match msg {
        Message::Text(txt) => {
            let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
            assert_eq!(v["event"], "system_log");
        }
        other => panic!("expected Text message, got {other:?}"),
    }
}

#[tokio::test]
async fn test_oracle_48_full_9_stage_e2e_workflow() {
    let (dir, app, state) = setup_app();
    let ext_dir = dir.path().join("user_media");
    fs::create_dir_all(&ext_dir).unwrap();

    let ext_mkv = ext_dir.join("Attack on Titan - S01E01.mkv");
    create_synthetic_mkv(&ext_mkv);

    let ext_ass = ext_dir.join("Attack on Titan - S01E01.ass");
    fs::copy(fixture_ass(), &ext_ass).unwrap();

    // Stage 1: Health check (200) + Unauthorized (401)
    let res_h = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_h.status(), StatusCode::OK);

    let res_unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/projects")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_unauth.status(), StatusCode::UNAUTHORIZED);

    // Stage 2: Create project & import-local ASS fixture
    let res_p = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/projects")
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Attack on Titan E01",
                        "media_path": ext_mkv.to_string_lossy(),
                        "original_filename": "Attack on Titan - S01E01.ass",
                        "source_dir": ext_dir.to_string_lossy(),
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_p.status(), StatusCode::OK);
    let proj: Project = serde_json::from_value(json_body(res_p).await).unwrap();

    let res_imp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/projects/{}/import-local", proj.id))
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "file_path": ext_ass.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_imp.status(), StatusCode::OK);
    let imp_json = json_body(res_imp).await;
    assert_eq!(imp_json["cues_imported"], 1);
    assert!(imp_json["project"]["raw_ass_header"].is_string());

    // Stage 3: Create Work in Works Archive + /api/media/recognize
    let res_w = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/works")
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "canonical_title": "Attack on Titan",
                        "arabic_title": "هجوم العمالقة",
                        "media_type": "anime",
                        "world_rules": "Translate Titans as العمالقة"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_w.status(), StatusCode::OK);
    let work_json = json_body(res_w).await;
    let work_id = work_json["id"].as_str().unwrap().to_string();

    app.clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/works/{work_id}/terms"))
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "term": "Titan",
                        "target": "العملاق",
                        "auto_forbidden": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    let res_rec = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/recognize")
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "filename": "Attack on Titan - S01E01.mkv",
                        "project_id": proj.id,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_rec.status(), StatusCode::OK);

    // Update cue text to English so Stage 4 translates it
    app.clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/projects/{}/cues/1", proj.id))
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "text": "The Titan is coming!" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    // Stage 4: Translate against wiremock LLM
    let mock_llm = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[{\"id\": 1, \"translation\": \"العملاق قادم!\"}]" },
                "finish_reason": "stop"
            }]
        })))
        .mount(&mock_llm)
        .await;

    let res_tr = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/translate/start")
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": proj.id,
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
    assert_eq!(res_tr.status(), StatusCode::OK);

    for _ in 0..40 {
        if !state.translation_queue.is_session_running(&proj.id).await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    // Stage 5 & 6: QA Lint + Auto-Fix + Sync Shift
    let res_qa = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/qa-sync/lint/{}", proj.id))
                .header("X-SubNova-Token", "e2e-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_qa.status(), StatusCode::OK);

    let res_shift = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/qa-sync/shift")
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "project_id": proj.id, "delta_ms": 100 }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_shift.status(), StatusCode::OK);

    // Stage 7: Export ASS & Save to Disk
    let res_exp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{}/export?format=ass", proj.id))
                .header("X-SubNova-Token", "e2e-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_exp.status(), StatusCode::OK);
    let exp_bytes = res_exp.into_body().collect().await.unwrap().to_bytes();
    let exp_str = String::from_utf8_lossy(&exp_bytes);
    assert!(exp_str.contains("Style: Default,Cairo,52"));
    assert!(exp_str.contains("العملاق قادم!"));

    // Stage 8: Soft-Mux with synthetic MKV
    let res_mux = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/media/mux")
                .header("X-SubNova-Token", "e2e-tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "project_id": proj.id,
                        "video_path": ext_mkv.to_string_lossy(),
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
    assert!(Path::new(mux_json["output_path"].as_str().unwrap()).is_file());

    // Stage 9: Delete project -> external media untouched & session_cache cleared
    let res_del = app
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/projects/{}", proj.id))
                .header("X-SubNova-Token", "e2e-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_del.status(), StatusCode::OK);
    assert!(ext_mkv.is_file());
    assert!(ext_ass.is_file());
    assert_eq!(state.session_cache.count_session(&proj.id).await, 0);
}
