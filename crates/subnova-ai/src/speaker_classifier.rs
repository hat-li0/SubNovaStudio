//! Chunked pre-pass speaker, addressee & gender classification engine.
//!
//! Runs a read-only classification pass over subtitle cues in deterministic chunks
//! using a 100% static system prompt (KV prefix cache safe) and strict JSON validation.
//! Never mutates `cue.speaker`, `cue.text`, `cue.raw_tags`, `cue.translated_text`,
//! `SeriesBible`, or `glossary`.

use crate::cloud::{resolve_api_key, ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use crate::gemma4_profile::strip_gemma4_thinking;
use crate::local::LocalAIAdapter;
use crate::{AiError, AiResult};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use subnova_core::{
    validate_endpoint_url, CueLabelPatchItem, CueReviewStatus, EmbeddedAiRuntime, GenderLabel,
    GeneratingGuard, GlossaryEntry, LabelSource, Project, ProviderId, SecretVault, SeriesBible,
    SpeakerClassifyStartRequest, SubtitleCue, TranslationConfig,
};
use subnova_subtitles::formatting::{extract_clean_dialogue, is_non_translatable_cue_for_lang};
use subnova_subtitles::tag_guardian::is_vector_drawing_cue;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_CHUNK_SIZE: usize = 30;
pub const MIN_CHUNK_SIZE: usize = 15;
pub const MAX_CHUNK_SIZE: usize = 40;
pub const MIN_BISECT_CHUNK_SIZE: usize = 8;
pub const PREV_CONTEXT_CUES: usize = 5;
pub const NEXT_CONTEXT_CUES: usize = 3;
pub const DEFAULT_CONFIDENCE_THRESHOLD: f32 = 0.65;
pub const MAX_SERIES_BIBLE_PROMPT_CHARS: usize = 2400;

const GENERIC_PLACEHOLDERS: &[&str] = &[
    "man",
    "woman",
    "girl",
    "boy",
    "person",
    "character",
    "speaker",
    "someone",
    "unknown",
    "narrator",
];

#[derive(Debug, Clone)]
pub struct ChunkClassificationUpdate {
    pub chunk_idx: usize,
    pub total_chunks: usize,
    pub patches: Vec<CueLabelPatchItem>,
    pub classified_cues_so_far: usize,
    pub eligible_cues: usize,
    pub skipped_locked: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassificationRunSummary {
    pub total_chunks: usize,
    pub classified_cues: usize,
    pub eligible_cues: usize,
    pub skipped_locked: usize,
}

enum ClassifierBackend {
    Local(LocalAIAdapter),
    OpenAI(CloudOpenAIAdapter),
    Claude(ClaudeAdapter),
    Gemini(GeminiAdapter),
}

pub struct SpeakerClassifierEngine {
    vault: SecretVault,
    embedded_ai: Option<Arc<dyn EmbeddedAiRuntime>>,
}

impl SpeakerClassifierEngine {
    pub fn new(vault: SecretVault) -> Self {
        Self {
            vault,
            embedded_ai: None,
        }
    }

    pub fn with_embedded_ai(mut self, embedded_ai: Arc<dyn EmbeddedAiRuntime>) -> Self {
        self.embedded_ai = Some(embedded_ai);
        self
    }

    pub async fn classify_project<F, Fut>(
        &self,
        project: &Project,
        series_bible: Option<&SeriesBible>,
        req: &SpeakerClassifyStartRequest,
        base_config: &TranslationConfig,
        cancel: CancellationToken,
        mut on_chunk: F,
    ) -> AiResult<ClassificationRunSummary>
    where
        F: FnMut(ChunkClassificationUpdate) -> Fut,
        Fut: std::future::Future<Output = AiResult<()>>,
    {
        let (eligible_indices, skipped_locked) =
            select_eligible_cue_indices_for_lang(&project.cues, req, &project.source_lang);
        let eligible_cues = eligible_indices.len();

        if eligible_cues == 0 {
            return Ok(ClassificationRunSummary {
                total_chunks: 0,
                classified_cues: 0,
                eligible_cues: 0,
                skipped_locked,
            });
        }

        let chunk_size = clamp_chunk_size(req.chunk_size);
        let chunk_index_groups: Vec<Vec<usize>> = eligible_indices
            .chunks(chunk_size)
            .map(|c| c.to_vec())
            .collect();
        let total_chunks = chunk_index_groups.len();

        // Resolve effective model/provider settings.
        let ov = req.model_override.as_ref();
        let provider = ov
            .and_then(|o| o.provider.clone())
            .unwrap_or_else(|| base_config.provider.clone());
        let model = ov
            .and_then(|o| o.model.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| base_config.model.trim())
            .to_string();
        let endpoint_url = ov
            .and_then(|o| o.endpoint_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if provider == base_config.provider {
                    base_config
                        .endpoint_url
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                }
            })
            .map(str::to_string);
        let raw_request_key = ov
            .and_then(|o| o.api_key.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if provider == base_config.provider {
                    base_config
                        .api_key
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                }
            });
        let temperature = ov
            .and_then(|o| o.temperature)
            .unwrap_or(0.1)
            .clamp(0.0, 1.0);
        let num_ctx = ov
            .and_then(|o| o.local_num_ctx)
            .and_then(|v| u32::try_from(v).ok())
            .or(base_config.local_num_ctx);
        let num_batch = ov
            .and_then(|o| o.local_num_batch)
            .and_then(|v| u32::try_from(v).ok())
            .or(base_config.local_num_batch);
        let gpu_yield_ms = ov
            .and_then(|o| o.gpu_yield_ms)
            .or(base_config.gpu_yield_ms)
            .unwrap_or(0);

        if let Some(ref ep) = endpoint_url {
            validate_endpoint_url(ep).map_err(|e| AiError::InvalidEndpoint(e.to_string()))?;
        }

        let backend = self
            .build_backend(
                &provider,
                &model,
                endpoint_url.as_deref(),
                raw_request_key,
            )
            .await?;

        // Build 100% static system prompt once for KV prefix cache reuse across all chunks.
        let system_prompt = build_classifier_system_prompt(series_bible, &project.glossary);

        let mut working_cues = project.cues.clone();
        let mut classified_cues_so_far = 0usize;

        for (chunk_idx, idxs) in chunk_index_groups.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }

            let patches = self
                .classify_index_slice(
                    &backend,
                    &provider,
                    &model,
                    &system_prompt,
                    &working_cues,
                    idxs,
                    &project.speaker_map,
                    series_bible,
                    req,
                    &project.source_lang,
                    temperature,
                    num_batch,
                    num_ctx,
                    gpu_yield_ms,
                    &cancel,
                    true,
                )
                .await?;

            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }

            apply_patches_in_memory(&mut working_cues, &patches);
            classified_cues_so_far = classified_cues_so_far.saturating_add(patches.len());

            on_chunk(ChunkClassificationUpdate {
                chunk_idx,
                total_chunks,
                patches,
                classified_cues_so_far,
                eligible_cues,
                skipped_locked,
            })
            .await?;
        }

        Ok(ClassificationRunSummary {
            total_chunks,
            classified_cues: classified_cues_so_far,
            eligible_cues,
            skipped_locked,
        })
    }

    /// Runs speaker/addressee/gender pre-pass in memory on a cue slice (used by `batch_runner`),
    /// always running non-interactively with `pause_on_low_confidence` disabled.
    #[allow(clippy::too_many_arguments)]
    pub async fn classify_cues_in_memory(
        &self,
        cues: &mut [SubtitleCue],
        source_lang: &str,
        glossary: &[GlossaryEntry],
        speaker_map: &HashMap<String, String>,
        series_bible: Option<&SeriesBible>,
        base_config: &TranslationConfig,
        cancel: CancellationToken,
    ) -> AiResult<ClassificationRunSummary> {
        let req = SpeakerClassifyStartRequest {
            task_id: None,
            confidence_threshold: Some(base_config.speaker_prepass.confidence_threshold),
            model_override: base_config.speaker_prepass.model_override.clone(),
            cue_ids: None,
            chunk_size: base_config.speaker_prepass.chunk_size,
            overwrite_existing: false,
            overwrite_manual: false,
            skip_reviewed: true,
            skip_songs: base_config.skip_songs,
            skip_signs: base_config.skip_signs,
        };
        let (eligible_indices, skipped_locked) =
            select_eligible_cue_indices_for_lang(cues, &req, source_lang);
        let eligible_cues = eligible_indices.len();
        if eligible_cues == 0 {
            return Ok(ClassificationRunSummary {
                total_chunks: 0,
                classified_cues: 0,
                eligible_cues: 0,
                skipped_locked,
            });
        }

        let chunk_size = clamp_chunk_size(req.chunk_size);
        let chunk_index_groups: Vec<Vec<usize>> = eligible_indices
            .chunks(chunk_size)
            .map(|c| c.to_vec())
            .collect();
        let total_chunks = chunk_index_groups.len();

        let ov = req.model_override.as_ref();
        let provider = ov
            .and_then(|o| o.provider.clone())
            .unwrap_or_else(|| base_config.provider.clone());
        let model = ov
            .and_then(|o| o.model.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| base_config.model.trim())
            .to_string();
        let endpoint_url = ov
            .and_then(|o| o.endpoint_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if provider == base_config.provider {
                    base_config
                        .endpoint_url
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                }
            })
            .map(str::to_string);
        let raw_request_key = ov
            .and_then(|o| o.api_key.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if provider == base_config.provider {
                    base_config
                        .api_key
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                } else {
                    None
                }
            });
        let temperature = ov
            .and_then(|o| o.temperature)
            .unwrap_or(0.1)
            .clamp(0.0, 1.0);
        let num_ctx = ov
            .and_then(|o| o.local_num_ctx)
            .and_then(|v| u32::try_from(v).ok())
            .or(base_config.local_num_ctx);
        let num_batch = ov
            .and_then(|o| o.local_num_batch)
            .and_then(|v| u32::try_from(v).ok())
            .or(base_config.local_num_batch);
        let gpu_yield_ms = ov
            .and_then(|o| o.gpu_yield_ms)
            .or(base_config.gpu_yield_ms)
            .unwrap_or(0);

        if let Some(ref ep) = endpoint_url {
            validate_endpoint_url(ep).map_err(|e| AiError::InvalidEndpoint(e.to_string()))?;
        }

        let backend = self
            .build_backend(&provider, &model, endpoint_url.as_deref(), raw_request_key)
            .await?;
        let effective_glossary: &[GlossaryEntry] = if base_config.glossary_injection {
            glossary
        } else {
            &[]
        };
        let system_prompt = build_classifier_system_prompt(series_bible, effective_glossary);

        let mut classified_cues_so_far = 0usize;
        for idxs in &chunk_index_groups {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            let patches = self
                .classify_index_slice(
                    &backend,
                    &provider,
                    &model,
                    &system_prompt,
                    cues,
                    idxs,
                    speaker_map,
                    series_bible,
                    &req,
                    source_lang,
                    temperature,
                    num_batch,
                    num_ctx,
                    gpu_yield_ms,
                    &cancel,
                    true,
                )
                .await?;
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            apply_patches_in_memory(cues, &patches);
            classified_cues_so_far = classified_cues_so_far.saturating_add(patches.len());
        }

        Ok(ClassificationRunSummary {
            total_chunks,
            classified_cues: classified_cues_so_far,
            eligible_cues,
            skipped_locked,
        })
    }

    async fn build_backend(
        &self,
        provider: &ProviderId,
        model: &str,
        endpoint_url: Option<&str>,
        raw_request_key: Option<&str>,
    ) -> AiResult<ClassifierBackend> {
        match provider {
            ProviderId::Embedded => {
                let rt = self.embedded_ai.as_ref().ok_or_else(|| {
                    AiError::ConnectionFailed(
                        "Embedded AI runtime is not available in this server mode".to_string(),
                    )
                })?;
                let ep = rt
                    .ensure_running(Some(model.to_string()))
                    .await
                    .map_err(AiError::ConnectionFailed)?;
                let adapter = LocalAIAdapter::new(
                    ProviderId::Embedded,
                    Some(&ep.base_url),
                    Some(ep.api_key),
                )?;
                Ok(ClassifierBackend::Local(adapter))
            }
            ProviderId::Ollama
            | ProviderId::Lmstudio
            | ProviderId::Llamacpp
            | ProviderId::Vllm => {
                let api_key = raw_request_key.map(str::to_string);
                let adapter = LocalAIAdapter::new(provider.clone(), endpoint_url, api_key)?;
                Ok(ClassifierBackend::Local(adapter))
            }
            ProviderId::Claude => {
                let key = resolve_api_key(provider, raw_request_key, &self.vault);
                let adapter = ClaudeAdapter::new(endpoint_url, key)?;
                Ok(ClassifierBackend::Claude(adapter))
            }
            ProviderId::Gemini => {
                let key = resolve_api_key(provider, raw_request_key, &self.vault);
                let adapter = GeminiAdapter::new(endpoint_url, key)?;
                Ok(ClassifierBackend::Gemini(adapter))
            }
            ProviderId::Openai
            | ProviderId::Deepseek
            | ProviderId::Groq
            | ProviderId::Openrouter => {
                let key = resolve_api_key(provider, raw_request_key, &self.vault);
                let adapter = CloudOpenAIAdapter::new(provider.clone(), endpoint_url, key)?;
                Ok(ClassifierBackend::OpenAI(adapter))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn invoke_llm(
        &self,
        backend: &ClassifierBackend,
        provider: &ProviderId,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        gpu_yield_ms: u64,
        cancel: &CancellationToken,
    ) -> AiResult<String> {
        let _guard = if *provider == ProviderId::Embedded {
            Some(GeneratingGuard::start(self.embedded_ai.clone(), model))
        } else {
            None
        };

        let fut = async {
            let result = match backend {
                ClassifierBackend::Local(adapter) => {
                    // Pass expect_json=false so LocalAIAdapter does not inject the
                    // translation-specific {id, translation} JSON schema for Embedded.
                    adapter
                        .chat(
                            model,
                            Some(system_prompt),
                            user_prompt,
                            temperature,
                            1.05,
                            0.9,
                            0.05,
                            max_tokens,
                            num_batch,
                            num_ctx,
                            gpu_yield_ms,
                            0,
                            false,
                        )
                        .await?
                }
                ClassifierBackend::OpenAI(adapter) => {
                    // Pass expect_json=false so CloudOpenAIAdapter does not append
                    // the translation-specific {"translations": [...]} output contract.
                    adapter
                        .chat_with_options(model, system_prompt, user_prompt, temperature, false)
                        .await?
                }
                ClassifierBackend::Claude(adapter) => {
                    adapter
                        .chat(model, system_prompt, user_prompt, temperature)
                        .await?
                }
                ClassifierBackend::Gemini(adapter) => {
                    adapter
                        .chat_with_options(model, system_prompt, user_prompt, temperature, true)
                        .await?
                }
            };
            Ok::<String, AiError>(result.content)
        };

        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(AiError::Cancelled),
            res = fut => res,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn classify_index_slice(
        &self,
        backend: &ClassifierBackend,
        provider: &ProviderId,
        model: &str,
        system_prompt: &str,
        working_cues: &[SubtitleCue],
        idxs: &[usize],
        speaker_map: &HashMap<String, String>,
        series_bible: Option<&SeriesBible>,
        req: &SpeakerClassifyStartRequest,
        source_lang: &str,
        temperature: f64,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        gpu_yield_ms: u64,
        cancel: &CancellationToken,
        allow_bisect: bool,
    ) -> AiResult<Vec<CueLabelPatchItem>> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }

        let (chunk_cues, prev_ctx, next_ctx) =
            build_context_slices_for_lang(working_cues, idxs, req, source_lang);
        let user_prompt = build_classifier_user_prompt(&chunk_cues, &prev_ctx, &next_ctx, speaker_map);
        let max_tokens = (chunk_cues.len() as u32)
            .saturating_mul(64)
            .clamp(512, 4096);

        let llm_res = self
            .invoke_llm(
                backend,
                provider,
                model,
                system_prompt,
                &user_prompt,
                temperature,
                max_tokens,
                num_batch,
                num_ctx,
                gpu_yield_ms,
                cancel,
            )
            .await;

        let should_bisect_or_fallback = match llm_res {
            Ok(ref raw) => {
                match validate_and_parse_chunk_response(raw, &chunk_cues, speaker_map, series_bible, req)
                {
                    Ok(patches) => return Ok(patches),
                    Err(parse_err) => {
                        tracing::warn!(
                            chunk_len = chunk_cues.len(),
                            error = %parse_err,
                            "Speaker classifier failed to parse chunk response"
                        );
                        true
                    }
                }
            }
            Err(AiError::ContextOverflow(ref msg)) => {
                tracing::warn!(
                    chunk_len = chunk_cues.len(),
                    error = %msg,
                    "Speaker classifier hit context overflow"
                );
                true
            }
            Err(e) => return Err(e),
        };

        if should_bisect_or_fallback && allow_bisect && idxs.len() >= MIN_BISECT_CHUNK_SIZE * 2 {
            let mid = idxs.len() / 2;
            let (left_idxs, right_idxs) = idxs.split_at(mid);

            let mut left_patches = Box::pin(self.classify_index_slice(
                backend,
                provider,
                model,
                system_prompt,
                working_cues,
                left_idxs,
                speaker_map,
                series_bible,
                req,
                source_lang,
                temperature,
                num_batch,
                num_ctx,
                gpu_yield_ms,
                cancel,
                false,
            ))
            .await?;

            let mut updated_working = working_cues.to_vec();
            apply_patches_in_memory(&mut updated_working, &left_patches);

            let right_patches = Box::pin(self.classify_index_slice(
                backend,
                provider,
                model,
                system_prompt,
                &updated_working,
                right_idxs,
                speaker_map,
                series_bible,
                req,
                source_lang,
                temperature,
                num_batch,
                num_ctx,
                gpu_yield_ms,
                cancel,
                false,
            ))
            .await?;

            left_patches.extend(right_patches);
            return Ok(left_patches);
        }

        Ok(build_unknown_fallback_patches(&chunk_cues, speaker_map))
    }
}

pub fn is_diarization_speaker_tag(s: &str) -> bool {
    let bytes = s.trim().as_bytes();
    bytes.len() > 8
        && bytes[..8].eq_ignore_ascii_case(b"SPEAKER_")
        && bytes[8..].iter().all(|b| b.is_ascii_digit())
}

pub fn clamp_chunk_size(raw: Option<usize>) -> usize {
    raw.unwrap_or(DEFAULT_CHUNK_SIZE)
        .clamp(MIN_CHUNK_SIZE, MAX_CHUNK_SIZE)
}

pub fn select_eligible_cue_indices(
    cues: &[SubtitleCue],
    req: &SpeakerClassifyStartRequest,
) -> (Vec<usize>, usize) {
    select_eligible_cue_indices_for_lang(cues, req, "en")
}

pub fn select_eligible_cue_indices_for_lang(
    cues: &[SubtitleCue],
    req: &SpeakerClassifyStartRequest,
    source_lang: &str,
) -> (Vec<usize>, usize) {
    let id_filter: Option<HashSet<i64>> = req
        .cue_ids
        .as_ref()
        .map(|ids| ids.iter().copied().collect());

    let mut eligible = Vec::new();
    let mut skipped_locked = 0usize;

    for (idx, cue) in cues.iter().enumerate() {
        if let Some(ref filter) = id_filter {
            if !filter.contains(&cue.id) {
                continue;
            }
        }
        if cue.review_status.is_locked() {
            skipped_locked = skipped_locked.saturating_add(1);
            continue;
        }
        if req.skip_reviewed && cue.review_status == CueReviewStatus::Reviewed {
            skipped_locked = skipped_locked.saturating_add(1);
            continue;
        }
        if is_non_translatable_cue_for_lang(cue, req.skip_songs, req.skip_signs, source_lang) {
            continue;
        }
        if is_vector_drawing_cue(&cue.text) {
            continue;
        }
        let (clean, _) = extract_clean_dialogue(&cue.text);
        if clean.trim().is_empty() {
            continue;
        }
        if cue.label_source == Some(LabelSource::Manual) && !req.overwrite_manual {
            continue;
        }
        if cue.label_source == Some(LabelSource::AiPrepass) && !req.overwrite_existing {
            continue;
        }
        eligible.push(idx);
    }

    (eligible, skipped_locked)
}

pub fn build_classifier_system_prompt(
    series_bible: Option<&SeriesBible>,
    glossary: &[GlossaryEntry],
) -> String {
    let mut prompt = String::from(
        "You are a subtitle speaker, addressee, and grammatical gender classifier.\n\
         Classify each target cue using only the dialogue, provided speaker hints, and read-only context.\n\
         Output STRICT JSON only, with no markdown fences, explanations, or extra keys:\n\
         {\"labels\":[{\"id\":12,\"s\":\"CharacterName\",\"sg\":\"male|female|plural|unknown\",\"a\":\"AddresseeName\",\"ag\":\"male|female|plural|unknown\",\"c\":0.92}]}\n\
         Rules:\n\
         - Include one object per target cue ID using exact integer IDs from [Target Cues].\n\
         - Use exact character names from the roster below when known.\n\
         - NEVER invent generic placeholder names such as Man, Woman, Girl, Boy, Person, Character, Speaker, Someone, Unknown, Narrator, or SPEAKER_XX tags.\n\
         - Use \"unknown\" for sg or ag and empty string \"\" for s or a whenever uncertain.\n\
         - Allowed gender values for sg and ag: \"male\", \"female\", \"plural\", \"unknown\".\n\
         - c is your confidence score from 0.0 to 1.0.",
    );

    let mut roster_block = String::new();

    if let Some(bible) = series_bible {
        let mut chars: Vec<_> = bible
            .characters
            .iter()
            .filter(|c| !c.name.trim().is_empty())
            .collect();
        chars.sort_by_key(|a| a.name.to_lowercase());

        if !chars.is_empty() {
            let mut section = String::from("\n\nKNOWN CHARACTERS:\n");
            for c in chars {
                let mut parts = vec![c.name.trim().to_string()];
                if !c.arabic_name.trim().is_empty() {
                    parts.push(format!("ar={}", c.arabic_name.trim()));
                }
                if !c.aliases.is_empty() {
                    let aliases: Vec<&str> = c
                        .aliases
                        .iter()
                        .map(String::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !aliases.is_empty() {
                        parts.push(format!("aliases={}", aliases.join("/")));
                    }
                }
                let gender = c.gender.trim();
                if !gender.is_empty() {
                    parts.push(format!("gender={gender}"));
                }
                if !c.pronoun_lock.trim().is_empty() {
                    parts.push(format!("pronoun_lock={}", c.pronoun_lock.trim()));
                }
                if !c.speech_register.trim().is_empty() {
                    parts.push(format!("register={}", c.speech_register.trim()));
                }
                let line = format!("- {}\n", parts.join(" | "));
                if roster_block.len() + section.len() + line.len() > MAX_SERIES_BIBLE_PROMPT_CHARS
                {
                    break;
                }
                section.push_str(&line);
            }
            roster_block.push_str(&section);
        }
    }

    fn is_forbidden(val: Option<&str>) -> bool {
        val.map(str::trim)
            .is_some_and(|s| s.eq_ignore_ascii_case("forbidden") || s == "ممنوع")
    }
    fn valid_char_gender(val: Option<&str>) -> Option<&str> {
        let trimmed = val?.trim();
        if trimmed.eq_ignore_ascii_case("male")
            || trimmed.eq_ignore_ascii_case("female")
            || trimmed.eq_ignore_ascii_case("plural")
            || trimmed.eq_ignore_ascii_case("neutral")
        {
            Some(trimmed)
        } else {
            None
        }
    }

    let mut char_glossary: Vec<&GlossaryEntry> = glossary
        .iter()
        .filter(|g| {
            !g.term.trim().is_empty()
                && !is_forbidden(g.category.as_deref())
                && !is_forbidden(g.gender.as_deref())
                && (g
                    .category
                    .as_deref()
                    .is_some_and(|cat| cat.trim().eq_ignore_ascii_case("character"))
                    || valid_char_gender(g.gender.as_deref()).is_some())
        })
        .collect();
    char_glossary.sort_by_key(|a| a.term.to_lowercase());

    if !char_glossary.is_empty() && roster_block.len() < MAX_SERIES_BIBLE_PROMPT_CHARS {
        let mut section = String::from("\n\nGLOSSARY CHARACTERS:\n");
        let mut added_any = false;
        for g in char_glossary {
            let mut line = format!("- {}", g.term.trim());
            if !g.target.trim().is_empty() {
                line.push_str(&format!(" = {}", g.target.trim()));
            }
            if let Some(gen) = valid_char_gender(g.gender.as_deref()) {
                line.push_str(&format!(" | gender={gen}"));
            }
            if !g.aliases.is_empty() {
                let aliases: Vec<&str> = g
                    .aliases
                    .iter()
                    .map(String::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !aliases.is_empty() {
                    line.push_str(&format!(" | aliases={}", aliases.join("/")));
                }
            }
            line.push('\n');
            if roster_block.len() + section.len() + line.len() > MAX_SERIES_BIBLE_PROMPT_CHARS {
                break;
            }
            section.push_str(&line);
            added_any = true;
        }
        if added_any {
            roster_block.push_str(&section);
        }
    }

    prompt.push_str(&roster_block);
    prompt
}

pub fn build_classifier_user_prompt(
    chunk: &[SubtitleCue],
    prev_ctx: &[SubtitleCue],
    next_ctx: &[SubtitleCue],
    speaker_map: &HashMap<String, String>,
) -> String {
    let mut sections = Vec::new();

    if !prev_ctx.is_empty() {
        let start = prev_ctx.len().saturating_sub(PREV_CONTEXT_CUES);
        let mut lines = Vec::with_capacity(prev_ctx.len() - start);
        for cue in &prev_ctx[start..] {
            let (clean, _) = extract_clean_dialogue(&cue.text);
            let single = single_line_dialogue(&clean);
            let spk = cue
                .classified_speaker
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| resolve_seeded_speaker(cue, speaker_map))
                .unwrap_or_else(|| "?".to_string());
            let sg = cue.speaker_gender.unwrap_or(GenderLabel::Unknown).as_str();
            let addr_part = match (
                cue.addressee.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                cue.addressee_gender,
            ) {
                (Some(a), Some(ag)) => format!(" -> {a} ({})", ag.as_str()),
                (Some(a), None) => format!(" -> {a}"),
                (None, Some(ag)) if ag.is_known() => format!(" -> ? ({})", ag.as_str()),
                _ => String::new(),
            };
            lines.push(format!("[{}] {} ({}){} : {}", cue.id, spk, sg, addr_part, single));
        }
        sections.push(format!(
            "[Previous Context - Read Only]\n{}",
            lines.join("\n")
        ));
    }

    let mut target_lines = Vec::with_capacity(chunk.len());
    for cue in chunk {
        let (clean, _) = extract_clean_dialogue(&cue.text);
        let single = single_line_dialogue(&clean);
        let hint = resolve_seeded_speaker(cue, speaker_map)
            .map(|s| format!("({s}) "))
            .unwrap_or_default();
        target_lines.push(format!("[{}] {hint}{single}", cue.id));
    }
    sections.push(format!("[Target Cues]\n{}", target_lines.join("\n")));

    if !next_ctx.is_empty() {
        let mut lines = Vec::with_capacity(next_ctx.len().min(NEXT_CONTEXT_CUES));
        for cue in next_ctx.iter().take(NEXT_CONTEXT_CUES) {
            let (clean, _) = extract_clean_dialogue(&cue.text);
            let single = single_line_dialogue(&clean);
            let hint = resolve_seeded_speaker(cue, speaker_map)
                .map(|s| format!("({s}) "))
                .unwrap_or_default();
            lines.push(format!("[{}] {hint}{single}", cue.id));
        }
        sections.push(format!(
            "[Upcoming Context - Read Only]\n{}",
            lines.join("\n")
        ));
    }

    sections.join("\n\n")
}

#[derive(Debug, Deserialize)]
struct RawLabelsEnvelope {
    labels: Vec<RawLabelItem>,
}

#[derive(Debug, Deserialize)]
struct RawLabelItem {
    id: i64,
    #[serde(default)]
    s: Option<String>,
    #[serde(default)]
    sg: Option<String>,
    #[serde(default)]
    a: Option<String>,
    #[serde(default)]
    ag: Option<String>,
    #[serde(default)]
    c: Option<f32>,
}

pub fn validate_and_parse_chunk_response(
    raw: &str,
    chunk_cues: &[SubtitleCue],
    speaker_map: &HashMap<String, String>,
    series_bible: Option<&SeriesBible>,
    req: &SpeakerClassifyStartRequest,
) -> Result<Vec<CueLabelPatchItem>, String> {
    let (without_thinking, _) = strip_gemma4_thinking(raw);
    let cleaned = sanitize_json_payload(&without_thinking);
    if cleaned.is_empty() {
        return Err("Empty classifier response after stripping thinking/fences".to_string());
    }

    let items: Vec<RawLabelItem> = if let Ok(env) = serde_json::from_str::<RawLabelsEnvelope>(&cleaned)
    {
        env.labels
    } else if let Ok(arr) = serde_json::from_str::<Vec<RawLabelItem>>(&cleaned) {
        arr
    } else {
        return Err("Failed to parse classifier JSON payload".to_string());
    };

    let cue_by_id: HashMap<i64, &SubtitleCue> = chunk_cues.iter().map(|c| (c.id, c)).collect();
    let allowed_bible_names = collect_series_bible_names(series_bible);
    let threshold = req
        .confidence_threshold
        .unwrap_or(DEFAULT_CONFIDENCE_THRESHOLD)
        .clamp(0.0, 1.0);

    let mut seen_ids = HashSet::new();
    let mut patches = Vec::new();

    for item in items {
        let Some(cue) = cue_by_id.get(&item.id).copied() else {
            continue;
        };
        if !seen_ids.insert(item.id) {
            continue;
        }

        let confidence = match item.c {
            Some(v) if v.is_finite() => v.clamp(0.0, 1.0),
            _ => 0.0,
        };

        let non_diar_ass_speaker = cue
            .speaker
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !is_diarization_speaker_tag(s))
            .map(str::to_string);

        let mapped_diar_speaker = cue
            .speaker
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && is_diarization_speaker_tag(s))
            .and_then(|tag| speaker_map.get(tag))
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_string);

        let seeded_speaker = non_diar_ass_speaker.clone().or(mapped_diar_speaker.clone());

        if confidence < threshold {
            patches.push(CueLabelPatchItem {
                cue_id: cue.id,
                classified_speaker: Some(seeded_speaker),
                speaker_gender: Some(Some(GenderLabel::Unknown)),
                addressee: Some(None),
                addressee_gender: Some(Some(GenderLabel::Unknown)),
                label_confidence: Some(Some(confidence)),
                label_source: Some(Some(LabelSource::AiPrepass)),
            });
            continue;
        }

        let parsed_speaker = sanitize_character_name(item.s.as_deref(), &allowed_bible_names);
        let parsed_addressee = sanitize_character_name(item.a.as_deref(), &allowed_bible_names);
        let speaker_gender = item
            .sg
            .as_deref()
            .map(GenderLabel::parse)
            .unwrap_or(GenderLabel::Unknown);
        let addressee_gender = item
            .ag
            .as_deref()
            .map(GenderLabel::parse)
            .unwrap_or(GenderLabel::Unknown);

        let final_speaker = if let Some(ass_name) = non_diar_ass_speaker {
            if req.overwrite_existing {
                parsed_speaker.or(Some(ass_name))
            } else {
                Some(ass_name)
            }
        } else if let Some(mapped_name) = mapped_diar_speaker {
            if req.overwrite_existing {
                parsed_speaker.or(Some(mapped_name))
            } else {
                Some(mapped_name)
            }
        } else {
            parsed_speaker
        };

        patches.push(CueLabelPatchItem {
            cue_id: cue.id,
            classified_speaker: Some(final_speaker),
            speaker_gender: Some(Some(speaker_gender)),
            addressee: Some(parsed_addressee),
            addressee_gender: Some(Some(addressee_gender)),
            label_confidence: Some(Some(confidence)),
            label_source: Some(Some(LabelSource::AiPrepass)),
        });
    }

    if patches.is_empty() {
        return Err("Classifier JSON contained 0 valid in-chunk cue IDs".to_string());
    }

    Ok(patches)
}

fn single_line_dialogue(clean: &str) -> String {
    clean
        .replace("\r\n", " / ")
        .replace(['\n', '\r'], " / ")
        .trim()
        .to_string()
}

fn resolve_seeded_speaker(cue: &SubtitleCue, speaker_map: &HashMap<String, String>) -> Option<String> {
    let raw = cue.speaker.as_deref()?.trim();
    if raw.is_empty() {
        return None;
    }
    if is_diarization_speaker_tag(raw) {
        speaker_map
            .get(raw)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    } else {
        Some(raw.to_string())
    }
}

fn collect_series_bible_names(series_bible: Option<&SeriesBible>) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Some(bible) = series_bible {
        for c in &bible.characters {
            let name = c.name.trim().to_ascii_lowercase();
            if !name.is_empty() {
                names.insert(name);
            }
            let ar = c.arabic_name.trim().to_ascii_lowercase();
            if !ar.is_empty() {
                names.insert(ar);
            }
            for alias in &c.aliases {
                let a = alias.trim().to_ascii_lowercase();
                if !a.is_empty() {
                    names.insert(a);
                }
            }
        }
    }
    names
}

fn sanitize_character_name(raw: Option<&str>, bible_names: &HashSet<String>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if bible_names.contains(&lower) {
        return Some(trimmed.to_string());
    }
    if GENERIC_PLACEHOLDERS.contains(&lower.as_str()) {
        return None;
    }
    if is_diarization_speaker_tag(trimmed) {
        return None;
    }
    Some(trimmed.to_string())
}

fn sanitize_json_payload(raw: &str) -> String {
    let mut text = raw.trim().to_string();

    if let Some(stripped) = strip_markdown_code_fence(&text) {
        text = stripped.trim().to_string();
    }

    if let Some(extracted) = extract_outer_json(&text) {
        text = extracted;
    }

    strip_trailing_commas(&text)
}

fn strip_markdown_code_fence(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    let start = trimmed.find("```")?;
    let after_open = &trimmed[start + 3..];
    let after_lang = if let Some(nl) = after_open.find('\n') {
        &after_open[nl + 1..]
    } else {
        after_open
    };
    let end = after_lang.rfind("```")?;
    Some(&after_lang[..end])
}

fn extract_outer_json(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return Some(trimmed.to_string());
    }
    let obj_bounds = trimmed.find('{').zip(trimmed.rfind('}'));
    let arr_bounds = trimmed.find('[').zip(trimmed.rfind(']'));
    match (obj_bounds, arr_bounds) {
        (Some((os, oe)), Some((as_, _ae))) if os <= as_ && os < oe => {
            Some(trimmed[os..=oe].to_string())
        }
        (_, Some((as_, ae))) if as_ < ae => Some(trimmed[as_..=ae].to_string()),
        (Some((os, oe)), _) if os < oe => Some(trimmed[os..=oe].to_string()),
        _ => None,
    }
}

fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }

        if ch == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }

        out.push(ch);
        i += 1;
    }

    out
}

fn is_context_eligible_cue(
    cue: &SubtitleCue,
    req: &SpeakerClassifyStartRequest,
    source_lang: &str,
) -> bool {
    if is_non_translatable_cue_for_lang(cue, req.skip_songs, req.skip_signs, source_lang) {
        return false;
    }
    if is_vector_drawing_cue(&cue.text) {
        return false;
    }
    let (clean, _) = extract_clean_dialogue(&cue.text);
    !clean.trim().is_empty()
}

pub fn build_context_slices(
    working_cues: &[SubtitleCue],
    idxs: &[usize],
    req: &SpeakerClassifyStartRequest,
) -> (Vec<SubtitleCue>, Vec<SubtitleCue>, Vec<SubtitleCue>) {
    build_context_slices_for_lang(working_cues, idxs, req, "en")
}

pub fn build_context_slices_for_lang(
    working_cues: &[SubtitleCue],
    idxs: &[usize],
    req: &SpeakerClassifyStartRequest,
    source_lang: &str,
) -> (Vec<SubtitleCue>, Vec<SubtitleCue>, Vec<SubtitleCue>) {
    let chunk_cues: Vec<SubtitleCue> = idxs
        .iter()
        .filter_map(|&i| working_cues.get(i).cloned())
        .collect();

    let first_idx = idxs.first().copied().unwrap_or(0);
    let last_idx = idxs.last().copied().unwrap_or(0);

    let mut prev_ctx: Vec<SubtitleCue> = (0..first_idx)
        .rev()
        .filter_map(|i| working_cues.get(i))
        .filter(|cue| is_context_eligible_cue(cue, req, source_lang))
        .take(PREV_CONTEXT_CUES)
        .cloned()
        .collect();
    prev_ctx.reverse();

    let next_start = last_idx.saturating_add(1).min(working_cues.len());
    let next_ctx: Vec<SubtitleCue> = (next_start..working_cues.len())
        .filter_map(|i| working_cues.get(i))
        .filter(|cue| is_context_eligible_cue(cue, req, source_lang))
        .take(NEXT_CONTEXT_CUES)
        .cloned()
        .collect();

    (chunk_cues, prev_ctx, next_ctx)
}

fn apply_patches_in_memory(working_cues: &mut [SubtitleCue], patches: &[CueLabelPatchItem]) {
    let idx_by_id: HashMap<i64, usize> = working_cues
        .iter()
        .enumerate()
        .map(|(idx, cue)| (cue.id, idx))
        .collect();

    for patch in patches {
        let Some(&idx) = idx_by_id.get(&patch.cue_id) else {
            continue;
        };
        if let Some(cue) = working_cues.get_mut(idx) {
            let incoming_source = match patch.label_source {
                Some(Some(s)) => Some(s),
                _ => None,
            };
            let lower_precedence = match (cue.label_source, incoming_source) {
                (Some(cur), Some(inc)) => inc.precedence_rank() < cur.precedence_rank(),
                _ => false,
            };
            if let Some(ref val) = patch.classified_speaker {
                if !lower_precedence || cue.classified_speaker.is_none() {
                    cue.classified_speaker = val.clone();
                }
            }
            if let Some(ref val) = patch.speaker_gender {
                if !lower_precedence || cue.speaker_gender.is_none_or(|g| !g.is_known()) {
                    cue.speaker_gender = *val;
                }
            }
            if let Some(ref val) = patch.addressee {
                if !lower_precedence || cue.addressee.is_none() {
                    cue.addressee = val.clone();
                }
            }
            if let Some(ref val) = patch.addressee_gender {
                if !lower_precedence || cue.addressee_gender.is_none_or(|g| !g.is_known()) {
                    cue.addressee_gender = *val;
                }
            }
            if let Some(ref val) = patch.label_confidence {
                if !lower_precedence || cue.label_confidence.is_none() {
                    cue.label_confidence = *val;
                }
            }
            if let Some(ref val) = patch.label_source {
                if !lower_precedence {
                    cue.label_source = *val;
                }
            }
        }
    }
}

fn build_unknown_fallback_patches(
    chunk_cues: &[SubtitleCue],
    speaker_map: &HashMap<String, String>,
) -> Vec<CueLabelPatchItem> {
    chunk_cues
        .iter()
        .map(|cue| CueLabelPatchItem {
            cue_id: cue.id,
            classified_speaker: Some(resolve_seeded_speaker(cue, speaker_map)),
            speaker_gender: Some(Some(GenderLabel::Unknown)),
            addressee: Some(None),
            addressee_gender: Some(Some(GenderLabel::Unknown)),
            label_confidence: Some(Some(0.0)),
            label_source: Some(Some(LabelSource::AiPrepass)),
        })
        .collect()
}

/// Returns cue IDs (from `eligible_ids`) whose AI pre-pass classification is missing
/// a concrete speaker/gender or falls below `threshold`.
pub fn collect_low_confidence_cue_ids(
    cues: &[SubtitleCue],
    eligible_ids: &HashSet<i64>,
    threshold: f32,
) -> Vec<i64> {
    cues.iter()
        .filter(|cue| eligible_ids.contains(&cue.id))
        .filter(|cue| cue.label_source == Some(LabelSource::AiPrepass))
        .filter(|cue| {
            let missing_speaker = cue
                .classified_speaker
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty();
            let unknown_gender = matches!(cue.speaker_gender, None | Some(GenderLabel::Unknown));
            let low_conf = cue.label_confidence.is_some_and(|c| c < threshold);
            missing_speaker || unknown_gender || low_conf
        })
        .map(|cue| cue.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_eligible_skips_reviewed_manual_songs_and_existing_ai_when_configured() {
        let cues = vec![
            SubtitleCue {
                id: 1,
                text: "Hello".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                text: "Manual line".to_string(),
                label_source: Some(LabelSource::Manual),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                text: "Existing AI line".to_string(),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
            SubtitleCue {
                id: 4,
                text: "Reviewed line".to_string(),
                review_status: CueReviewStatus::Reviewed,
                ..Default::default()
            },
            SubtitleCue {
                id: 5,
                text: "Locked line".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            },
            SubtitleCue {
                id: 6,
                text: "Opening song".to_string(),
                style: Some("OP_Eng".to_string()),
                ..Default::default()
            },
        ];

        let req = SpeakerClassifyStartRequest {
            skip_songs: true,
            skip_signs: true,
            skip_reviewed: true,
            overwrite_existing: false,
            overwrite_manual: false,
            ..Default::default()
        };
        let (eligible, skipped_protected) = select_eligible_cue_indices(&cues, &req);
        assert_eq!(eligible, vec![0]);
        assert_eq!(skipped_protected, 2);

        let req_overwrite = SpeakerClassifyStartRequest {
            overwrite_existing: true,
            ..req
        };
        let (eligible2, _) = select_eligible_cue_indices(&cues, &req_overwrite);
        assert_eq!(eligible2, vec![0, 2]);
    }

    #[test]
    fn collect_low_confidence_cue_ids_matches_threshold_and_unknown_gender() {
        let cues = vec![
            SubtitleCue {
                id: 1,
                classified_speaker: Some("Kael".to_string()),
                speaker_gender: Some(GenderLabel::Male),
                label_confidence: Some(0.92),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                classified_speaker: Some("Lyra".to_string()),
                speaker_gender: Some(GenderLabel::Female),
                label_confidence: Some(0.45),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                classified_speaker: Some("Kael".to_string()),
                speaker_gender: Some(GenderLabel::Unknown),
                label_confidence: Some(0.95),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
            SubtitleCue {
                id: 4,
                classified_speaker: Some("Lyra".to_string()),
                speaker_gender: Some(GenderLabel::Female),
                label_confidence: Some(0.30),
                label_source: Some(LabelSource::Manual),
                ..Default::default()
            },
        ];
        let eligible: HashSet<i64> = [1, 2, 3, 4].into_iter().collect();
        assert_eq!(
            collect_low_confidence_cue_ids(&cues, &eligible, 0.65),
            vec![2, 3]
        );
    }

    #[test]
    fn build_context_slices_for_lang_preserves_japanese_and_chinese_dialogue_when_skip_songs_true() {
        let req = SpeakerClassifyStartRequest {
            task_id: None,
            chunk_size: None,
            confidence_threshold: None,
            overwrite_existing: false,
            overwrite_manual: false,
            skip_songs: true,
            skip_signs: false,
            skip_reviewed: false,
            cue_ids: None,
            model_override: None,
        };
        let ja_cues = vec![
            SubtitleCue {
                id: 1,
                text: "おはようございます".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                text: "何をしているんだ？".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                text: "早く行こう！".to_string(),
                ..Default::default()
            },
        ];
        let (_chunk, prev_ja, next_ja) = build_context_slices_for_lang(&ja_cues, &[1], &req, "ja");
        assert_eq!(prev_ja.len(), 1);
        assert_eq!(prev_ja[0].id, 1);
        assert_eq!(next_ja.len(), 1);
        assert_eq!(next_ja[0].id, 3);

        let zh_cues = vec![
            SubtitleCue {
                id: 10,
                text: "你在做什么？".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 11,
                text: "我们快走吧！".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 12,
                text: "好的，我知道了。".to_string(),
                ..Default::default()
            },
        ];
        let (_chunk, prev_zh, next_zh) = build_context_slices_for_lang(&zh_cues, &[1], &req, "zh");
        assert_eq!(prev_zh.len(), 1);
        assert_eq!(prev_zh[0].id, 10);
        assert_eq!(next_zh.len(), 1);
        assert_eq!(next_zh[0].id, 12);
    }
}
