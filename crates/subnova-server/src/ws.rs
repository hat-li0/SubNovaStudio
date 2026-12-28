use crate::middleware::extract_query_token;
use crate::state::AppState;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use subnova_core::{is_allowed_ws_origin, verify_session_token, CueDeltaEvent, CueDeltaPatch};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct WsManager {
    tx: broadcast::Sender<String>,
    cue_seqs: Arc<Mutex<HashMap<String, u64>>>,
}

impl Default for WsManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WsManager {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            tx,
            cue_seqs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn next_cue_seq(&self, project_id: &str) -> u64 {
        let mut guard = self
            .cue_seqs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = guard.entry(project_id.to_string()).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    }

    pub fn broadcast_cue_delta(
        &self,
        project_id: &str,
        source: &str,
        patches: Vec<CueDeltaPatch>,
    ) -> u64 {
        let seq = self.next_cue_seq(project_id);
        let event_data = CueDeltaEvent {
            project_id: project_id.to_string(),
            seq,
            source: source.to_string(),
            patches,
        };
        let payload = serde_json::json!({
            "event": "cue_delta",
            "data": event_data,
        });
        if let Ok(text) = serde_json::to_string(&payload) {
            let _ = self.tx.send(text);
        }
        seq
    }

    pub fn broadcast<T: Serialize>(&self, event: &str, data: &T) {
        let mut payload = serde_json::json!({
            "event": event,
            "data": data,
        });
        if event == "cue_delta" {
            if let Some(obj) = payload.get_mut("data").and_then(|v| v.as_object_mut()) {
                let seq_missing_or_zero = matches!(obj.get("seq").and_then(|v| v.as_u64()), None | Some(0));
                if seq_missing_or_zero {
                    if let Some(pid) = obj
                        .get("project_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                    {
                        let seq = self.next_cue_seq(&pid);
                        obj.insert("seq".to_string(), serde_json::json!(seq));
                    }
                }
            }
        }
        if let Ok(text) = serde_json::to_string(&payload) {
            let _ = self.tx.send(text);
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.tx.subscribe()
    }
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let origin_ok = is_allowed_ws_origin(origin);

    let token_ok = match state.config.session_token.as_deref() {
        None => true,
        Some(expected) => {
            let header_tok = headers
                .get("X-SubNova-Token")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let query_tok = extract_query_token(uri.query());
            let provided = header_tok.or(query_tok).unwrap_or_default();
            verify_session_token(expected, &provided)
        }
    };

    if !origin_ok {
        return ws.on_upgrade(|mut socket| async move {
            let _ = socket
                .send(Message::Close(Some(CloseFrame {
                    code: 1008,
                    reason: Cow::Borrowed("Forbidden WebSocket origin"),
                })))
                .await;
            let _ = socket.close().await;
        });
    }

    if !token_ok {
        return ws.on_upgrade(|mut socket| async move {
            let _ = socket
                .send(Message::Close(Some(CloseFrame {
                    code: 1008,
                    reason: Cow::Borrowed("Unauthorized session token"),
                })))
                .await;
            let _ = socket.close().await;
        });
    }

    let shutdown = state.shutdown_token.clone();
    ws.on_upgrade(move |socket| handle_ws_connection(socket, state.ws_manager, shutdown))
}

async fn handle_ws_connection(
    socket: WebSocket,
    manager: WsManager,
    shutdown: CancellationToken,
) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = manager.subscribe();

    loop {
        tokio::select! {
            _ = shutdown.cancelled() => {
                let _ = sender
                    .send(Message::Close(Some(CloseFrame {
                        code: 1001,
                        reason: Cow::Borrowed("Server shutting down"),
                    })))
                    .await;
                let _ = sender.close().await;
                break;
            }
            msg_res = tokio::time::timeout(Duration::from_secs(60), receiver.next()) => {
                match msg_res {
                    Ok(Some(Ok(Message::Text(text)))) => {
                        if text.trim() == "ping"
                            && sender.send(Message::Text("pong".to_string())).await.is_err()
                        {
                            break;
                        }
                    }
                    Ok(Some(Ok(Message::Ping(data)))) => {
                        if sender.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => {
                        break;
                    }
                    Ok(Some(Ok(_))) => {}
                    Err(_) => {
                        if sender.send(Message::Text("ping".to_string())).await.is_err() {
                            break;
                        }
                    }
                }
            }
            bcast = rx.recv() => {
                match bcast {
                    Ok(text) => {
                        if sender.send(Message::Text(text)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use axum::Router;
    use std::time::Instant;
    use subnova_core::AppConfig;
    use subnova_db::Database;
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message as TungsteniteMessage;

    #[tokio::test]
    async fn shutdown_token_terminates_active_ws_connection_quickly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open(&dir.path().join("ws_test.db")).expect("open db");
        let config = AppConfig::load(None);
        let state = AppState::new(config, db, None, false);
        let shutdown_token = state.shutdown_token.clone();

        let app = Router::new()
            .route("/ws", get(ws_handler))
            .with_state(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server_shutdown = shutdown_token.clone();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(server_shutdown.cancelled_owned())
                .await;
        });

        let (mut ws_stream, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
                .await
                .expect("connect ws");

        // Confirm the WebSocket connection is active.
        ws_stream
            .send(TungsteniteMessage::Text("ping".to_string()))
            .await
            .expect("send ping");
        let reply = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .expect("pong timeout")
            .expect("pong stream item")
            .expect("pong ok");
        assert!(matches!(reply, TungsteniteMessage::Text(ref t) if t == "pong"));

        let start = Instant::now();
        shutdown_token.cancel();

        let close_result = tokio::time::timeout(Duration::from_millis(200), async {
            while let Some(msg) = ws_stream.next().await {
                match msg {
                    Ok(TungsteniteMessage::Close(frame)) => return Ok(frame),
                    Ok(_) => continue,
                    Err(e) => return Err(e),
                }
            }
            Ok(None)
        })
        .await
        .expect("ws connection should close within 200ms");

        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "expected WS close within 200ms, took {elapsed:?}"
        );
        if let Ok(Some(frame)) = close_result {
            assert_eq!(frame.code, tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Away);
        }

        let _ = tokio::time::timeout(Duration::from_millis(500), server_handle).await;
    }

    #[test]
    fn next_cue_seq_is_monotonic_per_project() {
        let mgr = WsManager::new();
        assert_eq!(mgr.next_cue_seq("proj_a"), 1);
        assert_eq!(mgr.next_cue_seq("proj_a"), 2);
        assert_eq!(mgr.next_cue_seq("proj_b"), 1);
        assert_eq!(mgr.next_cue_seq("proj_a"), 3);
        assert_eq!(mgr.next_cue_seq("proj_b"), 2);
    }

    #[test]
    fn broadcast_cue_delta_emits_expected_shape_and_seq() {
        let mgr = WsManager::new();
        let mut rx = mgr.subscribe();
        let seq = mgr.broadcast_cue_delta(
            "proj_1",
            "edit",
            vec![CueDeltaPatch {
                cue_id: 42,
                start_ms: None,
                end_ms: None,
                text: None,
                translated_text: Some("مرحبا".to_string()),
                speaker: None,
                review_status: None,
                ..Default::default()
            }],
        );
        assert_eq!(seq, 1);
        let raw = rx.try_recv().expect("expected cue_delta message");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(parsed["event"], "cue_delta");
        assert_eq!(parsed["data"]["project_id"], "proj_1");
        assert_eq!(parsed["data"]["seq"], 1);
        assert_eq!(parsed["data"]["source"], "edit");
        assert_eq!(parsed["data"]["patches"][0]["cue_id"], 42);
        assert_eq!(parsed["data"]["patches"][0]["translated_text"], "مرحبا");
        assert!(parsed["data"]["patches"][0].get("start_ms").is_none());
    }

    #[test]
    fn broadcast_cue_delta_auto_stamps_seq_when_zero_or_missing() {
        let mgr = WsManager::new();
        let mut rx = mgr.subscribe();

        // First call via broadcast_cue_delta takes seq 1
        assert_eq!(mgr.broadcast_cue_delta("proj_sync", "edit", vec![]), 1);
        let _ = rx.try_recv().expect("first msg");

        // Second call via broadcast with seq == 0 should auto-stamp seq 2
        mgr.broadcast(
            "cue_delta",
            &serde_json::json!({
                "project_id": "proj_sync",
                "seq": 0,
                "source": "translation",
                "patches": [{ "cue_id": 7, "translated_text": "أهلا" }],
            }),
        );
        let raw2 = rx.try_recv().expect("second msg");
        let parsed2: serde_json::Value = serde_json::from_str(&raw2).expect("valid json");
        assert_eq!(parsed2["event"], "cue_delta");
        assert_eq!(parsed2["data"]["seq"], 2);

        // Third call via broadcast with missing seq should auto-stamp seq 3
        mgr.broadcast(
            "cue_delta",
            &serde_json::json!({
                "project_id": "proj_sync",
                "source": "translation",
                "patches": [{ "cue_id": 8, "translated_text": "وداعا" }],
            }),
        );
        let raw3 = rx.try_recv().expect("third msg");
        let parsed3: serde_json::Value = serde_json::from_str(&raw3).expect("valid json");
        assert_eq!(parsed3["event"], "cue_delta");
        assert_eq!(parsed3["data"]["seq"], 3);
    }
}
