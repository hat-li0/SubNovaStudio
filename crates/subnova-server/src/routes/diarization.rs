use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::Json;
use std::collections::HashMap;
use std::path::PathBuf;
use subnova_core::{
    is_allowed_media_extension, CueDeltaPatch, DiarizationRequest, DiarizationResponse,
    SpeakerMapUpdateRequest, SubtitleCue,
};
use subnova_media::diarization::{diarize_project_cues, DEFAULT_MAX_SPEAKERS};
use subnova_media::MediaError;

fn map_media_error(err: MediaError) -> ApiError {
    match err {
        MediaError::Cancelled => ApiError::cancelled("Speaker diarization cancelled"),
        MediaError::InvalidInput(m) => ApiError::bad_request(m),
        MediaError::BitmapSubtitleUnsupported(c) => {
            ApiError::bad_request(format!("Bitmap subtitle codec is not supported: {c}"))
        }
        MediaError::BinaryNotFound(b) => {
            ApiError::internal(format!("Required binary not found on PATH: {b}"))
        }
        MediaError::Timeout(s) => {
            ApiError::internal(format!("Speaker diarization timed out ({s}s)"))
        }
        MediaError::ProcessFailed(m) | MediaError::ParseError(m) => ApiError::internal(m),
        MediaError::Io(e) => ApiError::internal(e.to_string()),
    }
}

pub async fn diarize_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<DiarizationRequest>,
) -> Result<Json<DiarizationResponse>, ApiError> {
    let pid = project_id.clone();
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let raw_path = req
        .media_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            proj.media_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .ok_or_else(|| ApiError::bad_request("media_path is required for speaker diarization"))?
        .to_string();

    if raw_path.starts_with("\\\\") || raw_path.starts_with("//") {
        return Err(ApiError::bad_request("UNC network paths are not allowed"));
    }

    let media_path = PathBuf::from(&raw_path);
    if !is_allowed_media_extension(&media_path) {
        return Err(ApiError::bad_request("Unsupported media file extension"));
    }
    let canonical_path = std::fs::canonicalize(&media_path)
        .map_err(|_| ApiError::bad_request("Media file does not exist"))?;
    let meta = std::fs::metadata(&canonical_path)
        .map_err(|_| ApiError::bad_request("Media file does not exist"))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(ApiError::bad_request("Media file must be a non-empty file"));
    }

    let task_id = req
        .task_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let token = if let Some(ref tid) = task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let models_dir = state.config.diarization_models_dir();
    let max_speakers = req.max_speakers.unwrap_or(DEFAULT_MAX_SPEAKERS);
    let ws_mgr = state.ws_manager.clone();
    let progress_task_id = task_id.clone();
    let progress_project_id = project_id.clone();
    let progress_media_name = canonical_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    let result_res = diarize_project_cues(
        &canonical_path,
        &proj.cues,
        &models_dir,
        max_speakers,
        token,
        |pct| {
            ws_mgr.broadcast(
                "diarization_progress",
                &serde_json::json!({
                    "task_id": progress_task_id,
                    "project_id": progress_project_id,
                    "media_path": progress_media_name,
                    "progress": pct,
                }),
            );
        },
    )
    .await;

    if let Some(ref tid) = task_id {
        state.task_registry.remove(tid).await;
    }

    let diar_result = result_res.map_err(map_media_error)?;
    let assigned_cues = diar_result.assignments.len();
    let assignments = diar_result.assignments;
    let apply_pid = project_id.clone();

    let (updated_cues, patches) = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&apply_pid)? else {
                return Ok(None);
            };
            let _ = db.create_project_snapshot(
                &apply_pid,
                "Before speaker diarization",
                "speaker_diarization",
                "",
            );

            let mut modified: Vec<SubtitleCue> = Vec::new();
            for cue in &mut proj.cues {
                if let Some(tag) = assignments.get(&cue.id) {
                    if cue.speaker.as_deref() != Some(tag.as_str()) {
                        cue.speaker = Some(tag.clone());
                        modified.push(cue.clone());
                    }
                }
            }

            if !modified.is_empty() {
                db.update_cues_immediate(&apply_pid, &modified)?;
            }

            let patches: Vec<CueDeltaPatch> = modified
                .into_iter()
                .map(|c| CueDeltaPatch {
                    cue_id: c.id,
                    start_ms: None,
                    end_ms: None,
                    text: None,
                    translated_text: None,
                    speaker: c.speaker,
                    review_status: None,
                    ..Default::default()
                })
                .collect();

            Ok(Some((proj.cues, patches)))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    if !patches.is_empty() {
        state
            .ws_manager
            .broadcast_cue_delta(&project_id, "speaker_diarization", patches);
    }

    Ok(Json(DiarizationResponse {
        project_id,
        backend: diar_result.backend,
        clusters: diar_result.clusters,
        assigned_cues,
        cues: updated_cues,
    }))
}

pub async fn update_speaker_map(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<SpeakerMapUpdateRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let speaker_map: HashMap<String, String> = req.speaker_map;
    let map_for_db = speaker_map.clone();

    let updated = state
        .db
        .run_blocking(move |db| db.update_project_speaker_map(&pid, &map_for_db))
        .await?;

    if !updated {
        return Err(ApiError::not_found("Project not found"));
    }

    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "speaker_map": speaker_map,
    })))
}
