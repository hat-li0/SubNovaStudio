use crate::batch_runner::detect_alignment_drift;
use crate::cloud::{resolve_api_key, ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use crate::gemma4_profile::{
    build_gemma4_system_prompt_for_config, build_gemma4_user_prompt_with_next,
    get_gemma4_optimal_chunk_size, parse_gemma4_numbered_response, should_use_gemma4_profile,
};
use crate::json_repairer::repair_and_parse_translations;
use crate::local::LocalAIAdapter;
use crate::prompt_builder::{
    apply_preset_and_model_defaults, build_alternatives_system_prompt,
    build_alternatives_user_prompt, build_condense_system_prompt, build_condense_user_prompt,
    build_system_prompt, build_user_prompt, compute_condense_char_budget, compute_glossary_hash,
    compute_prompt_context_hash, enrich_cues_with_speaker_context, is_local_provider,
    make_session_dedup_key_for_cue, match_batch_glossary, merge_series_bible_into_glossary,
    parse_alternatives_response, CondenseCueInput, CueAlternative,
};
use crate::session_cache::{InflightClaim, SessionTranslationCache};
use crate::speaker_classifier::{
    clamp_chunk_size as clamp_prepass_chunk_size, collect_low_confidence_cue_ids,
    select_eligible_cue_indices_for_lang, SpeakerClassifierEngine,
};
use crate::translategemma_profile::{
    build_translategemma_user_prompt_with_context, parse_translategemma_response,
    should_use_translategemma_fast_profile, TRANSLATEGEMMA_OPTIMAL_CHUNK_SIZE,
};
use crate::glossary_normalizer::normalize_glossary_terms;
use crate::review_pass::{
    collect_neighbor_cues, is_cue_protected_from_review, is_cue_review_eligible_for_scope_and_lang,
    validate_and_finalize_review_patch, ResolvedReviewModel, SecondPassReviewEngine,
};
use crate::verifier::{
    build_gender_correction_directive, collect_known_actor_names,
    detect_untranslated_reason_for_cue, has_leaked_actor_prefix, has_slash_alternative,
    is_dialect_selected, postprocess_translation_for_lang,
    strip_leaked_actor_prefixes_with_actors, UntranslatedReason,
};
use crate::{AiError, AiResult};
use futures_util::future::join_all;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use subnova_core::{
    build_subtitle_filename, compile_work_context, is_dir_writable, is_internal_project_dir,
    resolve_unique_output_path, AppConfig, CueReviewStatus, GlossaryEntry, JobStatus,
    LabelSource, Project, ProviderId, ReviewPatchDiff, SecondPassReviewSummary, SecretVault,
    SpeakerClassifyStartRequest, SpeakerPrepassSummary, SubtitleCue, TranslationConfig,
    TranslationJob,
};
use subnova_db::Database;
use subnova_subtitles::formatting::{
    extract_clean_dialogue, is_non_translatable_cue_for_lang, normalize_stutter, FormatMetadata,
};
use subnova_subtitles::{serialize_subtitles, ExportMode, SerializeOptions, SubtitleFormat};
use tokio::sync::{Notify, RwLock, Semaphore};
use tokio_util::sync::CancellationToken;

struct BatchEnv<'a> {
    job_id: &'a str,
    project: &'a Project,
    cfg: &'a TranslationConfig,
    local_adapter: Option<&'a LocalAIAdapter>,
    series_bible: Option<&'a subnova_core::SeriesBible>,
    media_path: Option<&'a std::path::Path>,
    glossary_hash: &'a str,
    context_hash: &'a str,
    all_cues_map: &'a HashMap<i64, SubtitleCue>,
    semaphore: &'a Semaphore,
    bypass_cache_reads: bool,
    total_batches: usize,
    wave_size: usize,
    ws_broadcast: &'a WsBroadcastFn,
    cancel: &'a CancellationToken,
}

enum BatchFatalError {
    ConnectionFailed(String),
    Fatal(String),
}

#[derive(Default)]
struct BatchOutcome {
    cancelled: bool,
    updates: Vec<(i64, String)>,
    translated: usize,
    skipped: usize,
    failed: usize,
    completed: usize,
}

/// Restores formatting, ASS tags, and approved glossary/name normalization consistently.
#[allow(clippy::too_many_arguments)]
fn finalize_translated_cue(
    raw_tr: &str,
    cue: &SubtitleCue,
    meta: &FormatMetadata,
    bidi_rlm_anchor: bool,
    target_lang: &str,
    glossary: &[GlossaryEntry],
    series_bible: Option<&subnova_core::SeriesBible>,
    speaker_map: &HashMap<String, String>,
) -> String {
    let known_actors =
        collect_known_actor_names(Some(cue), glossary, series_bible, Some(speaker_map));
    let mut restored = postprocess_translation_for_lang(
        raw_tr,
        &cue.text,
        meta,
        bidi_rlm_anchor,
        &known_actors,
        target_lang,
    );
    let protected_src = subnova_subtitles::tag_guardian::protect_ass_tags(&cue.text);
    if protected_src.has_tags() {
        let (guarded, _report) =
            subnova_subtitles::tag_guardian::restore_and_repair_ass_tags(&protected_src, &restored);
        restored = guarded;
    }
    if !subnova_subtitles::tag_guardian::is_vector_drawing_cue(&cue.text) {
        restored = normalize_glossary_terms(&restored, glossary, series_bible);
    }
    restored
}

#[derive(Clone)]
struct JobControl {
    cancel: CancellationToken,
    paused: Arc<RwLock<bool>>,
    resume_notify: Arc<Notify>,
}

pub type WsBroadcastFn = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;
type BoxedTranslateFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = AiResult<HashMap<i64, String>>> + Send + 'a>>;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CondenseResult {
    pub updated: Vec<(i64, String)>,
    pub skipped_locked_ids: Vec<i64>,
    pub failed_ids: Vec<i64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CueAlternativesResult {
    pub cue_id: i64,
    pub locked: bool,
    pub alternatives: Vec<CueAlternative>,
}

const MAX_RETAINED_FINISHED_JOBS: usize = 40;
const DUPLICATE_JOB_ERROR: &str =
    "A translation job is already running or paused for this project.";

#[derive(Clone)]
pub struct TranslationQueueManager {
    db: Database,
    config: AppConfig,
    vault: SecretVault,
    session_cache: SessionTranslationCache,
    embedded_ai: Option<Arc<dyn subnova_core::EmbeddedAiRuntime>>,
    jobs: Arc<RwLock<HashMap<String, TranslationJob>>>,
    controls: Arc<RwLock<HashMap<String, JobControl>>>,
    finished_order: Arc<RwLock<VecDeque<String>>>,
}

impl TranslationQueueManager {
    pub fn new(
        db: Database,
        config: AppConfig,
        vault: SecretVault,
        session_cache: SessionTranslationCache,
    ) -> Self {
        Self {
            db,
            config,
            vault,
            session_cache,
            embedded_ai: None,
            jobs: Arc::new(RwLock::new(HashMap::new())),
            controls: Arc::new(RwLock::new(HashMap::new())),
            finished_order: Arc::new(RwLock::new(VecDeque::new())),
        }
    }

    pub fn with_embedded_ai(
        mut self,
        embedded_ai: Arc<dyn subnova_core::EmbeddedAiRuntime>,
    ) -> Self {
        self.embedded_ai = Some(embedded_ai);
        self
    }

    async fn create_local_adapter(
        &self,
        cfg: &TranslationConfig,
    ) -> AiResult<LocalAIAdapter> {
        if cfg.provider == ProviderId::Embedded {
            let rt = self.embedded_ai.as_ref().ok_or_else(|| {
                AiError::ConnectionFailed(
                    "Embedded AI runtime is not available in this server mode".to_string(),
                )
            })?;
            let ep = rt
                .ensure_running(Some(cfg.model.clone()))
                .await
                .map_err(AiError::ConnectionFailed)?;
            return LocalAIAdapter::new(
                ProviderId::Embedded,
                Some(&ep.base_url),
                Some(ep.api_key),
            );
        }
        LocalAIAdapter::new(
            cfg.provider.clone(),
            cfg.endpoint_url.as_deref(),
            cfg.api_key.clone(),
        )
    }

    pub async fn prune_finished_jobs(&self, max_retained: usize) {
        let mut jobs = self.jobs.write().await;
        let mut controls = self.controls.write().await;
        let mut finished_order = self.finished_order.write().await;

        let mut seen = HashSet::new();
        let mut cleaned = VecDeque::with_capacity(finished_order.len());
        for id in finished_order.iter().rev() {
            let is_finished = jobs
                .get(id)
                .map(|j| !matches!(j.status, JobStatus::Running | JobStatus::Paused))
                .unwrap_or(false);
            if is_finished && seen.insert(id.clone()) {
                cleaned.push_front(id.clone());
            }
        }
        for (id, job) in jobs.iter() {
            if !matches!(job.status, JobStatus::Running | JobStatus::Paused)
                && seen.insert(id.clone())
            {
                cleaned.push_front(id.clone());
            }
        }

        while cleaned.len() > max_retained {
            if let Some(oldest_id) = cleaned.pop_front() {
                let still_finished = jobs
                    .get(&oldest_id)
                    .map(|j| !matches!(j.status, JobStatus::Running | JobStatus::Paused))
                    .unwrap_or(false);
                if still_finished {
                    jobs.remove(&oldest_id);
                    controls.remove(&oldest_id);
                }
            }
        }
        *finished_order = cleaned;
    }

    async fn record_finished_job(&self, job_id: &str) {
        let mut finished_order = self.finished_order.write().await;
        finished_order.retain(|id| id != job_id);
        finished_order.push_back(job_id.to_string());
    }

    pub async fn is_session_running(&self, session_id: &str) -> bool {
        let guard = self.jobs.read().await;
        guard
            .values()
            .any(|j| j.project_id == session_id && matches!(j.status, JobStatus::Running | JobStatus::Paused))
    }

    pub async fn pause_job(&self, job_id: &str) -> bool {
        let ctrl = { self.controls.read().await.get(job_id).cloned() };
        let Some(c) = ctrl else {
            return false;
        };
        *c.paused.write().await = true;
        let project_id = {
            let mut guard = self.jobs.write().await;
            if let Some(j) = guard.get_mut(job_id) {
                j.status = JobStatus::Paused;
                Some(j.project_id.clone())
            } else {
                None
            }
        };
        if let Some(pid) = project_id {
            let jid = job_id.to_string();
            let _ = self
                .db
                .run_blocking(move |db| {
                    let last = db
                        .get_translation_checkpoint(&pid)
                        .ok()
                        .flatten()
                        .and_then(|cp| cp.last_completed_cue_id)
                        .unwrap_or(0);
                    db.upsert_translation_checkpoint(&pid, &jid, "paused", last)
                })
                .await;
        }
        true
    }

    pub async fn resume_job(&self, job_id: &str) -> bool {
        let ctrl = { self.controls.read().await.get(job_id).cloned() };
        let Some(c) = ctrl else {
            return false;
        };
        *c.paused.write().await = false;
        c.resume_notify.notify_waiters();
        if let Some(j) = self.jobs.write().await.get_mut(job_id) {
            j.status = JobStatus::Running;
        }
        true
    }

    pub async fn cancel_job(&self, job_id: &str) -> bool {
        let ctrl = { self.controls.read().await.get(job_id).cloned() };
        let Some(c) = ctrl else {
            return false;
        };
        c.cancel.cancel();
        *c.paused.write().await = false;
        c.resume_notify.notify_waiters();
        if let Some(j) = self.jobs.write().await.get_mut(job_id) {
            j.status = JobStatus::Cancelled;
        }
        self.record_finished_job(job_id).await;
        true
    }

    pub async fn condense_cues(
        &self,
        mut project: Project,
        raw_config: TranslationConfig,
        cue_ids: &[i64],
        cps_limit: f64,
        cpl_limit: usize,
    ) -> AiResult<CondenseResult> {
        let cfg = apply_preset_and_model_defaults(&raw_config);

        if let Some(ref wid) = project.work_id {
            let wid_clone = wid.clone();
            if let Ok(Some(work)) = self
                .db
                .run_blocking(move |db| db.get_work(&wid_clone))
                .await
            {
                let compiled = compile_work_context(&work, &project.glossary);
                project.glossary = compiled.glossary;
            }
        }
        let mut loaded_series_bible: Option<subnova_core::SeriesBible> = None;
        if let Some(ref bid) = project.series_bible_id {
            let bid_clone = bid.clone();
            if let Ok(Some(bible)) = self
                .db
                .run_blocking(move |db| db.get_series_bible(&bid_clone))
                .await
            {
                project.glossary = merge_series_bible_into_glossary(&bible, &project.glossary);
                loaded_series_bible = Some(bible);
            }
        }

        let cue_by_id: HashMap<i64, &SubtitleCue> =
            project.cues.iter().map(|c| (c.id, c)).collect();
        let mut seen = HashSet::new();
        let mut skipped_locked_ids = Vec::new();
        let mut items: Vec<(CondenseCueInput, String, FormatMetadata)> = Vec::new();

        for &id in cue_ids {
            if !seen.insert(id) {
                continue;
            }
            let Some(&cue) = cue_by_id.get(&id) else {
                continue;
            };
            if cue.review_status.is_locked() {
                skipped_locked_ids.push(cue.id);
                continue;
            }
            if cue.translated_text.trim().is_empty() {
                continue;
            }
            let (clean_src, src_meta) = extract_clean_dialogue(&cue.text);
            let (clean_tr, tr_meta) = extract_clean_dialogue(&cue.translated_text);
            if clean_tr.trim().is_empty() {
                continue;
            }
            let has_tr_tags =
                cue.translated_text.contains('{') || cue.translated_text.contains('<');
            let (restore_anchor, restore_meta) = if has_tr_tags {
                (cue.translated_text.clone(), tr_meta)
            } else {
                (cue.text.clone(), src_meta)
            };
            let max_chars =
                compute_condense_char_budget(cue.start_ms, cue.end_ms, cps_limit, cpl_limit);
            items.push((
                CondenseCueInput {
                    cue: cue.clone(),
                    clean_source: clean_src,
                    clean_current_translation: clean_tr,
                    max_chars,
                    max_cpl: cpl_limit,
                },
                restore_anchor,
                restore_meta,
            ));
        }

        if items.is_empty() {
            return Ok(CondenseResult {
                updated: Vec::new(),
                skipped_locked_ids,
                failed_ids: Vec::new(),
            });
        }

        let is_local = is_local_provider(&cfg.provider);
        let local_adapter = if is_local {
            Some(self.create_local_adapter(&cfg).await?)
        } else {
            None
        };

        let use_numbered = should_use_gemma4_profile(&cfg.model, &cfg.gemma4_fast_profile);
        let chunk_size = if is_local || use_numbered { 6 } else { 12 };
        let active_glossary: &[GlossaryEntry] = if cfg.glossary_injection {
            &project.glossary
        } else {
            &[]
        };
        let allow_dialect = is_dialect_selected(
            &cfg.target_lang,
            Some(&cfg.style_preset),
            cfg.custom_system_prompt.as_deref(),
            cfg.custom_instruction.as_deref(),
        );

        let mut updated: Vec<(i64, String)> = Vec::new();
        let mut failed_ids: Vec<i64> = Vec::new();

        for chunk in items.chunks(chunk_size) {
            let chunk_inputs: Vec<CondenseCueInput> =
                chunk.iter().map(|(inp, _, _)| inp.clone()).collect();
            let chunk_cues: Vec<SubtitleCue> =
                chunk_inputs.iter().map(|i| i.cue.clone()).collect();
            let expected_ids: Vec<i64> = chunk_cues.iter().map(|c| c.id).collect();
            let batch_glossary = match_batch_glossary(active_glossary, &chunk_cues, &[], &[]);

            let sys_prompt = build_condense_system_prompt(
                &cfg.target_lang,
                active_glossary,
                cpl_limit,
                use_numbered,
            );
            let user_prompt =
                build_condense_user_prompt(&chunk_inputs, &batch_glossary, use_numbered);
            let temp = cfg.temperature.min(0.25);

            let raw_content = if let Some(adapter) = local_adapter.as_ref() {
                let _gen_guard = if cfg.provider == ProviderId::Embedded {
                    Some(subnova_core::GeneratingGuard::start(
                        self.embedded_ai.clone(),
                        &cfg.model,
                    ))
                } else {
                    None
                };
                let yield_ms = cfg.gpu_yield_ms.unwrap_or(0);
                let res = adapter
                    .chat(
                        &cfg.model,
                        Some(&sys_prompt),
                        &user_prompt,
                        temp,
                        cfg.repeat_penalty,
                        cfg.top_p,
                        cfg.min_p,
                        1024,
                        cfg.local_num_batch,
                        cfg.local_num_ctx,
                        yield_ms,
                        expected_ids.len(),
                        !use_numbered,
                    )
                    .await?;
                if let (Some(rt), Some(usage)) = (self.embedded_ai.as_ref(), res.usage.as_ref()) {
                    rt.record_token_usage(
                        &cfg.model,
                        usage.prompt_tokens,
                        usage.completion_tokens,
                        usage.tokens_per_second,
                    );
                }
                res.content
            } else {
                let key = resolve_api_key(&cfg.provider, cfg.api_key.as_deref(), &self.vault);
                match cfg.provider {
                    ProviderId::Claude => {
                        let adapter = ClaudeAdapter::new(cfg.endpoint_url.as_deref(), key)?;
                        adapter
                            .chat(&cfg.model, &sys_prompt, &user_prompt, temp)
                            .await?
                            .content
                    }
                    ProviderId::Gemini => {
                        let adapter = GeminiAdapter::new(cfg.endpoint_url.as_deref(), key)?;
                        adapter
                            .chat(&cfg.model, &sys_prompt, &user_prompt, temp)
                            .await?
                            .content
                    }
                    _ => {
                        let adapter = CloudOpenAIAdapter::new(
                            cfg.provider.clone(),
                            cfg.endpoint_url.as_deref(),
                            key,
                        )?;
                        adapter
                            .chat(&cfg.model, &sys_prompt, &user_prompt, temp)
                            .await?
                            .content
                    }
                }
            };

            let parsed_map = if use_numbered {
                let m = parse_gemma4_numbered_response(&raw_content, &expected_ids);
                if m.is_empty() {
                    repair_and_parse_translations(&raw_content, &expected_ids)
                } else {
                    m
                }
            } else {
                let m = repair_and_parse_translations(&raw_content, &expected_ids);
                if m.is_empty() {
                    parse_gemma4_numbered_response(&raw_content, &expected_ids)
                } else {
                    m
                }
            };

            for (inp, restore_anchor, restore_meta) in chunk {
                let Some(raw_tr) = parsed_map.get(&inp.cue.id) else {
                    failed_ids.push(inp.cue.id);
                    continue;
                };
                let known_actors = collect_known_actor_names(
                    Some(&inp.cue),
                    &project.glossary,
                    loaded_series_bible.as_ref(),
                    Some(&project.speaker_map),
                );
                let sanitized_tr = strip_leaked_actor_prefixes_with_actors(
                    raw_tr,
                    &inp.cue.text,
                    &known_actors,
                );
                if sanitized_tr.trim().is_empty()
                    || detect_untranslated_reason_for_cue(
                        &inp.cue,
                        &sanitized_tr,
                        &cfg.target_lang,
                        &project.glossary,
                        allow_dialect,
                        true,
                    )
                    .is_some()
                {
                    failed_ids.push(inp.cue.id);
                    continue;
                }
                let mut restored = postprocess_translation_for_lang(
                    &sanitized_tr,
                    restore_anchor,
                    restore_meta,
                    cfg.bidi_rlm_anchor,
                    &known_actors,
                    &cfg.target_lang,
                );
                if !subnova_subtitles::tag_guardian::is_vector_drawing_cue(&inp.cue.text) {
                    restored = normalize_glossary_terms(
                        &restored,
                        &project.glossary,
                        loaded_series_bible.as_ref(),
                    );
                }
                updated.push((inp.cue.id, restored));
            }
        }

        if !updated.is_empty() {
            let pid = project.id.clone();
            let snap_label = format!("Before condense ({} lines)", updated.len());
            let snap_model = format!("{:?} / {}", cfg.provider, cfg.model);
            let _ = self
                .db
                .run_blocking(move |db| {
                    db.create_project_snapshot(&pid, &snap_label, "auto_condense", &snap_model)
                })
                .await;
            let pid = project.id.clone();
            let updates_for_db = updated.clone();
            self.db
                .run_blocking(move |db| db.update_cues_translations(&pid, &updates_for_db))
                .await?;
        }

        Ok(CondenseResult {
            updated,
            skipped_locked_ids,
            failed_ids,
        })
    }

    pub async fn generate_cue_alternatives(
        &self,
        mut project: Project,
        raw_config: TranslationConfig,
        cue_id: i64,
    ) -> AiResult<CueAlternativesResult> {
        let Some(cue_idx) = project.cues.iter().position(|c| c.id == cue_id) else {
            return Err(AiError::ProviderError(format!("Cue #{cue_id} not found")));
        };
        if project.cues[cue_idx].review_status.is_locked() {
            return Ok(CueAlternativesResult {
                cue_id,
                locked: true,
                alternatives: Vec::new(),
            });
        }

        let cfg = apply_preset_and_model_defaults(&raw_config);
        if let Some(ref wid) = project.work_id {
            let wid_clone = wid.clone();
            if let Ok(Some(work)) = self
                .db
                .run_blocking(move |db| db.get_work(&wid_clone))
                .await
            {
                let compiled = compile_work_context(&work, &project.glossary);
                project.glossary = compiled.glossary;
            }
        }
        let mut loaded_series_bible: Option<subnova_core::SeriesBible> = None;
        if let Some(ref bid) = project.series_bible_id {
            let bid_clone = bid.clone();
            if let Ok(Some(bible)) = self
                .db
                .run_blocking(move |db| db.get_series_bible(&bid_clone))
                .await
            {
                project.glossary = merge_series_bible_into_glossary(&bible, &project.glossary);
                loaded_series_bible = Some(bible);
            }
        }

        let prev_start = cue_idx.saturating_sub(2);
        let prev_ctx = project.cues[prev_start..cue_idx].to_vec();
        let next_end = (cue_idx + 3).min(project.cues.len());
        let next_ctx = project.cues[(cue_idx + 1)..next_end].to_vec();
        let cue = project.cues[cue_idx].clone();

        let (clean_src, src_meta) = extract_clean_dialogue(&cue.text);
        let (clean_tr, tr_meta) = extract_clean_dialogue(&cue.translated_text);
        if clean_src.trim().is_empty() && clean_tr.trim().is_empty() {
            return Ok(CueAlternativesResult {
                cue_id,
                locked: false,
                alternatives: Vec::new(),
            });
        }
        let has_tr_tags = cue.translated_text.contains('{') || cue.translated_text.contains('<');
        let (restore_anchor, restore_meta) = if has_tr_tags {
            (cue.translated_text.clone(), tr_meta)
        } else {
            (cue.text.clone(), src_meta)
        };

        let active_glossary: &[GlossaryEntry] = if cfg.glossary_injection {
            &project.glossary
        } else {
            &[]
        };
        let batch_glossary =
            match_batch_glossary(active_glossary, std::slice::from_ref(&cue), &prev_ctx, &next_ctx);
        let use_numbered = should_use_gemma4_profile(&cfg.model, &cfg.gemma4_fast_profile);
        let sys_prompt =
            build_alternatives_system_prompt(&cfg.target_lang, active_glossary, use_numbered);
        let user_prompt = build_alternatives_user_prompt(
            &cue,
            &clean_src,
            &clean_tr,
            &prev_ctx,
            &next_ctx,
            &batch_glossary,
            use_numbered,
        );
        let temp = cfg.temperature.clamp(0.25, 0.55);

        let raw_content = if is_local_provider(&cfg.provider) {
            let adapter = self.create_local_adapter(&cfg).await?;
            let _gen_guard = if cfg.provider == ProviderId::Embedded {
                Some(subnova_core::GeneratingGuard::start(
                    self.embedded_ai.clone(),
                    &cfg.model,
                ))
            } else {
                None
            };
            let yield_ms = cfg.gpu_yield_ms.unwrap_or(0);
            let res = adapter
                .chat(
                    &cfg.model,
                    Some(&sys_prompt),
                    &user_prompt,
                    temp,
                    cfg.repeat_penalty,
                    cfg.top_p,
                    cfg.min_p,
                    768,
                    cfg.local_num_batch,
                    cfg.local_num_ctx,
                    yield_ms,
                    3,
                    !use_numbered,
                )
                .await?;
            if let (Some(rt), Some(usage)) = (self.embedded_ai.as_ref(), res.usage.as_ref()) {
                rt.record_token_usage(
                    &cfg.model,
                    usage.prompt_tokens,
                    usage.completion_tokens,
                    usage.tokens_per_second,
                );
            }
            res.content
        } else {
            let key = resolve_api_key(&cfg.provider, cfg.api_key.as_deref(), &self.vault);
            match cfg.provider {
                ProviderId::Claude => {
                    let adapter = ClaudeAdapter::new(cfg.endpoint_url.as_deref(), key)?;
                    adapter
                        .chat(&cfg.model, &sys_prompt, &user_prompt, temp)
                        .await?
                        .content
                }
                ProviderId::Gemini => {
                    let adapter = GeminiAdapter::new(cfg.endpoint_url.as_deref(), key)?;
                    adapter
                        .chat(&cfg.model, &sys_prompt, &user_prompt, temp)
                        .await?
                        .content
                }
                _ => {
                    let adapter = CloudOpenAIAdapter::new(
                        cfg.provider.clone(),
                        cfg.endpoint_url.as_deref(),
                        key,
                    )?;
                    adapter
                        .chat(&cfg.model, &sys_prompt, &user_prompt, temp)
                        .await?
                        .content
                }
            }
        };

        let allow_dialect = is_dialect_selected(
            &cfg.target_lang,
            Some(&cfg.style_preset),
            cfg.custom_system_prompt.as_deref(),
            cfg.custom_instruction.as_deref(),
        );
        let known_actors = collect_known_actor_names(
            Some(&cue),
            &project.glossary,
            loaded_series_bible.as_ref(),
            Some(&project.speaker_map),
        );
        let parsed = parse_alternatives_response(&raw_content, use_numbered);
        let alternatives = parsed
            .into_iter()
            .map(|mut alt| {
                alt.translation = strip_leaked_actor_prefixes_with_actors(
                    &alt.translation,
                    &cue.text,
                    &known_actors,
                );
                alt
            })
            .filter(|alt| {
                detect_untranslated_reason_for_cue(
                    &cue,
                    &alt.translation,
                    &cfg.target_lang,
                    &project.glossary,
                    allow_dialect,
                    true,
                )
                .is_none()
            })
            .map(|alt| {
                let mut translation = postprocess_translation_for_lang(
                    &alt.translation,
                    &restore_anchor,
                    &restore_meta,
                    cfg.bidi_rlm_anchor,
                    &known_actors,
                    &cfg.target_lang,
                );
                if !subnova_subtitles::tag_guardian::is_vector_drawing_cue(&cue.text) {
                    translation = normalize_glossary_terms(
                        &translation,
                        &project.glossary,
                        loaded_series_bible.as_ref(),
                    );
                }
                CueAlternative {
                    style: alt.style,
                    translation,
                }
            })
            .collect();

        Ok(CueAlternativesResult {
            cue_id,
            locked: false,
            alternatives,
        })
    }

    pub fn estimate_tokens_cost(&self, project: &Project, config: &TranslationConfig) -> serde_json::Value {
        let target_cues: Vec<&SubtitleCue> = match &config.selected_cue_ids {
            Some(ids) if !ids.is_empty() => {
                let set: HashSet<i64> = ids.iter().copied().collect();
                project
                    .cues
                    .iter()
                    .filter(|c| set.contains(&c.id) && !c.review_status.is_locked())
                    .collect()
            }
            _ => project
                .cues
                .iter()
                .filter(|c| !c.review_status.is_locked())
                .collect(),
        };

        let cues_count = target_cues.len();
        let batch_size = config.batch_size.max(1);
        let num_batches = cues_count.div_ceil(batch_size);

        let char_count: usize = target_cues.iter().map(|c| c.text.chars().count()).sum();
        let input_tokens = (char_count / 4).max(cues_count * 12) + num_batches * 250;
        let output_tokens = (char_count / 3).max(cues_count * 15);
        let total_tokens = input_tokens + output_tokens;
        let is_free = is_local_provider(&config.provider);
        let estimated_cost_usd = if is_free {
            0.0
        } else {
            (input_tokens as f64 * 0.0000015) + (output_tokens as f64 * 0.000006)
        };

        serde_json::json!({
            "cues_count": cues_count,
            "num_batches": num_batches,
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "total_tokens": total_tokens,
            "estimated_cost_usd": (estimated_cost_usd * 10000.0).round() / 10000.0,
            "is_free": is_free,
        })
    }

    pub async fn start_job(
        &self,
        project: Project,
        raw_config: TranslationConfig,
        ws_broadcast: WsBroadcastFn,
    ) -> TranslationJob {
        self.prune_finished_jobs(MAX_RETAINED_FINISHED_JOBS).await;

        let cfg = apply_preset_and_model_defaults(&raw_config);
        let job_id = uuid::Uuid::new_v4().to_string();

        let target_cues: Vec<SubtitleCue> = match &cfg.selected_cue_ids {
            Some(ids) if !ids.is_empty() => {
                let set: HashSet<i64> = ids.iter().copied().collect();
                project
                    .cues
                    .iter()
                    .filter(|c| set.contains(&c.id) && !c.review_status.is_locked())
                    .cloned()
                    .collect()
            }
            _ => project
                .cues
                .iter()
                .filter(|c| !c.review_status.is_locked())
                .cloned()
                .collect(),
        };

        let chunk_size = effective_chunk_size(&cfg);
        let total_cues = target_cues.len();
        let total_batches = if total_cues == 0 {
            0
        } else {
            total_cues.div_ceil(chunk_size)
        };

        let job = TranslationJob {
            id: job_id.clone(),
            project_id: project.id.clone(),
            status: JobStatus::Running,
            total_cues,
            completed_cues: 0,
            failed_cues: 0,
            translated_cues: 0,
            skipped_cues: 0,
            untranslated_cues: 0,
            untranslated_cue_ids: Vec::new(),
            current_batch: 0,
            total_batches,
            error_message: None,
            review_summary: None,
            prepass_summary: None,
        };

        let ctrl = JobControl {
            cancel: CancellationToken::new(),
            paused: Arc::new(RwLock::new(false)),
            resume_notify: Arc::new(Notify::new()),
        };

        let already_running = {
            let jobs = self.jobs.read().await;
            jobs.values().any(|j| {
                j.project_id == project.id
                    && matches!(j.status, JobStatus::Running | JobStatus::Paused)
            })
        };

        if already_running {
            return TranslationJob {
                id: job_id,
                project_id: project.id,
                status: JobStatus::Failed,
                total_cues: 0,
                completed_cues: 0,
                failed_cues: 0,
                translated_cues: 0,
                skipped_cues: 0,
                untranslated_cues: 0,
                untranslated_cue_ids: Vec::new(),
                current_batch: 0,
                total_batches: 0,
                error_message: Some(DUPLICATE_JOB_ERROR.to_string()),
                review_summary: None,
                prepass_summary: None,
            };
        }

        if !is_local_provider(&cfg.provider) {
            let key = resolve_api_key(&cfg.provider, cfg.api_key.as_deref(), &self.vault);
            if key.as_deref().map(str::trim).unwrap_or("").is_empty() {
                let message = format!("Missing API key for provider {:?}", cfg.provider);
                let untranslated_cue_ids: Vec<i64> = target_cues.iter().map(|c| c.id).collect();
                let failed_job = TranslationJob {
                    id: job_id.clone(),
                    project_id: project.id.clone(),
                    status: JobStatus::Failed,
                    total_cues,
                    completed_cues: 0,
                    failed_cues: total_cues,
                    translated_cues: 0,
                    skipped_cues: 0,
                    untranslated_cues: total_cues,
                    untranslated_cue_ids: untranslated_cue_ids.clone(),
                    current_batch: 0,
                    total_batches,
                    error_message: Some(message.clone()),
                    review_summary: None,
                    prepass_summary: None,
                };
                self.jobs.write().await.insert(job_id.clone(), failed_job.clone());
                self.record_finished_job(&job_id).await;
                self.prune_finished_jobs(MAX_RETAINED_FINISHED_JOBS).await;
                ws_broadcast(
                    "translation_progress",
                    serde_json::json!({
                        "project_id": project.id,
                        "job_id": job_id,
                        "status": "failed",
                        "message": message,
                        "total": total_cues,
                        "completed": 0,
                        "failed_cues": total_cues,
                        "translated_cues": 0,
                        "skipped_cues": 0,
                        "untranslated_cues": total_cues,
                        "untranslated_cue_ids": untranslated_cue_ids,
                        "current_batch": 0,
                        "total_batches": total_batches,
                    }),
                );
                return failed_job;
            }
        }

        let job_inserted = {
            let mut jobs = self.jobs.write().await;
            let mut controls = self.controls.write().await;
            let has_active = jobs.values().any(|j| {
                j.project_id == project.id
                    && matches!(j.status, JobStatus::Running | JobStatus::Paused)
            });
            if has_active {
                false
            } else {
                jobs.insert(job_id.clone(), job.clone());
                controls.insert(job_id.clone(), ctrl.clone());
                true
            }
        };

        if !job_inserted {
            return TranslationJob {
                id: job_id,
                project_id: project.id,
                status: JobStatus::Failed,
                total_cues: 0,
                completed_cues: 0,
                failed_cues: 0,
                translated_cues: 0,
                skipped_cues: 0,
                untranslated_cues: 0,
                untranslated_cue_ids: Vec::new(),
                current_batch: 0,
                total_batches: 0,
                error_message: Some(DUPLICATE_JOB_ERROR.to_string()),
                review_summary: None,
                prepass_summary: None,
            };
        }

        let mgr = self.clone();
        let jid = job_id.clone();
        tokio::spawn(async move {
            mgr.run_job(jid, project, cfg, target_cues, ctrl, ws_broadcast)
                .await;
        });

        job
    }

    async fn wait_if_paused(&self, ctrl: &JobControl) -> bool {
        loop {
            if ctrl.cancel.is_cancelled() {
                return false;
            }
            let is_paused = *ctrl.paused.read().await;
            if !is_paused {
                return true;
            }
            tokio::select! {
                _ = ctrl.cancel.cancelled() => return false,
                _ = ctrl.resume_notify.notified() => {}
            }
        }
    }

    async fn run_job(
        &self,
        job_id: String,
        mut project: Project,
        mut cfg: TranslationConfig,
        mut target_cues: Vec<SubtitleCue>,
        ctrl: JobControl,
        ws_broadcast: WsBroadcastFn,
    ) {
        if let Some(ref wid) = project.work_id {
            let wid_clone = wid.clone();
            if let Ok(Some(work)) = self
                .db
                .run_blocking(move |db| db.get_work(&wid_clone))
                .await
            {
                let compiled = compile_work_context(&work, &project.glossary);
                project.glossary = compiled.glossary;
                if !compiled.world_rules.trim().is_empty() {
                    let existing = cfg.custom_instruction.take().unwrap_or_default();
                    let combined = if existing.trim().is_empty() {
                        format!("WORLD RULES: {}", compiled.world_rules.trim())
                    } else {
                        format!("{existing}\nWORLD RULES: {}", compiled.world_rules.trim())
                    };
                    cfg.custom_instruction = Some(combined);
                }
            }
        }
        let mut loaded_series_bible: Option<subnova_core::SeriesBible> = None;
        if let Some(ref bid) = project.series_bible_id {
            let bid_clone = bid.clone();
            if let Ok(Some(bible)) = self
                .db
                .run_blocking(move |db| db.get_series_bible(&bid_clone))
                .await
            {
                let sb_block = crate::continuity::build_compact_series_bible_context_with_speakers(
                    &bible,
                    &project.cues,
                    &project.speaker_map,
                    900,
                );
                if !sb_block.is_empty() {
                    let existing = cfg.custom_instruction.take().unwrap_or_default();
                    let combined = if existing.trim().is_empty() {
                        sb_block
                    } else if existing.contains(&sb_block) {
                        existing
                    } else {
                        format!("{existing}\n{sb_block}")
                    };
                    cfg.custom_instruction = Some(combined);
                }
                project.glossary = merge_series_bible_into_glossary(&bible, &project.glossary);
                loaded_series_bible = Some(bible);
            }
        }

        // Optional T2 speaker/addressee/gender pre-pass before Pass 1 translation starts.
        let mut prepass_summary: Option<SpeakerPrepassSummary> = None;
        if cfg.speaker_prepass.enabled {
            if !self.wait_if_paused(&ctrl).await {
                self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
                return;
            }

            let threshold = cfg.speaker_prepass.confidence_threshold.clamp(0.1, 0.95);
            let prepass_req = SpeakerClassifyStartRequest {
                task_id: None,
                chunk_size: cfg.speaker_prepass.chunk_size,
                confidence_threshold: Some(threshold),
                overwrite_existing: cfg.speaker_prepass.overwrite_existing,
                overwrite_manual: false,
                skip_songs: cfg.skip_songs,
                skip_signs: cfg.skip_signs,
                skip_reviewed: true,
                cue_ids: cfg.selected_cue_ids.clone(),
                model_override: cfg.speaker_prepass.model_override.clone(),
            };

            let scope_ids: Option<HashSet<i64>> = prepass_req
                .cue_ids
                .as_ref()
                .map(|ids| ids.iter().copied().collect());
            let mut skipped_manual_cues = 0usize;
            let mut skipped_protected_cues = 0usize;
            for cue in &project.cues {
                if let Some(ref set) = scope_ids {
                    if !set.contains(&cue.id) {
                        continue;
                    }
                }
                if matches!(cue.review_status, CueReviewStatus::Locked | CueReviewStatus::Reviewed) {
                    skipped_protected_cues += 1;
                } else if cue.label_source == Some(LabelSource::Manual) {
                    skipped_manual_cues += 1;
                }
            }

            let (eligible_indices, _) =
                select_eligible_cue_indices_for_lang(&project.cues, &prepass_req, &cfg.source_lang);
            let eligible_ids: HashSet<i64> = eligible_indices
                .iter()
                .filter_map(|&idx| project.cues.get(idx).map(|c| c.id))
                .collect();
            let prepass_chunk_size = clamp_prepass_chunk_size(prepass_req.chunk_size);
            let total_prepass_chunks = if eligible_indices.is_empty() {
                0
            } else {
                eligible_indices.len().div_ceil(prepass_chunk_size)
            };

            let mut classified_cues = 0usize;
            let mut cancelled_in_prepass = false;

            if !eligible_indices.is_empty() {
                ws_broadcast(
                    "translation_progress",
                    serde_json::json!({
                        "project_id": project.id,
                        "job_id": job_id,
                        "completed": 0,
                        "total": target_cues.len(),
                        "percent": 0,
                        "current_batch": 0,
                        "total_batches": 0,
                        "status": "running",
                        "phase": "speaker_prepass",
                        "prepass_chunk": 0,
                        "prepass_total_chunks": total_prepass_chunks,
                        "message": "Running speaker pre-pass...",
                    }),
                );

                let mut engine = SpeakerClassifierEngine::new(self.vault.clone());
                if let Some(ref rt) = self.embedded_ai {
                    engine = engine.with_embedded_ai(rt.clone());
                }

                let db_for_prepass = self.db.clone();
                let pid_for_prepass = project.id.clone();
                let jid_for_prepass = job_id.clone();
                let ws_for_prepass = ws_broadcast.clone();
                let ctrl_for_prepass = ctrl.clone();
                let target_total = target_cues.len();

                let run_res = engine
                    .classify_project(
                        &project,
                        loaded_series_bible.as_ref(),
                        &prepass_req,
                        &cfg,
                        ctrl.cancel.clone(),
                        |update| {
                            let db_c = db_for_prepass.clone();
                            let pid_c = pid_for_prepass.clone();
                            let jid_c = jid_for_prepass.clone();
                            let ws_c = ws_for_prepass.clone();
                            let ctrl_c = ctrl_for_prepass.clone();
                            async move {
                                if !update.patches.is_empty() {
                                    let patches = update.patches;
                                    let pid_db = pid_c.clone();
                                    db_c.run_blocking(move |db| {
                                        db.update_cue_labels_guarded(
                                            &pid_db, &patches, false, true, true,
                                        )
                                    })
                                    .await?;
                                }
                                ws_c(
                                    "translation_progress",
                                    serde_json::json!({
                                        "project_id": pid_c,
                                        "job_id": jid_c,
                                        "completed": 0,
                                        "total": target_total,
                                        "percent": 0,
                                        "current_batch": 0,
                                        "total_batches": 0,
                                        "status": "running",
                                        "phase": "speaker_prepass",
                                        "prepass_chunk": update.chunk_idx + 1,
                                        "prepass_total_chunks": update.total_chunks,
                                        "prepass_classified": update.classified_cues_so_far,
                                        "prepass_eligible": update.eligible_cues,
                                        "message": format!(
                                            "Classifying speakers {}/{}...",
                                            update.chunk_idx + 1,
                                            update.total_chunks
                                        ),
                                    }),
                                );
                                // Honor pause/cancel cleanly between pre-pass chunks.
                                loop {
                                    if ctrl_c.cancel.is_cancelled() {
                                        return Err(AiError::Cancelled);
                                    }
                                    if !*ctrl_c.paused.read().await {
                                        break;
                                    }
                                    tokio::select! {
                                        _ = ctrl_c.cancel.cancelled() => return Err(AiError::Cancelled),
                                        _ = ctrl_c.resume_notify.notified() => {}
                                    }
                                }
                                Ok(())
                            }
                        },
                    )
                    .await;
                // Release any Embedded AI GeneratingGuard before Pass 1 starts.
                drop(engine);

                match run_res {
                    Ok(summary) => {
                        classified_cues = summary.classified_cues;
                    }
                    Err(AiError::Cancelled) => {
                        cancelled_in_prepass = true;
                    }
                    Err(err) => {
                        tracing::warn!(
                            "Speaker pre-pass failed ({err}); continuing to translation with existing labels"
                        );
                    }
                }
            }

            if cancelled_in_prepass || ctrl.cancel.is_cancelled() {
                self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
                return;
            }

            // Reload fresh cues from SQLite so new AI labels are visible before low-conf check & Pass 1.
            let pid_reload = project.id.clone();
            if let Ok(Some(fresh_project)) = self
                .db
                .run_blocking(move |db| db.get_project(&pid_reload))
                .await
            {
                project.cues = fresh_project.cues;
            }

            let low_confidence_cue_ids =
                collect_low_confidence_cue_ids(&project.cues, &eligible_ids, threshold);
            let mut summary = SpeakerPrepassSummary {
                enabled: true,
                total_chunks: total_prepass_chunks,
                eligible_cues: eligible_indices.len(),
                classified_cues,
                low_confidence_cues: low_confidence_cue_ids.len(),
                low_confidence_cue_ids,
                skipped_manual_cues,
                skipped_protected_cues,
                confidence_threshold: threshold,
                paused_for_review: false,
            };

            if cfg.speaker_prepass.pause_on_low_confidence && summary.low_confidence_cues > 0 {
                summary.paused_for_review = true;
                *ctrl.paused.write().await = true;
                if let Some(j) = self.jobs.write().await.get_mut(&job_id) {
                    j.status = JobStatus::Paused;
                    j.prepass_summary = Some(summary.clone());
                }
                ws_broadcast(
                    "translation_progress",
                    serde_json::json!({
                        "project_id": project.id,
                        "job_id": job_id,
                        "completed": 0,
                        "total": target_cues.len(),
                        "percent": 0,
                        "current_batch": 0,
                        "total_batches": 0,
                        "status": "paused",
                        "phase": "prepass_review_required",
                        "prepass_summary": summary,
                        "message": format!(
                            "Speaker pre-pass found {} low-confidence cues for review",
                            summary.low_confidence_cues
                        ),
                    }),
                );

                if !self.wait_if_paused(&ctrl).await {
                    self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
                    return;
                }

                summary.paused_for_review = false;
                let pid_after_review = project.id.clone();
                if let Ok(Some(fresh_project)) = self
                    .db
                    .run_blocking(move |db| db.get_project(&pid_after_review))
                    .await
                {
                    project.cues = fresh_project.cues;
                }
            }

            // Refresh target_cues with the newly classified (or user-reviewed) labels.
            let fresh_by_id: HashMap<i64, &SubtitleCue> =
                project.cues.iter().map(|c| (c.id, c)).collect();
            for cue in &mut target_cues {
                if let Some(fresh) = fresh_by_id.get(&cue.id) {
                    cue.classified_speaker = fresh.classified_speaker.clone();
                    cue.speaker_gender = fresh.speaker_gender;
                    cue.addressee = fresh.addressee.clone();
                    cue.addressee_gender = fresh.addressee_gender;
                    cue.label_confidence = fresh.label_confidence;
                    cue.label_source = fresh.label_source;
                }
            }

            if let Some(j) = self.jobs.write().await.get_mut(&job_id) {
                j.prepass_summary = Some(summary.clone());
            }
            ws_broadcast(
                "translation_progress",
                serde_json::json!({
                    "project_id": project.id,
                    "job_id": job_id,
                    "completed": 0,
                    "total": target_cues.len(),
                    "percent": 0,
                    "current_batch": 0,
                    "total_batches": 0,
                    "status": "running",
                    "phase": "translating",
                    "prepass_summary": summary,
                    "message": "Speaker pre-pass complete; starting translation...",
                }),
            );
            prepass_summary = Some(summary);
        }

        // Deterministic zero-latency gender & addressee resolver (strict precedence; never overwrites higher sources)
        let resolved_gender_count = crate::gender_resolver::resolve_cues_gender_and_addressee(
            &mut project.cues,
            loaded_series_bible.as_ref(),
            None,
            &project.speaker_map,
            &project.glossary,
        );
        if resolved_gender_count > 0 {
            let resolved_by_id: HashMap<i64, &SubtitleCue> =
                project.cues.iter().map(|c| (c.id, c)).collect();
            for cue in &mut target_cues {
                if let Some(res) = resolved_by_id.get(&cue.id) {
                    cue.classified_speaker = res.classified_speaker.clone();
                    cue.speaker_gender = res.speaker_gender;
                    cue.addressee = res.addressee.clone();
                    cue.addressee_gender = res.addressee_gender;
                    cue.label_confidence = res.label_confidence;
                    cue.label_source = res.label_source;
                }
            }
        }

        let project_media_path = project
            .media_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from);
        let mut local_adapter = if is_local_provider(&cfg.provider) {
            match self.create_local_adapter(&cfg).await {
                Ok(a) => Some(a),
                Err(e) => {
                    self.fail_job(&job_id, &project.id, &e.to_string(), &ws_broadcast)
                        .await;
                    return;
                }
            }
        } else {
            None
        };
        let mut embedded_recoveries = 0usize;

        let chunk_size = effective_chunk_size(&cfg);
        let glossary_hash = compute_glossary_hash(&project.glossary, cfg.glossary_injection);
        let context_hash = compute_prompt_context_hash(&cfg);
        let mut all_cues_map: HashMap<i64, SubtitleCue> = project
            .cues
            .iter()
            .cloned()
            .map(|c| (c.id, c))
            .collect();

        let mut completed = 0usize;
        let mut translated_count = 0usize;
        let mut skipped_count = 0usize;
        let mut failed_count = 0usize;

        let batches: Vec<Vec<SubtitleCue>> = target_cues
            .chunks(chunk_size)
            .map(|c| c.to_vec())
            .collect();
        let total_batches = batches.len();

        if !target_cues.is_empty() {
            let pid = project.id.clone();
            let snap_label = format!("Before translation ({})", cfg.model);
            let snap_model = format!("{:?} / {}", cfg.provider, cfg.model);
            let _ = self
                .db
                .run_blocking(move |db| {
                    db.create_project_snapshot(&pid, &snap_label, "auto_translate", &snap_model)
                })
                .await;
        }

        let bypass_cache_reads = cfg
            .selected_cue_ids
            .as_ref()
            .is_some_and(|ids| !ids.is_empty());
        let wave_size = if cfg.provider != ProviderId::Embedded
            && cfg.concurrency > 1
            && cfg.smooth_pc_mode != Some(true)
            && cfg.context_prev_count == 0
        {
            cfg.concurrency
        } else {
            1
        };
        let semaphore = Semaphore::new(wave_size);
        let indexed_batches: Vec<(usize, &Vec<SubtitleCue>)> = batches.iter().enumerate().collect();

        for wave in indexed_batches.chunks(wave_size) {
            if !self.wait_if_paused(&ctrl).await {
                self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
                return;
            }

            let mut wave_cancelled = false;
            let mut retried_wave_connection = false;
            let outcomes = loop {
                let raw_outcomes = {
                    let env = BatchEnv {
                        job_id: &job_id,
                        project: &project,
                        cfg: &cfg,
                        local_adapter: local_adapter.as_ref(),
                        series_bible: loaded_series_bible.as_ref(),
                        media_path: project_media_path.as_deref(),
                        glossary_hash: &glossary_hash,
                        context_hash: &context_hash,
                        all_cues_map: &all_cues_map,
                        semaphore: &semaphore,
                        bypass_cache_reads,
                        total_batches,
                        wave_size,
                        ws_broadcast: &ws_broadcast,
                        cancel: &ctrl.cancel,
                    };
                    join_all(
                        wave.iter()
                            .map(|(idx, batch)| self.process_batch(&env, *idx, batch.as_slice())),
                    )
                    .await
                };

                let conn_err_msg = if cfg.provider == ProviderId::Embedded
                    && !retried_wave_connection
                    && embedded_recoveries < 2
                {
                    raw_outcomes.iter().find_map(|o| match o {
                        Err(BatchFatalError::ConnectionFailed(msg)) => Some(msg.clone()),
                        _ => None,
                    })
                } else {
                    None
                };

                if let Some(msg) = conn_err_msg {
                    retried_wave_connection = true;
                    embedded_recoveries += 1;
                    tracing::warn!(
                        "Embedded AI connection failed (recovery {embedded_recoveries}/2): {msg}; restarting adapter and retrying batch"
                    );
                    match self.create_local_adapter(&cfg).await {
                        Ok(new_adapter) => {
                            local_adapter = Some(new_adapter);
                            continue;
                        }
                        Err(restart_err) => {
                            self.fail_job(
                                &job_id,
                                &project.id,
                                &restart_err.to_string(),
                                &ws_broadcast,
                            )
                            .await;
                            return;
                        }
                    }
                }

                break raw_outcomes;
            };

            for ((batch_idx, batch), outcome) in wave.iter().zip(outcomes) {
                let outcome = match outcome {
                    Ok(o) => o,
                    Err(BatchFatalError::ConnectionFailed(msg))
                    | Err(BatchFatalError::Fatal(msg)) => {
                        self.fail_job(&job_id, &project.id, &msg, &ws_broadcast).await;
                        return;
                    }
                };
                wave_cancelled |= outcome.cancelled;
                let cue_ids: Vec<i64> = batch.iter().map(|c| c.id).collect();
                completed += outcome.completed;
                translated_count += outcome.translated;
                skipped_count += outcome.skipped;
                failed_count += outcome.failed;
                let batch_updates = outcome.updates;
                for (id, tr) in &batch_updates {
                    if let Some(c) = all_cues_map.get_mut(id) {
                        c.translated_text = tr.clone();
                    }
                }

                if !batch_updates.is_empty() {
                    let pid = project.id.clone();
                    let updates_for_db = batch_updates.clone();
                    let _ = self
                        .db
                        .run_blocking(move |db| db.update_cues_translations(&pid, &updates_for_db))
                        .await;
                    let results_json: Vec<serde_json::Value> = batch_updates
                        .iter()
                        .map(|(id, tr)| serde_json::json!({ "id": id, "translation": tr }))
                        .collect();
                    ws_broadcast(
                        "batch_completed",
                        serde_json::json!({
                            "project_id": project.id,
                            "results": results_json,
                        }),
                    );
                    let patches_json: Vec<serde_json::Value> = batch_updates
                        .iter()
                        .map(|(id, tr)| {
                            serde_json::json!({
                                "cue_id": id,
                                "translated_text": tr,
                            })
                        })
                        .collect();
                    ws_broadcast(
                        "cue_delta",
                        serde_json::json!({
                            "project_id": project.id,
                            "seq": 0,
                            "source": "translation",
                            "patches": patches_json,
                        }),
                    );
                }

                if let Some(max_cue_id) = cue_ids.iter().copied().max() {
                    let pid = project.id.clone();
                    let jid = job_id.clone();
                    let _ = self
                        .db
                        .run_blocking(move |db| {
                            db.upsert_translation_checkpoint(&pid, &jid, "running", max_cue_id)
                        })
                        .await;
                }

                ws_broadcast(
                    "batch_done",
                    serde_json::json!({
                        "project_id": project.id,
                        "job_id": job_id,
                        "worker_id": batch_idx % wave_size,
                        "cue_ids": cue_ids,
                    }),
                );

                let untranslated_cue_ids: Vec<i64> = target_cues
                    .iter()
                    .filter(|c| {
                        !c.review_status.is_locked()
                            && !is_non_translatable_cue_for_lang(
                                c,
                                cfg.skip_songs,
                                cfg.skip_signs,
                                &cfg.source_lang,
                            )
                            && !extract_clean_dialogue(&c.text).0.is_empty()
                    })
                    .filter(|c| {
                        all_cues_map
                            .get(&c.id)
                            .map(|x| x.translated_text.trim().is_empty())
                            .unwrap_or(true)
                    })
                    .map(|c| c.id)
                    .collect();
                let untranslated_count = untranslated_cue_ids.len();
                {
                    let mut jobs = self.jobs.write().await;
                    if let Some(j) = jobs.get_mut(&job_id) {
                        j.completed_cues = completed;
                        j.translated_cues = translated_count;
                        j.skipped_cues = skipped_count;
                        j.failed_cues = failed_count;
                        j.untranslated_cues = untranslated_count;
                        j.untranslated_cue_ids = untranslated_cue_ids;
                        j.current_batch = batch_idx + 1;
                    }
                }

                let pct = if target_cues.is_empty() {
                    100
                } else {
                    ((completed as f64 / target_cues.len() as f64) * 100.0).round() as u8
                };
                ws_broadcast(
                    "translation_progress",
                    serde_json::json!({
                        "project_id": project.id,
                        "job_id": job_id,
                        "completed": completed,
                        "total": target_cues.len(),
                        "percent": pct,
                        "current_batch": batch_idx + 1,
                        "total_batches": total_batches,
                        "status": "running",
                        "message": format!("Translating batch {}/{total_batches}", batch_idx + 1),
                        "failed_cues": failed_count,
                        "translated_cues": translated_count,
                        "skipped_cues": skipped_count,
                        "untranslated_cues": untranslated_count,
                    }),
                );
            }
            if wave_cancelled {
                self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
                return;
            }
        }

        // Isolated single-cue retry sweep for any untranslated/leaked/forbidden/dialect/spacing cues
        let mut isolated_cfg = cfg.clone();
        isolated_cfg.isolated_retry = true;
        let allow_dialect = is_dialect_selected(
            &cfg.target_lang,
            Some(&cfg.style_preset),
            cfg.custom_system_prompt.as_deref(),
            cfg.custom_instruction.as_deref(),
        );
        let prev_retry_count = cfg.context_prev_count.max(2);
        let next_retry_count = cfg.context_next_count.max(1);
        let mut still_untranslated_ids = Vec::new();
        let mut ids_to_clear: Vec<i64> = Vec::new();
        let mut ids_to_flag: Vec<i64> = Vec::new();
        let mut retry_updates = Vec::new();

        let mut cancelled_during_retry = false;
        for cue in &target_cues {
            if !self.wait_if_paused(&ctrl).await {
                cancelled_during_retry = true;
                break;
            }
            if cue.review_status.is_locked() {
                continue;
            }
            if is_non_translatable_cue_for_lang(cue, cfg.skip_songs, cfg.skip_signs, &cfg.source_lang) {
                continue;
            }
            let live_cue = all_cues_map.get(&cue.id).cloned().unwrap_or_else(|| cue.clone());
            let current_tr = live_cue.translated_text.clone();
            let Some(initial_reason) = detect_untranslated_reason_for_cue(
                &live_cue,
                &current_tr,
                &cfg.target_lang,
                &project.glossary,
                allow_dialect,
                false,
            ) else {
                continue;
            };

            let (clean, meta) = extract_clean_dialogue(&live_cue.text);
            if clean.is_empty() {
                continue;
            }
            let mut retry_cfg = isolated_cfg.clone();
            if initial_reason == UntranslatedReason::GenderMismatch {
                if let Some(directive) = build_gender_correction_directive(&live_cue) {
                    let combined = match retry_cfg.custom_instruction.take() {
                        Some(existing) if !existing.trim().is_empty() => {
                            format!("{existing}\n{directive}")
                        }
                        _ => directive,
                    };
                    retry_cfg.custom_instruction = Some(combined);
                }
            }
            let item = vec![(live_cue.clone(), clean, meta.clone())];
            let (prev_ctx, next_ctx) = collect_isolated_retry_context(
                &project.cues,
                &all_cues_map,
                live_cue.id,
                prev_retry_count,
                next_retry_count,
            );
            let mut recovered = false;
            let mut final_reason = initial_reason;
            if let Ok(map) = self
                .translate_chunk(
                    &retry_cfg,
                    local_adapter.as_ref(),
                    &project.glossary,
                    &item,
                    &prev_ctx,
                    &next_ctx,
                    loaded_series_bible.as_ref(),
                    &project.speaker_map,
                    project_media_path.as_deref(),
                )
                .await
            {
                if let Some(raw_tr) = map.get(&live_cue.id) {
                    let restored = finalize_translated_cue(
                        raw_tr,
                        &live_cue,
                        &meta,
                        cfg.bidi_rlm_anchor,
                        &cfg.target_lang,
                        &project.glossary,
                        loaded_series_bible.as_ref(),
                        &project.speaker_map,
                    );
                    match detect_untranslated_reason_for_cue(
                        &live_cue,
                        &restored,
                        &cfg.target_lang,
                        &project.glossary,
                        allow_dialect,
                        true,
                    ) {
                        None => {
                            if let Some(c) = all_cues_map.get_mut(&live_cue.id) {
                                c.translated_text = restored.clone();
                            }
                            retry_updates.push((live_cue.id, restored));
                            recovered = true;
                        }
                        Some(reason) => final_reason = reason,
                    }
                }
            }
            if !recovered {
                still_untranslated_ids.push(live_cue.id);
                if !matches!(
                    live_cue.review_status,
                    CueReviewStatus::Locked | CueReviewStatus::Reviewed
                ) {
                    ids_to_flag.push(live_cue.id);
                    if let Some(c) = all_cues_map.get_mut(&live_cue.id) {
                        c.review_status = CueReviewStatus::Flagged;
                    }
                }
                let keep_existing = matches!(
                    final_reason,
                    UntranslatedReason::UntranslatedRemnant
                        | UntranslatedReason::ColloquialDialect
                        | UntranslatedReason::MalformedArabicSpacing
                        | UntranslatedReason::MissingApprovedName
                        | UntranslatedReason::SlashAlternative
                        | UntranslatedReason::ActorPrefixLeak
                        | UntranslatedReason::GenderMismatch
                ) && subnova_core::languages::text_matches_target_script(
                    &current_tr,
                    &cfg.target_lang,
                );
                if !keep_existing {
                    ids_to_clear.push(live_cue.id);
                    if let Some(c) = all_cues_map.get_mut(&live_cue.id) {
                        c.translated_text.clear();
                    }
                }
            }
        }

        if cancelled_during_retry {
            if !retry_updates.is_empty() {
                let pid = project.id.clone();
                let updates_for_db = retry_updates.clone();
                let _ = self
                    .db
                    .run_blocking(move |db| db.update_cues_translations(&pid, &updates_for_db))
                    .await;
            }
            if !ids_to_flag.is_empty() {
                let pid = project.id.clone();
                let flag_for_db = ids_to_flag.clone();
                let _ = self
                    .db
                    .run_blocking(move |db| {
                        for cid in flag_for_db {
                            let _ = db.update_cue(
                                &pid,
                                cid,
                                subnova_db::projects_db::CueUpdate {
                                    review_status: Some(CueReviewStatus::Flagged),
                                    ..Default::default()
                                },
                            );
                        }
                        Ok::<(), subnova_db::DbError>(())
                    })
                    .await;
            }
            let pid = project.id.clone();
            let jid = job_id.clone();
            let _ = self
                .db
                .run_blocking(move |db| {
                    let last = db
                        .get_translation_checkpoint(&pid)
                        .ok()
                        .flatten()
                        .and_then(|cp| cp.last_completed_cue_id)
                        .unwrap_or(0);
                    db.upsert_translation_checkpoint(&pid, &jid, "cancelled", last)
                })
                .await;
            self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
            return;
        }

        if !retry_updates.is_empty() {
            let pid = project.id.clone();
            let updates_for_db = retry_updates.clone();
            let _ = self
                .db
                .run_blocking(move |db| db.update_cues_translations(&pid, &updates_for_db))
                .await;
        }
        if !ids_to_clear.is_empty() {
            let pid = project.id.clone();
            let ids_for_db = ids_to_clear;
            let _ = self
                .db
                .run_blocking(move |db| db.clear_cues_translations(&pid, &ids_for_db))
                .await;
        }
        if !ids_to_flag.is_empty() {
            let pid = project.id.clone();
            let flag_for_db = ids_to_flag;
            let _ = self
                .db
                .run_blocking(move |db| {
                    for cid in flag_for_db {
                        let _ = db.update_cue(
                            &pid,
                            cid,
                            subnova_db::projects_db::CueUpdate {
                                review_status: Some(CueReviewStatus::Flagged),
                                ..Default::default()
                            },
                        );
                    }
                    Ok::<(), subnova_db::DbError>(())
                })
                .await;
        }

        let mut review_summary: Option<SecondPassReviewSummary> = None;
        if cfg.second_pass_review.enabled {
            drop(local_adapter);

            // Re-read latest cue states from SQLite so concurrent user edits, approvals, or locks
            // made during Pass 1 are strictly protected before building review chunks.
            let pid_reload = project.id.clone();
            if let Ok(Some(fresh_project)) = self
                .db
                .run_blocking(move |db| db.get_project(&pid_reload))
                .await
            {
                project.cues = fresh_project.cues;
                for cue in &project.cues {
                    all_cues_map.insert(cue.id, cue.clone());
                }
            }

            let target_id_set: HashSet<i64> = target_cues.iter().map(|c| c.id).collect();
            let mut skipped_protected_cues = 0usize;
            let mut eligible_cues: Vec<SubtitleCue> = Vec::new();
            for cue in &project.cues {
                if !target_id_set.contains(&cue.id) {
                    if is_cue_protected_from_review(cue) {
                        skipped_protected_cues += 1;
                    }
                    continue;
                }
                if is_cue_protected_from_review(cue) {
                    skipped_protected_cues += 1;
                    continue;
                }
                if is_cue_review_eligible_for_scope_and_lang(
                    cue,
                    cfg.skip_songs,
                    cfg.skip_signs,
                    cfg.second_pass_review.flagged_only,
                    &cfg.source_lang,
                ) {
                    eligible_cues.push(cue.clone());
                }
            }

            let chunk_size = cfg.second_pass_review.clamped_chunk_size();
            let review_chunks: Vec<Vec<SubtitleCue>> = eligible_cues
                .chunks(chunk_size)
                .map(|c| c.to_vec())
                .collect();
            let total_review_chunks = review_chunks.len();

            let mut summary = SecondPassReviewSummary {
                enabled: true,
                chunks_total: total_review_chunks,
                chunks_completed: 0,
                reviewed_cues: eligible_cues.len(),
                patched_cues: 0,
                rejected_patches: 0,
                skipped_protected_cues,
                snapshot_id: None,
                diffs: Vec::new(),
            };

            if !review_chunks.is_empty() {
                let resolved_model = ResolvedReviewModel::from_config(
                    &cfg,
                    cfg.second_pass_review.model_override.as_ref(),
                );
                let pid_snap = project.id.clone();
                let snap_label = format!(
                    "Before second-pass review ({})",
                    resolved_model.model
                );
                let snap_model = resolved_model.label();
                if let Ok(Some(snap)) = self
                    .db
                    .run_blocking(move |db| {
                        db.create_project_snapshot(&pid_snap, &snap_label, "auto_review", &snap_model)
                    })
                    .await
                {
                    summary.snapshot_id = Some(snap.id);
                }

                let mut engine = SecondPassReviewEngine::new(self.vault.clone());
                if let Some(ref rt) = self.embedded_ai {
                    engine = engine.with_embedded_ai(rt.clone());
                }

                let mut cancelled_in_review = false;
                for (chunk_idx, chunk) in review_chunks.iter().enumerate() {
                    if !self.wait_if_paused(&ctrl).await {
                        cancelled_in_review = true;
                        break;
                    }

                    ws_broadcast(
                        "translation_progress",
                        serde_json::json!({
                            "project_id": project.id,
                            "job_id": job_id,
                            "completed": completed,
                            "total": target_cues.len(),
                            "percent": 100,
                            "current_batch": total_batches,
                            "total_batches": total_batches,
                            "status": "running",
                            "phase": "reviewing",
                            "review_chunk": chunk_idx + 1,
                            "review_total_chunks": total_review_chunks,
                            "message": format!("Reviewing chunk {}/{total_review_chunks}...", chunk_idx + 1),
                        }),
                    );

                    let first_id = chunk.first().map(|c| c.id).unwrap_or(0);
                    let last_id = chunk.last().map(|c| c.id).unwrap_or(first_id);
                    let (prev_neighbors, next_neighbors) =
                        collect_neighbor_cues(&project.cues, first_id, last_id);

                    let chunk_result = engine
                        .review_chunk_for_langs(
                            &resolved_model,
                            &cfg.source_lang,
                            &cfg.target_lang,
                            allow_dialect,
                            &project.glossary,
                            &project.speaker_map,
                            chunk,
                            &prev_neighbors,
                            &next_neighbors,
                            loaded_series_bible.as_ref(),
                            &ctrl.cancel,
                        )
                        .await;

                    let raw_patches = match chunk_result {
                        Ok(p) => p,
                        Err(AiError::Cancelled) => {
                            cancelled_in_review = true;
                            break;
                        }
                        Err(err) => {
                            tracing::warn!(
                                "Second-pass review chunk {}/{} failed ({err}); keeping Pass 1 drafts",
                                chunk_idx + 1,
                                total_review_chunks
                            );
                            summary.chunks_completed += 1;
                            continue;
                        }
                    };

                    let chunk_cue_map: HashMap<i64, &SubtitleCue> =
                        chunk.iter().map(|c| (c.id, c)).collect();
                    let mut seen_patch_ids = HashSet::new();
                    let mut valid_updates: Vec<(i64, String)> = Vec::new();
                    let mut candidate_meta: HashMap<i64, (String, String, String, String)> =
                        HashMap::new();

                    for patch in raw_patches {
                        if !seen_patch_ids.insert(patch.id) {
                            summary.rejected_patches += 1;
                            continue;
                        }
                        let Some(&cue) = chunk_cue_map.get(&patch.id) else {
                            summary.rejected_patches += 1;
                            continue;
                        };
                        match validate_and_finalize_review_patch(
                            cue,
                            &patch.translation,
                            &cfg.target_lang,
                            cfg.bidi_rlm_anchor,
                            &project.glossary,
                            loaded_series_bible.as_ref(),
                            allow_dialect,
                        ) {
                            Ok(final_tr) => {
                                if final_tr == cue.translated_text {
                                    continue;
                                }
                                candidate_meta.insert(
                                    cue.id,
                                    (
                                        cue.text.clone(),
                                        cue.translated_text.clone(),
                                        final_tr.clone(),
                                        patch.reason,
                                    ),
                                );
                                valid_updates.push((cue.id, final_tr));
                            }
                            Err(reason) => {
                                summary.rejected_patches += 1;
                                summary.diffs.push(ReviewPatchDiff {
                                    cue_id: cue.id,
                                    source_text: cue.text.clone(),
                                    before: cue.translated_text.clone(),
                                    after: patch.translation,
                                    reason: patch.reason,
                                    applied: false,
                                    rejected_reason: Some(reason),
                                });
                            }
                        }
                    }

                    if !valid_updates.is_empty() {
                        let pid_apply = project.id.clone();
                        let updates_for_db = valid_updates.clone();
                        let applied_ids = self
                            .db
                            .run_blocking(move |db| {
                                db.apply_review_pass_patches(&pid_apply, &updates_for_db)
                            })
                            .await
                            .unwrap_or_default();
                        let applied_set: HashSet<i64> = applied_ids.iter().copied().collect();
                        let mut applied_json = Vec::new();

                        for (cid, final_tr) in valid_updates {
                            let Some((src, before, after, reason)) = candidate_meta.remove(&cid)
                            else {
                                continue;
                            };
                            if applied_set.contains(&cid) {
                                if let Some(c) = all_cues_map.get_mut(&cid) {
                                    c.translated_text = final_tr.clone();
                                }
                                summary.patched_cues += 1;
                                applied_json.push(serde_json::json!({
                                    "id": cid,
                                    "translation": final_tr,
                                }));
                                summary.diffs.push(ReviewPatchDiff {
                                    cue_id: cid,
                                    source_text: src,
                                    before,
                                    after,
                                    reason,
                                    applied: true,
                                    rejected_reason: None,
                                });
                            } else {
                                summary.rejected_patches += 1;
                                summary.diffs.push(ReviewPatchDiff {
                                    cue_id: cid,
                                    source_text: src,
                                    before,
                                    after,
                                    reason,
                                    applied: false,
                                    rejected_reason: Some("protected_by_db_guard".to_string()),
                                });
                            }
                        }

                        if !applied_json.is_empty() {
                            ws_broadcast(
                                "translation_batch_complete",
                                serde_json::json!({
                                    "project_id": project.id,
                                    "job_id": job_id,
                                    "phase": "reviewing",
                                    "results": applied_json,
                                }),
                            );
                        }
                    }

                    summary.chunks_completed += 1;
                }

                if cancelled_in_review {
                    self.mark_cancelled(&job_id, &project.id, &ws_broadcast).await;
                    return;
                }
            }

            review_summary = Some(summary);
        }

        let auto_saved_path = self.try_auto_save(&project, &cfg, &all_cues_map).await;

        let pid_cp = project.id.clone();
        let jid_cp = job_id.clone();
        let final_cue_id = target_cues.iter().map(|c| c.id).max().unwrap_or(0);
        let _ = self
            .db
            .run_blocking(move |db| {
                db.upsert_translation_checkpoint(&pid_cp, &jid_cp, "completed", final_cue_id)
            })
            .await;

        if let Some(j) = self.jobs.write().await.get_mut(&job_id) {
            j.status = JobStatus::Completed;
            j.completed_cues = completed;
            j.translated_cues = translated_count;
            j.skipped_cues = skipped_count;
            j.failed_cues = failed_count;
            j.untranslated_cues = still_untranslated_ids.len();
            j.untranslated_cue_ids = still_untranslated_ids.clone();
            j.current_batch = total_batches;
            j.review_summary = review_summary.clone();
            j.prepass_summary = prepass_summary.clone();
        }
        self.controls.write().await.remove(&job_id);
        self.record_finished_job(&job_id).await;
        self.prune_finished_jobs(MAX_RETAINED_FINISHED_JOBS).await;

        ws_broadcast(
            "translation_progress",
            serde_json::json!({
                "project_id": project.id,
                "job_id": job_id,
                "completed": completed,
                "total": target_cues.len(),
                "percent": 100,
                "current_batch": total_batches,
                "total_batches": total_batches,
                "status": "completed",
                "message": "Translation completed",
                "failed_cues": failed_count,
                "translated_cues": translated_count,
                "skipped_cues": skipped_count,
                "untranslated_cues": still_untranslated_ids.len(),
                "untranslated_cue_ids": still_untranslated_ids,
                "auto_saved_path": auto_saved_path,
                "review_summary": review_summary,
                "prepass_summary": prepass_summary,
            }),
        );
    }

    async fn try_auto_save(
        &self,
        project: &Project,
        cfg: &TranslationConfig,
        all_cues_map: &HashMap<i64, SubtitleCue>,
    ) -> Option<String> {
        let src_dir_str = project.source_dir.as_deref()?.trim();
        if src_dir_str.is_empty() {
            return None;
        }
        let src_dir = PathBuf::from(src_dir_str);
        if is_internal_project_dir(
            &src_dir,
            &self.config.base_dir,
            &self.config.data_dir,
            &self.config.media_dir(),
        ) || !is_dir_writable(&src_dir)
        {
            return None;
        }

        let mut cues: Vec<SubtitleCue> = all_cues_map.values().cloned().collect();
        cues.sort_by_key(|c| (c.start_ms, c.id));

        let fmt = default_auto_save_format();

        let base_name = project
            .original_filename
            .as_deref()
            .or(project.media_filename.as_deref())
            .unwrap_or(&project.name);
        let filename = build_subtitle_filename(base_name, fmt.ext());
        let out_path = resolve_unique_output_path(&src_dir, &filename, &[]);

        let is_arabic_target = subnova_core::languages::is_arabic_language(&cfg.target_lang);
        let is_rtl_target = subnova_core::languages::is_rtl_language(&cfg.target_lang);
        let serialized = serialize_subtitles(
            fmt,
            &cues,
            &SerializeOptions {
                mode: ExportMode::Translated,
                font_name: cfg.arabic_font_name.clone(),
                preserve_source_style: true,
                raw_ass_header: project.raw_ass_header.clone(),
                bidi_rlm_anchor: cfg.bidi_rlm_anchor && is_rtl_target,
                remap_latin_fonts: is_arabic_target,
                target_lang: Some(cfg.target_lang.clone()),
                ..Default::default()
            },
        );
        let write_path = out_path.clone();
        let write_bytes = serialized.into_bytes();
        let write_res = tokio::task::spawn_blocking(move || {
            subnova_core::fs_atomic::atomic_write_bytes(&write_path, &write_bytes)
        })
        .await;
        if matches!(write_res, Ok(Ok(()))) {
            Some(out_path.to_string_lossy().to_string())
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn translate_with_bisection<'a>(
        &'a self,
        cfg: &'a TranslationConfig,
        local_adapter: Option<&'a LocalAIAdapter>,
        glossary: &'a [GlossaryEntry],
        items: &'a [(SubtitleCue, String, FormatMetadata)],
        prev_ctx: &'a [SubtitleCue],
        next_ctx: &'a [SubtitleCue],
        series_bible: Option<&'a subnova_core::SeriesBible>,
        speaker_map: &'a HashMap<String, String>,
        media_path: Option<&'a std::path::Path>,
    ) -> BoxedTranslateFuture<'a> {
        Box::pin(async move {
            match self
                .translate_chunk(
                    cfg,
                    local_adapter,
                    glossary,
                    items,
                    prev_ctx,
                    next_ctx,
                    series_bible,
                    speaker_map,
                    media_path,
                )
                .await
            {
                Ok(m) => Ok(m),
                Err(AiError::ContextOverflow(_)) if items.len() > 1 => {
                    let mid = items.len() / 2;
                    let left = self
                        .translate_with_bisection(
                            cfg,
                            local_adapter,
                            glossary,
                            &items[..mid],
                            prev_ctx,
                            next_ctx,
                            series_bible,
                            speaker_map,
                            media_path,
                        )
                        .await?;
                    let right = self
                        .translate_with_bisection(
                            cfg,
                            local_adapter,
                            glossary,
                            &items[mid..],
                            prev_ctx,
                            next_ctx,
                            series_bible,
                            speaker_map,
                            media_path,
                        )
                        .await?;
                    let mut merged = left;
                    merged.extend(right);
                    Ok(merged)
                }
                Err(e) => Err(e),
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn translate_chunk(
        &self,
        cfg: &TranslationConfig,
        local_adapter: Option<&LocalAIAdapter>,
        glossary: &[GlossaryEntry],
        items: &[(SubtitleCue, String, FormatMetadata)],
        prev_ctx: &[SubtitleCue],
        next_ctx: &[SubtitleCue],
        series_bible: Option<&subnova_core::SeriesBible>,
        speaker_map: &HashMap<String, String>,
        media_path: Option<&std::path::Path>,
    ) -> AiResult<HashMap<i64, String>> {
        let glossary_terms: Vec<String> = glossary.iter().map(|g| g.term.clone()).collect();
        let raw_cues_for_prompt: Vec<SubtitleCue> = items
            .iter()
            .map(|(c, clean, _)| {
                let mut cloned = c.clone();
                cloned.text = normalize_stutter(clean, &glossary_terms);
                cloned
            })
            .collect();
        let use_tg = should_use_translategemma_fast_profile(&cfg.model, &cfg.translategemma_fast_profile);
        let use_g4 = !use_tg && should_use_gemma4_profile(&cfg.model, &cfg.gemma4_fast_profile);
        let is_small_local = is_local_provider(&cfg.provider);
        let active_glossary: &[GlossaryEntry] = if cfg.glossary_injection { glossary } else { &[] };
        let cues_for_prompt = enrich_cues_with_speaker_context(
            &raw_cues_for_prompt,
            speaker_map,
            series_bible,
            active_glossary,
        );
        let prev_ctx_enriched = enrich_cues_with_speaker_context(
            prev_ctx,
            speaker_map,
            series_bible,
            active_glossary,
        );
        let next_ctx_enriched = enrich_cues_with_speaker_context(
            next_ctx,
            speaker_map,
            series_bible,
            active_glossary,
        );
        let expected_ids: Vec<i64> = cues_for_prompt.iter().map(|c| c.id).collect();
        let batch_glossary = match_batch_glossary(
            active_glossary,
            &cues_for_prompt,
            &prev_ctx_enriched,
            &next_ctx_enriched,
        );

        let (sys_prompt, mut user_prompt, expect_json) = if use_tg && !cfg.isolated_retry {
            let up = build_translategemma_user_prompt_with_context(
                cfg,
                &cues_for_prompt,
                &prev_ctx_enriched,
                &batch_glossary,
            );
            (None, up, false)
        } else if use_g4 && !cfg.isolated_retry {
            let sp = build_gemma4_system_prompt_for_config(cfg, active_glossary);
            let up = build_gemma4_user_prompt_with_next(
                &cfg.model,
                &cues_for_prompt,
                &prev_ctx_enriched,
                &next_ctx_enriched,
                &batch_glossary,
            );
            (Some(sp), up, false)
        } else {
            let sp = build_system_prompt(cfg, active_glossary, is_small_local);
            let up = build_user_prompt(
                cfg,
                &cues_for_prompt,
                &prev_ctx_enriched,
                &next_ctx_enriched,
                &batch_glossary,
                is_small_local,
            );
            (Some(sp), up, true)
        };

        // Best-effort VLM frame extraction; preserves byte-identical text-only payloads when off or empty
        let mut vlm_frames = Vec::new();
        if cfg.enable_vlm_context && !cfg.isolated_retry {
            if let Some(mp) = media_path.filter(|p| p.is_file()) {
                let target_ids = subnova_media::frame_extract::select_ambiguous_vlm_cue_ids(
                    &raw_cues_for_prompt,
                    cfg.vlm_max_cue_chars.unwrap_or(32),
                    subnova_media::frame_extract::MAX_VLM_FRAMES_PER_BATCH,
                );
                for cid in target_ids {
                    if let Some(cue) = raw_cues_for_prompt.iter().find(|c| c.id == cid) {
                        let mid = cue.start_ms.saturating_add(cue.end_ms) / 2;
                        if let Ok(frame) = subnova_media::frame_extract::extract_frame_jpeg_base64(
                            mp,
                            mid.max(0),
                            cue.id,
                            None,
                        )
                        .await
                        {
                            vlm_frames.push(frame);
                        }
                    }
                }
            }
        }

        let images_base64: Vec<String> = vlm_frames.iter().map(|f| f.base64_jpeg.clone()).collect();
        if !vlm_frames.is_empty() {
            user_prompt = crate::gemma4_profile::append_vlm_frame_note(&user_prompt, &vlm_frames);
        }

        let raw_content = if let Some(adapter) = local_adapter {
            let _gen_guard = if cfg.provider == ProviderId::Embedded {
                Some(subnova_core::GeneratingGuard::start(
                    self.embedded_ai.clone(),
                    &cfg.model,
                ))
            } else {
                None
            };
            let yield_ms = cfg.gpu_yield_ms.unwrap_or(0);
            let res = if images_base64.is_empty() {
                adapter
                    .chat(
                        &cfg.model,
                        sys_prompt.as_deref(),
                        &user_prompt,
                        cfg.temperature,
                        cfg.repeat_penalty,
                        cfg.top_p,
                        cfg.min_p,
                        2048,
                        cfg.local_num_batch,
                        cfg.local_num_ctx,
                        yield_ms,
                        expected_ids.len(),
                        expect_json,
                    )
                    .await?
            } else {
                adapter
                    .chat_with_images(
                        &cfg.model,
                        sys_prompt.as_deref(),
                        &user_prompt,
                        cfg.temperature,
                        cfg.repeat_penalty,
                        cfg.top_p,
                        cfg.min_p,
                        2048,
                        cfg.local_num_batch,
                        cfg.local_num_ctx,
                        yield_ms,
                        expected_ids.len(),
                        expect_json,
                        &images_base64,
                    )
                    .await?
            };
            if let (Some(rt), Some(usage)) = (self.embedded_ai.as_ref(), res.usage.as_ref()) {
                rt.record_token_usage(
                    &cfg.model,
                    usage.prompt_tokens,
                    usage.completion_tokens,
                    usage.tokens_per_second,
                );
            }
            res.content
        } else {
            let key = resolve_api_key(&cfg.provider, cfg.api_key.as_deref(), &self.vault);
            let sys = sys_prompt.unwrap_or_default();
            match cfg.provider {
                ProviderId::Claude => {
                    let adapter = ClaudeAdapter::new(cfg.endpoint_url.as_deref(), key)?;
                    if images_base64.is_empty() {
                        adapter
                            .chat(&cfg.model, &sys, &user_prompt, cfg.temperature)
                            .await?
                            .content
                    } else {
                        adapter
                            .chat_with_images(
                                &cfg.model,
                                &sys,
                                &user_prompt,
                                cfg.temperature,
                                &images_base64,
                            )
                            .await?
                            .content
                    }
                }
                ProviderId::Gemini => {
                    let adapter = GeminiAdapter::new(cfg.endpoint_url.as_deref(), key)?;
                    if images_base64.is_empty() {
                        adapter
                            .chat_with_options(
                                &cfg.model,
                                &sys,
                                &user_prompt,
                                cfg.temperature,
                                expect_json,
                            )
                            .await?
                            .content
                    } else {
                        adapter
                            .chat_with_images_with_options(
                                &cfg.model,
                                &sys,
                                &user_prompt,
                                cfg.temperature,
                                &images_base64,
                                expect_json,
                            )
                            .await?
                            .content
                    }
                }
                _ => {
                    let adapter = CloudOpenAIAdapter::new(
                        cfg.provider.clone(),
                        cfg.endpoint_url.as_deref(),
                        key,
                    )?;
                    if images_base64.is_empty() {
                        adapter
                            .chat_with_options(
                                &cfg.model,
                                &sys,
                                &user_prompt,
                                cfg.temperature,
                                expect_json,
                            )
                            .await?
                            .content
                    } else {
                        adapter
                            .chat_with_images_with_options(
                                &cfg.model,
                                &sys,
                                &user_prompt,
                                cfg.temperature,
                                &images_base64,
                                expect_json,
                            )
                            .await?
                            .content
                    }
                }
            }
        };

        if use_tg && !cfg.isolated_retry {
            parse_translategemma_response(&raw_content, &expected_ids)
                .map_err(AiError::ProviderError)
        } else if use_g4 && !cfg.isolated_retry {
            Ok(parse_gemma4_numbered_response(&raw_content, &expected_ids))
        } else {
            Ok(repair_and_parse_translations(&raw_content, &expected_ids))
        }
    }

    async fn process_batch(
        &self,
        env: &BatchEnv<'_>,
        batch_idx: usize,
        batch: &[SubtitleCue],
    ) -> Result<BatchOutcome, BatchFatalError> {
        let cfg = env.cfg;
        let project = env.project;
        let mut out = BatchOutcome::default();
        let cue_ids: Vec<i64> = batch.iter().map(|c| c.id).collect();
        (env.ws_broadcast)(
            "batch_translating",
            serde_json::json!({
                "project_id": project.id,
                "job_id": env.job_id,
                "worker_id": batch_idx % env.wave_size,
                "batch_idx": batch_idx,
                "total_batches": env.total_batches,
                "cue_ids": cue_ids,
            }),
        );

        let claims_held = cfg.use_translation_cache && !env.bypass_cache_reads;
        let mut candidates: Vec<(SubtitleCue, String, FormatMetadata, String)> = Vec::new();
        let dedup_key_for = |clean: &str, cue: &SubtitleCue| {
            make_session_dedup_key_for_cue(
                clean,
                cue,
                env.glossary_hash,
                env.context_hash,
            )
        };

        for cue in batch {
            if cue.review_status.is_locked()
                || is_non_translatable_cue_for_lang(
                    cue,
                    cfg.skip_songs,
                    cfg.skip_signs,
                    &cfg.source_lang,
                )
            {
                out.skipped += 1;
                out.completed += 1;
                continue;
            }
            if subnova_subtitles::tag_guardian::is_vector_drawing_cue(&cue.text) {
                out.updates.push((cue.id, cue.text.clone()));
                out.skipped += 1;
                out.completed += 1;
                continue;
            }
            let (clean, meta) = extract_clean_dialogue(&cue.text);
            if clean.is_empty() {
                out.skipped += 1;
                out.completed += 1;
                continue;
            }

            let key = if claims_held {
                dedup_key_for(&clean, cue)
            } else {
                String::new()
            };
            candidates.push((cue.clone(), clean, meta, key));
        }

        // Claim inflight keys in sorted order so concurrent batches sharing keys in
        // opposite cue order can never wait on each other (AB-BA deadlock).
        let mut leader_keys: HashSet<String> = HashSet::new();
        let mut cached_by_key: HashMap<String, String> = HashMap::new();
        if claims_held {
            let mut keys: Vec<&String> = candidates.iter().map(|c| &c.3).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let claim = tokio::select! {
                    biased;
                    _ = env.cancel.cancelled() => None,
                    c = self.session_cache.wait_or_claim_inflight(
                        &project.id,
                        &cfg.target_lang,
                        &cfg.model,
                        key,
                    ) => Some(c),
                };
                match claim {
                    None => {
                        self.release_claims(env, &leader_keys).await;
                        out.cancelled = true;
                        return Ok(out);
                    }
                    Some(InflightClaim::Cached(cached)) => {
                        cached_by_key.insert(key.clone(), cached);
                    }
                    Some(InflightClaim::Leader) => {
                        leader_keys.insert(key.clone());
                    }
                }
            }
        }

        let mut to_translate: Vec<(SubtitleCue, String, FormatMetadata)> = Vec::new();
        let mut in_batch_duplicates: HashMap<String, Vec<(SubtitleCue, FormatMetadata)>> =
            HashMap::new();
        let mut seen_leader: HashSet<String> = HashSet::new();
        for (cue, clean, meta, key) in candidates {
            if !claims_held {
                to_translate.push((cue, clean, meta));
            } else if let Some(cached) = cached_by_key.get(&key) {
                let restored = finalize_translated_cue(
                    cached,
                    &cue,
                    &meta,
                    cfg.bidi_rlm_anchor,
                    &cfg.target_lang,
                    &project.glossary,
                    env.series_bible,
                    &project.speaker_map,
                );
                out.updates.push((cue.id, restored));
                out.translated += 1;
                out.completed += 1;
            } else if seen_leader.insert(key.clone()) {
                to_translate.push((cue, clean, meta));
            } else {
                in_batch_duplicates.entry(key).or_default().push((cue, meta));
            }
        }

        if to_translate.is_empty() {
            return Ok(out);
        }

        let prev_ctx = collect_prev_context(
            &project.cues,
            env.all_cues_map,
            batch[0].id,
            cfg.context_prev_count,
        );
        let next_ctx = collect_next_context(
            &project.cues,
            batch.last().map(|c| c.id).unwrap_or(0),
            cfg.context_next_count,
        );

        let result = {
            let work = async {
                let _permit = env.semaphore.acquire().await.ok();
                let mut map = self
                    .translate_with_bisection(
                        cfg,
                        env.local_adapter,
                        &project.glossary,
                        &to_translate,
                        &prev_ctx,
                        &next_ctx,
                        env.series_bible,
                        &project.speaker_map,
                        env.media_path,
                    )
                    .await?;
                let cues_only: Vec<SubtitleCue> =
                    to_translate.iter().map(|(c, _, _)| c.clone()).collect();
                if to_translate.len() > 1 && detect_alignment_drift(&cues_only, &map) {
                    for item in &to_translate {
                        if env.cancel.is_cancelled() {
                            break;
                        }
                        match self
                            .translate_chunk(
                                cfg,
                                env.local_adapter,
                                &project.glossary,
                                std::slice::from_ref(item),
                                &prev_ctx,
                                &next_ctx,
                                env.series_bible,
                                &project.speaker_map,
                                env.media_path,
                            )
                            .await
                        {
                            Ok(single) => {
                                if let Some(tr) = single.get(&item.0.id) {
                                    if !tr.trim().is_empty() {
                                        map.insert(item.0.id, tr.clone());
                                    }
                                }
                            }
                            Err(
                                err @ (AiError::ConnectionFailed(_)
                                | AiError::AuthRequired(_)
                                | AiError::InvalidEndpoint(_)),
                            ) => {
                                return Err(err);
                            }
                            Err(_) => {}
                        }
                    }
                }
                Ok::<_, AiError>(map)
            };
            tokio::select! {
                biased;
                _ = env.cancel.cancelled() => None,
                r = work => Some(r),
            }
        };

        match result {
            None => {
                self.release_claims(env, &leader_keys).await;
                out.cancelled = true;
                Ok(out)
            }
            Some(Ok(translated_map)) => {
                let mut cache_entries_to_put: Vec<(String, String, String)> = Vec::new();
                for (cue, clean, meta) in &to_translate {
                    let dedup_key = dedup_key_for(clean, cue);
                    if let Some(raw_tr) = translated_map.get(&cue.id) {
                        let known_actors = collect_known_actor_names(
                            Some(cue),
                            &project.glossary,
                            env.series_bible,
                            Some(&project.speaker_map),
                        );
                        let restored = finalize_translated_cue(
                            raw_tr,
                            cue,
                            meta,
                            cfg.bidi_rlm_anchor,
                            &cfg.target_lang,
                            &project.glossary,
                            env.series_bible,
                            &project.speaker_map,
                        );
                        let sanitized_raw = strip_leaked_actor_prefixes_with_actors(
                            raw_tr,
                            &cue.text,
                            &known_actors,
                        );
                        if cfg.use_translation_cache
                            && !sanitized_raw.trim().is_empty()
                            && !has_leaked_actor_prefix(&cue.text, &sanitized_raw)
                            && !has_slash_alternative(&cue.text, &sanitized_raw, &project.glossary)
                        {
                            cache_entries_to_put.push((
                                dedup_key.clone(),
                                clean.clone(),
                                sanitized_raw,
                            ));
                        }
                        out.updates.push((cue.id, restored));
                        out.translated += 1;

                        if let Some(dups) = in_batch_duplicates.remove(&dedup_key) {
                            for (dup_cue, dup_meta) in dups {
                                let dup_restored = finalize_translated_cue(
                                    raw_tr,
                                    &dup_cue,
                                    &dup_meta,
                                    cfg.bidi_rlm_anchor,
                                    &cfg.target_lang,
                                    &project.glossary,
                                    env.series_bible,
                                    &project.speaker_map,
                                );
                                out.updates.push((dup_cue.id, dup_restored));
                                out.translated += 1;
                                out.completed += 1;
                            }
                        }
                    } else {
                        out.failed += 1;
                        if let Some(dups) = in_batch_duplicates.remove(&dedup_key) {
                            out.failed += dups.len();
                            out.completed += dups.len();
                        }
                    }
                    out.completed += 1;
                }
                // Populate the cache before releasing claims so waiters get a cache hit.
                if !cache_entries_to_put.is_empty() {
                    self.session_cache
                        .put_many(&project.id, &cfg.target_lang, &cfg.model, &cache_entries_to_put)
                        .await;
                }
                self.release_claims(env, &leader_keys).await;
                Ok(out)
            }
            Some(Err(err)) => {
                self.release_claims(env, &leader_keys).await;
                match err {
                    AiError::ConnectionFailed(msg) => {
                        return Err(BatchFatalError::ConnectionFailed(msg));
                    }
                    AiError::AuthRequired(msg) | AiError::InvalidEndpoint(msg) => {
                        return Err(BatchFatalError::Fatal(msg));
                    }
                    _ => {}
                }
                let dup_count: usize = in_batch_duplicates.values().map(Vec::len).sum();
                out.failed += to_translate.len() + dup_count;
                out.completed += to_translate.len() + dup_count;
                tracing::warn!("Batch {batch_idx} failed: {err}");
                Ok(out)
            }
        }
    }

    async fn release_claims(&self, env: &BatchEnv<'_>, keys: &HashSet<String>) {
        for key in keys {
            self.session_cache
                .release_inflight(&env.project.id, &env.cfg.target_lang, &env.cfg.model, key)
                .await;
        }
    }

    async fn fail_job(
        &self,
        job_id: &str,
        project_id: &str,
        message: &str,
        ws_broadcast: &WsBroadcastFn,
    ) {
        let snapshot = {
            let mut jobs = self.jobs.write().await;
            if let Some(j) = jobs.get_mut(job_id) {
                j.status = JobStatus::Failed;
                j.error_message = Some(message.to_string());
                if j.untranslated_cues == 0 && j.total_cues > 0 {
                    j.untranslated_cues = j
                        .total_cues
                        .saturating_sub(j.translated_cues + j.skipped_cues);
                }
                j.failed_cues = j.failed_cues.max(j.untranslated_cues);
                Some((
                    j.completed_cues,
                    j.total_cues,
                    j.current_batch,
                    j.total_batches,
                    j.translated_cues,
                    j.skipped_cues,
                    j.failed_cues,
                    j.untranslated_cues,
                    j.untranslated_cue_ids.clone(),
                ))
            } else {
                None
            }
        };
        self.controls.write().await.remove(job_id);
        self.record_finished_job(job_id).await;
        self.prune_finished_jobs(MAX_RETAINED_FINISHED_JOBS).await;
        let (
            completed,
            total,
            current_batch,
            total_batches,
            translated_cues,
            skipped_cues,
            failed_cues,
            untranslated_cues,
            untranslated_cue_ids,
        ) = snapshot.unwrap_or_default();
        ws_broadcast(
            "translation_progress",
            serde_json::json!({
                "project_id": project_id,
                "job_id": job_id,
                "status": "failed",
                "message": message,
                "total": total,
                "completed": completed,
                "failed_cues": failed_cues,
                "translated_cues": translated_cues,
                "skipped_cues": skipped_cues,
                "untranslated_cues": untranslated_cues,
                "untranslated_cue_ids": untranslated_cue_ids,
                "current_batch": current_batch,
                "total_batches": total_batches,
            }),
        );
    }

    async fn mark_cancelled(
        &self,
        job_id: &str,
        project_id: &str,
        ws_broadcast: &WsBroadcastFn,
    ) {
        let snapshot = {
            let mut jobs = self.jobs.write().await;
            if let Some(j) = jobs.get_mut(job_id) {
                j.status = JobStatus::Cancelled;
                Some((
                    j.completed_cues,
                    j.total_cues,
                    j.current_batch,
                    j.total_batches,
                    j.translated_cues,
                    j.skipped_cues,
                    j.failed_cues,
                    j.untranslated_cues,
                    j.untranslated_cue_ids.clone(),
                ))
            } else {
                None
            }
        };
        self.controls.write().await.remove(job_id);
        self.record_finished_job(job_id).await;
        self.prune_finished_jobs(MAX_RETAINED_FINISHED_JOBS).await;
        let (
            completed,
            total,
            current_batch,
            total_batches,
            translated_cues,
            skipped_cues,
            failed_cues,
            untranslated_cues,
            untranslated_cue_ids,
        ) = snapshot.unwrap_or_default();
        ws_broadcast(
            "translation_progress",
            serde_json::json!({
                "project_id": project_id,
                "job_id": job_id,
                "status": "cancelled",
                "message": "Translation cancelled",
                "total": total,
                "completed": completed,
                "failed_cues": failed_cues,
                "translated_cues": translated_cues,
                "skipped_cues": skipped_cues,
                "untranslated_cues": untranslated_cues,
                "untranslated_cue_ids": untranslated_cue_ids,
                "current_batch": current_batch,
                "total_batches": total_batches,
            }),
        );
    }
}

pub fn default_auto_save_format() -> SubtitleFormat {
    SubtitleFormat::Ass
}

fn effective_chunk_size(cfg: &TranslationConfig) -> usize {
    if should_use_translategemma_fast_profile(&cfg.model, &cfg.translategemma_fast_profile) {
        return if cfg.batch_size_explicit {
            cfg.batch_size.max(1)
        } else {
            TRANSLATEGEMMA_OPTIMAL_CHUNK_SIZE
        };
    }
    if should_use_gemma4_profile(&cfg.model, &cfg.gemma4_fast_profile) {
        return get_gemma4_optimal_chunk_size(&cfg.model, cfg.batch_size.max(1));
    }
    cfg.batch_size.max(1)
}

pub fn collect_prev_context(
    cues: &[SubtitleCue],
    all_cues_map: &HashMap<i64, SubtitleCue>,
    first_id: i64,
    count: usize,
) -> Vec<SubtitleCue> {
    if count == 0 {
        return Vec::new();
    }
    let Some(pos) = cues.iter().position(|c| c.id == first_id) else {
        return Vec::new();
    };
    let start = pos.saturating_sub(count);
    cues[start..pos]
        .iter()
        .map(|c| all_cues_map.get(&c.id).cloned().unwrap_or_else(|| c.clone()))
        .collect()
}

fn collect_next_context(cues: &[SubtitleCue], last_id: i64, count: usize) -> Vec<SubtitleCue> {
    if count == 0 {
        return Vec::new();
    }
    let Some(pos) = cues.iter().position(|c| c.id == last_id) else {
        return Vec::new();
    };
    let start = pos + 1;
    let end = (start + count).min(cues.len());
    cues[start..end].to_vec()
}

pub(crate) fn collect_isolated_retry_context(
    cues: &[SubtitleCue],
    all_cues_map: &HashMap<i64, SubtitleCue>,
    cue_id: i64,
    prev_count: usize,
    next_count: usize,
) -> (Vec<SubtitleCue>, Vec<SubtitleCue>) {
    let prev = collect_prev_context(cues, all_cues_map, cue_id, prev_count);
    let next = collect_next_context(cues, cue_id, next_count);
    (prev, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::CueReviewStatus;
    use tempfile::TempDir;

    fn make_manager() -> (TempDir, TranslationQueueManager) {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("test.sqlite3")).expect("open db");
        let cfg = AppConfig::for_test(dir.path(), None);
        let vault = SecretVault::new(dir.path().join("vault.json"));
        let cache = SessionTranslationCache::new(db.clone());
        let mgr = TranslationQueueManager::new(db, cfg, vault, cache);
        (dir, mgr)
    }

    fn test_project(id: &str, cues: Vec<SubtitleCue>) -> Project {
        Project {
            id: id.to_string(),
            name: id.to_string(),
            work_id: None,
            series_bible_id: None,
            media_path: None,
            media_filename: None,
            media_duration_sec: None,
            source_dir: None,
            original_filename: None,
            raw_ass_header: None,
            source_lang: "English".to_string(),
            target_lang: "Arabic".to_string(),
            style_preset: "modern_standard_arabic".to_string(),
            created_at: 1.0,
            updated_at: 1.0,
            cues,
            glossary: vec![],
            speaker_map: Default::default(),
        }
    }

    fn test_config(selected_cue_ids: Option<Vec<i64>>) -> TranslationConfig {
        let mut cfg: TranslationConfig = serde_json::from_str("{}").expect("default cfg");
        cfg.selected_cue_ids = selected_cue_ids;
        cfg
    }

    #[tokio::test]
    async fn run_job_speaker_prepass_off_by_default_makes_no_prepass_calls() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let prepass_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "{\"labels\":[{\"id\":1,\"s\":\"Kael\",\"sg\":\"male\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.9}]}" }
            })))
            .expect(0)
            .mount(&prepass_server)
            .await;

        let pass1_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "[{\"id\": 1, \"translation\": \"مرحباً بك\"}]" }
            })))
            .mount(&pass1_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-prepass-off",
            vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                text: "Hello there".to_string(),
                ..Default::default()
            }],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(pass1_server.uri());
        cfg.model = "translator:e4b".to_string();
        cfg.use_translation_cache = false;
        cfg.bidi_rlm_anchor = false;
        cfg.speaker_prepass.model_override = Some(subnova_core::SpeakerClassifyModelOverride {
            provider: Some(ProviderId::Ollama),
            model: Some("classifier:7b".to_string()),
            endpoint_url: Some(prepass_server.uri()),
            ..Default::default()
        });
        assert!(!cfg.speaker_prepass.enabled);

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        for _ in 0..100 {
            if let Some(j) = mgr.jobs.read().await.get(&job.id).cloned() {
                if matches!(j.status, JobStatus::Completed | JobStatus::Failed) {
                    assert_eq!(j.status, JobStatus::Completed);
                    assert!(j.prepass_summary.is_none());
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let reloaded = mgr.db.get_project("p-prepass-off").expect("db").expect("proj");
        assert_eq!(reloaded.cues[0].translated_text, "مرحباً بك");
        assert!(reloaded.cues[0].classified_speaker.is_none());
    }

    #[tokio::test]
    async fn run_job_speaker_prepass_uses_separate_model_and_protects_labels() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let prepass_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "{\"labels\":[{\"id\":1,\"s\":\"Kael\",\"sg\":\"male\",\"a\":\"Lyra\",\"ag\":\"female\",\"c\":0.92},{\"id\":2,\"s\":\"Wrong\",\"sg\":\"female\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.9},{\"id\":3,\"s\":\"Wrong\",\"sg\":\"female\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.9},{\"id\":4,\"s\":\"Wrong\",\"sg\":\"female\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.9},{\"id\":5,\"s\":\"Wrong\",\"sg\":\"female\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.9},{\"id\":6,\"s\":\"Wrong\",\"sg\":\"female\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.9}]}"
                }
            })))
            .expect(1)
            .mount(&prepass_server)
            .await;

        let pass1_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "[{\"id\": 1, \"translation\": \"انتبهي يا ليرا!\"},{\"id\": 2, \"translation\": \"حسناً\"},{\"id\": 3, \"translation\": \"لنذهب\"},{\"id\": 4, \"translation\": \"مراجعة\"}]" }
            })))
            .mount(&pass1_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-prepass-on",
            vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1500,
                    text: "Watch out!".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1500,
                    end_ms: 3000,
                    text: "Okay".to_string(),
                    classified_speaker: Some("ManualHero".to_string()),
                    speaker_gender: Some(subnova_core::GenderLabel::Male),
                    label_source: Some(LabelSource::Manual),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 3000,
                    end_ms: 4500,
                    text: "Let us go".to_string(),
                    classified_speaker: Some("ExistingAI".to_string()),
                    speaker_gender: Some(subnova_core::GenderLabel::Female),
                    label_source: Some(LabelSource::AiPrepass),
                    label_confidence: Some(0.88),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 4,
                    start_ms: 4500,
                    end_ms: 6000,
                    text: "Reviewed".to_string(),
                    review_status: CueReviewStatus::Reviewed,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 5,
                    start_ms: 6000,
                    end_ms: 7500,
                    text: "Locked".to_string(),
                    translated_text: "مقفل".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 6,
                    start_ms: 7500,
                    end_ms: 9000,
                    text: "Opening song lyric".to_string(),
                    style: Some("OP_Eng".to_string()),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
            ],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(pass1_server.uri());
        cfg.model = "translator:e4b".to_string();
        cfg.use_translation_cache = false;
        cfg.skip_songs = true;
        cfg.bidi_rlm_anchor = false;
        cfg.speaker_prepass = subnova_core::SpeakerPrepassConfig {
            enabled: true,
            overwrite_existing: false,
            confidence_threshold: 0.65,
            pause_on_low_confidence: false,
            chunk_size: Some(25),
            model_override: Some(subnova_core::SpeakerClassifyModelOverride {
                provider: Some(ProviderId::Ollama),
                model: Some("classifier:7b".to_string()),
                endpoint_url: Some(prepass_server.uri()),
                ..Default::default()
            }),
        };

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let mut final_summary = None;
        for _ in 0..120 {
            if let Some(j) = mgr.jobs.read().await.get(&job.id).cloned() {
                if matches!(j.status, JobStatus::Completed | JobStatus::Failed) {
                    assert_eq!(j.status, JobStatus::Completed);
                    final_summary = j.prepass_summary;
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }

        let summary = final_summary.expect("prepass summary present");
        assert!(summary.enabled);
        assert_eq!(summary.eligible_cues, 1);
        assert_eq!(summary.classified_cues, 1);
        assert_eq!(summary.skipped_manual_cues, 1);
        assert_eq!(summary.skipped_protected_cues, 2);
        assert_eq!(summary.low_confidence_cues, 0);

        let reloaded = mgr.db.get_project("p-prepass-on").expect("db").expect("proj");
        assert_eq!(reloaded.cues[0].classified_speaker.as_deref(), Some("Kael"));
        assert_eq!(reloaded.cues[0].speaker_gender, Some(subnova_core::GenderLabel::Male));
        assert_eq!(reloaded.cues[1].classified_speaker.as_deref(), Some("ManualHero"));
        assert_eq!(reloaded.cues[2].classified_speaker.as_deref(), Some("ExistingAI"));
        assert!(reloaded.cues[3].classified_speaker.is_none());
        assert!(reloaded.cues[4].classified_speaker.is_none());
        assert!(reloaded.cues[5].classified_speaker.is_none());
    }

    #[tokio::test]
    async fn run_job_speaker_prepass_pauses_on_low_confidence_and_resumes_cleanly() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let prepass_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "{\"labels\":[{\"id\":1,\"s\":\"Kael\",\"sg\":\"male\",\"a\":\"\",\"ag\":\"unknown\",\"c\":0.35}]}"
                }
            })))
            .expect(1)
            .mount(&prepass_server)
            .await;

        let pass1_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "[{\"id\": 1, \"translation\": \"مرحباً\"}]" }
            })))
            .mount(&pass1_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-prepass-pause",
            vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                text: "Hello".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            }],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(pass1_server.uri());
        cfg.model = "translator:e4b".to_string();
        cfg.use_translation_cache = false;
        cfg.bidi_rlm_anchor = false;
        cfg.speaker_prepass = subnova_core::SpeakerPrepassConfig {
            enabled: true,
            overwrite_existing: false,
            confidence_threshold: 0.65,
            pause_on_low_confidence: true,
            chunk_size: Some(25),
            model_override: Some(subnova_core::SpeakerClassifyModelOverride {
                provider: Some(ProviderId::Ollama),
                model: Some("classifier:7b".to_string()),
                endpoint_url: Some(prepass_server.uri()),
                ..Default::default()
            }),
        };

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;

        // Wait for pause at prepass_review_required.
        let mut paused_ok = false;
        for _ in 0..100 {
            if let Some(j) = mgr.jobs.read().await.get(&job.id).cloned() {
                if j.status == JobStatus::Paused {
                    let s = j.prepass_summary.expect("prepass summary");
                    assert!(s.paused_for_review);
                    assert_eq!(s.low_confidence_cue_ids, vec![1]);
                    paused_ok = true;
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(paused_ok, "job must pause on low-confidence pre-pass cue");
        assert!(
            pass1_server.received_requests().await.unwrap_or_default().is_empty(),
            "Pass 1 must not start while paused for review"
        );

        // User edits cue 1 manually while paused, then resumes the same job (no 409 restart).
        mgr.db
            .update_cue_labels_guarded(
                "p-prepass-pause",
                &[subnova_core::CueLabelPatchItem {
                    cue_id: 1,
                    classified_speaker: Some(Some("Lyra".to_string())),
                    speaker_gender: Some(Some(subnova_core::GenderLabel::Female)),
                    addressee: Some(None),
                    addressee_gender: Some(Some(subnova_core::GenderLabel::Unknown)),
                    label_confidence: Some(Some(1.0)),
                    label_source: Some(Some(LabelSource::Manual)),
                }],
                true,
                false,
                false,
            )
            .expect("manual edit");

        assert!(mgr.resume_job(&job.id).await);

        let mut completed_ok = false;
        for _ in 0..120 {
            if let Some(j) = mgr.jobs.read().await.get(&job.id).cloned() {
                if j.status == JobStatus::Completed {
                    completed_ok = true;
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(completed_ok, "job must complete cleanly after resume");

        let reloaded = mgr.db.get_project("p-prepass-pause").expect("db").expect("proj");
        assert_eq!(reloaded.cues[0].classified_speaker.as_deref(), Some("Lyra"));
        assert_eq!(reloaded.cues[0].label_source, Some(LabelSource::Manual));
        assert_eq!(reloaded.cues[0].translated_text, "مرحباً");
    }

    #[tokio::test]
    async fn run_job_second_pass_review_off_by_default_makes_no_review_calls() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let pass1_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "[{\"id\": 1, \"translation\": \"مرحباً بك\"}]" }
            })))
            .mount(&pass1_server)
            .await;

        let review_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "[{\"id\": 1, \"translation\": \"أهلاً بك\", \"reason\": \"meaning\"}]" }
            })))
            .expect(0)
            .mount(&review_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-rev-off",
            vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                text: "Hello there".to_string(),
                ..Default::default()
            }],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(pass1_server.uri());
        cfg.model = "qwen2.5:7b".to_string();
        cfg.use_translation_cache = false;
        cfg.bidi_rlm_anchor = false;
        cfg.second_pass_review.model_override = Some(subnova_core::ReviewModelOverride {
            provider: Some(ProviderId::Ollama),
            model: Some("reviewer:26b".to_string()),
            endpoint_url: Some(review_server.uri()),
            ..Default::default()
        });
        assert!(!cfg.second_pass_review.enabled);

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        for _ in 0..100 {
            if let Some(j) = mgr.jobs.read().await.get(&job.id).cloned() {
                if matches!(j.status, JobStatus::Completed | JobStatus::Failed) {
                    assert_eq!(j.status, JobStatus::Completed);
                    assert!(j.review_summary.is_none());
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let reloaded = mgr.db.get_project("p-rev-off").expect("db").expect("proj");
        assert_eq!(reloaded.cues[0].translated_text, "مرحباً بك");
    }

    #[tokio::test]
    async fn run_job_second_pass_review_uses_separate_model_protects_cues_and_snapshots() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let pass1_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "[{\"id\": 1, \"translation\": \"{\\\\i1}ساعدا كيل!{\\\\i0}\"},{\"id\": 5, \"translation\": \"انتبه الآن\"}]"
                }
            })))
            .mount(&pass1_server)
            .await;

        let review_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "[{\"id\": 1, \"translation\": \"{\\\\i1}ساعد كايل!{\\\\i0}\", \"reason\": \"gender\"},{\"id\": 2, \"translation\": \"تغيير مرفوض\", \"reason\": \"meaning\"},{\"id\": 3, \"translation\": \"تغيير مقفل\", \"reason\": \"meaning\"},{\"id\": 4, \"translation\": \"تغيير يدوي\", \"reason\": \"meaning\"},{\"id\": 5, \"translation\": \"وقف هون\", \"reason\": \"grammar\"}]"
                }
            })))
            .expect(1)
            .mount(&review_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-rev-on",
            vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1500,
                    text: "{\\i1}Help Kael!{\\i0}".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1500,
                    end_ms: 3000,
                    text: "Reviewed cue".to_string(),
                    translated_text: "نص مراجع لا يمس".to_string(),
                    review_status: CueReviewStatus::Reviewed,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 3000,
                    end_ms: 4500,
                    text: "Locked cue".to_string(),
                    translated_text: "نص مقفل لا يمس".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 4,
                    start_ms: 4500,
                    end_ms: 6000,
                    text: "Manual cue".to_string(),
                    translated_text: "نص يدوي لا يمس".to_string(),
                    review_status: CueReviewStatus::Draft,
                    manually_edited: true,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 5,
                    start_ms: 6000,
                    end_ms: 7500,
                    text: "Watch out now".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
            ],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(pass1_server.uri());
        cfg.model = "draft-model:e4b".to_string();
        cfg.use_translation_cache = false;
        cfg.bidi_rlm_anchor = false;
        cfg.second_pass_review = subnova_core::SecondPassReviewConfig {
            enabled: true,
            chunk_size: 25,
            flagged_only: false,
            model_override: Some(subnova_core::ReviewModelOverride {
                provider: Some(ProviderId::Ollama),
                model: Some("review-model:26b".to_string()),
                endpoint_url: Some(review_server.uri()),
                ..Default::default()
            }),
        };

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let mut final_summary = None;
        for _ in 0..120 {
            if let Some(j) = mgr.jobs.read().await.get(&job.id).cloned() {
                if matches!(j.status, JobStatus::Completed | JobStatus::Failed) {
                    assert_eq!(j.status, JobStatus::Completed);
                    final_summary = j.review_summary;
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }

        let summary = final_summary.expect("review summary present");
        assert!(summary.enabled);
        assert_eq!(summary.patched_cues, 1);
        assert!(summary.rejected_patches >= 4);
        assert!(summary.skipped_protected_cues >= 3);
        assert!(summary.snapshot_id.is_some());

        let reloaded = mgr.db.get_project("p-rev-on").expect("db").expect("proj");
        assert_eq!(reloaded.cues[0].translated_text, "{\\i1}ساعد كايل!{\\i0}");
        assert_eq!(reloaded.cues[1].translated_text, "نص مراجع لا يمس");
        assert_eq!(reloaded.cues[2].translated_text, "نص مقفل لا يمس");
        assert_eq!(reloaded.cues[3].translated_text, "نص يدوي لا يمس");
        // Dialect patch on cue 5 was rejected by gate, so Pass 1 draft stays verbatim.
        assert_eq!(reloaded.cues[4].translated_text, "انتبه الآن");
        let snaps = mgr.db.list_project_snapshots("p-rev-on").expect("snaps");
        assert!(snaps.iter().any(|s| s.trigger_type == "auto_review"));
    }

    #[test]
    fn estimate_tokens_cost_excludes_locked_cues() {
        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-est",
            vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1000,
                    text: "Locked line".to_string(),
                    translated_text: "مقفل".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "Draft line".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
            ],
        );

        let est_all = mgr.estimate_tokens_cost(&project, &test_config(None));
        assert_eq!(est_all["cues_count"], 1);

        let est_selected = mgr.estimate_tokens_cost(&project, &test_config(Some(vec![1, 2])));
        assert_eq!(est_selected["cues_count"], 1);

        let est_only_locked = mgr.estimate_tokens_cost(&project, &test_config(Some(vec![1])));
        assert_eq!(est_only_locked["cues_count"], 0);
    }

    #[tokio::test]
    async fn start_job_strictly_skips_locked_cues_even_when_selected() {
        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-skip",
            vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1000,
                    text: "Locked line".to_string(),
                    translated_text: "مقفل أصلي".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "Locked second".to_string(),
                    translated_text: "ثانٍ مقفل".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
            ],
        );
        mgr.db.save_project(&project).expect("save project");

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr
            .start_job(project, test_config(Some(vec![1, 2])), ws)
            .await;
        assert_eq!(job.total_cues, 0);
        assert_eq!(job.total_batches, 0);

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let reloaded = mgr.db.get_project("p-skip").expect("get").expect("exists");
        assert_eq!(reloaded.cues[0].translated_text, "مقفل أصلي");
        assert_eq!(reloaded.cues[1].translated_text, "ثانٍ مقفل");
    }

    #[tokio::test]
    async fn condense_cues_skips_locked_and_preserves_ass_tags() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "[{\"id\": 2, \"translation\": \"انتبه أيها القائد!\"}]"
                }
            })))
            .mount(&mock_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-condense",
            vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1000,
                    text: "Locked line".to_string(),
                    translated_text: "نص مقفل لا يُعدّل أبداً".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1000,
                    end_ms: 2500,
                    text: "{\\i1}Watch out Commander!{\\i0}".to_string(),
                    translated_text: "{\\i1}انتبه جيداً أيها القائد العظيم الآن فوراً!{\\i0}".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
            ],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(mock_server.uri());
        cfg.model = "qwen2.5:7b".to_string();

        let res = mgr
            .condense_cues(project, cfg, &[1, 2], 20.0, 42)
            .await
            .expect("condense succeeds");
        assert_eq!(res.skipped_locked_ids, vec![1]);
        assert!(res.failed_ids.is_empty());
        assert_eq!(res.updated.len(), 1);
        assert_eq!(res.updated[0].0, 2);
        assert!(res.updated[0].1.contains("{\\i1}"));
        assert!(res.updated[0].1.contains("انتبه أيها القائد!"));

        let reloaded = mgr.db.get_project("p-condense").expect("get").expect("exists");
        assert_eq!(reloaded.cues[0].translated_text, "نص مقفل لا يُعدّل أبداً");
        assert!(reloaded.cues[1].translated_text.contains("{\\i1}"));
    }

    #[tokio::test]
    async fn condense_cues_only_locked_never_calls_llm() {
        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-condense-locked-only",
            vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "Locked".to_string(),
                translated_text: "مقفل".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            }],
        );
        mgr.db.save_project(&project).expect("save project");

        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        // Unreachable endpoint proves no HTTP call is made
        cfg.endpoint_url = Some("http://127.0.0.1:1".to_string());

        let res = mgr
            .condense_cues(project, cfg, &[1], 20.0, 42)
            .await
            .expect("should return early without calling LLM");
        assert!(res.updated.is_empty());
        assert_eq!(res.skipped_locked_ids, vec![1]);
        assert!(res.failed_ids.is_empty());
    }

    #[tokio::test]
    async fn generate_cue_alternatives_skips_llm_when_locked() {
        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-alt-locked",
            vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                text: "Locked line".to_string(),
                translated_text: "مقفل".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            }],
        );
        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some("http://127.0.0.1:1".to_string());

        let res = mgr
            .generate_cue_alternatives(project, cfg, 1)
            .await
            .expect("locked cue returns cleanly without LLM call");
        assert!(res.locked);
        assert!(res.alternatives.is_empty());
    }

    #[tokio::test]
    async fn generate_cue_alternatives_restores_ass_tags_and_handles_malformed() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "[{\"style\":\"طبيعي\",\"translation\":\"انتبه يا صديقي!\"},{\"style\":\"مختصر\",\"translation\":\"انتبه!\"},{\"style\":\"تعبيري\",\"translation\":\"احذر أيها الرفيق!\"}]"
                }
            })))
            .mount(&mock_server)
            .await;

        let (_dir, mgr) = make_manager();
        let project = test_project(
            "p-alt-ok",
            vec![SubtitleCue {
                id: 2,
                start_ms: 1000,
                end_ms: 2500,
                text: "{\\i1}Watch out my friend!{\\i0}".to_string(),
                translated_text: "{\\i1}انتبه يا صديقي!{\\i0}".to_string(),
                ..Default::default()
            }],
        );
        let mut cfg = test_config(None);
        cfg.provider = ProviderId::Ollama;
        cfg.endpoint_url = Some(mock_server.uri());
        cfg.model = "qwen2.5:7b".to_string();

        let res = mgr
            .generate_cue_alternatives(project, cfg, 2)
            .await
            .expect("alternatives succeed");
        assert!(!res.locked);
        assert_eq!(res.alternatives.len(), 3);
        assert!(res.alternatives.iter().all(|a| a.translation.contains("{\\i1}")));

        // Malformed response returns empty list cleanly
        let bad_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "sorry I cannot help" }
            })))
            .mount(&bad_server)
            .await;

        let project2 = test_project(
            "p-alt-bad",
            vec![SubtitleCue {
                id: 2,
                start_ms: 1000,
                end_ms: 2500,
                text: "Hello world".to_string(),
                ..Default::default()
            }],
        );
        let mut cfg2 = test_config(None);
        cfg2.provider = ProviderId::Ollama;
        cfg2.endpoint_url = Some(bad_server.uri());
        cfg2.model = "qwen2.5:7b".to_string();

        let res2 = mgr
            .generate_cue_alternatives(project2, cfg2, 2)
            .await
            .expect("malformed response returns empty list");
        assert!(res2.alternatives.is_empty());
    }

    #[tokio::test]
    async fn condense_cues_uses_series_bible_and_respects_selected_dialect() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "[{\"id\": 2, \"translation\": \"خلينا نذهب مع كيل!\"}]"
                }
            })))
            .mount(&mock_server)
            .await;

        let (_dir, mgr) = make_manager();
        let bible = subnova_core::SeriesBible {
            id: "sb-condense".to_string(),
            title: "Synthetic Series".to_string(),
            arabic_title: String::new(),
            description: String::new(),
            world_notes: String::new(),
            default_formality: "casual".to_string(),
            characters: vec![subnova_core::CharacterCard {
                id: "ch-kael".to_string(),
                bible_id: "sb-condense".to_string(),
                name: "Kael".to_string(),
                arabic_name: "كايل".to_string(),
                aliases: vec!["كيل".to_string()],
                gender: "male".to_string(),
                pronoun_lock: String::new(),
                speech_register: "casual".to_string(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: true,
                created_at: 0.0,
                updated_at: 0.0,
            }],
            created_at: 0.0,
            updated_at: 0.0,
        };
        mgr.db.create_series_bible(&bible).expect("create bible");

        let mut project = test_project(
            "p-condense-sb",
            vec![SubtitleCue {
                id: 2,
                start_ms: 1000,
                end_ms: 2500,
                text: "Let us go with Kael!".to_string(),
                translated_text: "دعونا نذهب الآن بسرعة مع كيل إلى هناك!".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            }],
        );
        project.series_bible_id = Some(bible.id.clone());
        mgr.db.save_project(&project).expect("save project");

        // MSA config must reject colloquial "خلينا"
        let mut msa_cfg = test_config(None);
        msa_cfg.provider = ProviderId::Ollama;
        msa_cfg.endpoint_url = Some(mock_server.uri());
        msa_cfg.model = "qwen2.5:7b".to_string();
        msa_cfg.target_lang = "Arabic".to_string();

        let msa_res = mgr
            .condense_cues(project.clone(), msa_cfg, &[2], 20.0, 42)
            .await
            .expect("msa condense returns ok");
        assert!(msa_res.updated.is_empty());
        assert_eq!(msa_res.failed_ids, vec![2]);

        // Dialect config must accept colloquial line and normalize alias "كيل" -> "كايل"
        let mut dialect_cfg = test_config(None);
        dialect_cfg.provider = ProviderId::Ollama;
        dialect_cfg.endpoint_url = Some(mock_server.uri());
        dialect_cfg.model = "qwen2.5:7b".to_string();
        dialect_cfg.target_lang = "Arabic".to_string();
        dialect_cfg.custom_instruction = Some("استخدم لهجة عامية".to_string());

        let dialect_res = mgr
            .condense_cues(project, dialect_cfg, &[2], 20.0, 42)
            .await
            .expect("dialect condense returns ok");
        assert!(dialect_res.failed_ids.is_empty());
        assert_eq!(dialect_res.updated.len(), 1);
        assert!(
            dialect_res.updated[0].1.contains("كايل"),
            "expected normalized name كايل, got: {}",
            dialect_res.updated[0].1
        );
        assert!(
            !dialect_res.updated[0].1.contains("كيل"),
            "expected alias كيل to be replaced, got: {}",
            dialect_res.updated[0].1
        );
    }

    #[tokio::test]
    async fn generate_cue_alternatives_uses_series_bible_and_respects_selected_dialect() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    "content": "[{\"style\":\"طبيعي\",\"translation\":\"انتبه يا كيل!\"},{\"style\":\"تعبيري\",\"translation\":\"خلينا نساعد كيل!\"}]"
                }
            })))
            .mount(&mock_server)
            .await;

        let (_dir, mgr) = make_manager();
        let bible = subnova_core::SeriesBible {
            id: "sb-alt".to_string(),
            title: "Synthetic Series".to_string(),
            arabic_title: String::new(),
            description: String::new(),
            world_notes: String::new(),
            default_formality: "casual".to_string(),
            characters: vec![subnova_core::CharacterCard {
                id: "ch-kael-alt".to_string(),
                bible_id: "sb-alt".to_string(),
                name: "Kael".to_string(),
                arabic_name: "كايل".to_string(),
                aliases: vec!["كيل".to_string()],
                gender: "male".to_string(),
                pronoun_lock: String::new(),
                speech_register: "casual".to_string(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: true,
                created_at: 0.0,
                updated_at: 0.0,
            }],
            created_at: 0.0,
            updated_at: 0.0,
        };
        mgr.db.create_series_bible(&bible).expect("create bible");

        let mut project = test_project(
            "p-alt-sb",
            vec![SubtitleCue {
                id: 2,
                start_ms: 1000,
                end_ms: 2500,
                text: "Watch out, Kael!".to_string(),
                translated_text: "انتبه يا كيل!".to_string(),
                ..Default::default()
            }],
        );
        project.series_bible_id = Some(bible.id.clone());

        // MSA config keeps only the MSA alternative and normalizes "كيل" -> "كايل"
        let mut msa_cfg = test_config(None);
        msa_cfg.provider = ProviderId::Ollama;
        msa_cfg.endpoint_url = Some(mock_server.uri());
        msa_cfg.model = "qwen2.5:7b".to_string();
        msa_cfg.target_lang = "Arabic".to_string();

        let msa_res = mgr
            .generate_cue_alternatives(project.clone(), msa_cfg, 2)
            .await
            .expect("msa alternatives succeed");
        assert_eq!(msa_res.alternatives.len(), 1);
        assert_eq!(msa_res.alternatives[0].style, "طبيعي");
        assert!(msa_res.alternatives[0].translation.contains("كايل"));
        assert!(!msa_res.alternatives[0].translation.contains("كيل"));

        // Dialect config keeps both alternatives and normalizes "كيل" -> "كايل" in both
        let mut dialect_cfg = test_config(None);
        dialect_cfg.provider = ProviderId::Ollama;
        dialect_cfg.endpoint_url = Some(mock_server.uri());
        dialect_cfg.model = "qwen2.5:7b".to_string();
        dialect_cfg.target_lang = "Arabic Egyptian".to_string();

        let dialect_res = mgr
            .generate_cue_alternatives(project, dialect_cfg, 2)
            .await
            .expect("dialect alternatives succeed");
        assert_eq!(dialect_res.alternatives.len(), 2);
        for alt in &dialect_res.alternatives {
            assert!(
                alt.translation.contains("كايل"),
                "expected كايل in alternative, got: {}",
                alt.translation
            );
            assert!(
                !alt.translation.contains("كيل"),
                "expected كيل replaced in alternative, got: {}",
                alt.translation
            );
        }
    }

    #[tokio::test]
    async fn start_job_rejects_duplicate_running_or_paused_project() {
        let (_dir, mgr) = make_manager();
        let active_job = TranslationJob {
            id: "active-1".to_string(),
            project_id: "p-dup".to_string(),
            status: JobStatus::Running,
            total_cues: 5,
            completed_cues: 1,
            failed_cues: 0,
            translated_cues: 1,
            skipped_cues: 0,
            untranslated_cues: 0,
            untranslated_cue_ids: Vec::new(),
            current_batch: 1,
            total_batches: 1,
            error_message: None,
            review_summary: None,
            prepass_summary: None,
        };
        mgr.jobs.write().await.insert("active-1".to_string(), active_job);

        let project = test_project(
            "p-dup",
            vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "Hello".to_string(),
                ..Default::default()
            }],
        );
        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let dup_res = mgr.start_job(project.clone(), test_config(None), ws.clone()).await;
        assert_eq!(dup_res.status, JobStatus::Failed);
        assert_eq!(dup_res.error_message.as_deref(), Some(DUPLICATE_JOB_ERROR));
        assert_eq!(mgr.jobs.read().await.len(), 1);
        assert!(mgr.controls.read().await.is_empty());

        if let Some(j) = mgr.jobs.write().await.get_mut("active-1") {
            j.status = JobStatus::Paused;
        }
        let paused_dup = mgr.start_job(project, test_config(None), ws).await;
        assert_eq!(paused_dup.status, JobStatus::Failed);
        assert_eq!(paused_dup.error_message.as_deref(), Some(DUPLICATE_JOB_ERROR));
        assert_eq!(mgr.jobs.read().await.len(), 1);
    }

    #[tokio::test]
    async fn prune_finished_jobs_keeps_active_and_most_recent_40() {
        let (_dir, mgr) = make_manager();
        mgr.jobs.write().await.insert(
            "running-1".to_string(),
            TranslationJob {
                id: "running-1".to_string(),
                project_id: "p-active".to_string(),
                status: JobStatus::Running,
                total_cues: 1,
                completed_cues: 0,
                failed_cues: 0,
                translated_cues: 0,
                skipped_cues: 0,
                untranslated_cues: 0,
                untranslated_cue_ids: Vec::new(),
                current_batch: 0,
                total_batches: 1,
                error_message: None,
                review_summary: None,
                prepass_summary: None,
            },
        );
        mgr.controls.write().await.insert(
            "running-1".to_string(),
            JobControl {
                cancel: CancellationToken::new(),
                paused: Arc::new(RwLock::new(false)),
                resume_notify: Arc::new(Notify::new()),
            },
        );
        mgr.jobs.write().await.insert(
            "paused-1".to_string(),
            TranslationJob {
                id: "paused-1".to_string(),
                project_id: "p-paused".to_string(),
                status: JobStatus::Paused,
                total_cues: 1,
                completed_cues: 0,
                failed_cues: 0,
                translated_cues: 0,
                skipped_cues: 0,
                untranslated_cues: 0,
                untranslated_cue_ids: Vec::new(),
                current_batch: 0,
                total_batches: 1,
                error_message: None,
                review_summary: None,
                prepass_summary: None,
            },
        );

        for i in 0..45 {
            let id = format!("done-{i}");
            let status = match i % 3 {
                0 => JobStatus::Completed,
                1 => JobStatus::Failed,
                _ => JobStatus::Cancelled,
            };
            mgr.jobs.write().await.insert(
                id.clone(),
                TranslationJob {
                    id: id.clone(),
                    project_id: format!("p-{i}"),
                    status,
                    total_cues: 1,
                    completed_cues: 1,
                    failed_cues: 0,
                    translated_cues: 0,
                    skipped_cues: 0,
                    untranslated_cues: 0,
                    untranslated_cue_ids: Vec::new(),
                    current_batch: 1,
                    total_batches: 1,
                    error_message: None,
                    review_summary: None,
                    prepass_summary: None,
                },
            );
            mgr.controls.write().await.insert(
                id.clone(),
                JobControl {
                    cancel: CancellationToken::new(),
                    paused: Arc::new(RwLock::new(false)),
                    resume_notify: Arc::new(Notify::new()),
                },
            );
            mgr.record_finished_job(&id).await;
        }

        mgr.prune_finished_jobs(MAX_RETAINED_FINISHED_JOBS).await;

        let jobs = mgr.jobs.read().await;
        let controls = mgr.controls.read().await;
        assert_eq!(jobs.len(), 42);
        assert!(jobs.contains_key("running-1"));
        assert!(controls.contains_key("running-1"));
        assert!(jobs.contains_key("paused-1"));
        for i in 0..5 {
            assert!(!jobs.contains_key(&format!("done-{i}")));
            assert!(!controls.contains_key(&format!("done-{i}")));
        }
        for i in 5..45 {
            assert!(jobs.contains_key(&format!("done-{i}")));
        }
    }
}

#[cfg(test)]
mod parallel_wave_tests {
    use super::*;
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    struct ArabicByText;

    impl Respond for ArabicByText {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let user = body["messages"]
                .as_array()
                .and_then(|m| m.iter().rev().find(|x| x["role"] == "user"))
                .and_then(|m| m["content"].as_str())
                .unwrap_or("")
                .to_string();
            let mut items = Vec::new();
            for line in user.lines() {
                let Some(rest) = line.trim().strip_prefix('[') else {
                    continue;
                };
                let Some((id, text)) = rest.split_once("] ") else {
                    continue;
                };
                let Ok(id) = id.parse::<i64>() else {
                    continue;
                };
                let tr = if text.contains("Line A") {
                    "السطر الأول"
                } else {
                    "السطر الثاني"
                };
                items.push(serde_json::json!({ "id": id, "translation": tr }));
            }
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": serde_json::Value::Array(items).to_string() },
                    "finish_reason": "stop"
                }]
            }))
        }
    }

    fn cue(id: i64, text: &str) -> SubtitleCue {
        SubtitleCue {
            id,
            start_ms: id * 2000,
            end_ms: id * 2000 + 1500,
            text: text.to_string(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn cross_ordered_duplicate_cues_in_parallel_wave_do_not_deadlock_or_duplicate_calls() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("wave.sqlite3")).expect("open db");
        let app_cfg = AppConfig::for_test(dir.path(), None);
        let vault = SecretVault::new(dir.path().join("vault.json"));
        let cache = SessionTranslationCache::new(db.clone());
        let mgr = TranslationQueueManager::new(db, app_cfg, vault, cache);

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ArabicByText)
            .mount(&server)
            .await;

        let project = Project {
            id: "wave-proj".to_string(),
            name: "wave".to_string(),
            work_id: None,
            series_bible_id: None,
            media_path: None,
            media_filename: None,
            media_duration_sec: None,
            source_dir: None,
            original_filename: None,
            raw_ass_header: None,
            source_lang: "English".to_string(),
            target_lang: "Arabic".to_string(),
            style_preset: "modern_standard_arabic".to_string(),
            created_at: 1.0,
            updated_at: 1.0,
            cues: vec![
                cue(1, "Line A"),
                cue(2, "Line B"),
                cue(3, "Line B"),
                cue(4, "Line A"),
            ],
            glossary: vec![],
            speaker_map: Default::default(),
        };
        mgr.db.create_project(&project).expect("create project");

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", server.uri()),
            "model": "qwen2.5-7b",
            "batch_size": 2,
            "batch_size_explicit": true,
            "force_prev_ctx": true,
            "translation_preset": "custom",
            "concurrency": 2,
            "smooth_pc_mode": false,
            "context_prev_count": 0,
            "context_next_count": 0,
            "use_translation_cache": true,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let ws: WsBroadcastFn = Arc::new(|_: &str, _: serde_json::Value| {});
        mgr.start_job(project, cfg, ws).await;

        let finished = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while mgr.is_session_running("wave-proj").await {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "parallel wave deadlocked");

        let saved = mgr
            .db
            .get_project("wave-proj")
            .expect("get project")
            .expect("project exists");
        let tr: Vec<&str> = saved.cues.iter().map(|c| c.translated_text.as_str()).collect();
        assert_eq!(tr, ["السطر الأول", "السطر الثاني", "السطر الثاني", "السطر الأول"]);

        let requests = server.received_requests().await.unwrap_or_default();
        for needle in ["Line A", "Line B"] {
            let hits = requests
                .iter()
                .filter(|r| String::from_utf8_lossy(&r.body).contains(needle))
                .count();
            assert!(hits <= 1, "{needle} translated {hits} times");
        }
    }

    fn make_test_mgr(dir: &TempDir) -> TranslationQueueManager {
        let db = Database::open(&dir.path().join("test.sqlite3")).expect("open db");
        let app_cfg = AppConfig::for_test(dir.path(), None);
        let vault = SecretVault::new(dir.path().join("vault.json"));
        let cache = SessionTranslationCache::new(db.clone());
        TranslationQueueManager::new(db, app_cfg, vault, cache)
    }

    fn make_test_project(id: &str, cues: Vec<SubtitleCue>) -> Project {
        Project {
            id: id.to_string(),
            name: id.to_string(),
            work_id: None,
            series_bible_id: None,
            media_path: None,
            media_filename: None,
            media_duration_sec: None,
            source_dir: None,
            original_filename: None,
            raw_ass_header: None,
            source_lang: "English".to_string(),
            target_lang: "Arabic".to_string(),
            style_preset: "modern_standard_arabic".to_string(),
            created_at: 1.0,
            updated_at: 1.0,
            cues,
            glossary: vec![],
            speaker_map: Default::default(),
        }
    }

    #[tokio::test]
    async fn start_job_fails_immediately_for_cloud_provider_without_api_key() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);
        let project = make_test_project("no-key-proj", vec![cue(1, "Hello"), cue(2, "World")]);
        mgr.db.create_project(&project).expect("create project");

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "openai",
            "model": "gpt-4o-mini",
            "batch_size": 2,
            "batch_size_explicit": true
        }))
        .expect("config");

        let events = Arc::new(tokio::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let events_clone = events.clone();
        let ws: WsBroadcastFn = Arc::new(move |_event: &str, payload: serde_json::Value| {
            if let Ok(mut guard) = events_clone.try_lock() {
                guard.push(payload);
            }
        });

        let job = mgr.start_job(project, cfg, ws).await;
        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.total_cues, 2);
        assert_eq!(job.failed_cues, 2);
        assert_eq!(job.untranslated_cues, 2);
        assert_eq!(job.total_batches, 1);
        assert!(job.error_message.as_deref().unwrap_or("").contains("Missing API key"));
        assert!(!mgr.controls.read().await.contains_key(&job.id));
        assert!(mgr.jobs.read().await.contains_key(&job.id));

        let ev = events.lock().await;
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0]["status"], "failed");
        assert_eq!(ev[0]["total"], 2);
        assert_eq!(ev[0]["completed"], 0);
        assert_eq!(ev[0]["failed_cues"], 2);
        assert_eq!(ev[0]["translated_cues"], 0);
        assert_eq!(ev[0]["skipped_cues"], 0);
        assert_eq!(ev[0]["untranslated_cues"], 2);
        assert_eq!(ev[0]["current_batch"], 0);
        assert_eq!(ev[0]["total_batches"], 1);
    }

    #[tokio::test]
    async fn process_batch_propagates_auth_and_invalid_endpoint_as_fatal_job_errors() {
        for (provider, endpoint, expected_sub) in [
            ("openai", "http://169.254.169.254/latest", "blocked"),
            ("lmstudio", "http://127.0.0.1:1/v1", "401"),
        ] {
            let dir = TempDir::new().expect("tempdir");
            let mgr = make_test_mgr(&dir);
            let server = MockServer::start().await;
            let ep = if provider == "lmstudio" {
                Mock::given(method("POST"))
                    .and(path("/v1/chat/completions"))
                    .respond_with(ResponseTemplate::new(401).set_body_string("unauthorized"))
                    .mount(&server)
                    .await;
                format!("{}/v1", server.uri())
            } else {
                endpoint.to_string()
            };

            let project = make_test_project(&format!("fatal-{provider}"), vec![cue(1, "Hi")]);
            mgr.db.create_project(&project).expect("create project");

            let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
                "provider": provider,
                "endpoint_url": ep,
                "api_key": "dummy-key",
                "model": "test-model",
                "batch_size": 1,
                "batch_size_explicit": true,
                "translation_preset": "custom",
                "use_translation_cache": false
            }))
            .expect("config");

            let events = Arc::new(tokio::sync::Mutex::new(Vec::<serde_json::Value>::new()));
            let events_clone = events.clone();
            let ws: WsBroadcastFn = Arc::new(move |_event: &str, payload: serde_json::Value| {
                if let Ok(mut guard) = events_clone.try_lock() {
                    guard.push(payload);
                }
            });

            let job = mgr.start_job(project, cfg, ws).await;
            let finished = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while mgr.is_session_running(&format!("fatal-{provider}")).await {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await;
            assert!(finished.is_ok(), "job did not finish for {provider}");

            let saved = mgr
                .jobs
                .read()
                .await
                .get(&job.id)
                .cloned()
                .expect("job recorded");
            assert_eq!(saved.status, JobStatus::Failed, "expected failed for {provider}");
            assert!(
                saved
                    .error_message
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&expected_sub.to_ascii_lowercase()),
                "unexpected error for {provider}: {:?}",
                saved.error_message
            );
        }
    }

    #[tokio::test]
    async fn fail_job_emits_all_progress_fields() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);
        let job_id = "fail-payload-job";
        mgr.jobs.write().await.insert(
            job_id.to_string(),
            TranslationJob {
                id: job_id.to_string(),
                project_id: "proj-1".to_string(),
                status: JobStatus::Running,
                total_cues: 10,
                completed_cues: 4,
                failed_cues: 0,
                translated_cues: 3,
                skipped_cues: 1,
                untranslated_cues: 0,
                untranslated_cue_ids: vec![5, 6],
                current_batch: 2,
                total_batches: 5,
                error_message: None,
                review_summary: None,
                prepass_summary: None,
            },
        );

        let events = Arc::new(tokio::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let events_clone = events.clone();
        let ws: WsBroadcastFn = Arc::new(move |_event: &str, payload: serde_json::Value| {
            if let Ok(mut guard) = events_clone.try_lock() {
                guard.push(payload);
            }
        });

        mgr.fail_job(job_id, "proj-1", "boom", &ws).await;

        let ev = events.lock().await;
        assert_eq!(ev.len(), 1);
        let p = &ev[0];
        assert_eq!(p["status"], "failed");
        assert_eq!(p["message"], "boom");
        assert_eq!(p["total"], 10);
        assert_eq!(p["completed"], 4);
        assert_eq!(p["translated_cues"], 3);
        assert_eq!(p["skipped_cues"], 1);
        assert_eq!(p["untranslated_cues"], 6);
        assert_eq!(p["failed_cues"], 6);
        assert_eq!(p["untranslated_cue_ids"], serde_json::json!([5, 6]));
        assert_eq!(p["current_batch"], 2);
        assert_eq!(p["total_batches"], 5);
    }

    #[tokio::test]
    async fn run_job_preserves_batch1_progress_when_batch2_hits_connection_error() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        // One-shot loopback HTTP server: serves Batch 1 with 200 OK, then closes the
        // listener so Batch 2 deterministically fails with AiError::ConnectionFailed.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let endpoint = format!("http://{addr}/v1");
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                let body = r#"{"choices":[{"message":{"content":"[{\"id\":1,\"translation\":\"السطر الأول\"},{\"id\":2,\"translation\":\"السطر الثاني\"}]"},"finish_reason":"stop"}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.flush().await;
            }
            // Drop listener immediately so Batch 2 gets connection refused.
        });

        let project = make_test_project(
            "partial-fail-proj",
            vec![
                cue(1, "Line A"),
                cue(2, "Line B"),
                cue(3, "Line C"),
                cue(4, "Line D"),
            ],
        );
        mgr.db.create_project(&project).expect("create project");

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": endpoint,
            "model": "qwen2.5-7b",
            "batch_size": 2,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "concurrency": 1,
            "smooth_pc_mode": false,
            "context_prev_count": 0,
            "context_next_count": 0,
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let events = Arc::new(tokio::sync::Mutex::new(Vec::<(String, serde_json::Value)>::new()));
        let events_clone = events.clone();
        let ws: WsBroadcastFn = Arc::new(move |event: &str, payload: serde_json::Value| {
            if let Ok(mut guard) = events_clone.try_lock() {
                guard.push((event.to_string(), payload));
            }
        });

        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("partial-fail-proj").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let ev = events.lock().await;
        let running_ev = ev
            .iter()
            .find(|(name, p)| name == "translation_progress" && p["status"] == "running")
            .map(|(_, p)| p)
            .expect("expected running translation_progress event");
        assert_eq!(running_ev["translated_cues"], 2);
        assert_eq!(running_ev["skipped_cues"], 0);
        assert_eq!(running_ev["untranslated_cues"], 2);
        assert_eq!(running_ev["current_batch"], 1);

        let failed_ev = ev
            .iter()
            .rev()
            .find(|(name, p)| name == "translation_progress" && p["status"] == "failed")
            .map(|(_, p)| p)
            .expect("expected failed translation_progress event");
        assert_eq!(failed_ev["completed"], 2);
        assert_eq!(failed_ev["translated_cues"], 2);
        assert_eq!(failed_ev["current_batch"], 1);
        assert_eq!(failed_ev["total_batches"], 2);
        assert_eq!(failed_ev["untranslated_cues"], 2);
        assert_eq!(failed_ev["untranslated_cue_ids"], serde_json::json!([3, 4]));

        let saved = mgr
            .jobs
            .read()
            .await
            .get(&job.id)
            .cloned()
            .expect("saved job");
        assert_eq!(saved.status, JobStatus::Failed);
        assert_eq!(saved.completed_cues, 2);
        assert_eq!(saved.translated_cues, 2);
        assert_eq!(saved.current_batch, 1);
        assert_eq!(saved.untranslated_cues, 2);
        assert_eq!(saved.untranslated_cue_ids, vec![3, 4]);
    }

    #[tokio::test]
    async fn isolated_retry_sends_surrounding_context_and_flags_persistent_failure() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        let mut c1 = cue(1, "We must move quickly.");
        c1.speaker = Some("Alice".to_string());
        let mut c2 = cue(2, "Wait for me!");
        c2.speaker = Some("Bob".to_string());
        let mut c3 = cue(3, "Hurry up!");
        c3.speaker = Some("Alice".to_string());

        let project = make_test_project("iso-retry-ctx", vec![c1.clone(), c2.clone(), c3.clone()]);
        mgr.db.create_project(&project).expect("create project");

        // Verify collect_isolated_retry_context directly returns non-empty prev and next cues
        let mut cues_map = HashMap::new();
        let mut c1_tr = c1.clone();
        c1_tr.translated_text = "يجب أن نتحرك بسرعة.".to_string();
        cues_map.insert(1, c1_tr);
        cues_map.insert(2, c2.clone());
        cues_map.insert(3, c3.clone());
        let (prev_ctx, next_ctx) =
            collect_isolated_retry_context(&project.cues, &cues_map, 2, 2, 1);
        assert_eq!(prev_ctx.len(), 1);
        assert_eq!(prev_ctx[0].id, 1);
        assert_eq!(prev_ctx[0].speaker.as_deref(), Some("Alice"));
        assert_eq!(prev_ctx[0].translated_text, "يجب أن نتحرك بسرعة.");
        assert_eq!(next_ctx.len(), 1);
        assert_eq!(next_ctx[0].id, 3);
        assert_eq!(next_ctx[0].speaker.as_deref(), Some("Alice"));

        // End-to-end job test: cue 2 returns colloquial dialect in both initial batch and isolated retry.
        // It must be persisted with review_status == CueReviewStatus::Flagged in SQLite,
        // and the captured retry request must contain the cue text and surrounding context if rendered.
        let server = MockServer::start().await;
        let captured = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let captured_clone = captured.clone();
        let call_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let call_idx_clone = call_idx.clone();

        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(move |req: &wiremock::Request| {
                let body = String::from_utf8_lossy(&req.body).into_owned();
                if let Ok(mut g) = captured_clone.try_lock() {
                    g.push(body);
                }
                let n = call_idx_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let content = if n == 0 {
                    r#"[{"id":1,"translation":"يجب أن نتحرك بسرعة."},{"id":2,"translation":"ليش تتأخر؟"},{"id":3,"translation":"أسرع!"}]"#
                } else {
                    r#"[{"id":2,"translation":"ليش تتأخر؟"}]"#
                };
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "choices": [{"message": {"content": content}}]
                }))
            })
            .mount(&server)
            .await;

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", server.uri()),
            "model": "test-model",
            "target_lang": "Arabic",
            "batch_size": 3,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "context_prev_count": 2,
            "context_next_count": 1,
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("iso-retry-ctx").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let saved = mgr.jobs.read().await.get(&job.id).cloned().expect("job");
        assert_eq!(saved.status, JobStatus::Completed);
        assert_eq!(saved.untranslated_cue_ids, vec![2]);

        let reqs = captured.lock().await;
        assert!(reqs.len() >= 2, "expected initial batch + isolated retry call");
        let retry_body = &reqs[1];
        assert!(
            retry_body.contains("We must move quickly."),
            "isolated retry prompt must include prev_ctx text: {retry_body}"
        );
        assert!(
            retry_body.contains("Hurry up!"),
            "isolated retry prompt must include next_ctx text: {retry_body}"
        );

        let reloaded = mgr
            .db
            .get_project("iso-retry-ctx")
            .expect("get project")
            .expect("project exists");
        let r1 = reloaded.cues.iter().find(|c| c.id == 1).expect("cue 1");
        let r2 = reloaded.cues.iter().find(|c| c.id == 2).expect("cue 2");
        let r3 = reloaded.cues.iter().find(|c| c.id == 3).expect("cue 3");
        assert_eq!(r1.review_status, CueReviewStatus::Draft);
        assert_eq!(r2.review_status, CueReviewStatus::Flagged);
        // Existing Arabic draft with colloquial dialect is preserved while flagged
        assert_eq!(r2.translated_text, "ليش تتأخر؟");
        assert_eq!(r3.review_status, CueReviewStatus::Draft);
    }

    #[tokio::test]
    async fn isolated_retry_missing_approved_name_recovers_pronoun_only_and_flags_unresolved() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        let mut project = make_test_project(
            "iso-retry-missing-name",
            vec![
                cue(1, "We need help."),
                cue(2, "Tell Kael to hurry."),
                cue(3, "Help Kael now!"),
                cue(4, "Move!"),
            ],
        );
        project.glossary = vec![subnova_core::GlossaryEntry {
            term: "Kael".to_string(),
            target: "كايل".to_string(),
            category: Some("character".to_string()),
            aliases: vec!["كيل".to_string()],
            ..Default::default()
        }];
        mgr.db.create_project(&project).expect("create project");

        let server = MockServer::start().await;
        let captured = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let captured_clone = captured.clone();
        let call_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let call_idx_clone = call_idx.clone();

        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(move |req: &wiremock::Request| {
                let body = String::from_utf8_lossy(&req.body).into_owned();
                if let Ok(mut g) = captured_clone.try_lock() {
                    g.push(body);
                }
                let n = call_idx_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let content = match n {
                    // Initial batch: cue 2 uses pronoun-only, cue 3 uses wrong transliteration without pronoun
                    0 => r#"[{"id":1,"translation":"نحتاج إلى المساعدة."},{"id":2,"translation":"أخبره أن يسرع."},{"id":3,"translation":"ساعد كاييل الآن!"},{"id":4,"translation":"تحرك!"}]"#,
                    // Retry cue 2: keeps natural pronoun-only rendering -> passes after retry!
                    1 => r#"[{"id":2,"translation":"أخبره أن يسرع."}]"#,
                    // Retry cue 3: still omits approved name and has no pronoun -> flagged!
                    _ => r#"[{"id":3,"translation":"ساعد كاييل الآن!"}]"#,
                };
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "choices": [{"message": {"content": content}}]
                }))
            })
            .mount(&server)
            .await;

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", server.uri()),
            "model": "test-model",
            "target_lang": "Arabic",
            "batch_size": 4,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "context_prev_count": 2,
            "context_next_count": 1,
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("iso-retry-missing-name").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let saved = mgr.jobs.read().await.get(&job.id).cloned().expect("job");
        assert_eq!(saved.status, JobStatus::Completed);
        assert_eq!(saved.untranslated_cue_ids, vec![3]);

        // Initial batch + 1 retry for cue 2 + 1 retry for cue 3 = 3 calls
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 3, "expected 1 initial batch + 2 single-cue retries");
        assert!(reqs[1].contains("We need help."), "cue 2 retry must include prev context");
        assert!(reqs[1].contains("كايل"), "cue 2 retry must include glossary target");
        assert!(reqs[2].contains("Move!"), "cue 3 retry must include next context");

        let reloaded = mgr
            .db
            .get_project("iso-retry-missing-name")
            .expect("get project")
            .expect("project exists");
        let r2 = reloaded.cues.iter().find(|c| c.id == 2).expect("cue 2");
        let r3 = reloaded.cues.iter().find(|c| c.id == 3).expect("cue 3");
        assert_eq!(r2.review_status, CueReviewStatus::Draft);
        assert_eq!(r2.translated_text, "أخبره أن يسرع.");
        assert_eq!(r3.review_status, CueReviewStatus::Flagged);
        assert_eq!(r3.translated_text, "ساعد كاييل الآن!");
    }

    #[tokio::test]
    async fn isolated_retry_slash_alternative_retries_once_recovers_or_flags() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        let project = make_test_project(
            "iso-retry-slash",
            vec![
                cue(1, "Stop right there!"),
                cue(2, "Wait for me!"),
                cue(3, "Okay."),
            ],
        );
        mgr.db.create_project(&project).expect("create project");

        let server = MockServer::start().await;
        let call_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let call_idx_clone = call_idx.clone();

        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(move |_req: &wiremock::Request| {
                let n = call_idx_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let content = match n {
                    // Initial batch: cue 1 and cue 2 both have slash alternatives
                    0 => r#"[{"id":1,"translation":"توقف/توقفي هناك!"},{"id":2,"translation":"انتظر/انتظري قليلاً!"},{"id":3,"translation":"حسناً."}]"#,
                    // Retry cue 1: resolved cleanly
                    1 => r#"[{"id":1,"translation":"توقف هناك!"}]"#,
                    // Retry cue 2: still outputs slash alternative -> flagged
                    _ => r#"[{"id":2,"translation":"انتظر/انتظري قليلاً!"}]"#,
                };
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "choices": [{"message": {"content": content}}]
                }))
            })
            .mount(&server)
            .await;

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", server.uri()),
            "model": "test-model",
            "target_lang": "Arabic",
            "batch_size": 3,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("iso-retry-slash").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let saved = mgr.jobs.read().await.get(&job.id).cloned().expect("job");
        assert_eq!(saved.status, JobStatus::Completed);
        assert_eq!(saved.untranslated_cue_ids, vec![2]);
        assert_eq!(call_idx.load(std::sync::atomic::Ordering::SeqCst), 3);

        let reloaded = mgr
            .db
            .get_project("iso-retry-slash")
            .expect("get project")
            .expect("project exists");
        let r1 = reloaded.cues.iter().find(|c| c.id == 1).expect("cue 1");
        let r2 = reloaded.cues.iter().find(|c| c.id == 2).expect("cue 2");
        let r3 = reloaded.cues.iter().find(|c| c.id == 3).expect("cue 3");
        assert_eq!(r1.review_status, CueReviewStatus::Draft);
        assert_eq!(r1.translated_text, "توقف هناك!");
        assert_eq!(r2.review_status, CueReviewStatus::Flagged);
        assert_eq!(r2.translated_text, "انتظر/انتظري قليلاً!");
        assert_eq!(r3.review_status, CueReviewStatus::Draft);
    }

    #[tokio::test]
    async fn run_job_second_pass_review_flagged_only_reviews_only_flagged_cues() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        let project = make_test_project(
            "rev-flagged-only",
            vec![cue(1, "Hello there."), cue(2, "Stop right now!")],
        );
        mgr.db.create_project(&project).expect("create project");

        let pass1_server = MockServer::start().await;
        let pass1_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pass1_calls_clone = pass1_calls.clone();
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(move |_req: &wiremock::Request| {
                let n = pass1_calls_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let content = if n == 0 {
                    r#"[{"id":1,"translation":"مرحباً بك."},{"id":2,"translation":"توقف/توقفي الآن!"}]"#
                } else {
                    // Isolated retry still emits slash alternative -> cue 2 gets Flagged
                    r#"[{"id":2,"translation":"توقف/توقفي الآن!"}]"#
                };
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "choices": [{"message": {"content": content}}]
                }))
            })
            .mount(&pass1_server)
            .await;

        let review_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": {
                    // Reviewer attempts to patch both cue 1 (not flagged -> must be rejected) and cue 2 (flagged -> applied)
                    "content": "[{\"id\": 1, \"translation\": \"تعديل غير مصرح\", \"reason\": \"meaning\"},{\"id\": 2, \"translation\": \"توقف الآن!\", \"reason\": \"grammar\"}]"
                }
            })))
            .expect(1)
            .mount(&review_server)
            .await;

        let mut cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", pass1_server.uri()),
            "model": "draft-model",
            "target_lang": "Arabic",
            "batch_size": 2,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");
        assert!(!cfg.second_pass_review.enabled);
        assert!(!cfg.second_pass_review.flagged_only);
        cfg.second_pass_review = subnova_core::SecondPassReviewConfig {
            enabled: true,
            chunk_size: 25,
            flagged_only: true,
            model_override: Some(subnova_core::ReviewModelOverride {
                provider: Some(ProviderId::Ollama),
                model: Some("reviewer:26b".to_string()),
                endpoint_url: Some(review_server.uri()),
                ..Default::default()
            }),
        };

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("rev-flagged-only").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let saved = mgr.jobs.read().await.get(&job.id).cloned().expect("job");
        assert_eq!(saved.status, JobStatus::Completed);
        let summary = saved.review_summary.expect("review summary");
        assert!(summary.enabled);
        assert_eq!(summary.reviewed_cues, 1, "only the flagged cue should be reviewed");
        assert_eq!(summary.patched_cues, 1);
        assert_eq!(summary.rejected_patches, 1, "patch for non-flagged cue 1 must be rejected");

        let reloaded = mgr
            .db
            .get_project("rev-flagged-only")
            .expect("db")
            .expect("proj");
        assert_eq!(reloaded.cues[0].translated_text, "مرحباً بك.");
        assert_eq!(reloaded.cues[1].translated_text, "توقف الآن!");
    }

    #[tokio::test]
    async fn run_job_second_pass_review_flagged_only_skips_when_no_cues_flagged() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        let project = make_test_project("rev-flagged-none", vec![cue(1, "Hello there.")]);
        mgr.db.create_project(&project).expect("create project");

        let pass1_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{"message": {"content": r#"[{"id":1,"translation":"مرحباً بك."}]"#}}]
            })))
            .mount(&pass1_server)
            .await;

        let review_server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/chat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "message": { "content": "[]" }
            })))
            .expect(0)
            .mount(&review_server)
            .await;

        let mut cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", pass1_server.uri()),
            "model": "draft-model",
            "target_lang": "Arabic",
            "batch_size": 2,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");
        cfg.second_pass_review = subnova_core::SecondPassReviewConfig {
            enabled: true,
            chunk_size: 25,
            flagged_only: true,
            model_override: Some(subnova_core::ReviewModelOverride {
                provider: Some(ProviderId::Ollama),
                model: Some("reviewer:26b".to_string()),
                endpoint_url: Some(review_server.uri()),
                ..Default::default()
            }),
        };

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("rev-flagged-none").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let saved = mgr.jobs.read().await.get(&job.id).cloned().expect("job");
        assert_eq!(saved.status, JobStatus::Completed);
        let summary = saved.review_summary.expect("review summary");
        assert_eq!(summary.reviewed_cues, 0);
        assert_eq!(summary.chunks_total, 0);
        assert_eq!(summary.patched_cues, 0);
    }

    #[tokio::test]
    async fn plain_colon_prefix_strips_known_actor_and_retries_then_flags_unknown_without_deleting() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);

        let mut project = make_test_project(
            "plain-colon-prefix-e2e",
            vec![
                cue(1, "I know!"),
                cue(2, "Who are you?"),
                cue(3, "There is only one thing, we won't give up."),
            ],
        );
        project.glossary = vec![subnova_core::GlossaryEntry {
            term: "Eren".to_string(),
            target: "إيرين".to_string(),
            category: Some("character".to_string()),
            ..Default::default()
        }];
        mgr.db.create_project(&project).expect("create project");

        let server = MockServer::start().await;
        let call_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let call_idx_clone = call_idx.clone();

        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(move |_req: &wiremock::Request| {
                let n = call_idx_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let content = if n == 0 {
                    r#"[{"id":1,"translation":"إيرين: أعلم!"},{"id":2,"translation":"رجل غريب: من أنت؟"},{"id":3,"translation":"هناك أمر واحد فقط: لن نستسلم."}]"#
                } else {
                    // Retry cue 2 still returns unknown 2-word prefix -> must be flagged, never deleted
                    r#"[{"id":2,"translation":"رجل غريب: من أنت؟"}]"#
                };
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "choices": [{"message": {"content": content}}]
                }))
            })
            .mount(&server)
            .await;

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", server.uri()),
            "model": "test-model",
            "target_lang": "Arabic",
            "batch_size": 3,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("plain-colon-prefix-e2e").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");

        let saved = mgr.jobs.read().await.get(&job.id).cloned().expect("job");
        assert_eq!(saved.status, JobStatus::Completed);
        assert_eq!(saved.untranslated_cue_ids, vec![2]);
        // Only cue 2 retried once (1 initial batch + 1 retry = 2 calls)
        assert_eq!(call_idx.load(std::sync::atomic::Ordering::SeqCst), 2);

        let reloaded = mgr
            .db
            .get_project("plain-colon-prefix-e2e")
            .expect("get project")
            .expect("project exists");
        let r1 = reloaded.cues.iter().find(|c| c.id == 1).expect("cue 1");
        let r2 = reloaded.cues.iter().find(|c| c.id == 2).expect("cue 2");
        let r3 = reloaded.cues.iter().find(|c| c.id == 3).expect("cue 3");
        // Cue 1: known actor "إيرين:" stripped cleanly
        assert_eq!(r1.review_status, CueReviewStatus::Draft);
        assert_eq!(r1.translated_text, "أعلم!");
        // Cue 2: unknown 2-word prefix retried once, flagged, and NEVER deleted
        assert_eq!(r2.review_status, CueReviewStatus::Flagged);
        assert_eq!(r2.translated_text, "رجل غريب: من أنت؟");
        // Cue 3: real Arabic line with a colon stays unchanged
        assert_eq!(r3.review_status, CueReviewStatus::Draft);
        assert_eq!(r3.translated_text, "هناك أمر واحد فقط: لن نستسلم.");
    }

    #[tokio::test]
    async fn gender_mismatch_isolated_retry_retains_unrecovered_text_and_flags_cue() {
        let dir = TempDir::new().expect("tempdir");
        let mgr = make_test_mgr(&dir);
        let project = make_test_project(
            "gender-mismatch-retry-e2e",
            vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 1000,
                    end_ms: 3500,
                    text: "Listen carefully!".to_string(),
                    addressee: Some("Eren".to_string()),
                    addressee_gender: Some(subnova_core::GenderLabel::Male),
                    label_source: Some(LabelSource::Manual),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 4000,
                    end_ms: 6500,
                    text: "I am sorry.".to_string(),
                    classified_speaker: Some("Mikasa".to_string()),
                    speaker_gender: Some(subnova_core::GenderLabel::Female),
                    label_source: Some(LabelSource::Manual),
                    ..Default::default()
                },
            ],
        );
        mgr.db.create_project(&project).expect("create project");

        let server = MockServer::start().await;
        let call_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let saw_correction_directive = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let call_idx_clone = call_idx.clone();
        let saw_dir_clone = saw_correction_directive.clone();

        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(move |req: &wiremock::Request| {
                let n = call_idx_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let body = String::from_utf8_lossy(&req.body);
                if body.contains("GENDER CORRECTION REQUIRED") {
                    saw_dir_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let content = match n {
                    // Initial batch: cue 1 addresses male with feminine "اسمعي", cue 2 female speaker says masculine "أنا آسف"
                    0 => r#"[{"id":1,"translation":"اسمعي جيداً!"},{"id":2,"translation":"أنا آسف."}]"#,
                    // Isolated retry for cue 1: recovers cleanly to masculine "اسمع جيداً!"
                    1 if body.contains("Listen carefully!") => {
                        r#"[{"id":1,"translation":"اسمع جيداً!"}]"#
                    }
                    // Isolated retry for cue 2: fails to recover -> stays "أنا آسف." and must be retained + Flagged
                    _ => r#"[{"id":2,"translation":"أنا آسف."}]"#,
                };
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "choices": [{"message": {"content": content}}]
                }))
            })
            .mount(&server)
            .await;

        let cfg: TranslationConfig = serde_json::from_value(serde_json::json!({
            "provider": "lmstudio",
            "endpoint_url": format!("{}/v1", server.uri()),
            "model": "test-model",
            "target_lang": "Arabic",
            "batch_size": 2,
            "batch_size_explicit": true,
            "translation_preset": "custom",
            "use_translation_cache": false,
            "bidi_rlm_anchor": false
        }))
        .expect("config");

        let ws: WsBroadcastFn = Arc::new(|_, _| {});
        let _job = mgr.start_job(project, cfg, ws).await;
        let finished = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while mgr.is_session_running("gender-mismatch-retry-e2e").await {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(finished.is_ok(), "job did not finish in time");
        assert!(
            saw_correction_directive.load(std::sync::atomic::Ordering::SeqCst),
            "isolated retry must inject GENDER CORRECTION REQUIRED directive"
        );

        let reloaded = mgr
            .db
            .get_project("gender-mismatch-retry-e2e")
            .expect("get project")
            .expect("project exists");
        let r1 = reloaded.cues.iter().find(|c| c.id == 1).expect("cue 1");
        let r2 = reloaded.cues.iter().find(|c| c.id == 2).expect("cue 2");
        assert_eq!(r1.translated_text, "اسمع جيداً!");
        assert_eq!(r1.review_status, CueReviewStatus::Draft);
        assert_eq!(r2.translated_text, "أنا آسف.");
        assert_eq!(r2.review_status, CueReviewStatus::Flagged);
    }
}
