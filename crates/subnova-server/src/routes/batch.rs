use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use std::path::Path as StdPath;
use std::sync::Arc;
use subnova_ai::batch_runner::BatchConfigPatch;
use subnova_core::{
    now_unix_secs, BatchEpisode, BatchEpisodeStatus, BatchFileType, BatchJob, BatchJobStatus,
    BatchOutputMode, BatchScanResult, BatchSubFormat, TranslationConfig,
};
use subnova_media::folder_scanner::scan_folder;
use subnova_media::MediaError;

#[derive(Debug, Deserialize)]
pub struct ScanFolderRequest {
    pub folder_path: String,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EpisodeInput {
    pub file_path: String,
    pub filename: String,
    #[serde(default)]
    pub file_type: BatchFileType,
    #[serde(default = "default_true")]
    pub selected: bool,
    #[serde(default)]
    pub stream_index: i64,
    #[serde(default = "default_subrip")]
    pub codec_name: String,
    #[serde(default)]
    pub matched_sub_path: Option<String>,
    #[serde(default)]
    pub custom_output_name: Option<String>,
}

fn default_true() -> bool {
    true
}
fn default_subrip() -> String {
    "subrip".to_string()
}

#[derive(Debug, Deserialize)]
pub struct CreateBatchJobRequest {
    pub folder_path: String,
    #[serde(default)]
    pub name: Option<String>,
    pub config: TranslationConfig,
    #[serde(default)]
    pub output_mode: BatchOutputMode,
    #[serde(default)]
    pub sub_format: BatchSubFormat,
    #[serde(default = "default_true")]
    pub continue_on_error: bool,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default = "default_suffix")]
    pub output_suffix: String,
    #[serde(default)]
    pub glossary_project_id: Option<String>,
    #[serde(default)]
    pub work_id: Option<String>,
    #[serde(default)]
    pub series_bible_id: Option<String>,
    #[serde(default = "default_true")]
    pub preserve_source_style: bool,
    #[serde(default = "default_true")]
    pub bidi_rlm_anchor: bool,
    #[serde(default = "default_true")]
    pub run_qa_gate: bool,
    #[serde(default)]
    pub auto_fix_before_export: bool,
    #[serde(default)]
    pub pause_export_on_errors: bool,
    pub episodes: Vec<EpisodeInput>,
}

fn default_suffix() -> String {
    ".ara".to_string()
}

#[derive(Debug, Deserialize)]
pub struct UpdateBatchConfigRequest {
    #[serde(default)]
    pub config: Option<TranslationConfig>,
    #[serde(default)]
    pub output_mode: Option<BatchOutputMode>,
    #[serde(default)]
    pub sub_format: Option<BatchSubFormat>,
    #[serde(default)]
    pub continue_on_error: Option<bool>,
    #[serde(default)]
    pub output_dir: Option<Option<String>>,
    #[serde(default)]
    pub output_suffix: Option<String>,
    #[serde(default)]
    pub glossary_project_id: Option<Option<String>>,
    #[serde(default)]
    pub work_id: Option<Option<String>>,
    #[serde(default)]
    pub series_bible_id: Option<Option<String>>,
    #[serde(default)]
    pub preserve_source_style: Option<bool>,
    #[serde(default)]
    pub bidi_rlm_anchor: Option<bool>,
    #[serde(default)]
    pub run_qa_gate: Option<bool>,
    #[serde(default)]
    pub auto_fix_before_export: Option<bool>,
    #[serde(default)]
    pub pause_export_on_errors: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub struct RetryBatchRequest {
    #[serde(default)]
    pub episode_id: Option<String>,
}

pub async fn scan_batch_folder(
    State(state): State<AppState>,
    Json(req): Json<ScanFolderRequest>,
) -> Result<Json<BatchScanResult>, ApiError> {
    let dir_path = StdPath::new(req.folder_path.trim());
    if !dir_path.is_dir() {
        return Err(ApiError::bad_request("Invalid folder_path"));
    }

    let token = if let Some(ref tid) = req.task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let res = scan_folder(&state.ffprobe, dir_path, token).await;
    if let Some(ref tid) = req.task_id {
        state.task_registry.remove(tid).await;
    }

    match res {
        Ok(r) => Ok(Json(r)),
        Err(MediaError::Cancelled) => Err(ApiError::cancelled("Scan cancelled")),
        Err(MediaError::InvalidInput(m)) => Err(ApiError::bad_request(m)),
        Err(e) => Err(ApiError::internal(e.to_string())),
    }
}

pub async fn create_batch_job(
    State(state): State<AppState>,
    Json(req): Json<CreateBatchJobRequest>,
) -> Result<Json<BatchJob>, ApiError> {
    let folder = req.folder_path.trim();
    if folder.is_empty() || !StdPath::new(folder).is_dir() {
        return Err(ApiError::bad_request("Invalid batch folder_path"));
    }
    if req.episodes.is_empty() {
        return Err(ApiError::bad_request("episodes list cannot be empty"));
    }

    let batch_id = uuid::Uuid::new_v4().to_string();
    let now = now_unix_secs();
    let job_name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            StdPath::new(folder)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Batch Job".to_string())
        });

    let episodes: Vec<BatchEpisode> = req
        .episodes
        .into_iter()
        .enumerate()
        .map(|(idx, e)| BatchEpisode {
            id: uuid::Uuid::new_v4().to_string(),
            batch_id: batch_id.clone(),
            file_path: e.file_path.trim().to_string(),
            filename: e.filename.trim().to_string(),
            file_type: e.file_type,
            order_index: idx,
            selected: e.selected,
            stream_index: e.stream_index.max(0),
            codec_name: e.codec_name,
            matched_sub_path: e.matched_sub_path,
            status: BatchEpisodeStatus::Pending,
            project_id: None,
            total_cues: 0,
            completed_cues: 0,
            failed_cues: 0,
            error_message: None,
            output_path: None,
            output_sub_path: None,
            output_video_path: None,
            custom_output_name: e.custom_output_name,
            qa_summary: None,
        })
        .collect();

    let selected_count = episodes.iter().filter(|e| e.selected).count();
    let job = BatchJob {
        id: batch_id,
        folder_path: folder.to_string(),
        name: job_name,
        status: BatchJobStatus::Idle,
        config: req.config,
        output_mode: req.output_mode,
        sub_format: req.sub_format,
        continue_on_error: req.continue_on_error,
        output_dir: req.output_dir,
        output_suffix: req.output_suffix,
        glossary_project_id: req.glossary_project_id,
        work_id: req.work_id,
        series_bible_id: req.series_bible_id,
        preserve_source_style: req.preserve_source_style,
        bidi_rlm_anchor: req.bidi_rlm_anchor,
        run_qa_gate: req.run_qa_gate,
        auto_fix_before_export: req.auto_fix_before_export,
        pause_export_on_errors: req.pause_export_on_errors,
        created_at: now,
        updated_at: now,
        current_episode_index: 0,
        total_episodes: selected_count,
        completed_episodes: 0,
        failed_episodes: 0,
        episodes,
    };

    let job_to_save = job.clone();
    state
        .db
        .run_blocking(move |db| db.save_batch_job(&job_to_save))
        .await?;
    Ok(Json(job))
}

pub async fn update_batch_config(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
    Json(req): Json<UpdateBatchConfigRequest>,
) -> Result<Json<BatchJob>, ApiError> {
    let patch = BatchConfigPatch {
        config: req.config,
        output_mode: req.output_mode,
        sub_format: req.sub_format,
        continue_on_error: req.continue_on_error,
        output_dir: req.output_dir,
        output_suffix: req.output_suffix,
        glossary_project_id: req.glossary_project_id,
        work_id: req.work_id,
        series_bible_id: req.series_bible_id,
        preserve_source_style: req.preserve_source_style,
        bidi_rlm_anchor: req.bidi_rlm_anchor,
        run_qa_gate: req.run_qa_gate,
        auto_fix_before_export: req.auto_fix_before_export,
        pause_export_on_errors: req.pause_export_on_errors,
    };
    let updated = state
        .batch_runner
        .update_batch_config(&batch_id, patch)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("Batch job not found"))?;
    Ok(Json(updated))
}

pub async fn retry_failed_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
    body: Option<Json<RetryBatchRequest>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ep_id = body.and_then(|b| b.0.episode_id);
    let ws_mgr = state.ws_manager.clone();
    let ws_fn = Arc::new(move |event: &str, data: serde_json::Value| {
        ws_mgr.broadcast(event, &data);
    });

    let res = state
        .batch_runner
        .retry_failed(&batch_id, ep_id.as_deref(), ws_fn)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("Batch job not found"))?;

    match res {
        Err("batch_running") => Err(ApiError::conflict_detail(
            "batch_running",
            None,
            None,
            "Cannot retry while batch job is actively running",
        )),
        Err(other) => Err(ApiError::bad_request(other)),
        Ok(0) => Ok(Json(serde_json::json!({
            "status": "nothing_to_retry",
            "batch_id": batch_id,
            "retried_count": 0,
        }))),
        Ok(n) => Ok(Json(serde_json::json!({
            "status": "restarted",
            "batch_id": batch_id,
            "retried_count": n,
        }))),
    }
}

pub async fn start_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ws_mgr = state.ws_manager.clone();
    let ws_fn = Arc::new(move |event: &str, data: serde_json::Value| {
        ws_mgr.broadcast(event, &data);
    });
    let status = state
        .batch_runner
        .start_batch(&batch_id, ws_fn)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("Batch job not found"))?;
    Ok(Json(serde_json::json!({
        "status": status,
        "batch_id": batch_id,
    })))
}

pub async fn pause_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let status = state
        .batch_runner
        .pause_batch(&batch_id)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .unwrap_or("failed");
    Ok(Json(serde_json::json!({
        "status": status,
        "batch_id": batch_id,
    })))
}

pub async fn resume_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let status = state
        .batch_runner
        .resume_batch(&batch_id)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .unwrap_or("failed");
    Ok(Json(serde_json::json!({
        "status": status,
        "batch_id": batch_id,
    })))
}

pub async fn cancel_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let status = state
        .batch_runner
        .cancel_batch(&batch_id)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .unwrap_or("failed");
    Ok(Json(serde_json::json!({
        "status": status,
        "batch_id": batch_id,
    })))
}

pub async fn delete_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let success = state
        .batch_runner
        .delete_batch(&batch_id)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(serde_json::json!({
        "success": success,
        "batch_id": batch_id,
    })))
}

pub async fn get_batch(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<BatchJob>, ApiError> {
    let job = state
        .batch_runner
        .get_job(&batch_id)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("Batch job not found"))?;
    Ok(Json(job))
}

pub async fn list_batches(State(state): State<AppState>) -> Result<Json<Vec<BatchJob>>, ApiError> {
    let jobs = state
        .batch_runner
        .list_jobs()
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(jobs))
}

pub async fn get_season_queue_status(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
) -> Result<Json<subnova_core::SeasonQueueStatus>, ApiError> {
    let status = state
        .batch_runner
        .get_season_status(&batch_id)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("Batch job not found"))?;
    Ok(Json(status))
}
