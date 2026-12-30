use crate::error::ApiError;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::Json;
use serde::Deserialize;
use std::path::Path as StdPath;
use subnova_core::languages::{
    canonical_lang_id_opt, detect_language_from_samples, is_arabic_language, is_auto_language,
    resolve_language, resolve_non_self_target_lang,
};
use subnova_core::{
    now_unix_secs, CueDeltaPatch, CueTimingPatchRequest, HardwareProfile, LiveAssPreviewResponse,
    WaveformPeaksRequest, WaveformPeaksResponse, WhisperDownloadRequest, WhisperDownloadResponse,
    WhisperStatusResponse, WhisperTranscribeRequest, WhisperTranscribeResponse,
};
use subnova_media::waveform_peaks::{extract_waveform_peaks, DEFAULT_PEAKS_PER_SECOND};
use subnova_media::MediaError;
use subnova_subtitles::karaoke_ass::{export_shorts_karaoke_ass, ShortsKaraokePreset};
use subnova_subtitles::live_preview::build_live_ass_preview;
use subnova_subtitles::ExportMode;

#[derive(Debug, Deserialize)]
pub struct WaveformQuery {
    pub media_path: String,
    #[serde(default)]
    pub peaks_per_second: Option<u32>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PreviewAssQuery {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub font_name: Option<String>,
    #[serde(default)]
    pub font_size: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct ExportShortsAssQuery {
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub font_name: Option<String>,
    #[serde(default)]
    pub font_size: Option<u32>,
}

fn sanitize_filename_stem(raw: &str) -> String {
    let base = StdPath::new(raw)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(raw);
    let cleaned: String = base
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii()
                && !matches!(
                    c,
                    '"' | '\\' | '/' | ':' | '*' | '?' | '<' | '>' | '|' | '\r' | '\n'
                )
            {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "project".to_string()
    } else {
        trimmed.to_string()
    }
}

fn map_media_error(err: MediaError) -> ApiError {
    match err {
        MediaError::Cancelled => ApiError::cancelled("Task cancelled"),
        MediaError::InvalidInput(m) => ApiError::bad_request(m),
        MediaError::BitmapSubtitleUnsupported(c) => {
            ApiError::bad_request(format!("Bitmap subtitle codec is not supported: {c}"))
        }
        MediaError::BinaryNotFound(b) => {
            ApiError::internal(format!("Required binary not found: {b}"))
        }
        MediaError::Timeout(s) => ApiError::internal(format!("Media operation timed out ({s}s)")),
        MediaError::ProcessFailed(m) | MediaError::ParseError(m) => ApiError::internal(m),
        MediaError::Io(e) => ApiError::internal(e.to_string()),
    }
}

async fn probe_hardware_optional() -> Option<HardwareProfile> {
    tokio::task::spawn_blocking(|| subnova_core::diagnostics::probe_hardware_profile(false, false, false))
        .await
        .ok()
}

async fn run_waveform_peaks(
    state: AppState,
    media_path: String,
    peaks_per_second: Option<u32>,
    task_id: Option<String>,
) -> Result<Json<WaveformPeaksResponse>, ApiError> {
    let trimmed = media_path.trim().to_string();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("media_path must not be empty"));
    }

    let pps = peaks_per_second.unwrap_or(DEFAULT_PEAKS_PER_SECOND);
    let normalized_task_id = task_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let cancel = if let Some(ref tid) = normalized_task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let waveforms_dir = state.config.waveforms_dir();
    let media_for_ws = trimmed.clone();
    let task_for_ws = normalized_task_id.clone();
    let ws = state.ws_manager.clone();

    let res = extract_waveform_peaks(
        StdPath::new(&trimmed),
        &waveforms_dir,
        &state.ffprobe,
        pps,
        cancel,
        move |pct| {
            ws.broadcast(
                "waveform_peaks_progress",
                &serde_json::json!({
                    "task_id": task_for_ws,
                    "media_path": media_for_ws,
                    "percent": pct,
                    "cancellable": true,
                }),
            );
        },
    )
    .await;

    if let Some(ref tid) = normalized_task_id {
        state.task_registry.remove(tid).await;
    }

    let response = res.map_err(map_media_error)?;
    Ok(Json(response))
}

pub async fn post_waveform_peaks(
    State(state): State<AppState>,
    Json(req): Json<WaveformPeaksRequest>,
) -> Result<Json<WaveformPeaksResponse>, ApiError> {
    run_waveform_peaks(state, req.media_path, req.peaks_per_second, req.task_id).await
}

pub async fn get_waveform_peaks(
    State(state): State<AppState>,
    Query(q): Query<WaveformQuery>,
) -> Result<Json<WaveformPeaksResponse>, ApiError> {
    run_waveform_peaks(state, q.media_path, q.peaks_per_second, q.task_id).await
}

pub async fn get_live_ass_preview(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(q): Query<PreviewAssQuery>,
) -> Result<Json<LiveAssPreviewResponse>, ApiError> {
    let pid = project_id.clone();
    let project = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found(format!("Project not found: {project_id}")))?;

    let mode = ExportMode::parse(q.mode.as_deref().unwrap_or("translated"));
    let font_name = q.font_name.as_deref().unwrap_or("Cairo");
    let font_size = q.font_size.unwrap_or(54);

    let response = build_live_ass_preview(&project, mode, font_name, font_size);
    Ok(Json(response))
}

pub async fn patch_cue_timing(
    State(state): State<AppState>,
    Path((project_id, cue_id)): Path<(String, i64)>,
    Json(req): Json<CueTimingPatchRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let updated = state
        .db
        .run_blocking(move |db| {
            db.update_cue_timing(&pid, cue_id, req.start_ms, req.end_ms, req.prevent_overlap)
        })
        .await?
        .ok_or_else(|| ApiError::not_found(format!("Cue {cue_id} not found in project {project_id}")))?;

    state.ws_manager.broadcast_cue_delta(
        &project_id,
        "timing_drag",
        vec![CueDeltaPatch {
            cue_id: updated.id,
            start_ms: Some(updated.start_ms),
            end_ms: Some(updated.end_ms),
            text: None,
            translated_text: None,
            speaker: None,
            review_status: None,
            ..Default::default()
        }],
    );

    Ok(Json(serde_json::json!({ "cue": updated })))
}

pub async fn get_whisper_status(
    State(state): State<AppState>,
) -> Result<Json<WhisperStatusResponse>, ApiError> {
    let hw = probe_hardware_optional().await;
    let config = state.config.clone();
    let status = tokio::task::spawn_blocking(move || {
        subnova_media::whisper::get_whisper_status(&config, hw.as_ref())
    })
    .await
    .map_err(|e| ApiError::internal(format!("Whisper status probe failed: {e}")))?;

    Ok(Json(status))
}

pub async fn download_whisper_asset(
    State(state): State<AppState>,
    Json(req): Json<WhisperDownloadRequest>,
) -> Result<Json<WhisperDownloadResponse>, ApiError> {
    let target = req.target.trim().to_ascii_lowercase();
    let model_id = req
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if target != "binary" && target != "model" {
        return Err(ApiError::bad_request("target must be 'binary' or 'model'"));
    }
    if target == "model" && model_id.is_none() {
        return Err(ApiError::bad_request(
            "model_id is required when target is 'model'",
        ));
    }

    let normalized_task_id = req
        .task_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let cancel = if let Some(ref tid) = normalized_task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let ws = state.ws_manager.clone();
    let task_for_ws = normalized_task_id.clone();
    let target_for_ws = target.clone();
    let model_for_ws = model_id.clone();

    let res = match target.as_str() {
        "binary" => {
            subnova_media::whisper::download_whisper_binary(
                &state.config,
                cancel,
                move |downloaded_bytes, total_bytes, percent| {
                    ws.broadcast(
                        "whisper_download_progress",
                        &serde_json::json!({
                            "task_id": task_for_ws,
                            "target": target_for_ws,
                            "model_id": model_for_ws,
                            "downloaded_bytes": downloaded_bytes,
                            "total_bytes": total_bytes,
                            "percent": percent,
                            "cancellable": true,
                        }),
                    );
                },
            )
            .await
        }
        "model" => {
            let mid = model_id.clone().unwrap_or_default();
            subnova_media::whisper::download_whisper_model(
                &state.config,
                &mid,
                cancel,
                move |downloaded_bytes, total_bytes, percent| {
                    ws.broadcast(
                        "whisper_download_progress",
                        &serde_json::json!({
                            "task_id": task_for_ws,
                            "target": target_for_ws,
                            "model_id": model_for_ws,
                            "downloaded_bytes": downloaded_bytes,
                            "total_bytes": total_bytes,
                            "percent": percent,
                            "cancellable": true,
                        }),
                    );
                },
            )
            .await
        }
        _ => unreachable!(),
    };

    if let Some(ref tid) = normalized_task_id {
        state.task_registry.remove(tid).await;
    }

    let response = res.map_err(map_media_error)?;
    Ok(Json(response))
}

pub async fn transcribe_with_whisper(
    State(state): State<AppState>,
    Json(req): Json<WhisperTranscribeRequest>,
) -> Result<Json<WhisperTranscribeResponse>, ApiError> {
    let pid_check = req.project_id.clone();
    let mut project = state
        .db
        .run_blocking(move |db| db.get_project(&pid_check))
        .await?
        .ok_or_else(|| ApiError::not_found(format!("Project not found: {}", req.project_id)))?;

    let normalized_task_id = req
        .task_id
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let cancel = if let Some(ref tid) = normalized_task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let hw = probe_hardware_optional().await;
    let _gpu_lease = if let Some(rt) = state.embedded_ai.as_ref() {
        Some(
            rt.acquire_whisper_gpu_lease()
                .await
                .map_err(ApiError::internal)?,
        )
    } else {
        None
    };
    let ws = state.ws_manager.clone();
    let task_for_ws = normalized_task_id.clone();
    let project_for_ws = req.project_id.clone();

    let res = subnova_media::whisper::transcribe_media(
        &state.config,
        &req,
        hw.as_ref(),
        cancel,
        move |percent, stage| {
            ws.broadcast(
                "whisper_transcribe_progress",
                &serde_json::json!({
                    "task_id": task_for_ws,
                    "project_id": project_for_ws,
                    "percent": percent,
                    "stage": stage,
                    "cancellable": true,
                }),
            );
        },
    )
    .await;

    if let Some(ref tid) = normalized_task_id {
        state.task_registry.remove(tid).await;
    }

    let (new_cues, response) = res.map_err(map_media_error)?;

    if req.replace_existing {
        project.cues = new_cues
            .into_iter()
            .enumerate()
            .map(|(idx, mut cue)| {
                cue.id = (idx as i64) + 1;
                cue
            })
            .collect();
    } else {
        let mut next_id = project.cues.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        for mut cue in new_cues {
            cue.id = next_id;
            next_id = next_id.saturating_add(1);
            project.cues.push(cue);
        }
    }
    let explicit_lang_id = req
        .language
        .as_deref()
        .filter(|l| !is_auto_language(l))
        .and_then(resolve_language)
        .map(|s| s.id);
    let detected_id = explicit_lang_id
        .or_else(|| detect_language_from_samples(project.cues.iter().map(|c| c.text.as_str())));

    let mut detected_source_lang = None;
    let mut auto_adjusted_target_lang = None;
    if let Some(det_id) = detected_id {
        if let Some(spec) = resolve_language(det_id) {
            detected_source_lang = Some(spec.english_name.to_string());
            let should_update = explicit_lang_id.is_some()
                || is_auto_language(&project.source_lang)
                || (canonical_lang_id_opt(&project.source_lang) == Some("en") && det_id != "en");
            if should_update {
                project.source_lang = spec.english_name.to_string();
            }
        }
    }
    if let Some(new_target) = resolve_non_self_target_lang(&project.source_lang, &project.target_lang)
    {
        project.target_lang = new_target.to_string();
        auto_adjusted_target_lang = Some(new_target.to_string());
    }

    project.updated_at = now_unix_secs();

    let project_to_save = project.clone();
    state
        .db
        .run_blocking(move |db| db.save_project(&project_to_save))
        .await?;

    state.ws_manager.broadcast(
        "project_updated",
        &serde_json::json!({
            "project_id": project.id,
            "reason": "whisper_transcribe",
            "cue_count": project.cues.len(),
            "detected_source_lang": detected_source_lang,
            "auto_adjusted_target_lang": auto_adjusted_target_lang,
        }),
    );

    Ok(Json(response))
}

pub async fn export_shorts_ass(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(q): Query<ExportShortsAssQuery>,
) -> Result<axum::response::Response, ApiError> {
    let pid = project_id.clone();
    let project = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found(format!("Project not found: {project_id}")))?;

    let preset = ShortsKaraokePreset::parse(q.preset.as_deref().unwrap_or("highlight"));
    let default_font = if is_arabic_language(&project.target_lang) {
        "Cairo"
    } else {
        "Arial"
    };
    let font_name = q
        .font_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_font);
    let font_size = q.font_size.unwrap_or(72);

    let ass = export_shorts_karaoke_ass(&project.cues, preset, font_name, font_size);

    let raw_name = project
        .original_filename
        .as_deref()
        .or(project.media_filename.as_deref())
        .unwrap_or(&project.name);
    let stem = sanitize_filename_stem(raw_name);
    let content_disposition = format!("attachment; filename=\"{stem}_shorts.ass\"");

    let mut resp = axum::response::Response::new(Body::from(ass.into_bytes()));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if let Ok(cd_val) = HeaderValue::from_str(&content_disposition) {
        resp.headers_mut()
            .insert(header::CONTENT_DISPOSITION, cd_val);
    }
    Ok(resp)
}
