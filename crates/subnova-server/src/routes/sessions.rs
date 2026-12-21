use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::Json;

fn validate_session_id(raw: &str) -> Result<&str, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.contains('/') || trimmed.contains('\\') {
        return Err(ApiError::bad_request("Invalid session_id"));
    }
    Ok(trimmed)
}

pub async fn get_session_cache_stats(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let sid = validate_session_id(&session_id)?;
    let count = state.session_cache.count_session(sid).await;
    Ok(Json(serde_json::json!({
        "session_id": sid,
        "entries_count": count,
    })))
}

pub async fn clear_session_cache(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let sid = validate_session_id(&session_id)?;
    if state.translation_queue.is_session_running(sid).await {
        return Err(ApiError::conflict_detail(
            "job_running",
            None,
            None,
            "Cannot clear session cache while a translation job is actively running",
        ));
    }
    let removed = state.session_cache.clear_session(sid).await;
    Ok(Json(serde_json::json!({
        "cleared": true,
        "entries_removed": removed,
        "session_id": sid,
    })))
}
