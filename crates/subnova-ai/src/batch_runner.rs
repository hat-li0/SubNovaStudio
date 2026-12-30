use crate::cloud::{resolve_api_key, ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use crate::gemma4_profile::{
    build_gemma4_system_prompt_for_config, build_gemma4_user_prompt_with_next,
    parse_gemma4_numbered_response, should_use_gemma4_profile,
};
use crate::json_repairer::repair_and_parse_translations;
use crate::local::LocalAIAdapter;
use crate::prompt_builder::{
    apply_preset_and_model_defaults, build_system_prompt, build_user_prompt,
    enrich_cues_with_speaker_context, is_local_provider, make_cue_dedup_actor_key,
    match_batch_glossary, merge_series_bible_into_glossary,
};
use crate::review_pass::SecondPassReviewEngine;
use crate::speaker_classifier::SpeakerClassifierEngine;
use crate::translategemma_profile::{
    build_translategemma_user_prompt_with_context, parse_translategemma_response,
    should_use_translategemma_fast_profile,
};
use crate::translation_queue::WsBroadcastFn;
use crate::glossary_normalizer::normalize_glossary_terms;
use crate::verifier::{
    build_gender_correction_directive, collect_known_actor_names,
    detect_untranslated_reason_for_cue, is_dialect_selected, postprocess_translation_for_lang,
    UntranslatedReason,
};
use crate::{AiError, AiResult};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use subnova_core::{
    compile_work_context, get_clean_stem, now_unix_secs, resolve_unique_output_path,
    sanitize_upload_filename, AppConfig, BatchEpisodeStatus, BatchFileType, BatchJob,
    BatchJobStatus, BatchOutputMode, BatchSubFormat, CueReviewStatus, GlossaryEntry, ProviderId,
    SeasonQueueStatus, SecretVault, SeriesBible, SeriesTmEntry, SubtitleCue, TranslationConfig,
};
use subnova_db::Database;
use subnova_media::extractor::extract_subtitle_track;
use subnova_media::muxer::soft_mux;
use subnova_subtitles::formatting::{
    extract_clean_dialogue, is_non_translatable_cue_for_lang, normalize_stutter, FormatMetadata,
};
use subnova_subtitles::qa_linter::{
    auto_fix_all_for_lang, lint_cues_for_langs, sequence_similarity, summarize_qa_warnings,
};
use subnova_subtitles::{
    decode_subtitle_bytes, parse_subtitles, serialize_subtitles, ExportMode, SerializeOptions,
    SubtitleFormat,
};
use tokio::sync::{Notify, RwLock};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub const MAX_PROBLEM_RETRIES: usize = 3;

#[derive(Debug, Clone, Default)]
pub struct BatchConfigPatch {
    pub config: Option<TranslationConfig>,
    pub output_mode: Option<BatchOutputMode>,
    pub sub_format: Option<BatchSubFormat>,
    pub continue_on_error: Option<bool>,
    pub output_dir: Option<Option<String>>,
    pub output_suffix: Option<String>,
    pub glossary_project_id: Option<Option<String>>,
    pub work_id: Option<Option<String>>,
    pub series_bible_id: Option<Option<String>>,
    pub preserve_source_style: Option<bool>,
    pub bidi_rlm_anchor: Option<bool>,
    pub run_qa_gate: Option<bool>,
    pub auto_fix_before_export: Option<bool>,
    pub pause_export_on_errors: Option<bool>,
}

#[derive(Clone)]
struct BatchControl {
    cancel: CancellationToken,
    paused: Arc<RwLock<bool>>,
    resume_notify: Arc<Notify>,
    handle: Arc<RwLock<Option<JoinHandle<()>>>>,
}

type BoxedBatchTranslateFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = AiResult<HashMap<i64, String>>> + Send + 'a>>;

pub fn detect_alignment_drift(
    cues: &[SubtitleCue],
    translated: &HashMap<i64, String>,
) -> bool {
    if cues.is_empty() {
        return false;
    }
    if translated.len() < cues.len() {
        return true;
    }
    if cues.len() >= 2 {
        let mut seen_translations: HashMap<String, String> = HashMap::new();
        for c in cues {
            let Some(tr) = translated.get(&c.id) else {
                return true;
            };
            let tr_trim = tr.trim();
            if tr_trim.is_empty() {
                return true;
            }
            let (clean_src, _) = extract_clean_dialogue(&c.text);
            let src_trim = clean_src.trim();
            let src_q = src_trim.ends_with('?');
            let tgt_q = tr_trim.ends_with('؟') || tr_trim.ends_with('?');
            if cues.len() >= 3 && src_q && !tgt_q && src_trim.len() > 8 {
                let any_other_q = cues.iter().any(|other| {
                    other.id != c.id
                        && translated
                            .get(&other.id)
                            .map(|t| t.trim().ends_with('؟') || t.trim().ends_with('?'))
                            .unwrap_or(false)
                        && !extract_clean_dialogue(&other.text).0.trim().ends_with('?')
                });
                if any_other_q {
                    return true;
                }
            }
            if src_trim.len() >= 25 && tr_trim.chars().count() <= 3 {
                return true;
            }
            let norm_tr = tr_trim.to_string();
            if let Some(prev_src) = seen_translations.get(&norm_tr) {
                if sequence_similarity(prev_src, src_trim) < 0.50 {
                    return true;
                }
            } else {
                seen_translations.insert(norm_tr, src_trim.to_string());
            }
        }
    }
    false
}

#[derive(Clone)]
pub struct BatchRunnerManager {
    db: Database,
    config: AppConfig,
    vault: SecretVault,
    embedded_ai: Option<Arc<dyn subnova_core::EmbeddedAiRuntime>>,
    jobs: Arc<RwLock<HashMap<String, BatchJob>>>,
    controls: Arc<RwLock<HashMap<String, BatchControl>>>,
}

impl BatchRunnerManager {
    pub fn new(db: Database, config: AppConfig, vault: SecretVault) -> Self {
        Self {
            db,
            config,
            vault,
            embedded_ai: None,
            jobs: Arc::new(RwLock::new(HashMap::new())),
            controls: Arc::new(RwLock::new(HashMap::new())),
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

    pub async fn get_job(&self, batch_id: &str) -> AiResult<Option<BatchJob>> {
        if let Some(j) = self.jobs.read().await.get(batch_id).cloned() {
            return Ok(Some(self.hydrate_job_api_key(j)));
        }
        let bid = batch_id.to_string();
        let loaded = self
            .db
            .run_blocking(move |db| db.get_batch_job(&bid))
            .await?;
        Ok(loaded.map(|j| self.hydrate_job_api_key(j)))
    }

    pub async fn list_jobs(&self) -> AiResult<Vec<BatchJob>> {
        let mut db_jobs = self.db.run_blocking(|db| db.list_batch_jobs()).await?;
        let mem = self.jobs.read().await;
        for j in &mut db_jobs {
            if let Some(live) = mem.get(&j.id) {
                *j = live.clone();
            }
            *j = self.hydrate_job_api_key(j.clone());
        }
        Ok(db_jobs)
    }

    fn hydrate_job_api_key(&self, mut job: BatchJob) -> BatchJob {
        if job.config.api_key.as_deref().unwrap_or("").trim().is_empty() {
            job.config.api_key = resolve_api_key(&job.config.provider, None, &self.vault);
        }
        job
    }

    pub async fn update_batch_config(
        &self,
        batch_id: &str,
        patch: BatchConfigPatch,
    ) -> AiResult<Option<BatchJob>> {
        let mut job = match self.get_job(batch_id).await? {
            Some(j) => j,
            None => return Ok(None),
        };

        if let Some(c) = patch.config {
            job.config = c;
        }
        if let Some(m) = patch.output_mode {
            job.output_mode = m;
        }
        if let Some(f) = patch.sub_format {
            job.sub_format = f;
        }
        if let Some(ce) = patch.continue_on_error {
            job.continue_on_error = ce;
        }
        if let Some(od) = patch.output_dir {
            job.output_dir = od;
        }
        if let Some(os) = patch.output_suffix {
            job.output_suffix = os;
        }
        if let Some(gp) = patch.glossary_project_id {
            job.glossary_project_id = gp;
        }
        if let Some(wid) = patch.work_id {
            job.work_id = wid;
        }
        if let Some(sbid) = patch.series_bible_id {
            job.series_bible_id = sbid;
        }
        if let Some(ps) = patch.preserve_source_style {
            job.preserve_source_style = ps;
        }
        if let Some(ba) = patch.bidi_rlm_anchor {
            job.bidi_rlm_anchor = ba;
        }
        if let Some(rq) = patch.run_qa_gate {
            job.run_qa_gate = rq;
        }
        if let Some(af) = patch.auto_fix_before_export {
            job.auto_fix_before_export = af;
        }
        if let Some(pe) = patch.pause_export_on_errors {
            job.pause_export_on_errors = pe;
        }
        job.updated_at = now_unix_secs();

        let job_to_save = job.clone();
        self.db
            .run_blocking(move |db| db.save_batch_job(&job_to_save))
            .await?;
        if let Some(live) = self.jobs.write().await.get_mut(batch_id) {
            *live = job.clone();
        }
        Ok(Some(self.hydrate_job_api_key(job)))
    }

    pub async fn get_season_status(&self, batch_id: &str) -> AiResult<Option<SeasonQueueStatus>> {
        let Some(job) = self.get_job(batch_id).await? else {
            return Ok(None);
        };
        let series_bible_id = job.series_bible_id.clone();
        let tm_entries_propagated = if let Some(ref bid) = series_bible_id {
            let bid_c = bid.clone();
            self.db
                .run_blocking(move |db| db.count_series_tm_entries(&bid_c))
                .await
                .unwrap_or(0)
        } else {
            0
        };
        let active_episode_id = job
            .episodes
            .get(job.current_episode_index)
            .map(|e| e.id.clone());
        let total = job.total_episodes.max(1) as f64;
        let done = (job.completed_episodes + job.failed_episodes) as f64;
        let progress_percent = ((done / total) * 100.0).clamp(0.0, 100.0);
        Ok(Some(SeasonQueueStatus {
            job,
            series_bible_id,
            tm_entries_propagated,
            active_episode_id,
            progress_percent,
        }))
    }

    pub fn hash_tm_source(source: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(source.trim().as_bytes());
        format!("{:x}", hasher.finalize())
    }

    pub fn hash_tm_source_for_cue(
        source: &str,
        source_lang: &str,
        target_lang: &str,
        cue: &SubtitleCue,
    ) -> String {
        use sha2::{Digest, Sha256};
        let src_id = subnova_core::languages::canonical_lang_id_or(source_lang, "en");
        let tgt_id = subnova_core::languages::canonical_lang_id_or(target_lang, "ar");
        let actor_key = make_cue_dedup_actor_key(cue).unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(source.trim().as_bytes());
        hasher.update(b"\x1f");
        hasher.update(src_id.as_bytes());
        hasher.update(b"\x1f");
        hasher.update(tgt_id.as_bytes());
        if !actor_key.is_empty() {
            hasher.update(b"\x1f");
            hasher.update(actor_key.as_bytes());
        }
        format!("{:x}", hasher.finalize())
    }

    pub async fn harvest_episode_tm_to_series(
        &self,
        bible_id: &str,
        episode_id: &str,
        cues: &[SubtitleCue],
    ) -> AiResult<usize> {
        self.harvest_episode_tm_to_series_for_langs(bible_id, episode_id, cues, "en", "ar")
            .await
    }

    pub async fn harvest_episode_tm_to_series_for_langs(
        &self,
        bible_id: &str,
        episode_id: &str,
        cues: &[SubtitleCue],
        source_lang: &str,
        target_lang: &str,
    ) -> AiResult<usize> {
        let entries: Vec<SeriesTmEntry> = cues
            .iter()
            .filter_map(|c| {
                let src = c.text.trim();
                let tr = c.translated_text.trim();
                if src.is_empty() || tr.is_empty() {
                    return None;
                }
                if subnova_subtitles::tag_guardian::is_vector_drawing_cue(src) {
                    return None;
                }
                if !subnova_core::languages::text_matches_target_script(tr, target_lang) {
                    return None;
                }
                Some(SeriesTmEntry {
                    bible_id: bible_id.to_string(),
                    source_hash: Self::hash_tm_source_for_cue(src, source_lang, target_lang, c),
                    source_text: src.to_string(),
                    translated_text: tr.to_string(),
                    episode_id: episode_id.to_string(),
                    updated_at: now_unix_secs(),
                })
            })
            .collect();
        if entries.is_empty() {
            return Ok(0);
        }
        let bid = bible_id.to_string();
        let eid = episode_id.to_string();
        Ok(self
            .db
            .run_blocking(move |db| db.upsert_series_tm_entries(&bid, &eid, &entries))
            .await?)
    }

    pub async fn propagate_series_tm_to_cues(
        &self,
        bible_id: &str,
        cues: &mut [SubtitleCue],
    ) -> AiResult<usize> {
        self.propagate_series_tm_to_cues_for_langs(bible_id, cues, "en", "ar")
            .await
    }

    pub async fn propagate_series_tm_to_cues_for_langs(
        &self,
        bible_id: &str,
        cues: &mut [SubtitleCue],
        source_lang: &str,
        target_lang: &str,
    ) -> AiResult<usize> {
        let hashes: Vec<String> = cues
            .iter()
            .filter(|c| c.translated_text.trim().is_empty() && !c.text.trim().is_empty())
            .filter(|c| !subnova_subtitles::tag_guardian::is_vector_drawing_cue(&c.text))
            .map(|c| Self::hash_tm_source_for_cue(&c.text, source_lang, target_lang, c))
            .collect();
        if hashes.is_empty() {
            return Ok(0);
        }
        let bid = bible_id.to_string();
        let hits = self
            .db
            .run_blocking(move |db| db.lookup_series_tm(&bid, &hashes))
            .await?;
        if hits.is_empty() {
            return Ok(0);
        }
        let mut applied = 0usize;
        for cue in cues.iter_mut() {
            if !cue.translated_text.trim().is_empty() {
                continue;
            }
            let h = Self::hash_tm_source_for_cue(&cue.text, source_lang, target_lang, cue);
            if let Some(tr) = hits.get(&h) {
                if subnova_core::languages::text_matches_target_script(tr, target_lang) {
                    cue.translated_text = tr.clone();
                    applied += 1;
                }
            }
        }
        Ok(applied)
    }

    pub async fn load_series_bible_for_job(&self, job: &BatchJob) -> Option<SeriesBible> {
        let bid = job.series_bible_id.clone()?;
        self.db
            .run_blocking(move |db| db.get_series_bible(&bid))
            .await
            .ok()
            .flatten()
    }

    async fn load_speaker_map_for_job(&self, job: &BatchJob) -> HashMap<String, String> {
        let Some(pid) = job.glossary_project_id.clone() else {
            return HashMap::new();
        };
        self.db
            .run_blocking(move |db| db.get_project(&pid))
            .await
            .ok()
            .flatten()
            .map(|p| p.speaker_map)
            .unwrap_or_default()
    }

    pub async fn start_batch(
        &self,
        batch_id: &str,
        ws_broadcast: WsBroadcastFn,
    ) -> AiResult<Option<&'static str>> {
        let Some(mut job) = self.get_job(batch_id).await? else {
            return Ok(None);
        };

        if let Some(ctrl) = self.controls.read().await.get(batch_id).cloned() {
            if job.status == BatchJobStatus::Paused {
                *ctrl.paused.write().await = false;
                ctrl.resume_notify.notify_waiters();
                job.status = BatchJobStatus::Running;
                self.persist_job_state(&job).await;
                return Ok(Some("resumed"));
            }
            if job.status == BatchJobStatus::Running {
                return Ok(Some("already_running"));
            }
        }

        self.stop_pipeline(batch_id).await;
        job.status = BatchJobStatus::Running;
        job.updated_at = now_unix_secs();
        self.persist_job_state(&job).await;
        self.spawn_pipeline(job, ws_broadcast).await;
        Ok(Some("started"))
    }

    pub async fn pause_batch(&self, batch_id: &str) -> AiResult<Option<&'static str>> {
        let ctrl = self.controls.read().await.get(batch_id).cloned();
        let Some(c) = ctrl else {
            return Ok(None);
        };
        *c.paused.write().await = true;
        let job_to_save = {
            let mut jobs = self.jobs.write().await;
            if let Some(j) = jobs.get_mut(batch_id) {
                j.status = BatchJobStatus::Paused;
                j.updated_at = now_unix_secs();
                Some(j.clone())
            } else {
                None
            }
        };
        if let Some(j) = job_to_save {
            let _ = self.db.run_blocking(move |db| db.save_batch_job(&j)).await;
        }
        Ok(Some("paused"))
    }

    pub async fn resume_batch(&self, batch_id: &str) -> AiResult<Option<&'static str>> {
        let ctrl = self.controls.read().await.get(batch_id).cloned();
        let Some(c) = ctrl else {
            return Ok(None);
        };
        *c.paused.write().await = false;
        c.resume_notify.notify_waiters();
        let job_to_save = {
            let mut jobs = self.jobs.write().await;
            if let Some(j) = jobs.get_mut(batch_id) {
                j.status = BatchJobStatus::Running;
                j.updated_at = now_unix_secs();
                Some(j.clone())
            } else {
                None
            }
        };
        if let Some(j) = job_to_save {
            let _ = self.db.run_blocking(move |db| db.save_batch_job(&j)).await;
        }
        Ok(Some("resumed"))
    }

    pub async fn cancel_batch(&self, batch_id: &str) -> AiResult<Option<&'static str>> {
        self.stop_pipeline(batch_id).await;
        if let Some(mut job) = self.get_job(batch_id).await? {
            job.status = BatchJobStatus::Cancelled;
            job.updated_at = now_unix_secs();
            self.persist_job_state(&job).await;
            return Ok(Some("cancelled"));
        }
        Ok(None)
    }

    pub async fn delete_batch(&self, batch_id: &str) -> AiResult<bool> {
        self.stop_pipeline(batch_id).await;
        self.jobs.write().await.remove(batch_id);
        let bid = batch_id.to_string();
        Ok(self
            .db
            .run_blocking(move |db| db.delete_batch_job(&bid))
            .await?)
    }

    pub async fn retry_failed(
        &self,
        batch_id: &str,
        episode_id: Option<&str>,
        ws_broadcast: WsBroadcastFn,
    ) -> AiResult<Option<Result<usize, &'static str>>> {
        let Some(mut job) = self.get_job(batch_id).await? else {
            return Ok(None);
        };
        if job.status == BatchJobStatus::Running {
            return Ok(Some(Err("batch_running")));
        }

        self.stop_pipeline(batch_id).await;

        let mut retried = 0usize;
        for ep in &mut job.episodes {
            let matches_ep = episode_id.map(|eid| eid == ep.id).unwrap_or(true);
            if matches_ep
                && matches!(
                    ep.status,
                    BatchEpisodeStatus::Failed | BatchEpisodeStatus::Skipped
                )
            {
                ep.status = BatchEpisodeStatus::Pending;
                ep.error_message = None;
                ep.selected = true;
                retried += 1;
            }
        }

        if retried == 0 {
            return Ok(Some(Ok(0)));
        }

        job.status = BatchJobStatus::Running;
        job.failed_episodes = job
            .episodes
            .iter()
            .filter(|e| e.status == BatchEpisodeStatus::Failed)
            .count();
        job.updated_at = now_unix_secs();
        self.persist_job_state(&job).await;
        self.spawn_pipeline(job, ws_broadcast).await;

        Ok(Some(Ok(retried)))
    }

    async fn stop_pipeline(&self, batch_id: &str) {
        let ctrl = self.controls.write().await.remove(batch_id);
        if let Some(c) = ctrl {
            c.cancel.cancel();
            *c.paused.write().await = false;
            c.resume_notify.notify_waiters();
            if let Some(h) = c.handle.write().await.take() {
                let _ = h.await;
            }
        }
    }

    async fn persist_job_state(&self, job: &BatchJob) {
        self.jobs
            .write()
            .await
            .insert(job.id.clone(), job.clone());
        let job_clone = job.clone();
        let _ = self
            .db
            .run_blocking(move |db| db.save_batch_job(&job_clone))
            .await;
    }

    async fn spawn_pipeline(&self, job: BatchJob, ws_broadcast: WsBroadcastFn) {
        let ctrl = BatchControl {
            cancel: CancellationToken::new(),
            paused: Arc::new(RwLock::new(false)),
            resume_notify: Arc::new(Notify::new()),
            handle: Arc::new(RwLock::new(None)),
        };
        let batch_id = job.id.clone();
        self.jobs
            .write()
            .await
            .insert(batch_id.clone(), job);
        self.controls
            .write()
            .await
            .insert(batch_id.clone(), ctrl.clone());

        let runner = self.clone();
        let ctrl_for_task = ctrl.clone();
        let handle = tokio::spawn(async move {
            runner
                .run_batch_pipeline(batch_id, ctrl_for_task, ws_broadcast)
                .await;
        });
        *ctrl.handle.write().await = Some(handle);
    }

    async fn wait_if_paused(&self, ctrl: &BatchControl) -> bool {
        loop {
            if ctrl.cancel.is_cancelled() {
                return false;
            }
            if !*ctrl.paused.read().await {
                return true;
            }
            tokio::select! {
                _ = ctrl.cancel.cancelled() => return false,
                _ = ctrl.resume_notify.notified() => {}
            }
        }
    }

    async fn run_batch_pipeline(
        &self,
        batch_id: String,
        ctrl: BatchControl,
        ws_broadcast: WsBroadcastFn,
    ) {
        let mut job = match self.get_job(&batch_id).await {
            Ok(Some(j)) => j,
            _ => return,
        };

        let ep_count = job.episodes.len();
        for idx in 0..ep_count {
            if !self.wait_if_paused(&ctrl).await {
                job.status = BatchJobStatus::Cancelled;
                job.updated_at = now_unix_secs();
                self.persist_job_state(&job).await;
                return;
            }

            // Refresh live config in case PATCH /config ran
            if let Some(live_job) = self.jobs.read().await.get(&batch_id).cloned() {
                job.config = live_job.config;
                job.output_mode = live_job.output_mode;
                job.sub_format = live_job.sub_format;
                job.continue_on_error = live_job.continue_on_error;
                job.output_dir = live_job.output_dir;
                job.output_suffix = live_job.output_suffix;
                job.glossary_project_id = live_job.glossary_project_id;
                job.preserve_source_style = live_job.preserve_source_style;
                job.bidi_rlm_anchor = live_job.bidi_rlm_anchor;
                job.run_qa_gate = live_job.run_qa_gate;
                job.auto_fix_before_export = live_job.auto_fix_before_export;
                job.pause_export_on_errors = live_job.pause_export_on_errors;
            }
            job = self.hydrate_job_api_key(job);

            if !job.episodes[idx].selected
                || job.episodes[idx].status == BatchEpisodeStatus::Completed
            {
                continue;
            }

            job.current_episode_index = idx;
            self.persist_job_state(&job).await;

            let (glossary, world_rules) = self.load_batch_work_context(&job).await;
            let ep_snapshot = job.episodes[idx].clone();
            let res = self
                .process_single_episode(
                    &job,
                    &ep_snapshot,
                    &glossary,
                    world_rules.as_deref(),
                    &ctrl,
                    &ws_broadcast,
                )
                .await;

            match res {
                Ok(updated_ep) => {
                    job.episodes[idx] = updated_ep;
                    job.completed_episodes = job
                        .episodes
                        .iter()
                        .filter(|e| e.status == BatchEpisodeStatus::Completed)
                        .count();
                }
                Err((status, err_msg)) => {
                    if status == BatchEpisodeStatus::Pending {
                        // Cancelled mid-episode
                        job.status = BatchJobStatus::Cancelled;
                        job.updated_at = now_unix_secs();
                        self.persist_job_state(&job).await;
                        return;
                    }
                    job.episodes[idx].status = status;
                    job.episodes[idx].error_message = Some(err_msg);
                    job.failed_episodes = job
                        .episodes
                        .iter()
                        .filter(|e| {
                            matches!(
                                e.status,
                                BatchEpisodeStatus::Failed | BatchEpisodeStatus::Skipped
                            )
                        })
                        .count();
                    if !job.continue_on_error {
                        job.status = BatchJobStatus::Failed;
                        job.updated_at = now_unix_secs();
                        self.persist_job_state(&job).await;
                        return;
                    }
                }
            }

            job.updated_at = now_unix_secs();
            self.persist_job_state(&job).await;

            let tm_count = if let Some(ref bid) = job.series_bible_id {
                let bid_c = bid.clone();
                self.db
                    .run_blocking(move |db| db.count_series_tm_entries(&bid_c))
                    .await
                    .unwrap_or(0)
            } else {
                0
            };
            let total = job.total_episodes.max(1) as f64;
            let done = (job.completed_episodes + job.failed_episodes) as f64;
            ws_broadcast(
                "season_queue_progress",
                serde_json::json!({
                    "batch_id": job.id,
                    "series_bible_id": job.series_bible_id,
                    "active_episode_id": job.episodes.get(idx).map(|e| &e.id),
                    "completed_episodes": job.completed_episodes,
                    "total_episodes": job.total_episodes,
                    "tm_entries_propagated": tm_count,
                    "progress_percent": ((done / total) * 100.0).clamp(0.0, 100.0),
                    "status": job.status,
                }),
            );
        }

        job.status = BatchJobStatus::Completed;
        job.updated_at = now_unix_secs();
        self.persist_job_state(&job).await;
        self.controls.write().await.remove(&batch_id);
    }

    async fn load_batch_work_context(&self, job: &BatchJob) -> (Vec<GlossaryEntry>, Option<String>) {
        let pid_opt = job.glossary_project_id.clone();
        let wid_opt = job.work_id.clone();
        self.db
            .run_blocking(move |db| {
                let project_glossary = if let Some(ref pid) = pid_opt {
                    db.get_project(pid)
                        .ok()
                        .flatten()
                        .map(|p| p.glossary)
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };

                if let Some(ref wid) = wid_opt {
                    if let Ok(Some(work)) = db.get_work(wid) {
                        let compiled = compile_work_context(&work, &project_glossary);
                        let wr = if compiled.world_rules.trim().is_empty() {
                            None
                        } else {
                            Some(compiled.world_rules)
                        };
                        return Ok((compiled.glossary, wr));
                    }
                }
                Ok((project_glossary, None))
            })
            .await
            .unwrap_or_default()
    }

    async fn process_single_episode(
        &self,
        job: &BatchJob,
        ep_in: &subnova_core::BatchEpisode,
        glossary: &[GlossaryEntry],
        world_rules: Option<&str>,
        ctrl: &BatchControl,
        ws_broadcast: &WsBroadcastFn,
    ) -> Result<subnova_core::BatchEpisode, (BatchEpisodeStatus, String)> {
        let mut ep = ep_in.clone();
        let mut cfg = apply_preset_and_model_defaults(&job.config);
        if let Some(wr) = world_rules.map(str::trim).filter(|s| !s.is_empty()) {
            let wr_directive = format!("WORLD RULES: {wr}");
            let existing = cfg.custom_instruction.take().unwrap_or_default();
            if !existing.contains(&wr_directive) {
                let combined = if existing.trim().is_empty() {
                    wr_directive
                } else {
                    format!("{existing}\n{wr_directive}")
                };
                cfg.custom_instruction = Some(combined);
            } else {
                cfg.custom_instruction = Some(existing);
            }
        }

        let (sub_content, sub_filename) = if ep.file_type == BatchFileType::Subtitle {
            let bytes = fs::read(&ep.file_path)
                .map_err(|e| (BatchEpisodeStatus::Failed, format!("Read failed: {e}")))?;
            (decode_subtitle_bytes(&bytes), ep.filename.clone())
        } else if let Some(ref matched) = ep.matched_sub_path {
            let bytes = fs::read(matched)
                .map_err(|e| (BatchEpisodeStatus::Failed, format!("Read matched sub: {e}")))?;
            let fname = Path::new(matched)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "subtitles.srt".to_string());
            (decode_subtitle_bytes(&bytes), fname)
        } else {
            ep.status = BatchEpisodeStatus::Extracting;
            let ep_clone = ep.clone();
            let _ = self
                .db
                .run_blocking(move |db| db.update_batch_episode(&ep_clone))
                .await;
            let tmp_dir = self.config.media_dir().join("tmp_batch_extract");
            let extracted = extract_subtitle_track(
                Path::new(&ep.file_path),
                ep.stream_index,
                &ep.codec_name,
                &tmp_dir,
                Some(ctrl.cancel.clone()),
                |_| {},
            )
            .await
            .map_err(|e| match e {
                subnova_media::MediaError::Cancelled => {
                    (BatchEpisodeStatus::Pending, "Cancelled".to_string())
                }
                other => (BatchEpisodeStatus::Failed, other.to_string()),
            })?;
            let bytes = fs::read(&extracted)
                .map_err(|e| (BatchEpisodeStatus::Failed, format!("Read extracted: {e}")))?;
            let _ = fs::remove_file(&extracted);
            let fname = extracted
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "extracted.srt".to_string());
            (decode_subtitle_bytes(&bytes), fname)
        };

        let parsed = parse_subtitles(Some(&sub_filename), &sub_content)
            .map_err(|e| (BatchEpisodeStatus::Failed, e.to_string()))?;

        let mut cues = parsed.cues;
        // Auto-detect episode source language when configured as auto or English with non-Latin script
        if let Some(det_id) = subnova_core::languages::detect_language_from_samples(
            cues.iter().map(|c| c.text.as_str()),
        ) {
            let is_non_latin_det = matches!(det_id, "ja" | "zh" | "ko" | "ar" | "ru");
            let should_update = subnova_core::languages::is_auto_language(&cfg.source_lang)
                || (subnova_core::languages::canonical_lang_id_opt(&cfg.source_lang) == Some("en")
                    && is_non_latin_det);
            if should_update {
                if let Some(spec) = subnova_core::languages::resolve_language(det_id) {
                    cfg.source_lang = spec.english_name.to_string();
                }
            }
        }
        if let Some(new_target) =
            subnova_core::languages::resolve_non_self_target_lang(&cfg.source_lang, &cfg.target_lang)
        {
            cfg.target_lang = new_target.to_string();
        }

        ep.total_cues = cues.len();
        ep.status = BatchEpisodeStatus::Translating;
        let ep_clone = ep.clone();
        let jid = job.id.clone();
        let eid = ep.id.clone();
        let saved_states = self
            .db
            .run_blocking(move |db| {
                let _ = db.update_batch_episode(&ep_clone);
                db.load_batch_episode_cue_states(&jid, &eid)
            })
            .await
            .unwrap_or_default();
        for cue in &mut cues {
            if let Some(st) = saved_states.get(&cue.id) {
                cue.translated_text = st.translated_text.clone();
                cue.review_status = st.review_status;
                if st.classified_speaker.is_some() {
                    cue.classified_speaker = st.classified_speaker.clone();
                }
                if st.speaker_gender.is_some() {
                    cue.speaker_gender = st.speaker_gender;
                }
                if st.addressee.is_some() {
                    cue.addressee = st.addressee.clone();
                }
                if st.addressee_gender.is_some() {
                    cue.addressee_gender = st.addressee_gender;
                }
                if st.label_confidence.is_some() {
                    cue.label_confidence = st.label_confidence;
                }
                if st.label_source.is_some() {
                    cue.label_source = st.label_source;
                }
            }
        }
        let loaded_bible = self.load_series_bible_for_job(job).await;
        let speaker_map = self.load_speaker_map_for_job(job).await;
        if let Some(ref bible) = loaded_bible {
            let sb_block = crate::continuity::build_compact_series_bible_context(
                bible,
                &cues,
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
        }
        let merged_glossary: Vec<GlossaryEntry> = if let Some(ref bible) = loaded_bible {
            merge_series_bible_into_glossary(bible, glossary)
        } else {
            glossary.to_vec()
        };
        let effective_glossary: &[GlossaryEntry] = &merged_glossary;

        // Optional in-memory AI speaker pre-pass (always non-interactive in batch runner)
        let mut prepass_classified = 0usize;
        if cfg.speaker_prepass.enabled && !ctrl.cancel.is_cancelled() {
            let mut spk_engine = SpeakerClassifierEngine::new(self.vault.clone());
            if let Some(ref rt) = self.embedded_ai {
                spk_engine = spk_engine.with_embedded_ai(rt.clone());
            }
            match spk_engine
                .classify_cues_in_memory(
                    &mut cues,
                    &cfg.source_lang,
                    effective_glossary,
                    &speaker_map,
                    loaded_bible.as_ref(),
                    &cfg,
                    ctrl.cancel.clone(),
                )
                .await
            {
                Ok(summary) => {
                    prepass_classified = summary.classified_cues;
                }
                Err(AiError::Cancelled) => {
                    return Err((BatchEpisodeStatus::Pending, "Cancelled".to_string()));
                }
                Err(err) => {
                    tracing::warn!(
                        "Batch speaker pre-pass failed ({err}); continuing with deterministic gender resolver"
                    );
                }
            }
        }

        // Deterministic zero-latency gender & addressee resolver (never overwrites higher-precedence sources)
        let resolved_gender_cues = crate::gender_resolver::resolve_cues_gender_and_addressee(
            &mut cues,
            loaded_bible.as_ref(),
            None,
            &speaker_map,
            effective_glossary,
        );

        let tm_propagated = if let Some(ref bid) = job.series_bible_id {
            self.propagate_series_tm_to_cues_for_langs(
                bid,
                &mut cues,
                &cfg.source_lang,
                &cfg.target_lang,
            )
            .await
            .unwrap_or(0)
        } else {
            0
        };
        if cfg.speaker_prepass.enabled
            || prepass_classified > 0
            || resolved_gender_cues > 0
            || tm_propagated > 0
        {
            let jid = job.id.clone();
            let eid = ep.id.clone();
            let snapshot_cues = cues.clone();
            let _ = self
                .db
                .run_blocking(move |db| {
                    db.save_batch_episode_cue_states(&jid, &eid, &snapshot_cues)
                })
                .await;
        }
        ep.completed_cues = cues
            .iter()
            .filter(|c| !c.translated_text.trim().is_empty())
            .count();

        let mut local_adapter = if is_local_provider(&cfg.provider) {
            Some(
                self.create_local_adapter(&cfg)
                    .await
                    .map_err(|e| (BatchEpisodeStatus::Failed, e.to_string()))?,
            )
        } else {
            None
        };
        let mut embedded_recoveries = 0usize;

        let remaining_indices: Vec<usize> = cues
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.translated_text.trim().is_empty()
                    && !is_non_translatable_cue_for_lang(
                        c,
                        cfg.skip_songs,
                        cfg.skip_signs,
                        &cfg.source_lang,
                    )
            })
            .map(|(i, _)| i)
            .collect();

        for cue in &mut cues {
            if cue.translated_text.trim().is_empty()
                && subnova_subtitles::tag_guardian::is_vector_drawing_cue(&cue.text)
            {
                cue.translated_text = cue.text.clone();
            }
        }

        let batch_size = cfg.batch_size.max(1);
        for chunk_indices in remaining_indices.chunks(batch_size) {
            if !self.wait_if_paused(ctrl).await {
                return Err((BatchEpisodeStatus::Pending, "Cancelled".to_string()));
            }

            let chunk_items: Vec<(SubtitleCue, String, FormatMetadata)> = chunk_indices
                .iter()
                .filter_map(|&idx| {
                    let c = &cues[idx];
                    if subnova_subtitles::tag_guardian::is_vector_drawing_cue(&c.text) {
                        return None;
                    }
                    let (clean, meta) = extract_clean_dialogue(&c.text);
                    if clean.is_empty() {
                        None
                    } else {
                        Some((c.clone(), clean, meta))
                    }
                })
                .collect();

            if chunk_items.is_empty() {
                continue;
            }

            let prev_ctx: Vec<SubtitleCue> = if cfg.context_prev_count == 0 {
                Vec::new()
            } else if let Some(pos) = cues.iter().position(|c| c.id == chunk_items[0].0.id) {
                let start = pos.saturating_sub(cfg.context_prev_count);
                cues[start..pos].to_vec()
            } else {
                Vec::new()
            };

            let next_ctx: Vec<SubtitleCue> = if cfg.context_next_count == 0 {
                Vec::new()
            } else if let Some(last_item) = chunk_items.last() {
                if let Some(pos) = cues.iter().position(|c| c.id == last_item.0.id) {
                    let start = pos + 1;
                    let end = (start + cfg.context_next_count).min(cues.len());
                    cues[start..end].to_vec()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            let mut problem_tries = 0usize;
            let mut retried_connection = false;
            let mut translated_map: Option<HashMap<i64, String>> = None;

            while problem_tries < MAX_PROBLEM_RETRIES {
                if !self.wait_if_paused(ctrl).await {
                    return Err((BatchEpisodeStatus::Pending, "Cancelled".to_string()));
                }
                match self
                    .translate_batch_with_bisection(
                        &cfg,
                        local_adapter.as_ref(),
                        effective_glossary,
                        &chunk_items,
                        &prev_ctx,
                        &next_ctx,
                        loaded_bible.as_ref(),
                        &speaker_map,
                    )
                    .await
                {
                    Ok(map) => {
                        let chunk_cues: Vec<SubtitleCue> =
                            chunk_items.iter().map(|(c, _, _)| c.clone()).collect();
                        if detect_alignment_drift(&chunk_cues, &map) {
                            if let Ok(fallback) = self
                                .translate_one_by_one(
                                    &cfg,
                                    local_adapter.as_ref(),
                                    effective_glossary,
                                    &chunk_items,
                                    &prev_ctx,
                                    &next_ctx,
                                    loaded_bible.as_ref(),
                                    &speaker_map,
                                )
                                .await
                            {
                                translated_map = Some(fallback);
                                break;
                            }
                            problem_tries += 1;
                        } else {
                            translated_map = Some(map);
                            break;
                        }
                    }
                    Err(AiError::ConnectionFailed(msg)) => {
                        if cfg.provider == ProviderId::Embedded
                            && !retried_connection
                            && embedded_recoveries < 2
                        {
                            retried_connection = true;
                            embedded_recoveries += 1;
                            tracing::warn!(
                                "Embedded AI connection failed in batch runner (recovery {embedded_recoveries}/2): {msg}; restarting adapter and retrying chunk"
                            );
                            match self.create_local_adapter(&cfg).await {
                                Ok(new_adapter) => {
                                    local_adapter = Some(new_adapter);
                                    continue;
                                }
                                Err(restart_err) => {
                                    return Err((
                                        BatchEpisodeStatus::Failed,
                                        restart_err.to_string(),
                                    ));
                                }
                            }
                        }
                        return Err((BatchEpisodeStatus::Failed, msg));
                    }
                    Err(AiError::ProviderError(ref msg))
                        if local_adapter.is_some()
                            && (msg.contains("HTTP 5") || msg.contains("Ollama HTTP 5")) =>
                    {
                        // LocalAIAdapter already exhausted its transient 5xx retries (3 attempts).
                        break;
                    }
                    Err(_) => {
                        problem_tries += 1;
                    }
                }
            }

            let Some(map) = translated_map else {
                return Err((
                    BatchEpisodeStatus::Skipped,
                    format!("Exceeded {MAX_PROBLEM_RETRIES} retries on batch chunk"),
                ));
            };

            let mut updated_cue_states: Vec<SubtitleCue> = Vec::new();
            for (cue_orig, _clean, meta) in &chunk_items {
                if let Some(raw_tr) = map.get(&cue_orig.id) {
                    let known_actors = collect_known_actor_names(
                        Some(cue_orig),
                        effective_glossary,
                        loaded_bible.as_ref(),
                        Some(&speaker_map),
                    );
                    let mut restored = postprocess_translation_for_lang(
                        raw_tr,
                        &cue_orig.text,
                        meta,
                        job.bidi_rlm_anchor,
                        &known_actors,
                        &cfg.target_lang,
                    );
                    let protected_src =
                        subnova_subtitles::tag_guardian::protect_ass_tags(&cue_orig.text);
                    if protected_src.has_tags() {
                        let (guarded, _report) =
                            subnova_subtitles::tag_guardian::restore_and_repair_ass_tags(
                                &protected_src,
                                &restored,
                            );
                        restored = guarded;
                    }
                    if !subnova_subtitles::tag_guardian::is_vector_drawing_cue(&cue_orig.text) {
                        restored = normalize_glossary_terms(
                            &restored,
                            effective_glossary,
                            loaded_bible.as_ref(),
                        );
                    }
                    if let Some(c) = cues.iter_mut().find(|x| x.id == cue_orig.id) {
                        c.translated_text = restored;
                        updated_cue_states.push(c.clone());
                    }
                }
            }
            ep.completed_cues = cues
                .iter()
                .filter(|c| !c.translated_text.trim().is_empty())
                .count();
            let jid = job.id.clone();
            let eid = ep.id.clone();
            let ep_clone = ep.clone();
            let _ = self
                .db
                .run_blocking(move |db| {
                    let _ = db.save_batch_episode_cue_states(&jid, &eid, &updated_cue_states);
                    db.update_batch_episode(&ep_clone)
                })
                .await;
            if let Some(live) = self.jobs.write().await.get_mut(&job.id) {
                if let Some(target_ep) = live.episodes.iter_mut().find(|e| e.id == ep.id) {
                    *target_ep = ep.clone();
                }
            }
        }

        // Final untranslated + gender mismatch verification pass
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
        let mut retry_state_updates: Vec<SubtitleCue> = Vec::new();
        for idx in 0..cues.len() {
            let cue = cues[idx].clone();
            if cue.review_status.is_locked()
                || is_non_translatable_cue_for_lang(
                    &cue,
                    cfg.skip_songs,
                    cfg.skip_signs,
                    &cfg.source_lang,
                )
                || subnova_subtitles::tag_guardian::is_vector_drawing_cue(&cue.text)
            {
                continue;
            }
            let Some(initial_reason) = detect_untranslated_reason_for_cue(
                &cue,
                &cue.translated_text,
                &cfg.target_lang,
                effective_glossary,
                allow_dialect,
                false,
            ) else {
                continue;
            };
            let (clean, meta) = extract_clean_dialogue(&cue.text);
            if clean.is_empty() {
                continue;
            }
            let mut retry_cfg = isolated_cfg.clone();
            if initial_reason == UntranslatedReason::GenderMismatch {
                if let Some(directive) = build_gender_correction_directive(&cue) {
                    let combined = match retry_cfg.custom_instruction.take() {
                        Some(existing) if !existing.trim().is_empty() => {
                            format!("{existing}\n{directive}")
                        }
                        _ => directive,
                    };
                    retry_cfg.custom_instruction = Some(combined);
                }
            }
            let prev_start = idx.saturating_sub(prev_retry_count);
            let prev_ctx = cues[prev_start..idx].to_vec();
            let next_end = (idx + 1 + next_retry_count).min(cues.len());
            let next_ctx = cues[(idx + 1)..next_end].to_vec();
            let single = vec![(cue.clone(), clean, meta.clone())];
            let mut recovered = false;
            let mut final_reason = initial_reason;
            if let Ok(m) = self
                .translate_batch_chunk(
                    &retry_cfg,
                    local_adapter.as_ref(),
                    effective_glossary,
                    &single,
                    &prev_ctx,
                    &next_ctx,
                    loaded_bible.as_ref(),
                    &speaker_map,
                )
                .await
            {
                if let Some(raw_tr) = m.get(&cue.id) {
                    let known_actors = collect_known_actor_names(
                        Some(&cue),
                        effective_glossary,
                        loaded_bible.as_ref(),
                        Some(&speaker_map),
                    );
                    let mut restored = postprocess_translation_for_lang(
                        raw_tr,
                        &cue.text,
                        &meta,
                        job.bidi_rlm_anchor,
                        &known_actors,
                        &cfg.target_lang,
                    );
                    let protected_src =
                        subnova_subtitles::tag_guardian::protect_ass_tags(&cue.text);
                    if protected_src.has_tags() {
                        let (guarded, _report) =
                            subnova_subtitles::tag_guardian::restore_and_repair_ass_tags(
                                &protected_src,
                                &restored,
                            );
                        restored = guarded;
                    }
                    restored = normalize_glossary_terms(
                        &restored,
                        effective_glossary,
                        loaded_bible.as_ref(),
                    );
                    match detect_untranslated_reason_for_cue(
                        &cue,
                        &restored,
                        &cfg.target_lang,
                        effective_glossary,
                        allow_dialect,
                        true,
                    ) {
                        None => {
                            cues[idx].translated_text = restored;
                            retry_state_updates.push(cues[idx].clone());
                            recovered = true;
                        }
                        Some(reason) => final_reason = reason,
                    }
                }
            }
            if !recovered {
                if !matches!(
                    cues[idx].review_status,
                    CueReviewStatus::Locked | CueReviewStatus::Reviewed
                ) {
                    cues[idx].review_status = CueReviewStatus::Flagged;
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
                    &cues[idx].translated_text,
                    &cfg.target_lang,
                );
                if !keep_existing {
                    cues[idx].translated_text.clear();
                }
                retry_state_updates.push(cues[idx].clone());
            }
        }
        if !retry_state_updates.is_empty() {
            let jid = job.id.clone();
            let eid = ep.id.clone();
            let _ = self
                .db
                .run_blocking(move |db| {
                    db.save_batch_episode_cue_states(&jid, &eid, &retry_state_updates)
                })
                .await;
        }

        // Optional in-memory second-pass semantic & gender review
        if cfg.second_pass_review.enabled && !ctrl.cancel.is_cancelled() {
            let mut rev_engine = SecondPassReviewEngine::new(self.vault.clone());
            if let Some(ref rt) = self.embedded_ai {
                rev_engine = rev_engine.with_embedded_ai(rt.clone());
            }
            match rev_engine
                .review_cues_in_memory(
                    &cfg,
                    &mut cues,
                    effective_glossary,
                    loaded_bible.as_ref(),
                    &speaker_map,
                    allow_dialect,
                    job.bidi_rlm_anchor,
                    &ctrl.cancel,
                )
                .await
            {
                Ok(rev_sum) if rev_sum.patched_cues > 0 => {
                    let jid = job.id.clone();
                    let eid = ep.id.clone();
                    let snapshot_cues = cues.clone();
                    let _ = self
                        .db
                        .run_blocking(move |db| {
                            db.save_batch_episode_cue_states(&jid, &eid, &snapshot_cues)
                        })
                        .await;
                }
                Ok(_) => {}
                Err(AiError::Cancelled) => {
                    return Err((BatchEpisodeStatus::Pending, "Cancelled".to_string()));
                }
                Err(err) => {
                    tracing::warn!(
                        "Batch second-pass review failed ({err}); keeping Pass 1 drafts"
                    );
                }
            }
        }

        if let Some(ref bid) = job.series_bible_id {
            let _ = self
                .harvest_episode_tm_to_series_for_langs(
                    bid,
                    &ep.id,
                    &cues,
                    &cfg.source_lang,
                    &cfg.target_lang,
                )
                .await;
        }

        // Optional post-translation QA Gate (with lock-safe auto-fix) before export/mux
        if job.run_qa_gate {
            let mut auto_fixes_count = 0usize;
            if job.auto_fix_before_export {
                auto_fixes_count = auto_fix_all_for_lang(&mut cues, 80, &cfg.target_lang);
            }
            let warnings = lint_cues_for_langs(
                &cues,
                glossary,
                20.0,
                42,
                &cfg.source_lang,
                &cfg.target_lang,
            );
            let summary = summarize_qa_warnings(
                &warnings,
                job.auto_fix_before_export,
                auto_fixes_count,
            );
            ep.qa_summary = Some(summary);
            let ep_clone = ep.clone();
            let _ = self
                .db
                .run_blocking(move |db| db.update_batch_episode(&ep_clone))
                .await;
        }

        // Export subtitle & optional soft-mux
        let dest_dir = job
            .output_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(&ep.file_path)
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf()
            });
        fs::create_dir_all(&dest_dir)
            .map_err(|e| (BatchEpisodeStatus::Failed, format!("Create output dir: {e}")))?;

        let sub_fmt = match job.sub_format {
            BatchSubFormat::Ass => SubtitleFormat::Ass,
            BatchSubFormat::Srt => SubtitleFormat::Srt,
        };
        let is_arabic_target = subnova_core::languages::is_arabic_language(&cfg.target_lang);
        let is_rtl_target = subnova_core::languages::is_rtl_language(&cfg.target_lang);
        let target_spec = subnova_core::languages::resolve_language(&cfg.target_lang);
        let suffix: String = if job.output_suffix.trim().is_empty()
            || (job.output_suffix.trim() == ".ara" && !is_arabic_target)
        {
            target_spec
                .map(|s| s.default_suffix.to_string())
                .unwrap_or_else(|| ".ara".to_string())
        } else {
            job.output_suffix.trim().to_string()
        };
        let base_stem = match ep.custom_output_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(c) => sanitize_upload_filename(c),
            None => get_clean_stem(&ep.filename),
        };
        let sub_filename_out = format!("{base_stem}{suffix}.{}", sub_fmt.ext());
        let sub_out_path = resolve_unique_output_path(&dest_dir, &sub_filename_out, &[]);

        let serialized = serialize_subtitles(
            sub_fmt,
            &cues,
            &SerializeOptions {
                mode: ExportMode::Translated,
                font_name: cfg.arabic_font_name.clone(),
                preserve_source_style: job.preserve_source_style,
                raw_ass_header: parsed.raw_ass_header.clone(),
                bidi_rlm_anchor: job.bidi_rlm_anchor && is_rtl_target,
                remap_latin_fonts: is_arabic_target,
                target_lang: Some(cfg.target_lang.clone()),
                ..Default::default()
            },
        );
        let write_path = sub_out_path.clone();
        let write_bytes = serialized.into_bytes();
        tokio::task::spawn_blocking(move || {
            subnova_core::fs_atomic::atomic_write_bytes(&write_path, &write_bytes)
        })
        .await
        .map_err(|e| (BatchEpisodeStatus::Failed, format!("Write subtitle task: {e}")))?
        .map_err(|e| (BatchEpisodeStatus::Failed, format!("Write subtitle: {e}")))?;
        ep.output_sub_path = Some(sub_out_path.to_string_lossy().to_string());
        ep.output_path = ep.output_sub_path.clone();

        if job.run_qa_gate && job.pause_export_on_errors {
            if let Some(ref summary) = ep.qa_summary {
                if summary.error_count > 0 {
                    return Err((
                        BatchEpisodeStatus::Failed,
                        format!(
                            "QA gate paused muxing: {} errors, {} warnings (subtitle saved)",
                            summary.error_count, summary.warning_count
                        ),
                    ));
                }
            }
        }

        if ep.file_type == BatchFileType::Video
            && matches!(job.output_mode, BatchOutputMode::SoftMux | BatchOutputMode::Both)
        {
            ep.status = BatchEpisodeStatus::Muxing;
            let ep_clone = ep.clone();
            let _ = self
                .db
                .run_blocking(move |db| db.update_batch_episode(&ep_clone))
                .await;
            let video_out_name = format!("{base_stem}{suffix}.mkv");
            let video_out_path = resolve_unique_output_path(
                &dest_dir,
                &video_out_name,
                &[PathBuf::from(&ep.file_path)],
            );
            let ws = ws_broadcast.clone();
            let bid = job.id.clone();
            let mux_lang = target_spec.map(|s| s.iso639_2).unwrap_or("ara");
            let mux_title = target_spec
                .map(|s| format!("SubNova {}", s.english_name))
                .unwrap_or_else(|| "SubNova Arabic".to_string());
            let muxed = soft_mux(
                Path::new(&ep.file_path),
                &sub_out_path,
                &video_out_path,
                "mkv",
                mux_lang,
                &mux_title,
                0.0,
                Some(ctrl.cancel.clone()),
                |pct| {
                    ws(
                        "mux_progress",
                        serde_json::json!({
                            "project_id": bid,
                            "percent": pct,
                            "message": format!("Muxing batch episode ({pct}%)"),
                        }),
                    );
                },
            )
            .await
            .map_err(|e| match e {
                subnova_media::MediaError::Cancelled => {
                    (BatchEpisodeStatus::Pending, "Cancelled".to_string())
                }
                other => (BatchEpisodeStatus::Failed, other.to_string()),
            })?;
            ep.output_video_path = Some(muxed.to_string_lossy().to_string());
            ep.output_path = ep.output_video_path.clone();

            if job.output_mode == BatchOutputMode::SoftMux {
                let _ = fs::remove_file(&sub_out_path);
                ep.output_sub_path = None;
            }
        }

        ep.status = BatchEpisodeStatus::Completed;
        ep.error_message = None;
        let ep_clone = ep.clone();
        let _ = self
            .db
            .run_blocking(move |db| db.update_batch_episode(&ep_clone))
            .await;
        Ok(ep)
    }

    #[allow(clippy::too_many_arguments)]
    fn translate_batch_with_bisection<'a>(
        &'a self,
        cfg: &'a TranslationConfig,
        local_adapter: Option<&'a LocalAIAdapter>,
        glossary: &'a [GlossaryEntry],
        items: &'a [(SubtitleCue, String, FormatMetadata)],
        prev_ctx: &'a [SubtitleCue],
        next_ctx: &'a [SubtitleCue],
        series_bible: Option<&'a SeriesBible>,
        speaker_map: &'a HashMap<String, String>,
    ) -> BoxedBatchTranslateFuture<'a> {
        Box::pin(async move {
            match self
                .translate_batch_chunk(
                    cfg,
                    local_adapter,
                    glossary,
                    items,
                    prev_ctx,
                    next_ctx,
                    series_bible,
                    speaker_map,
                )
                .await
            {
                Ok(m) => Ok(m),
                Err(AiError::ContextOverflow(_)) if items.len() > 1 => {
                    let mid = items.len() / 2;
                    let left = self
                        .translate_batch_with_bisection(
                            cfg,
                            local_adapter,
                            glossary,
                            &items[..mid],
                            prev_ctx,
                            next_ctx,
                            series_bible,
                            speaker_map,
                        )
                        .await?;
                    let right = self
                        .translate_batch_with_bisection(
                            cfg,
                            local_adapter,
                            glossary,
                            &items[mid..],
                            prev_ctx,
                            next_ctx,
                            series_bible,
                            speaker_map,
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
    async fn translate_one_by_one(
        &self,
        cfg: &TranslationConfig,
        local_adapter: Option<&LocalAIAdapter>,
        glossary: &[GlossaryEntry],
        items: &[(SubtitleCue, String, FormatMetadata)],
        prev_ctx: &[SubtitleCue],
        next_ctx: &[SubtitleCue],
        series_bible: Option<&SeriesBible>,
        speaker_map: &HashMap<String, String>,
    ) -> AiResult<HashMap<i64, String>> {
        let mut out = HashMap::new();
        for item in items {
            let single = std::slice::from_ref(item);
            let m = self
                .translate_batch_chunk(
                    cfg,
                    local_adapter,
                    glossary,
                    single,
                    prev_ctx,
                    next_ctx,
                    series_bible,
                    speaker_map,
                )
                .await?;
            out.extend(m);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    async fn translate_batch_chunk(
        &self,
        cfg: &TranslationConfig,
        local_adapter: Option<&LocalAIAdapter>,
        glossary: &[GlossaryEntry],
        items: &[(SubtitleCue, String, FormatMetadata)],
        prev_ctx: &[SubtitleCue],
        next_ctx: &[SubtitleCue],
        series_bible: Option<&SeriesBible>,
        speaker_map: &HashMap<String, String>,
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

        let use_tg =
            should_use_translategemma_fast_profile(&cfg.model, &cfg.translategemma_fast_profile);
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

        let (sys_prompt, user_prompt, expect_json) = if use_tg && !cfg.isolated_retry {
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
            let res = adapter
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
            let sys = sys_prompt.unwrap_or_default();
            match cfg.provider {
                ProviderId::Claude => ClaudeAdapter::new(cfg.endpoint_url.as_deref(), key)?
                    .chat(&cfg.model, &sys, &user_prompt, cfg.temperature)
                    .await?
                    .content,
                ProviderId::Gemini => GeminiAdapter::new(cfg.endpoint_url.as_deref(), key)?
                    .chat_with_options(&cfg.model, &sys, &user_prompt, cfg.temperature, expect_json)
                    .await?
                    .content,
                _ => CloudOpenAIAdapter::new(
                    cfg.provider.clone(),
                    cfg.endpoint_url.as_deref(),
                    key,
                )?
                .chat_with_options(&cfg.model, &sys, &user_prompt, cfg.temperature, expect_json)
                .await?
                .content,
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
}
