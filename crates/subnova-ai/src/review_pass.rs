//! Optional second-pass subtitle review engine.
//!
//! Reviews translated draft cues in chunks of 20-30 with read-only neighbor context,
//! returning only changed cues as structured JSON. Every patch must pass the ASS
//! tag guardian, approved glossary/Series Bible normalization, and verifier before
//! it can be applied. Never mutates `reviewed`, `locked`, or `manually_edited` cues,
//! signs, songs (when `skip_songs` is on), vector drawings, timings, or styles.

use crate::cloud::{resolve_api_key, ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use crate::continuity::build_compact_series_bible_context_with_speakers;
use crate::gemma4_profile::strip_gemma4_thinking;
use crate::glossary_normalizer::normalize_glossary_terms;
use crate::local::LocalAIAdapter;
use crate::prompt_builder::match_batch_glossary;
use crate::verifier::{
    collect_known_actor_names, detect_untranslated_reason_for_cue,
    postprocess_translation_for_lang, strip_leaked_actor_prefixes_with_actors,
};
use crate::{AiError, AiResult};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use subnova_core::{
    CueReviewStatus, EmbeddedAiRuntime, GeneratingGuard, GlossaryEntry, Project, ProviderId,
    ReviewModelOverride, ReviewPatchDiff, SecondPassReviewSummary, SecretVault, SeriesBible,
    SubtitleCue, TranslationConfig,
};
use subnova_subtitles::formatting::{extract_clean_dialogue, is_non_translatable_cue_for_lang};
use subnova_subtitles::tag_guardian::{is_vector_drawing_cue, protect_ass_tags};
use tokio_util::sync::CancellationToken;

pub const NEIGHBOR_CONTEXT_CUES: usize = 2;
pub const MAX_REVIEW_SERIES_BIBLE_CHARS: usize = 1000;
const STRAY_PLACEHOLDER_PREFIX: &str = "__SNTAG";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawReviewPatch {
    pub id: i64,
    pub translation: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedReviewModel {
    pub provider: ProviderId,
    pub model: String,
    pub endpoint_url: Option<String>,
    pub api_key: Option<String>,
    pub temperature: f64,
    pub local_num_ctx: Option<u32>,
    pub local_num_batch: Option<u32>,
    pub gpu_yield_ms: u64,
}

impl ResolvedReviewModel {
    pub fn from_config(
        base: &TranslationConfig,
        override_opt: Option<&ReviewModelOverride>,
    ) -> Self {
        let ov = override_opt;
        let provider = ov
            .and_then(|o| o.provider.clone())
            .unwrap_or_else(|| base.provider.clone());
        let model = ov
            .and_then(|o| o.model.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| base.model.clone());
        let endpoint_url = ov
            .and_then(|o| o.endpoint_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                if provider == base.provider {
                    base.endpoint_url.clone()
                } else {
                    None
                }
            });
        let api_key = ov
            .and_then(|o| o.api_key.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                if provider == base.provider {
                    base.api_key.clone()
                } else {
                    None
                }
            });
        let temperature = ov
            .and_then(|o| o.temperature)
            .unwrap_or(0.1)
            .clamp(0.0, 0.15);
        let local_num_ctx = ov
            .and_then(|o| o.local_num_ctx)
            .or(base.local_num_ctx);
        let local_num_batch = ov
            .and_then(|o| o.local_num_batch)
            .or(base.local_num_batch);
        let gpu_yield_ms = ov
            .and_then(|o| o.gpu_yield_ms)
            .or(base.gpu_yield_ms)
            .unwrap_or(0);

        Self {
            provider,
            model,
            endpoint_url,
            api_key,
            temperature,
            local_num_ctx,
            local_num_batch,
            gpu_yield_ms,
        }
    }

    pub fn label(&self) -> String {
        format!("{:?} / {}", self.provider, self.model)
    }
}

pub fn is_cue_protected_from_review(cue: &SubtitleCue) -> bool {
    matches!(
        cue.review_status,
        CueReviewStatus::Reviewed | CueReviewStatus::Locked
    ) || cue.manually_edited
}

pub fn is_cue_review_eligible(cue: &SubtitleCue, skip_songs: bool, skip_signs: bool) -> bool {
    is_cue_review_eligible_for_lang(cue, skip_songs, skip_signs, "en")
}

pub fn is_cue_review_eligible_for_lang(
    cue: &SubtitleCue,
    skip_songs: bool,
    skip_signs: bool,
    source_lang: &str,
) -> bool {
    if is_cue_protected_from_review(cue) {
        return false;
    }
    if cue.translated_text.trim().is_empty() {
        return false;
    }
    if is_vector_drawing_cue(&cue.text) || is_vector_drawing_cue(&cue.translated_text) {
        return false;
    }
    if is_non_translatable_cue_for_lang(cue, skip_songs, skip_signs, source_lang) {
        return false;
    }
    let (clean_src, _) = extract_clean_dialogue(&cue.text);
    let (clean_tr, _) = extract_clean_dialogue(&cue.translated_text);
    !clean_src.trim().is_empty() && !clean_tr.trim().is_empty()
}

pub fn is_cue_review_eligible_for_scope(
    cue: &SubtitleCue,
    skip_songs: bool,
    skip_signs: bool,
    flagged_only: bool,
) -> bool {
    is_cue_review_eligible_for_scope_and_lang(cue, skip_songs, skip_signs, flagged_only, "en")
}

pub fn is_cue_review_eligible_for_scope_and_lang(
    cue: &SubtitleCue,
    skip_songs: bool,
    skip_signs: bool,
    flagged_only: bool,
    source_lang: &str,
) -> bool {
    if flagged_only && cue.review_status != CueReviewStatus::Flagged {
        return false;
    }
    is_cue_review_eligible_for_lang(cue, skip_songs, skip_signs, source_lang)
}

/// Static KV-cache-friendly system prompt for second-pass review.
pub fn build_review_system_prompt(target_lang: &str, allow_dialect: bool) -> String {
    build_review_system_prompt_for_langs("English", target_lang, allow_dialect)
}

pub fn build_review_system_prompt_for_langs(
    source_lang: &str,
    target_lang: &str,
    allow_dialect: bool,
) -> String {
    let src_name = subnova_core::languages::normalize_lang_for_prompt(source_lang);
    let tgt_name = subnova_core::languages::normalize_lang_for_prompt(target_lang);
    let is_arabic = subnova_core::languages::is_arabic_language(target_lang);
    if !is_arabic {
        return format!(
            "You are a senior subtitle editor reviewing {src_name} to {tgt_name} draft translations.\n\
Fix ONLY clear errors in:\n\
1. Meaning or mistranslation.\n\
2. Speaker/addressee gender or number agreement (use speaker/addressee labels in `meta` when provided).\n\
3. Broken, awkward, or ungrammatical {tgt_name} sentences.\n\
\n\
Strict rules:\n\
- Do NOT rewrite lines that are already accurate, natural, and grammatical.\n\
- Do NOT change approved glossary spellings or proper character names.\n\
- Do NOT add speaker prefixes (like 'Name:' or '->') or explanatory commentary.\n\
- Preserve any ASS override tags ({{...}}) and line breaks (\\N) exactly as shown.\n\
- Output ONLY a JSON array of changed cues: [{{\"id\": 12, \"translation\": \"...\", \"reason\": \"meaning|gender|grammar\"}}].\n\
- If no cues need changes, output exactly: []"
        );
    }

    let register_rule = if allow_dialect {
        "Preserve the requested Arabic dialect register consistently."
    } else {
        "Keep strictly Modern Standard Arabic (الفصحى). Never introduce colloquial dialect tokens."
    };
    format!(
        "You are a senior subtitle editor reviewing {src_name} to {tgt_name} draft translations.\n\
Fix ONLY clear errors in:\n\
1. Meaning or mistranslation.\n\
2. Arabic gender or number agreement (separate speaker_gender for 1st-person predicates from addressee_gender for 2nd-person pronouns/verbs/imperatives using `meta` labels when provided).\n\
3. Broken, awkward, or ungrammatical Arabic sentences.\n\
\n\
Strict rules:\n\
- Do NOT rewrite lines that are already accurate, natural, and grammatical.\n\
- Do NOT change approved glossary spellings or proper character names.\n\
- {register_rule}\n\
- Do NOT add speaker prefixes (like 'Name:' or '->') or explanatory commentary.\n\
- Preserve any ASS override tags ({{...}}) and line breaks (\\N) exactly as shown.\n\
- Output ONLY a JSON array of changed cues: [{{\"id\": 12, \"translation\": \"...\", \"reason\": \"meaning|gender|grammar\"}}].\n\
- If no cues need changes, output exactly: []"
    )
}

fn format_cue_role_metadata(cue: &SubtitleCue) -> String {
    let mut parts = Vec::new();
    let speaker = cue
        .classified_speaker
        .as_deref()
        .or(cue.speaker.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(sp) = speaker {
        if let Some(g) = cue.speaker_gender {
            parts.push(format!("speaker={sp}({})", g.as_str()));
        } else {
            parts.push(format!("speaker={sp}"));
        }
    } else if let Some(g) = cue.speaker_gender {
        parts.push(format!("speaker_gender={}", g.as_str()));
    }
    if let Some(addr) = cue
        .addressee
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(g) = cue.addressee_gender {
            parts.push(format!("addressee={addr}({})", g.as_str()));
        } else {
            parts.push(format!("addressee={addr}"));
        }
    } else if let Some(g) = cue.addressee_gender {
        parts.push(format!("addressee_gender={}", g.as_str()));
    }
    parts.join(", ")
}

pub fn build_review_user_prompt(
    chunk: &[SubtitleCue],
    prev_neighbors: &[SubtitleCue],
    next_neighbors: &[SubtitleCue],
    glossary: &[GlossaryEntry],
    series_bible: Option<&SeriesBible>,
    speaker_map: &HashMap<String, String>,
) -> String {
    let mut out = String::with_capacity(2048);

    let matched_glossary = match_batch_glossary(glossary, chunk, prev_neighbors, next_neighbors);
    if !matched_glossary.is_empty() {
        out.push_str("APPROVED GLOSSARY:\n");
        for g in matched_glossary {
            let note = g
                .gender
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!(" [{s}]"))
                .unwrap_or_default();
            out.push_str(&format!("- {} => {}{note}\n", g.term, g.target));
        }
        out.push('\n');
    }

    if let Some(bible) = series_bible {
        let sb_ctx = build_compact_series_bible_context_with_speakers(
            bible,
            chunk,
            speaker_map,
            MAX_REVIEW_SERIES_BIBLE_CHARS,
        );
        if !sb_ctx.trim().is_empty() {
            out.push_str(sb_ctx.trim());
            out.push_str("\n\n");
        }
    }

    if !prev_neighbors.is_empty() {
        out.push_str("PREVIOUS CONTEXT (read-only):\n");
        for cue in prev_neighbors {
            let (src, _) = extract_clean_dialogue(&cue.text);
            let (tr, _) = extract_clean_dialogue(&cue.translated_text);
            let meta = format_cue_role_metadata(cue);
            if meta.is_empty() {
                out.push_str(&format!("#{} EN: {} | AR: {}\n", cue.id, src.trim(), tr.trim()));
            } else {
                out.push_str(&format!(
                    "#{} [{meta}] EN: {} | AR: {}\n",
                    cue.id,
                    src.trim(),
                    tr.trim()
                ));
            }
        }
        out.push('\n');
    }

    out.push_str("REVIEW CUES (return ONLY cues that need fixes):\n");
    for cue in chunk {
        let (src, _) = extract_clean_dialogue(&cue.text);
        let (tr, _) = extract_clean_dialogue(&cue.translated_text);
        let meta = format_cue_role_metadata(cue);
        if meta.is_empty() {
            out.push_str(&format!(
                "{{\"id\":{},\"src\":{},\"draft\":{}}}\n",
                cue.id,
                serde_json::to_string(src.trim()).unwrap_or_else(|_| "\"\"".to_string()),
                serde_json::to_string(tr.trim()).unwrap_or_else(|_| "\"\"".to_string()),
            ));
        } else {
            out.push_str(&format!(
                "{{\"id\":{},\"meta\":{},\"src\":{},\"draft\":{}}}\n",
                cue.id,
                serde_json::to_string(&meta).unwrap_or_else(|_| "\"\"".to_string()),
                serde_json::to_string(src.trim()).unwrap_or_else(|_| "\"\"".to_string()),
                serde_json::to_string(tr.trim()).unwrap_or_else(|_| "\"\"".to_string()),
            ));
        }
    }

    if !next_neighbors.is_empty() {
        out.push_str("\nNEXT CONTEXT (read-only):\n");
        for cue in next_neighbors {
            let (src, _) = extract_clean_dialogue(&cue.text);
            let (tr, _) = extract_clean_dialogue(&cue.translated_text);
            let meta = format_cue_role_metadata(cue);
            if meta.is_empty() {
                out.push_str(&format!("#{} EN: {} | AR: {}\n", cue.id, src.trim(), tr.trim()));
            } else {
                out.push_str(&format!(
                    "#{} [{meta}] EN: {} | AR: {}\n",
                    cue.id,
                    src.trim(),
                    tr.trim()
                ));
            }
        }
    }

    out
}

#[derive(Debug, Deserialize)]
struct PatchWireItem {
    id: i64,
    #[serde(default, alias = "text", alias = "arabic", alias = "after")]
    translation: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

fn strip_markdown_fences(s: &str) -> &str {
    let trimmed = s.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest
            .split_once('\n')
            .map(|(_, body)| body)
            .unwrap_or(rest);
        return after_lang
            .trim()
            .strip_suffix("```")
            .unwrap_or(after_lang)
            .trim();
    }
    trimmed
}

fn extract_json_slice(s: &str) -> Option<&str> {
    let trimmed = s.trim();
    let arr_start = trimmed.find('[');
    let obj_start = trimmed.find('{');
    match (arr_start, obj_start) {
        (Some(a), Some(o)) if a < o => {
            let end = trimmed.rfind(']')?;
            (end >= a).then_some(&trimmed[a..=end])
        }
        (_, Some(o)) => {
            let end = trimmed.rfind('}')?;
            (end >= o).then_some(&trimmed[o..=end])
        }
        (Some(a), None) => {
            let end = trimmed.rfind(']')?;
            (end >= a).then_some(&trimmed[a..=end])
        }
        (None, None) => None,
    }
}

pub fn parse_review_patches_response(raw: &str) -> Vec<RawReviewPatch> {
    let (without_thinking, _) = strip_gemma4_thinking(raw);
    let unfenced = strip_markdown_fences(&without_thinking);
    let Some(json_str) = extract_json_slice(unfenced) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return Vec::new();
    };

    let arr_opt = match val {
        serde_json::Value::Array(arr) => Some(arr),
        serde_json::Value::Object(mut obj) => ["patches", "changes", "cues", "translations"]
            .iter()
            .find_map(|key| obj.remove(*key))
            .and_then(|v| match v {
                serde_json::Value::Array(arr) => Some(arr),
                _ => None,
            }),
        _ => None,
    };

    let Some(items) = arr_opt else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in items {
        let Ok(parsed) = serde_json::from_value::<PatchWireItem>(item) else {
            continue;
        };
        let Some(tr) = parsed
            .translation
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let reason = parsed
            .reason
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "review".to_string());
        out.push(RawReviewPatch {
            id: parsed.id,
            translation: tr,
            reason,
        });
    }
    out
}

fn has_balanced_braces(text: &str) -> bool {
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '{' => depth += 1,
            '}' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    depth == 0
}

fn extract_override_blocks(tokens: &[String]) -> Vec<&str> {
    tokens
        .iter()
        .map(String::as_str)
        .filter(|t| t.starts_with('{') && t.ends_with('}'))
        .collect()
}

/// Validates and finalizes a candidate review patch through the ASS tag guardian,
/// approved glossary/Series Bible normalizer, and untranslated/dialect/spacing verifier.
/// Returns `Err(reason)` when the patch must be rejected so the Pass 1 draft is kept.
pub fn validate_and_finalize_review_patch(
    cue: &SubtitleCue,
    raw_candidate: &str,
    target_lang: &str,
    bidi_rlm_anchor: bool,
    glossary: &[GlossaryEntry],
    series_bible: Option<&SeriesBible>,
    allow_dialect: bool,
) -> Result<String, String> {
    if !has_balanced_braces(raw_candidate) || raw_candidate.contains(STRAY_PLACEHOLDER_PREFIX) {
        return Err("unbalanced_ass_braces".to_string());
    }

    let known_actors = collect_known_actor_names(Some(cue), glossary, series_bible, None);
    let sanitized = strip_leaked_actor_prefixes_with_actors(raw_candidate, &cue.text, &known_actors);
    if sanitized.trim().is_empty() {
        return Err("empty_candidate".to_string());
    }

    let (_clean_src, src_meta) = extract_clean_dialogue(&cue.text);
    let (_clean_tr, tr_meta) = extract_clean_dialogue(&cue.translated_text);
    let has_tr_tags = cue.translated_text.contains('{') || cue.translated_text.contains('<');
    let (restore_anchor, restore_meta) = if has_tr_tags {
        (cue.translated_text.as_str(), &tr_meta)
    } else {
        (cue.text.as_str(), &src_meta)
    };

    let protected_anchor = protect_ass_tags(restore_anchor);
    if raw_candidate.contains('{') {
        let raw_protected = protect_ass_tags(raw_candidate);
        let expected_blocks = extract_override_blocks(&protected_anchor.tokens);
        let raw_blocks = extract_override_blocks(&raw_protected.tokens);
        if expected_blocks != raw_blocks {
            return Err("tag_guardian_mismatch".to_string());
        }
    }
    let mut restored = postprocess_translation_for_lang(
        &sanitized,
        restore_anchor,
        restore_meta,
        bidi_rlm_anchor,
        &known_actors,
        target_lang,
    );

    if !has_balanced_braces(&restored) || restored.contains(STRAY_PLACEHOLDER_PREFIX) {
        return Err("tag_guardian_unbalanced".to_string());
    }

    if protected_anchor.has_tags() {
        let restored_protected = protect_ass_tags(&restored);
        let expected_blocks = extract_override_blocks(&protected_anchor.tokens);
        let actual_blocks = extract_override_blocks(&restored_protected.tokens);
        if expected_blocks != actual_blocks {
            return Err("tag_guardian_mismatch".to_string());
        }
    }

    if !is_vector_drawing_cue(&cue.text) {
        restored = normalize_glossary_terms(&restored, glossary, series_bible);
    }

    if let Some(reason) = detect_untranslated_reason_for_cue(
        cue,
        &restored,
        target_lang,
        glossary,
        allow_dialect,
        true,
    ) {
        return Err(format!("verifier:{}", reason.as_str()));
    }

    Ok(restored)
}

pub fn collect_neighbor_cues(
    all_cues: &[SubtitleCue],
    chunk_start_id: i64,
    chunk_end_id: i64,
) -> (Vec<SubtitleCue>, Vec<SubtitleCue>) {
    let start_pos = all_cues
        .iter()
        .position(|c| c.id == chunk_start_id)
        .unwrap_or(0);
    let end_pos = all_cues
        .iter()
        .position(|c| c.id == chunk_end_id)
        .unwrap_or(start_pos);

    let prev_start = start_pos.saturating_sub(NEIGHBOR_CONTEXT_CUES);
    let prev = all_cues[prev_start..start_pos].to_vec();

    let next_start = (end_pos + 1).min(all_cues.len());
    let next_end = (next_start + NEIGHBOR_CONTEXT_CUES).min(all_cues.len());
    let next = all_cues[next_start..next_end].to_vec();

    (prev, next)
}

enum ReviewBackend {
    Local(LocalAIAdapter),
    OpenAI(CloudOpenAIAdapter),
    Claude(ClaudeAdapter),
    Gemini(GeminiAdapter),
}

pub struct SecondPassReviewEngine {
    vault: SecretVault,
    embedded_ai: Option<Arc<dyn EmbeddedAiRuntime>>,
}

impl SecondPassReviewEngine {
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

    async fn build_backend(&self, resolved: &ResolvedReviewModel) -> AiResult<ReviewBackend> {
        match resolved.provider {
            ProviderId::Embedded => {
                let rt = self.embedded_ai.as_ref().ok_or_else(|| {
                    AiError::ConnectionFailed(
                        "Embedded AI runtime is not available for second-pass review".to_string(),
                    )
                })?;
                let ep = rt
                    .ensure_running(Some(resolved.model.clone()))
                    .await
                    .map_err(AiError::ConnectionFailed)?;
                let adapter = LocalAIAdapter::new(
                    ProviderId::Embedded,
                    Some(&ep.base_url),
                    Some(ep.api_key),
                )?;
                Ok(ReviewBackend::Local(adapter))
            }
            ProviderId::Ollama
            | ProviderId::Lmstudio
            | ProviderId::Llamacpp
            | ProviderId::Vllm => {
                let adapter = LocalAIAdapter::new(
                    resolved.provider.clone(),
                    resolved.endpoint_url.as_deref(),
                    resolved.api_key.clone(),
                )?;
                Ok(ReviewBackend::Local(adapter))
            }
            ProviderId::Claude => {
                let key = resolve_api_key(
                    &resolved.provider,
                    resolved.api_key.as_deref(),
                    &self.vault,
                );
                let adapter = ClaudeAdapter::new(resolved.endpoint_url.as_deref(), key)?;
                Ok(ReviewBackend::Claude(adapter))
            }
            ProviderId::Gemini => {
                let key = resolve_api_key(
                    &resolved.provider,
                    resolved.api_key.as_deref(),
                    &self.vault,
                );
                let adapter = GeminiAdapter::new(resolved.endpoint_url.as_deref(), key)?;
                Ok(ReviewBackend::Gemini(adapter))
            }
            ProviderId::Openai
            | ProviderId::Deepseek
            | ProviderId::Groq
            | ProviderId::Openrouter => {
                let key = resolve_api_key(
                    &resolved.provider,
                    resolved.api_key.as_deref(),
                    &self.vault,
                );
                let adapter = CloudOpenAIAdapter::new(
                    resolved.provider.clone(),
                    resolved.endpoint_url.as_deref(),
                    key,
                )?;
                Ok(ReviewBackend::OpenAI(adapter))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn review_chunk(
        &self,
        resolved: &ResolvedReviewModel,
        target_lang: &str,
        allow_dialect: bool,
        project: &Project,
        chunk: &[SubtitleCue],
        prev_neighbors: &[SubtitleCue],
        next_neighbors: &[SubtitleCue],
        series_bible: Option<&SeriesBible>,
        cancel: &CancellationToken,
    ) -> AiResult<Vec<RawReviewPatch>> {
        self.review_chunk_for_langs(
            resolved,
            &project.source_lang,
            target_lang,
            allow_dialect,
            &project.glossary,
            &project.speaker_map,
            chunk,
            prev_neighbors,
            next_neighbors,
            series_bible,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn review_chunk_for_langs(
        &self,
        resolved: &ResolvedReviewModel,
        source_lang: &str,
        target_lang: &str,
        allow_dialect: bool,
        glossary: &[GlossaryEntry],
        speaker_map: &HashMap<String, String>,
        chunk: &[SubtitleCue],
        prev_neighbors: &[SubtitleCue],
        next_neighbors: &[SubtitleCue],
        series_bible: Option<&SeriesBible>,
        cancel: &CancellationToken,
    ) -> AiResult<Vec<RawReviewPatch>> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        if chunk.is_empty() {
            return Ok(Vec::new());
        }

        let backend = self.build_backend(resolved).await?;
        let system_prompt =
            build_review_system_prompt_for_langs(source_lang, target_lang, allow_dialect);
        let user_prompt = build_review_user_prompt(
            chunk,
            prev_neighbors,
            next_neighbors,
            glossary,
            series_bible,
            speaker_map,
        );

        let _guard = if resolved.provider == ProviderId::Embedded {
            Some(GeneratingGuard::start(
                self.embedded_ai.clone(),
                &resolved.model,
            ))
        } else {
            None
        };

        let fut = async {
            let result = match &backend {
                ReviewBackend::Local(adapter) => {
                    adapter
                        .chat(
                            &resolved.model,
                            Some(&system_prompt),
                            &user_prompt,
                            resolved.temperature,
                            1.05,
                            0.9,
                            0.05,
                            1536,
                            resolved.local_num_batch,
                            resolved.local_num_ctx,
                            resolved.gpu_yield_ms,
                            0,
                            false,
                        )
                        .await?
                }
                ReviewBackend::OpenAI(adapter) => {
                    adapter
                        .chat_with_options(
                            &resolved.model,
                            &system_prompt,
                            &user_prompt,
                            resolved.temperature,
                            false,
                        )
                        .await?
                }
                ReviewBackend::Claude(adapter) => {
                    adapter
                        .chat(
                            &resolved.model,
                            &system_prompt,
                            &user_prompt,
                            resolved.temperature,
                        )
                        .await?
                }
                ReviewBackend::Gemini(adapter) => {
                    adapter
                        .chat_with_options(
                            &resolved.model,
                            &system_prompt,
                            &user_prompt,
                            resolved.temperature,
                            true,
                        )
                        .await?
                }
            };
            if let (Some(rt), Some(usage)) = (self.embedded_ai.as_ref(), result.usage.as_ref()) {
                rt.record_token_usage(
                    &resolved.model,
                    usage.prompt_tokens,
                    usage.completion_tokens,
                    usage.tokens_per_second,
                );
            }
            Ok::<String, AiError>(result.content)
        };

        let raw_content = tokio::select! {
            _ = cancel.cancelled() => return Err(AiError::Cancelled),
            res = fut => res?,
        };

        Ok(parse_review_patches_response(&raw_content))
    }

    /// Runs second-pass semantic & gender review in memory on a cue slice (used by `batch_runner`).
    #[allow(clippy::too_many_arguments)]
    pub async fn review_cues_in_memory(
        &self,
        cfg: &TranslationConfig,
        cues: &mut [SubtitleCue],
        glossary: &[GlossaryEntry],
        series_bible: Option<&SeriesBible>,
        speaker_map: &HashMap<String, String>,
        allow_dialect: bool,
        bidi_rlm_anchor: bool,
        cancel: &CancellationToken,
    ) -> AiResult<SecondPassReviewSummary> {
        let mut skipped_protected_cues = 0usize;
        let mut eligible_cues: Vec<SubtitleCue> = Vec::new();
        for cue in cues.iter() {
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

        if review_chunks.is_empty() {
            return Ok(summary);
        }

        let resolved_model =
            ResolvedReviewModel::from_config(cfg, cfg.second_pass_review.model_override.as_ref());

        for chunk in &review_chunks {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            let first_id = chunk.first().map(|c| c.id).unwrap_or(0);
            let last_id = chunk.last().map(|c| c.id).unwrap_or(first_id);
            let (prev_neighbors, next_neighbors) = collect_neighbor_cues(cues, first_id, last_id);

            let raw_patches = match self
                .review_chunk_for_langs(
                    &resolved_model,
                    &cfg.source_lang,
                    &cfg.target_lang,
                    allow_dialect,
                    glossary,
                    speaker_map,
                    chunk,
                    &prev_neighbors,
                    &next_neighbors,
                    series_bible,
                    cancel,
                )
                .await
            {
                Ok(p) => p,
                Err(AiError::Cancelled) => return Err(AiError::Cancelled),
                Err(err) => {
                    tracing::warn!(
                        "In-memory second-pass review chunk failed ({err}); keeping Pass 1 drafts"
                    );
                    summary.chunks_completed += 1;
                    continue;
                }
            };

            let chunk_cue_map: HashMap<i64, &SubtitleCue> =
                chunk.iter().map(|c| (c.id, c)).collect();
            let mut seen_patch_ids = HashSet::new();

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
                    bidi_rlm_anchor,
                    glossary,
                    series_bible,
                    allow_dialect,
                ) {
                    Ok(final_tr) => {
                        if final_tr == cue.translated_text {
                            continue;
                        }
                        if let Some(target_cue) = cues.iter_mut().find(|c| c.id == cue.id) {
                            if is_cue_protected_from_review(target_cue) {
                                continue;
                            }
                            let before = target_cue.translated_text.clone();
                            target_cue.translated_text = final_tr.clone();
                            summary.patched_cues += 1;
                            summary.diffs.push(ReviewPatchDiff {
                                cue_id: cue.id,
                                source_text: target_cue.text.clone(),
                                before,
                                after: final_tr,
                                reason: patch.reason,
                                applied: true,
                                rejected_reason: None,
                            });
                        }
                    }
                    Err(_) => {
                        summary.rejected_patches += 1;
                    }
                }
            }
            summary.chunks_completed += 1;
        }

        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::CharacterCard;

    fn sample_cue(id: i64, src: &str, tr: &str) -> SubtitleCue {
        SubtitleCue {
            id,
            start_ms: id * 1000,
            end_ms: id * 1000 + 900,
            text: src.to_string(),
            translated_text: tr.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn eligibility_skips_reviewed_locked_manual_songs_signs_and_drawings() {
        let draft = sample_cue(1, "Hello there", "مرحباً بك");
        assert!(is_cue_review_eligible(&draft, true, true));

        let mut reviewed = sample_cue(2, "Hello", "مرحباً");
        reviewed.review_status = CueReviewStatus::Reviewed;
        assert!(!is_cue_review_eligible(&reviewed, true, true));

        let mut locked = sample_cue(3, "Hello", "مرحباً");
        locked.review_status = CueReviewStatus::Locked;
        assert!(!is_cue_review_eligible(&locked, true, true));

        let mut manual = sample_cue(4, "Hello", "مرحباً");
        manual.manually_edited = true;
        assert!(!is_cue_review_eligible(&manual, true, true));

        let empty_draft = sample_cue(5, "Hello", "   ");
        assert!(!is_cue_review_eligible(&empty_draft, true, true));

        let drawing = sample_cue(6, "{\\p1}m 0 0 l 10 10{\\p0}", "{\\p1}m 0 0 l 10 10{\\p0}");
        assert!(!is_cue_review_eligible(&drawing, true, true));

        let mut song = sample_cue(7, "Sing along", "غن معنا");
        song.style = Some("OP_Eng".to_string());
        assert!(!is_cue_review_eligible(&song, true, false));
        assert!(is_cue_review_eligible(&song, false, false));

        let mut sign = sample_cue(8, "Chapter One", "الفصل الأول");
        sign.style = Some("Signs".to_string());
        assert!(!is_cue_review_eligible(&sign, true, true));
        assert!(is_cue_review_eligible(&sign, true, false));
    }

    #[test]
    fn parse_review_patches_handles_json_array_fences_thinking_and_malformed() {
        let direct = r#"[{"id": 3, "translation": "انتبه يا صديقي!", "reason": "gender"}]"#;
        let parsed = parse_review_patches_response(direct);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, 3);
        assert_eq!(parsed[0].translation, "انتبه يا صديقي!");
        assert_eq!(parsed[0].reason, "gender");

        let fenced = "<think>checking</think>\n```json\n{\"patches\":[{\"id\":7,\"translation\":\"سنعود غداً\",\"reason\":\"meaning\"}]}\n```";
        let parsed_fenced = parse_review_patches_response(fenced);
        assert_eq!(parsed_fenced.len(), 1);
        assert_eq!(parsed_fenced[0].id, 7);

        let empty = "[]";
        assert!(parse_review_patches_response(empty).is_empty());

        let malformed = "Sorry, I cannot review this right now.";
        assert!(parse_review_patches_response(malformed).is_empty());
    }

    #[test]
    fn gate_rejects_broken_ass_tags_dialect_forbidden_and_actor_leak_keeping_draft() {
        let tagged = sample_cue(1, "{\\i1}Watch out!{\\i0}", "{\\i1}احترس الآن!{\\i0}");
        let unbalanced = validate_and_finalize_review_patch(
            &tagged,
            "{\\i1 انتبه!",
            "Arabic",
            false,
            &[],
            None,
            false,
        );
        assert!(unbalanced.is_err());

        let changed_tag = validate_and_finalize_review_patch(
            &tagged,
            "{\\b1}انتبه!{\\b0}",
            "Arabic",
            false,
            &[],
            None,
            false,
        );
        assert!(changed_tag.is_err());

        let plain = sample_cue(2, "Wait here", "انتظر هنا");
        let dialect = validate_and_finalize_review_patch(
            &plain,
            "وقف هون",
            "Arabic",
            false,
            &[],
            None,
            false,
        );
        assert_eq!(dialect.err().as_deref(), Some("verifier:colloquial_dialect"));

        let glossary = vec![GlossaryEntry {
            term: "ForbiddenWord".to_string(),
            target: "كلمة محظورة".to_string(),
            gender: Some("forbidden".to_string()),
            ..Default::default()
        }];
        let forbidden = validate_and_finalize_review_patch(
            &plain,
            "هذه كلمة محظورة هنا",
            "Arabic",
            false,
            &glossary,
            None,
            false,
        );
        assert!(forbidden.is_err());

        let actor_src = sample_cue(3, "Kael: Stop!", "توقف!");
        let leak = validate_and_finalize_review_patch(
            &actor_src,
            "(-> Kael) توقف الآن!",
            "Arabic",
            false,
            &[],
            None,
            false,
        );
        assert!(leak.is_ok());
        assert!(!leak.unwrap_or_default().contains("->"));
    }

    #[test]
    fn gate_normalizes_series_bible_and_accepts_clean_patch() {
        let cue = sample_cue(10, "{\\i1}Help Kael!{\\i0}", "{\\i1}ساعدا كيل!{\\i0}");
        let bible = SeriesBible {
            id: "sb-1".to_string(),
            title: "Synthetic".to_string(),
            arabic_title: "تجريبي".to_string(),
            description: String::new(),
            world_notes: String::new(),
            default_formality: "formal".to_string(),
            characters: vec![CharacterCard {
                id: "ch-1".to_string(),
                bible_id: "sb-1".to_string(),
                name: "Kael".to_string(),
                arabic_name: "كايل".to_string(),
                aliases: vec!["كيل".to_string()],
                gender: "male".to_string(),
                pronoun_lock: String::new(),
                speech_register: String::new(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: false,
                created_at: 0.0,
                updated_at: 0.0,
            }],
            created_at: 0.0,
            updated_at: 0.0,
        };

        let result = validate_and_finalize_review_patch(
            &cue,
            "ساعد كيل!",
            "Arabic",
            false,
            &[],
            Some(&bible),
            false,
        );
        let patched = result.expect("clean patch should pass gate");
        assert!(patched.contains("{\\i1}"));
        assert!(patched.contains("{\\i0}"));
        assert!(patched.contains("كايل"));
        assert!(!patched.contains("كيل"));
    }

    #[test]
    fn eligibility_flagged_only_selects_only_flagged_non_protected_cues() {
        let draft = sample_cue(1, "Hello", "مرحباً");
        let mut flagged = sample_cue(2, "Stop!", "توقف/توقفي!");
        flagged.review_status = CueReviewStatus::Flagged;
        let mut flagged_manual = sample_cue(3, "Wait!", "انتظر/انتظري!");
        flagged_manual.review_status = CueReviewStatus::Flagged;
        flagged_manual.manually_edited = true;
        let mut reviewed = sample_cue(4, "Done", "تم");
        reviewed.review_status = CueReviewStatus::Reviewed;

        assert!(is_cue_review_eligible_for_scope(&draft, true, false, false));
        assert!(!is_cue_review_eligible_for_scope(&draft, true, false, true));
        assert!(is_cue_review_eligible_for_scope(&flagged, true, false, false));
        assert!(is_cue_review_eligible_for_scope(&flagged, true, false, true));
        assert!(!is_cue_review_eligible_for_scope(&flagged_manual, true, false, true));
        assert!(!is_cue_review_eligible_for_scope(&reviewed, true, false, true));
    }

    #[test]
    fn gate_rejects_slash_alternative_and_allows_pronoun_only_missing_name() {
        let glossary = vec![GlossaryEntry {
            term: "Kael".to_string(),
            target: "كايل".to_string(),
            category: Some("character".to_string()),
            ..Default::default()
        }];
        let cue = sample_cue(11, "Tell Kael to stop.", "أخبر كاييل أن يتوقف.");

        let slash_res = validate_and_finalize_review_patch(
            &cue,
            "أخبر كايل أن يتوقف/تتوقف.",
            "Arabic",
            false,
            &glossary,
            None,
            false,
        );
        assert_eq!(slash_res.unwrap_err(), "verifier:slash_alternative");

        let missing_res = validate_and_finalize_review_patch(
            &cue,
            "توقف الآن.",
            "Arabic",
            false,
            &glossary,
            None,
            false,
        );
        assert_eq!(missing_res.unwrap_err(), "verifier:missing_approved_name");

        let pronoun_res = validate_and_finalize_review_patch(
            &cue,
            "أخبره أن يتوقف.",
            "Arabic",
            false,
            &glossary,
            None,
            false,
        );
        assert_eq!(pronoun_res.expect("pronoun-only passes review"), "أخبره أن يتوقف.");
    }

    #[test]
    fn review_system_prompt_for_langs_injects_dynamic_source_and_target_languages() {
        let ja_ar = build_review_system_prompt_for_langs("ja", "ar", false);
        assert!(ja_ar.contains("Japanese to Arabic"));
        assert!(ja_ar.contains("speaker_gender"));
        assert!(ja_ar.contains("addressee_gender"));
        assert!(ja_ar.contains("Modern Standard Arabic"));

        let es_en = build_review_system_prompt_for_langs("es", "en", false);
        assert!(es_en.contains("Spanish to English"));
        assert!(!es_en.contains("Modern Standard Arabic"));
    }
}
