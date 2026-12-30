use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use subnova_core::{
    now_unix_secs, AudioAutoSyncRequest, AudioAutoSyncResponse, CueDeltaPatch, SceneDetectRequest,
    SceneDetectResponse, SnapToScenesRequest, SnapToScenesResponse, TranslationConfig,
};
use subnova_media::audio_sync::estimate_audio_sync;
use subnova_media::scene_detect::{
    detect_scene_cuts as run_detect_scene_cuts, DEFAULT_SCENE_THRESHOLD,
};
use subnova_media::MediaError;
use subnova_subtitles::qa_linter::{
    auto_fix_safe_issues_for_langs, lint_cues_for_langs, normalize_glossary_terms,
    scan_qc_issues_for_langs, QcScanOptions,
};
use subnova_subtitles::sync_engine::{
    apply_audio_sync_alignment, convert_framerate, enforce_minimum_gap, linear_drift_sync,
    shift_time, snap_to_scene_cuts,
};

#[derive(Debug, Deserialize)]
pub struct LintQuery {
    #[serde(default = "default_cps")]
    pub cps_limit: f64,
    #[serde(default = "default_cpl")]
    pub cpl_limit: usize,
    #[serde(default)]
    pub check_diacritics: bool,
}

fn default_cps() -> f64 {
    20.0
}
fn default_cpl() -> usize {
    42
}

#[derive(Debug, Deserialize)]
pub struct ShiftRequest {
    pub project_id: String,
    pub delta_ms: i64,
}

#[derive(Debug, Deserialize)]
pub struct LinearDriftRequest {
    pub project_id: String,
    pub t1_orig: i64,
    pub t1_target: i64,
    pub t2_orig: i64,
    pub t2_target: i64,
}

#[derive(Debug, Deserialize)]
pub struct FramerateRequest {
    pub project_id: String,
    pub from_fps: f64,
    pub to_fps: f64,
}

#[derive(Debug, Deserialize)]
pub struct MinGapRequest {
    pub project_id: String,
    #[serde(default = "default_min_gap")]
    pub min_gap_ms: i64,
}

fn default_min_gap() -> i64 {
    80
}

#[derive(Debug, Deserialize)]
pub struct CondenseRequest {
    pub cue_ids: Vec<i64>,
    #[serde(default = "default_cps")]
    pub cps_limit: f64,
    #[serde(default = "default_cpl")]
    pub cpl_limit: usize,
    #[serde(default)]
    pub config: Option<TranslationConfig>,
}

pub async fn condense_project_cues(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<CondenseRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if req.cue_ids.is_empty() {
        return Err(ApiError::unprocessable("cue_ids must not be empty"));
    }
    let pid = project_id.clone();
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    let cfg: TranslationConfig = match req.config {
        Some(c) => c,
        None => serde_json::from_str("{}").map_err(|e| ApiError::internal(e.to_string()))?,
    };
    let res = state
        .translation_queue
        .condense_cues(proj, cfg, &req.cue_ids, req.cps_limit, req.cpl_limit)
        .await
        .map_err(|e| ApiError::bad_gateway(e.to_string()))?;

    let reload_pid = project_id.clone();
    let cues = state
        .db
        .run_blocking(move |db| Ok(db.get_project(&reload_pid)?.map(|p| p.cues).unwrap_or_default()))
        .await?;
    let updated_count = res.updated.len();
    Ok(Json(serde_json::json!({
        "status": "condensed",
        "updated_cues": updated_count,
        "updated": res.updated,
        "skipped_locked_ids": res.skipped_locked_ids,
        "failed_ids": res.failed_ids,
        "cues": cues,
    })))
}

pub async fn lint_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<LintQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    let warnings = lint_cues_for_langs(
        &proj.cues,
        &proj.glossary,
        query.cps_limit,
        query.cpl_limit,
        &proj.source_lang,
        &proj.target_lang,
    );
    let total = warnings.len();
    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "warnings": warnings,
        "total_warnings": total,
    })))
}

pub async fn scan_qc_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<LintQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    let issues = scan_qc_issues_for_langs(
        &proj.cues,
        &proj.glossary,
        query.cps_limit,
        query.cpl_limit,
        &proj.source_lang,
        &proj.target_lang,
        QcScanOptions {
            check_diacritics: query.check_diacritics,
        },
    );
    let total_issues = issues.len();
    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "issues": issues,
        "total_issues": total_issues,
    })))
}

pub async fn auto_fix_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let (summary, patches, cues_count) = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&pid)? else {
                return Ok(None);
            };
            let _ = db.create_project_snapshot(&pid, "Before auto-fix", "auto_qa_fix", "");
            let (summary, modified_ids) = auto_fix_safe_issues_for_langs(
                &pid,
                &mut proj.cues,
                &proj.glossary,
                80,
                20.0,
                42,
                &proj.source_lang,
                &proj.target_lang,
            );
            let cues_count = proj.cues.len();
            let modified_set: std::collections::HashSet<i64> =
                modified_ids.into_iter().collect();
            let updated_cues: Vec<subnova_core::SubtitleCue> = proj
                .cues
                .iter()
                .filter(|c| modified_set.contains(&c.id))
                .cloned()
                .collect();
            if !updated_cues.is_empty() {
                db.update_cues_immediate(&pid, &updated_cues)?;
            }
            let patches: Vec<CueDeltaPatch> = updated_cues
                .into_iter()
                .map(|c| CueDeltaPatch {
                    cue_id: c.id,
                    start_ms: Some(c.start_ms),
                    end_ms: Some(c.end_ms),
                    text: None,
                    translated_text: Some(c.translated_text),
                    speaker: None,
                    review_status: None,
                    ..Default::default()
                })
                .collect();
            Ok(Some((summary, patches, cues_count)))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    if !patches.is_empty() {
        state
            .ws_manager
            .broadcast_cue_delta(&project_id, "auto_qc_fix", patches);
    }

    Ok(Json(serde_json::json!({
        "status": "fixed",
        "fixes_applied": summary.total_fixes,
        "cues_count": cues_count,
        "project_id": summary.project_id,
        "scanned_cues": summary.scanned_cues,
        "fixed_cues": summary.fixed_cues,
        "total_fixes": summary.total_fixes,
        "bidi_fixes": summary.bidi_fixes,
        "punctuation_fixes": summary.punctuation_fixes,
        "line_wrap_fixes": summary.line_wrap_fixes,
        "timing_fixes": summary.timing_fixes,
        "tag_repairs": summary.tag_repairs,
        "skipped_locked_cues": summary.skipped_locked_cues,
        "remaining_issues": summary.remaining_issues,
    })))
}

pub async fn normalize_glossary(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (updated_cues, cues) = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&project_id)? else {
                return Ok(None);
            };
            let _ = db.create_project_snapshot(&project_id, "Before glossary normalization", "auto_glossary", "");
            let updated_cues = normalize_glossary_terms(&mut proj.cues, &proj.glossary);
            proj.updated_at = now_unix_secs();
            db.save_project(&proj)?;
            Ok(Some((updated_cues, proj.cues)))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(serde_json::json!({
        "status": "normalized",
        "updated_cues": updated_cues,
        "cues": cues,
    })))
}

pub async fn shift_project_time(
    State(state): State<AppState>,
    Json(req): Json<ShiftRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let delta_ms = req.delta_ms;
    let project_id = req.project_id;
    let cues = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&project_id)? else {
                return Ok(None);
            };
            shift_time(&mut proj.cues, delta_ms);
            proj.updated_at = now_unix_secs();
            db.save_project(&proj)?;
            Ok(Some(proj.cues))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(serde_json::json!({
        "status": "shifted",
        "delta_ms": delta_ms,
        "cues": cues,
    })))
}

pub async fn linear_drift_project(
    State(state): State<AppState>,
    Json(req): Json<LinearDriftRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if req.t1_orig < 0 || req.t1_target < 0 || req.t2_orig < 0 || req.t2_target < 0 {
        return Err(ApiError::unprocessable("Timestamps must be >= 0"));
    }
    let cues = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&req.project_id)? else {
                return Ok(None);
            };
            linear_drift_sync(
                &mut proj.cues,
                req.t1_orig,
                req.t1_target,
                req.t2_orig,
                req.t2_target,
            );
            proj.updated_at = now_unix_secs();
            db.save_project(&proj)?;
            Ok(Some(proj.cues))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(serde_json::json!({
        "status": "synchronized",
        "cues": cues,
    })))
}

pub async fn convert_project_framerate(
    State(state): State<AppState>,
    Json(req): Json<FramerateRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if req.from_fps <= 0.0
        || req.to_fps <= 0.0
        || !req.from_fps.is_finite()
        || !req.to_fps.is_finite()
    {
        return Err(ApiError::unprocessable("FPS values must be finite and > 0"));
    }
    let cues = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&req.project_id)? else {
                return Ok(None);
            };
            convert_framerate(&mut proj.cues, req.from_fps, req.to_fps);
            proj.updated_at = now_unix_secs();
            db.save_project(&proj)?;
            Ok(Some(proj.cues))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(serde_json::json!({
        "status": "converted",
        "cues": cues,
    })))
}

pub async fn enforce_project_min_gap(
    State(state): State<AppState>,
    Json(req): Json<MinGapRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if req.min_gap_ms < 0 {
        return Err(ApiError::unprocessable("min_gap_ms must be >= 0"));
    }
    let cues = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&req.project_id)? else {
                return Ok(None);
            };
            enforce_minimum_gap(&mut proj.cues, req.min_gap_ms);
            proj.updated_at = now_unix_secs();
            db.save_project(&proj)?;
            Ok(Some(proj.cues))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(serde_json::json!({
        "status": "min_gap_enforced",
        "cues": cues,
    })))
}

pub async fn detect_scene_cuts(
    State(state): State<AppState>,
    Json(req): Json<SceneDetectRequest>,
) -> Result<Json<SceneDetectResponse>, ApiError> {
    let raw_path = req.media_path.trim().to_string();
    if raw_path.is_empty() {
        return Err(ApiError::bad_request("media_path cannot be empty"));
    }
    if raw_path.starts_with("\\\\") || raw_path.starts_with("//") {
        return Err(ApiError::bad_request("UNC network paths are not allowed"));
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

    let media_path = std::path::PathBuf::from(&raw_path);
    let scenes_dir = state.config.scenes_dir();
    let threshold = req.threshold.unwrap_or(DEFAULT_SCENE_THRESHOLD);
    let ws_mgr = state.ws_manager.clone();
    let progress_task_id = task_id.clone();
    let progress_media_path = raw_path.clone();

    let result = run_detect_scene_cuts(
        &media_path,
        &scenes_dir,
        &state.ffprobe,
        threshold,
        token,
        |pct| {
            ws_mgr.broadcast(
                "scene_detect_progress",
                &serde_json::json!({
                    "task_id": progress_task_id,
                    "media_path": progress_media_path,
                    "progress": pct,
                }),
            );
        },
    )
    .await;

    if let Some(ref tid) = task_id {
        state.task_registry.remove(tid).await;
    }

    let resp = result.map_err(|err| match err {
        MediaError::Cancelled => ApiError::cancelled("Scene detection cancelled"),
        MediaError::InvalidInput(m) => ApiError::bad_request(m),
        MediaError::BitmapSubtitleUnsupported(c) => {
            ApiError::bad_request(format!("Bitmap subtitle codec is not supported: {c}"))
        }
        MediaError::BinaryNotFound(b) => {
            ApiError::internal(format!("Required binary not found on PATH: {b}"))
        }
        MediaError::Timeout(s) => ApiError::internal(format!("Scene detection timed out ({s}s)")),
        MediaError::ProcessFailed(m) | MediaError::ParseError(m) => ApiError::internal(m),
        MediaError::Io(e) => ApiError::internal(e.to_string()),
    })?;

    Ok(Json(resp))
}

pub async fn snap_project_to_scenes(
    State(state): State<AppState>,
    Json(req): Json<SnapToScenesRequest>,
) -> Result<Json<SnapToScenesResponse>, ApiError> {
    let pid = req.project_id.clone();
    let cuts_ms = req.cuts_ms;
    let max_snap_ms = req.max_snap_ms;
    let lead_in_ms = req.lead_in_ms;
    let lead_out_ms = req.lead_out_ms;
    let respect_locked = req.respect_locked;

    let (snapped_cues, cues, patches) = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&pid)? else {
                return Ok(None);
            };
            let _ = db.create_project_snapshot(&pid, "Before scene-cut snap", "scene_snap", "");

            let before: std::collections::HashMap<i64, (i64, i64)> = proj
                .cues
                .iter()
                .map(|c| (c.id, (c.start_ms, c.end_ms)))
                .collect();

            let snapped_cues = snap_to_scene_cuts(
                &mut proj.cues,
                &cuts_ms,
                max_snap_ms,
                lead_in_ms,
                lead_out_ms,
                respect_locked,
            );

            let updated_cues: Vec<subnova_core::SubtitleCue> = proj
                .cues
                .iter()
                .filter(|c| before.get(&c.id) != Some(&(c.start_ms, c.end_ms)))
                .cloned()
                .collect();

            if !updated_cues.is_empty() {
                db.update_cues_immediate(&pid, &updated_cues)?;
            }

            let patches: Vec<CueDeltaPatch> = updated_cues
                .into_iter()
                .map(|c| CueDeltaPatch {
                    cue_id: c.id,
                    start_ms: Some(c.start_ms),
                    end_ms: Some(c.end_ms),
                    text: None,
                    translated_text: None,
                    speaker: None,
                    review_status: None,
                    ..Default::default()
                })
                .collect();

            Ok(Some((snapped_cues, proj.cues, patches)))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    if !patches.is_empty() {
        state
            .ws_manager
            .broadcast_cue_delta(&req.project_id, "scene_snap", patches);
    }

    Ok(Json(SnapToScenesResponse {
        status: "snapped".to_string(),
        snapped_cues,
        cues,
    }))
}

pub async fn audio_auto_sync_project(
    State(state): State<AppState>,
    Json(req): Json<AudioAutoSyncRequest>,
) -> Result<Json<AudioAutoSyncResponse>, ApiError> {
    let pid = req.project_id.clone();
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
        .ok_or_else(|| ApiError::bad_request("media_path is required for audio auto-sync"))?
        .to_string();

    if raw_path.starts_with("\\\\") || raw_path.starts_with("//") {
        return Err(ApiError::bad_request("UNC network paths are not allowed"));
    }

    let media_path = std::path::PathBuf::from(&raw_path);
    let meta = std::fs::metadata(&media_path)
        .map_err(|_| ApiError::bad_request(format!("Media file does not exist: {raw_path}")))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(ApiError::bad_request(format!(
            "Media file must be a non-empty file: {raw_path}"
        )));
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

    let max_offset_ms = req.max_offset_ms.unwrap_or(15_000).max(0);
    let ws_mgr = state.ws_manager.clone();
    let progress_task_id = task_id.clone();
    let progress_project_id = req.project_id.clone();
    let progress_media_path = raw_path.clone();

    let alignment_res = estimate_audio_sync(
        &media_path,
        &proj.cues,
        max_offset_ms,
        req.allow_drift,
        token,
        |pct| {
            ws_mgr.broadcast(
                "audio_sync_progress",
                &serde_json::json!({
                    "task_id": progress_task_id,
                    "project_id": progress_project_id,
                    "media_path": progress_media_path,
                    "progress": pct,
                }),
            );
        },
    )
    .await;

    if let Some(ref tid) = task_id {
        state.task_registry.remove(tid).await;
    }

    let alignment = alignment_res.map_err(|err| match err {
        MediaError::Cancelled => ApiError::cancelled("Audio auto-sync cancelled"),
        MediaError::InvalidInput(m) => ApiError::bad_request(m),
        MediaError::BitmapSubtitleUnsupported(c) => {
            ApiError::bad_request(format!("Bitmap subtitle codec is not supported: {c}"))
        }
        MediaError::BinaryNotFound(b) => {
            ApiError::internal(format!("Required binary not found on PATH: {b}"))
        }
        MediaError::Timeout(s) => ApiError::internal(format!("Audio auto-sync timed out ({s}s)")),
        MediaError::ProcessFailed(m) | MediaError::ParseError(m) => ApiError::internal(m),
        MediaError::Io(e) => ApiError::internal(e.to_string()),
    })?;

    if req.dry_run {
        return Ok(Json(AudioAutoSyncResponse {
            offset_ms: alignment.offset_ms,
            drift_scale: alignment.drift_scale,
            confidence: alignment.confidence,
            applied: false,
            updated_cues: 0,
            cues: proj.cues,
        }));
    }

    let apply_pid = req.project_id.clone();
    let offset_ms = alignment.offset_ms;
    let drift_scale = alignment.drift_scale;
    let (updated_cues, cues, patches) = state
        .db
        .run_blocking(move |db| {
            let Some(mut proj) = db.get_project(&apply_pid)? else {
                return Ok(None);
            };
            let _ = db.create_project_snapshot(
                &apply_pid,
                "Before audio auto-sync",
                "audio_auto_sync",
                "",
            );

            let before: std::collections::HashMap<i64, (i64, i64)> = proj
                .cues
                .iter()
                .map(|c| (c.id, (c.start_ms, c.end_ms)))
                .collect();

            let updated_count =
                apply_audio_sync_alignment(&mut proj.cues, offset_ms, drift_scale, true);

            let modified: Vec<subnova_core::SubtitleCue> = proj
                .cues
                .iter()
                .filter(|c| before.get(&c.id) != Some(&(c.start_ms, c.end_ms)))
                .cloned()
                .collect();

            if !modified.is_empty() {
                db.update_cues_immediate(&apply_pid, &modified)?;
            }

            let patches: Vec<CueDeltaPatch> = modified
                .into_iter()
                .map(|c| CueDeltaPatch {
                    cue_id: c.id,
                    start_ms: Some(c.start_ms),
                    end_ms: Some(c.end_ms),
                    text: None,
                    translated_text: None,
                    speaker: None,
                    review_status: None,
                    ..Default::default()
                })
                .collect();

            Ok(Some((updated_count, proj.cues, patches)))
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    if !patches.is_empty() {
        state
            .ws_manager
            .broadcast_cue_delta(&req.project_id, "audio_auto_sync", patches);
    }

    Ok(Json(AudioAutoSyncResponse {
        offset_ms: alignment.offset_ms,
        drift_scale: alignment.drift_scale,
        confidence: alignment.confidence,
        applied: true,
        updated_cues,
        cues,
    }))
}
