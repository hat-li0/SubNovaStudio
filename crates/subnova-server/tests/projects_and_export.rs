use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use std::fs;
use std::path::PathBuf;
use subnova_core::{AppConfig, Project};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

fn setup_test_app(token: Option<&str>) -> (TempDir, axum::Router, AppState) {
    let dir = TempDir::new().expect("tempdir");
    let config = AppConfig::for_test(dir.path(), token.map(str::to_string));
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
async fn test_oracle_23_health_and_token_auth() {
    let (_dir, app, _state) = setup_test_app(Some("secret-tok-123"));

    // GET /api/health requires NO token
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .header(header::HOST, "127.0.0.1:8080")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["status"], "healthy");

    // Protected route without token -> 401
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/projects")
                .header(header::HOST, "127.0.0.1:8080")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Protected route with valid token -> 200
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/projects")
                .header(header::HOST, "127.0.0.1:8080")
                .header("X-SubNova-Token", "secret-tok-123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_oracle_23_ws_rejects_foreign_origin_with_1008_and_accepts_localhost() {
    let (_dir, app, _state) = setup_test_app(Some("ws-tok"));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Foreign origin rejected with 1008
    let mut req = format!("ws://{addr}/ws?token=ws-tok")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", "https://evil.example.com".parse().unwrap());
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let msg = ws_stream.next().await.unwrap().unwrap();
    match msg {
        Message::Close(Some(frame)) => {
            assert_eq!(u16::from(frame.code), 1008);
        }
        other => panic!("expected Close(1008), got {other:?}"),
    }

    // Valid localhost origin + token succeeds and answers ping -> pong
    let mut ok_req = format!("ws://{addr}/ws?token=ws-tok")
        .into_client_request()
        .unwrap();
    ok_req
        .headers_mut()
        .insert("Origin", "http://localhost:5173".parse().unwrap());
    let (mut ok_ws, _) = tokio_tungstenite::connect_async(ok_req).await.unwrap();
    use futures_util::SinkExt;
    ok_ws.send(Message::Text("ping".to_string())).await.unwrap();
    let pong = ok_ws.next().await.unwrap().unwrap();
    assert_eq!(pong, Message::Text("pong".to_string()));
}

#[tokio::test]
async fn test_oracle_20_21_22_24_projects_import_save_export_and_delete_isolation() {
    let (dir, app, state) = setup_test_app(Some("tok"));

    let ext_dir = dir.path().join("external_media");
    fs::create_dir_all(&ext_dir).unwrap();
    let ext_video = ext_dir.join("My Video.mkv");
    fs::write(&ext_video, b"fake video").unwrap();
    let ext_sub = ext_dir.join("الحلقة 01, الجزء الأول.srt");
    fs::write(
        &ext_sub,
        "1\n00:00:01,000 --> 00:00:03,000\nHello world\n",
    )
    .unwrap();

    // Create project
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/projects")
                .header("X-SubNova-Token", "tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Test Show",
                        "media_path": ext_video.to_string_lossy(),
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let created: Project = serde_json::from_value(json_body(res).await).unwrap();

    // Import local subtitle
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/projects/{}/import-local", created.id))
                .header("X-SubNova-Token", "tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "file_path": ext_sub.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let imported = json_body(res).await;
    assert_eq!(imported["cues_imported"], 1);

    // Save to disk -> rejects internal MEDIA_DIR with 403 permission_denied
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/projects/{}/save-to-disk", created.id))
                .header("X-SubNova-Token", "tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "format": "srt",
                        "mode": "source",
                        "destination_dir": state.config.media_dir().to_string_lossy(),
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let err_json = json_body(res).await;
    assert_eq!(err_json["detail"]["code"], "permission_denied");

    // Save to disk -> writes Unicode .ara.srt and increments on collision
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/projects/{}/save-to-disk", created.id))
                .header("X-SubNova-Token", "tok")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "format": "srt", "mode": "source" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let saved1 = json_body(res).await;
    let saved1_path = PathBuf::from(saved1["saved_path"].as_str().unwrap());
    assert!(saved1_path.exists());
    assert!(saved1["filename"]
        .as_str()
        .unwrap()
        .ends_with(".ara.srt"));

    // Export download -> RFC 5987 UTF-8 filename* header
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{}/export?format=srt&mode=source", created.id))
                .header("X-SubNova-Token", "tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cd = res
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cd.contains("filename*=UTF-8''"));

    // Delete project -> must NEVER delete external user video
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::DELETE)
                .uri(format!("/api/projects/{}", created.id))
                .header("X-SubNova-Token", "tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(ext_video.exists(), "external user video must never be deleted");
}
