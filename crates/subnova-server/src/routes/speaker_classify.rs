use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use subnova_ai::speaker_classifier::{
    clamp_chunk_size, select_eligible_cue_indices_for_lang, SpeakerClassifierEngine,
};
use subnova_ai::AiError;
use subnova_core::{
    validate_endpoint_url, BulkCueLabelsPatchRequest, ClearCueLabelsRequest, CueDeltaPatch,
    CueLabelUpdateResult, SpeakerClassifyCancelRequest, SpeakerClassifyProgressEvent,
    SpeakerClassifyStartRequest, SpeakerClassifyStartResponse, SubtitleCue, TranslationConfig,
};

fn active_jobs() -> &'static Mutex<HashSet<(PathBuf, String)>> {
    static ACTIVE: OnceLock<Mutex<HashSet<(PathBuf, String)>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

struct ActiveClassifyGuard {
    key: (PathBuf, String),
}

impl ActiveClassifyGuard {
    fn acquire(db_path: &std::path::Path, project_id: &str) -> Option<Self> {
        let key = (db_path.to_path_buf(), project_id.to_string());
        let mut guard = active_jobs()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.insert(key.clone()) {
            return None;
        }
        Some(Self { key })
    }
}

impl Drop for ActiveClassifyGuard {
    fn drop(&mut self) {
        let mut guard = active_jobs()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(&self.key);
    }
}

fn project_registry_key(project_id: &str) -> String {
    format!("speaker_classify:{project_id}")
}

fn now_epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn cue_to_label_delta_patch(cue: &SubtitleCue) -> CueDeltaPatch {
    CueDeltaPatch {
        cue_id: cue.id,
        clear_classification: Some(true),
        classified_speaker: cue.classified_speaker.clone(),
        speaker_gender: cue.speaker_gender,
        addressee: cue.addressee.clone(),
        addressee_gender: cue.addressee_gender,
        label_confidence: cue.label_confidence,
        label_source: cue.label_source,
        ..Default::default()
    }
}

fn default_base_config() -> TranslationConfig {
    TranslationConfig {
        provider: subnova_core::ProviderId::Ollama,
        endpoint_url: None,
        api_key: None,
        model: "llama3:latest".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: subnova_core::StylePreset::ModernStandardArabic,
        custom_system_prompt: None,
        translation_preset: None,
        qa_mode: subnova_core::QAMode::Standard,
        glossary_injection: true,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: false,
        batch_size: 6,
        concurrency: 1,
        temperature: 0.3,
        repeat_penalty: 1.18,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 4,
        context_next_count: 1,
        smooth_pc_mode: None,
        gpu_yield_ms: None,
        local_num_batch: None,
        local_num_ctx: None,
        selected_cue_ids: None,
        custom_instruction: None,
        skip_signs: false,
        skip_songs: true,
        bidi_rlm_anchor: true,
        use_translation_cache: true,
        small_model_mode: None,
        small_model_batch_size: None,
        translategemma_fast_profile: subnova_core::ProfileToggle::Auto,
        gemma4_fast_profile: subnova_core::ProfileToggle::Auto,
        isolated_retry: false,
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    }
}

fn build_model_info(req: &SpeakerClassifyStartRequest, base_config: &TranslationConfig) -> String {
    let ov = req.model_override.as_ref();
    let provider = ov
        .and_then(|o| o.provider.as_ref())
        .unwrap_or(&base_config.provider);
    let model = ov
        .and_then(|o| o.model.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| base_config.model.trim());
    let provider_str = serde_json::to_value(provider)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{provider:?}"));
    if model.is_empty() {
        provider_str
    } else {
        format!("{provider_str}:{model}")
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    ws_manager: &crate::ws::WsManager,
    project_id: &str,
    task_id: &str,
    status: &str,
    completed_chunks: usize,
    total_chunks: usize,
    classified_cues: usize,
    eligible_cues: usize,
    skipped_locked: usize,
    error: Option<String>,
) {
    let progress = if status == "completed" {
        1.0
    } else if total_chunks == 0 {
        0.0
    } else {
        (completed_chunks as f32 / total_chunks as f32).clamp(0.0, 1.0)
    };
    let event = SpeakerClassifyProgressEvent {
        project_id: project_id.to_string(),
        task_id: task_id.to_string(),
        status: status.to_string(),
        completed_chunks,
        total_chunks,
        classified_cues,
        eligible_cues,
        skipped_locked,
        progress,
        error,
    };
    ws_manager.broadcast("speaker_classify_progress", &event);
}

pub async fn start_speaker_classification(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<SpeakerClassifyStartRequest>,
) -> Result<(StatusCode, Json<SpeakerClassifyStartResponse>), ApiError> {
    let pid = project_id.clone();
    let project = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    if let Some(ref ov) = req.model_override {
        if let Some(ep) = ov
            .endpoint_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            validate_endpoint_url(ep).map_err(|e| ApiError::bad_request(e.to_string()))?;
        }
    }

    let active_guard = ActiveClassifyGuard::acquire(state.db.db_path(), &project_id).ok_or_else(
        || {
            ApiError::conflict_detail(
                "speaker_classify_in_progress",
                None,
                None,
                "Speaker classification is already running for this project",
            )
        },
    )?;

    let task_id = req
        .task_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("classify-{project_id}-{}", now_epoch_ms()));

    let total_cues = project.cues.len();
    let (eligible_indices, skipped_locked) =
        select_eligible_cue_indices_for_lang(&project.cues, &req, &project.source_lang);
    let eligible_cues = eligible_indices.len();
    let chunk_size = clamp_chunk_size(req.chunk_size);
    let total_chunks = if eligible_cues == 0 {
        0
    } else {
        eligible_cues.div_ceil(chunk_size)
    };

    let bible_id = project.series_bible_id.clone();
    let series_bible = if let Some(bid) = bible_id {
        state
            .db
            .run_blocking(move |db| db.get_series_bible(&bid))
            .await?
    } else {
        None
    };

    let base_config = default_base_config();
    let model_info = build_model_info(&req, &base_config);

    let snap_pid = project_id.clone();
    let snap_model_info = model_info.clone();
    let snapshot_id = state
        .db
        .run_blocking(move |db| {
            db.create_project_snapshot(
                &snap_pid,
                "Before speaker classification",
                "speaker_classify",
                &snap_model_info,
            )
        })
        .await?
        .map(|s| s.id);

    let proj_key = project_registry_key(&project_id);
    let proj_token = state.task_registry.register(&proj_key).await;
    let task_token = state.task_registry.register(&task_id).await;

    let watcher_proj = proj_token.clone();
    let watcher_task = task_token.clone();
    let cancel_watcher = tokio::spawn(async move {
        tokio::select! {
            _ = watcher_proj.cancelled() => {},
            _ = watcher_task.cancelled() => {
                watcher_proj.cancel();
            }
        }
    });

    let ws_manager = state.ws_manager.clone();
    let db = state.db.clone();
    let vault = state.vault.clone();
    let embedded_ai = state.embedded_ai.clone();
    let task_registry = state.task_registry.clone();
    let bg_project_id = project_id.clone();
    let bg_task_id = task_id.clone();
    let bg_proj_key = proj_key;

    tokio::spawn(async move {
        let _guard = active_guard;
        emit_progress(
            &ws_manager,
            &bg_project_id,
            &bg_task_id,
            "started",
            0,
            total_chunks,
            0,
            eligible_cues,
            skipped_locked,
            None,
        );

        let mut engine = SpeakerClassifierEngine::new(vault);
        if let Some(rt) = embedded_ai {
            engine = engine.with_embedded_ai(rt);
        }

        let mut last_completed_chunks = 0usize;
        let mut last_classified_cues = 0usize;
        let mut last_skipped_locked = skipped_locked;

        let result = engine
            .classify_project(
                &project,
                series_bible.as_ref(),
                &req,
                &base_config,
                proj_token.clone(),
                |update| {
                    let completed_chunks = update.chunk_idx.saturating_add(1);
                    last_completed_chunks = completed_chunks;
                    last_classified_cues = update.classified_cues_so_far;
                    last_skipped_locked = update.skipped_locked;

                    let db = db.clone();
                    let ws_manager = ws_manager.clone();
                    let bg_project_id = bg_project_id.clone();
                    let bg_task_id = bg_task_id.clone();

                    async move {
                        if !update.patches.is_empty() {
                            let patch_pid = bg_project_id.clone();
                            let patches = update.patches;
                            let delta_patches = db
                                .run_blocking(move |db| {
                                    let (_, skipped_ids) = db.update_cue_labels_immediate(
                                        &patch_pid, &patches, false,
                                    )?;
                                    let skipped_set: HashSet<i64> =
                                        skipped_ids.into_iter().collect();
                                    let updated_ids: Vec<i64> = patches
                                        .iter()
                                        .map(|p| p.cue_id)
                                        .filter(|id| !skipped_set.contains(id))
                                        .collect();
                                    if updated_ids.is_empty() {
                                        return Ok(Vec::new());
                                    }
                                    let updated_cues =
                                        db.get_cues_by_ids(&patch_pid, &updated_ids)?;
                                    Ok(updated_cues
                                        .iter()
                                        .map(cue_to_label_delta_patch)
                                        .collect::<Vec<CueDeltaPatch>>())
                                })
                                .await?;

                            if !delta_patches.is_empty() {
                                ws_manager.broadcast_cue_delta(
                                    &bg_project_id,
                                    "speaker_classify",
                                    delta_patches,
                                );
                            }
                        }

                        emit_progress(
                            &ws_manager,
                            &bg_project_id,
                            &bg_task_id,
                            "running",
                            completed_chunks,
                            update.total_chunks,
                            update.classified_cues_so_far,
                            update.eligible_cues,
                            update.skipped_locked,
                            None,
                        );
                        Ok(())
                    }
                },
            )
            .await;

        cancel_watcher.abort();
        task_registry.remove(&bg_proj_key).await;
        task_registry.remove(&bg_task_id).await;

        match result {
            Ok(summary) => {
                emit_progress(
                    &ws_manager,
                    &bg_project_id,
                    &bg_task_id,
                    "completed",
                    summary.total_chunks,
                    summary.total_chunks,
                    summary.classified_cues,
                    summary.eligible_cues,
                    summary.skipped_locked,
                    None,
                );
            }
            Err(AiError::Cancelled) => {
                emit_progress(
                    &ws_manager,
                    &bg_project_id,
                    &bg_task_id,
                    "cancelled",
                    last_completed_chunks,
                    total_chunks,
                    last_classified_cues,
                    eligible_cues,
                    last_skipped_locked,
                    None,
                );
            }
            Err(err) => {
                if proj_token.is_cancelled() {
                    emit_progress(
                        &ws_manager,
                        &bg_project_id,
                        &bg_task_id,
                        "cancelled",
                        last_completed_chunks,
                        total_chunks,
                        last_classified_cues,
                        eligible_cues,
                        last_skipped_locked,
                        None,
                    );
                } else {
                    emit_progress(
                        &ws_manager,
                        &bg_project_id,
                        &bg_task_id,
                        "failed",
                        last_completed_chunks,
                        total_chunks,
                        last_classified_cues,
                        eligible_cues,
                        last_skipped_locked,
                        Some(err.to_string()),
                    );
                }
            }
        }
    });

    Ok((
        StatusCode::ACCEPTED,
        Json(SpeakerClassifyStartResponse {
            project_id,
            task_id,
            status: "started".to_string(),
            total_cues,
            eligible_cues,
            total_chunks,
            snapshot_id,
        }),
    ))
}

pub async fn cancel_speaker_classification(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    req: Option<Json<SpeakerClassifyCancelRequest>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let proj_key = project_registry_key(&project_id);
    let mut cancelled = state.task_registry.cancel(&proj_key).await;

    let task_id_opt = req
        .and_then(|Json(body)| body.task_id)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(ref tid) = task_id_opt {
        if state.task_registry.cancel(tid).await {
            cancelled = true;
        }
    }

    Ok(Json(serde_json::json!({
        "project_id": project_id,
        "cancelled": cancelled,
    })))
}

pub async fn patch_cue_labels(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<BulkCueLabelsPatchRequest>,
) -> Result<Json<CueLabelUpdateResult>, ApiError> {
    let check_pid = project_id.clone();
    let exists = state
        .db
        .run_blocking(move |db| Ok(db.get_project(&check_pid)?.is_some()))
        .await?;
    if !exists {
        return Err(ApiError::not_found("Project not found"));
    }

    let mark_manual = req.mark_manual.unwrap_or(true);
    let patches = req.patches;
    let patch_pid = project_id.clone();
    let (updated_count, skipped_locked_ids, delta_patches) = state
        .db
        .run_blocking(move |db| {
            let (updated_count, skipped_locked_ids) =
                db.update_cue_labels_immediate(&patch_pid, &patches, mark_manual)?;
            let skipped_set: HashSet<i64> = skipped_locked_ids.iter().copied().collect();
            let updated_ids: Vec<i64> = patches
                .iter()
                .map(|p| p.cue_id)
                .filter(|id| !skipped_set.contains(id))
                .collect();
            let delta_patches = if updated_ids.is_empty() {
                Vec::new()
            } else {
                db.get_cues_by_ids(&patch_pid, &updated_ids)?
                    .iter()
                    .map(cue_to_label_delta_patch)
                    .collect()
            };
            Ok((updated_count, skipped_locked_ids, delta_patches))
        })
        .await?;

    if !delta_patches.is_empty() {
        state
            .ws_manager
            .broadcast_cue_delta(&project_id, "label_review", delta_patches);
    }

    Ok(Json(CueLabelUpdateResult {
        project_id,
        updated_count,
        skipped_locked_ids,
    }))
}

pub async fn delete_cue_labels(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    req: Option<Json<ClearCueLabelsRequest>>,
) -> Result<Json<CueLabelUpdateResult>, ApiError> {
    let check_pid = project_id.clone();
    let exists = state
        .db
        .run_blocking(move |db| Ok(db.get_project(&check_pid)?.is_some()))
        .await?;
    if !exists {
        return Err(ApiError::not_found("Project not found"));
    }

    let body = req.map(|Json(b)| b).unwrap_or_default();
    let del_pid = project_id.clone();
    let (cleared_ids, skipped_locked_ids) = state
        .db
        .run_blocking(move |db| {
            db.clear_cue_labels_immediate(&del_pid, body.ai_only, body.cue_ids.as_deref())
        })
        .await?;

    let updated_count = cleared_ids.len();
    if !cleared_ids.is_empty() {
        let delta_patches: Vec<CueDeltaPatch> = cleared_ids
            .into_iter()
            .map(|cue_id| CueDeltaPatch {
                cue_id,
                clear_classification: Some(true),
                ..Default::default()
            })
            .collect();
        state
            .ws_manager
            .broadcast_cue_delta(&project_id, "label_clear", delta_patches);
    }

    Ok(Json(CueLabelUpdateResult {
        project_id,
        updated_count,
        skipped_locked_ids,
    }))
}
