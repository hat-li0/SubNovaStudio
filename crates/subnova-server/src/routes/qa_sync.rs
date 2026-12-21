use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use subnova_core::{now_unix_secs, CueDeltaPatch, TranslationConfig};
use subnova_subtitles::qa_linter::{
    auto_fix_safe_issues, lint_cues, normalize_glossary_terms, scan_qc_issues,
};
use subnova_subtitles::sync_engine::{
    convert_framerate, enforce_minimum_gap, linear_drift_sync, shift_time,
};

#[derive(Debug, Deserialize)]
pub struct LintQuery {
    #[serde(default = "default_cps")]
    pub cps_limit: f64,
    #[serde(default = "default_cpl")]
    pub cpl_limit: usize,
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
    let warnings = lint_cues(&proj.cues, &proj.glossary, query.cps_limit, query.cpl_limit);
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
    let issues = scan_qc_issues(&proj.cues, &proj.glossary, query.cps_limit, query.cpl_limit);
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
            let (summary, modified_ids) =
                auto_fix_safe_issues(&pid, &mut proj.cues, &proj.glossary, 80, 20.0, 42);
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
