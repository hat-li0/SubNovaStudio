use crate::translategemma_profile::is_translategemma_model;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use subnova_core::{
    all_translation_presets, GenderLabel, GlossaryEntry, LabelSource, ProviderId, StylePreset,
    SubtitleCue, TranslationConfig, TranslationPresetSetting,
};
use subnova_subtitles::formatting::extract_clean_dialogue;

pub const LOCAL_PROVIDERS: &[ProviderId] = &[
    ProviderId::Ollama,
    ProviderId::Lmstudio,
    ProviderId::Llamacpp,
    ProviderId::Vllm,
    ProviderId::Embedded,
];

pub const _METADATA_SPEAKERS: &[&str] = &[
    "sign", "signs", "title", "titles", "screen", "caption", "captions", "sfx", "note", "notes",
    "text", "op", "ed", "karaoke", "typeset", "default", "main", "dialogue", "song", "songs",
    "lyrics", "credit", "credits", "subtitle",
];

pub const SIGN_BRACKET_PREFIXES: &[&str] = &["(", "[", "【", "〔", "（", "{", "「"];

const DIALECT_KEYWORDS: &[&str] = &[
    "عامية",
    "عامي",
    "لهجة",
    "مصري",
    "مصرية",
    "خليجي",
    "خليجية",
    "شامي",
    "شامية",
    "سعودي",
    "عراقي",
    "مغربي",
    "dialect",
    "colloquial",
    "egyptian",
    "gulf",
    "levantine",
    "khaleeji",
    "shami",
    "slang",
];

fn prefix_window_before(lowered: &str, match_start: usize, max_chars: usize) -> &str {
    let mut start = match_start;
    let mut count = 0usize;
    for (byte_idx, ch) in lowered[..match_start].char_indices().rev() {
        if matches!(ch, '.' | '!' | '?' | '\n' | ';' | '،' | '؛') {
            break;
        }
        start = byte_idx;
        count += 1;
        if count >= max_chars {
            break;
        }
    }
    &lowered[start..match_start]
}

fn contains_standalone_negation(prefix: &str) -> bool {
    const NEGATIONS: &[&str] = &[
        "avoid",
        "no",
        "not",
        "don't",
        "do not",
        "without",
        "never",
        "لا تستخدم",
        "تجنب",
        "بدون",
        "ممنوع",
        "بلا",
        "لا ",
    ];
    NEGATIONS.iter().any(|neg| {
        let neg_ends_ws = neg.chars().last().is_some_and(char::is_whitespace);
        prefix.match_indices(neg).any(|(pos, _)| {
            let before_ok = prefix[..pos]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            let after_pos = pos + neg.len();
            let after_ok = neg_ends_ws
                || prefix[after_pos..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric());
            before_ok && after_ok
        })
    })
}

/// Returns `true` when `text` contains at least one non-negated dialect/colloquial keyword.
pub fn prompt_requests_dialect(text: &str) -> bool {
    let lowered = text.to_lowercase();
    for kw in DIALECT_KEYWORDS {
        for (idx, _) in lowered.match_indices(kw) {
            let prefix = prefix_window_before(&lowered, idx, 40);
            if !contains_standalone_negation(prefix) {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_arabic_target(target_lang: &str) -> bool {
    subnova_core::languages::is_arabic_language(target_lang)
}

pub fn is_local_provider(provider: &ProviderId) -> bool {
    LOCAL_PROVIDERS.contains(provider)
}

pub fn style_preset_description(preset: &StylePreset) -> &'static str {
    match preset {
        StylePreset::FaithfulSource => {
            "Strictly preserve the exact style, tone, register, and character voice of the source dialogue (الحفاظ التام على أسلوب وستايل النص المصدر بدون زيادة أو تفلسف). Do NOT invent artificial flair, embellishments, or flowery phrasing that does not exist in the source. If the source is casual, keep it casual; if formal, keep it formal; if slang or humorous, preserve its exact intent."
        }
        StylePreset::ModernStandardArabic => {
            "Translate into natural, concise Modern Standard Arabic (الفصحى السلسة) suitable for subtitles. Avoid dialect/colloquial words and literal English idioms; keep grammar and gender agreement accurate."
        }
        StylePreset::Cinematic => {
            "Translate with cinematic, dramatic flair suited for high-budget films and series. Use expressive vocabulary, emotional punch, and concise dialogue that fits screen pacing."
        }
        StylePreset::AnimeCasual => {
            "Translate suited for anime and youth media: lively, engaging dialogue while maintaining clean Arabic phrasing. Pay special attention to honorific tones, camaraderie, and character personality."
        }
        StylePreset::Documentary => {
            "Translate with formal, accurate, objective documentary terminology. Maintain dignified, authoritative Arabic academic and journalistic prose."
        }
        StylePreset::Custom => "",
    }
}

pub fn apply_preset_and_model_defaults(config: &TranslationConfig) -> TranslationConfig {
    let mut cfg = config.clone();
    let presets = all_translation_presets();
    let preset_id_str = cfg.translation_preset.as_ref().map(|p| match p {
        TranslationPresetSetting::Auto => "balanced",
        TranslationPresetSetting::BestQuality => "best_quality",
        TranslationPresetSetting::Balanced => "balanced",
        TranslationPresetSetting::BestPerformance => "best_performance",
        TranslationPresetSetting::AnimeContext => "anime_context",
        TranslationPresetSetting::Custom => "custom",
    });

    let mut auto_disable_tg = true;
    if let Some(pid) = preset_id_str {
        if let Some(spec) = presets.iter().find(|p| p.id == pid) {
            auto_disable_tg = spec.auto_disable_prev_ctx_for_translategemma;
            if !cfg.batch_size_explicit {
                if let Some(bs) = spec.batch_size {
                    cfg.batch_size = bs;
                }
            }
            if !cfg.force_prev_ctx {
                if let Some(prev) = spec.prev_ctx {
                    cfg.context_prev_count = prev;
                }
                if let Some(next) = spec.next_ctx {
                    cfg.context_next_count = next;
                }
            }
            if let Some(temp) = spec.temperature {
                cfg.temperature = temp;
            }
            if let Some(rp) = spec.repeat_penalty {
                cfg.repeat_penalty = rp;
            }
            cfg.qa_mode = spec.qa_mode.clone();
            cfg.glossary_injection = spec.glossary_injection;
        }
    }

    let is_custom = matches!(
        cfg.translation_preset,
        Some(TranslationPresetSetting::Custom)
    );
    let is_tg = is_translategemma_model(&cfg.model);
    if ((is_tg && auto_disable_tg) || cfg.small_model_mode == Some(true))
        && !cfg.force_prev_ctx
        && !is_custom
    {
        cfg.context_prev_count = 0;
        cfg.context_next_count = 0;
    }

    if is_local_provider(&cfg.provider) {
        let is_best_perf = matches!(
            cfg.translation_preset,
            Some(TranslationPresetSetting::BestPerformance)
        );
        let smooth = cfg
            .smooth_pc_mode
            .unwrap_or(!is_best_perf && cfg.concurrency <= 1);
        cfg.smooth_pc_mode = Some(smooth);
        if smooth {
            cfg.concurrency = 1;
            if cfg.gpu_yield_ms.is_none() {
                cfg.gpu_yield_ms = Some(150);
            }
            if cfg.local_num_batch.is_none() {
                cfg.local_num_batch = Some(256);
            }
        }
    }

    cfg
}

fn has_arabic_letters(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

pub fn compute_glossary_hash(glossary: &[GlossaryEntry], glossary_injection: bool) -> String {
    if !glossary_injection || glossary.is_empty() {
        return "none".to_string();
    }
    let mut normalized: Vec<&GlossaryEntry> = glossary
        .iter()
        .filter(|g| !g.term.trim().is_empty())
        .collect();
    if normalized.is_empty() {
        return "none".to_string();
    }
    normalized.sort_by(|a, b| {
        a.term
            .trim()
            .to_ascii_lowercase()
            .cmp(&b.term.trim().to_ascii_lowercase())
            .then_with(|| a.target.trim().cmp(b.target.trim()))
    });

    let mut hasher = Sha256::new();
    for g in normalized {
        hasher.update(g.term.trim().as_bytes());
        hasher.update(b"\x1f");
        hasher.update(g.target.trim().as_bytes());
        hasher.update(b"\x1f");
        hasher.update(g.gender.as_deref().unwrap_or("").trim().as_bytes());
        hasher.update(b"\x1f");
        hasher.update(g.category.as_deref().unwrap_or("").trim().as_bytes());
        hasher.update(b"\x1f");
        hasher.update(g.plural_term.as_deref().unwrap_or("").trim().as_bytes());
        hasher.update(b"\x1f");
        hasher.update(g.plural_target.as_deref().unwrap_or("").trim().as_bytes());
        hasher.update(b"\x1f");
        for a in &g.aliases {
            hasher.update(a.trim().as_bytes());
            hasher.update(b",");
        }
        hasher.update(b"\x1f");
        for f in &g.forbidden_alternatives {
            hasher.update(f.trim().as_bytes());
            hasher.update(b",");
        }
        hasher.update(b"\x1f");
        hasher.update(if g.keep_original { b"1" } else { b"0" });
        hasher.update(if g.is_pinned { b"1" } else { b"0" });
        hasher.update(b"\n");
    }
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

pub fn compute_prompt_context_hash(config: &TranslationConfig) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{:?}", config.style_preset).as_bytes());
    hasher.update(b"\x1f");
    hasher.update(
        config
            .custom_system_prompt
            .as_deref()
            .unwrap_or("")
            .trim()
            .as_bytes(),
    );
    hasher.update(b"\x1f");
    hasher.update(
        config
            .custom_instruction
            .as_deref()
            .unwrap_or("")
            .trim()
            .as_bytes(),
    );
    let src_id = subnova_core::languages::canonical_lang_id_or(&config.source_lang, "en");
    if src_id != "en" {
        hasher.update(b"\x1f");
        hasher.update(src_id.as_bytes());
    }
    let tgt_id = subnova_core::languages::canonical_lang_id_or(&config.target_lang, "ar");
    if tgt_id != "ar" {
        hasher.update(b"\x1f");
        hasher.update(tgt_id.as_bytes());
    }
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_string()
}

pub fn make_session_dedup_key(
    clean_text: &str,
    speaker: Option<&str>,
    glossary_hash: &str,
) -> String {
    let spk = speaker
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    match spk {
        Some(s) => format!("{clean_text}||spk:{s}||gl:{glossary_hash}"),
        None => format!("{clean_text}||gl:{glossary_hash}"),
    }
}

pub fn make_session_dedup_key_with_context(
    clean_text: &str,
    speaker: Option<&str>,
    glossary_hash: &str,
    context_hash: &str,
) -> String {
    let base = make_session_dedup_key(clean_text, speaker, glossary_hash);
    format!("{base}||ctx:{context_hash}")
}

fn is_raw_diarization_speaker(s: &str) -> bool {
    s.len() > 8
        && s.as_bytes()[..8].eq_ignore_ascii_case(b"speaker_")
        && s.as_bytes()[8..].iter().all(|b| b.is_ascii_digit())
}

fn format_actor_with_gender(name: Option<&str>, gender: Option<GenderLabel>) -> String {
    match (name, gender) {
        (Some(n), Some(g)) if !(n.contains('[') && n.contains(']')) => {
            format!("{n} [{}]", g.as_str())
        }
        (Some(n), _) => n.to_string(),
        (None, Some(g)) => format!("[{}]", g.as_str()),
        (None, None) => String::new(),
    }
}

fn resolve_cue_actor_parts(
    cue: &SubtitleCue,
) -> (Option<&str>, Option<GenderLabel>, Option<&str>, Option<GenderLabel>) {
    let raw_spk = cue
        .speaker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cls_spk = cue
        .classified_speaker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let src_rank = cue.label_source.map(|s| s.precedence_rank()).unwrap_or(0);
    let chosen_speaker = if src_rank >= LabelSource::Manual.precedence_rank() {
        cls_spk.or(raw_spk)
    } else if let Some(raw) = raw_spk {
        if is_raw_diarization_speaker(raw) && cls_spk.is_some() {
            cls_spk
        } else {
            Some(raw)
        }
    } else {
        cls_spk
    };

    let spk_gender = cue.speaker_gender.filter(GenderLabel::is_known);
    let addr = cue
        .addressee
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let addr_gender = cue.addressee_gender.filter(GenderLabel::is_known);

    (chosen_speaker, spk_gender, addr, addr_gender)
}

/// Formats a compact actor/addressee prefix for prompt lines.
/// Returns an empty string (0 tokens) when no speaker/addressee/gender info is present.
pub fn format_cue_actor_prefix(cue: &SubtitleCue) -> String {
    let (chosen_speaker, spk_gender, addr, addr_gender) = resolve_cue_actor_parts(cue);

    let spk_tok = format_actor_with_gender(chosen_speaker, spk_gender);
    let addr_tok = format_actor_with_gender(addr, addr_gender);

    match (spk_tok.is_empty(), addr_tok.is_empty()) {
        (false, false) => format!("({spk_tok} -> {addr_tok}) "),
        (true, false) => format!("(-> {addr_tok}) "),
        (false, true) => {
            if chosen_speaker.is_some() {
                format!("{spk_tok}: ")
            } else {
                format!("({spk_tok}) ")
            }
        }
        (true, true) => String::new(),
    }
}

fn normalize_actor_hint_name(name: &str) -> (String, bool) {
    let trimmed = name.trim();
    if let Some(without_close) = trimmed.strip_suffix(']') {
        if let Some(open_idx) = without_close.rfind('[') {
            let base = without_close[..open_idx].trim_end();
            let meta = without_close[open_idx + 1..].trim();
            if !meta.is_empty() {
                let normalized = if base.is_empty() {
                    meta.to_string()
                } else {
                    format!("{base} ({meta})")
                };
                return (normalized, true);
            }
            if !base.is_empty() {
                return (base.to_string(), false);
            }
        }
    }
    (trimmed.to_string(), false)
}

fn format_actor_hint_value(name: Option<&str>, gender: Option<GenderLabel>) -> Option<String> {
    match (name, gender) {
        (Some(n), g) => {
            let (normalized, had_bracket_meta) = normalize_actor_hint_name(n);
            if had_bracket_meta {
                Some(normalized)
            } else if let Some(g) = g {
                Some(format!("{normalized} ({})", g.as_str()))
            } else {
                Some(normalized)
            }
        }
        (None, Some(g)) => Some(g.as_str().to_string()),
        (None, None) => None,
    }
}

/// Computes a compact per-cue character budget hint (`max_chars=N`) ONLY for tight/fast cues
/// (`<= 24` chars at the target reading speed). Returns `None` for normal or untimed cues.
pub fn compute_cue_max_chars_hint(cue: &SubtitleCue, target_cps: f64) -> Option<usize> {
    let dur_ms = cue.end_ms - cue.start_ms;
    if dur_ms <= 0 {
        return None;
    }
    let dur_sec = (dur_ms as f64) / 1000.0;
    let budget = ((dur_sec * target_cps.clamp(12.0, 25.0)).floor() as usize).clamp(10, 84);
    (budget <= 24).then_some(budget)
}

/// Formats resolved speaker/addressee metadata as structured read-only key-value hints
/// (never using `(-> ...)` or `[male]`/`[female]` dialogue-like prefixes).
/// Also appends `max_chars=N` for tight/fast cues when timed.
/// Returns `None` when no actor, gender, or tight-budget metadata is present (0 extra tokens).
pub fn format_cue_actor_hint_metadata(cue: &SubtitleCue) -> Option<String> {
    let (chosen_speaker, spk_gender, addr, addr_gender) = resolve_cue_actor_parts(cue);
    let mut parts = Vec::with_capacity(3);

    if let Some(val) = format_actor_hint_value(chosen_speaker, spk_gender) {
        parts.push(format!("speaker={val}"));
    }

    if let Some(val) = format_actor_hint_value(addr, addr_gender) {
        parts.push(format!("addressee={val}"));
    }

    if let Some(max_chars) = compute_cue_max_chars_hint(cue, 20.0) {
        parts.push(format!("max_chars={max_chars}"));
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

/// Formats a standalone read-only speaker & gender metadata block placed before target cues
/// for small/edge local models so actor tags never sit inline next to dialogue.
pub fn format_actor_hints_section(entries: &[(String, &SubtitleCue)]) -> Option<String> {
    let lines: Vec<String> = entries
        .iter()
        .filter_map(|(label, cue)| {
            format_cue_actor_hint_metadata(cue).map(|hint| format!("{label} {hint}"))
        })
        .collect();
    if lines.is_empty() {
        None
    } else {
        Some(format!(
            "[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]\n{}",
            lines.join("\n")
        ))
    }
}

/// Produces a compact normalized actor suffix component for session dedup keys.
/// Returns `None` when no classification speaker/addressee or known gender is present.
pub fn make_cue_dedup_actor_key(cue: &SubtitleCue) -> Option<String> {
    let mut parts = Vec::with_capacity(4);
    if let Some(cs) = cue
        .classified_speaker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("cs={}", cs.to_ascii_lowercase()));
    }
    if let Some(sg) = cue.speaker_gender.filter(GenderLabel::is_known) {
        parts.push(format!("sg={}", sg.as_str()));
    }
    if let Some(a) = cue
        .addressee
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("a={}", a.to_ascii_lowercase()));
    }
    if let Some(ag) = cue.addressee_gender.filter(GenderLabel::is_known) {
        parts.push(format!("ag={}", ag.as_str()));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("|"))
    }
}

/// Builds a session dedup key incorporating cue classification metadata and tight-cue
/// duration bucket (`max_chars <= 24`) when present.
/// Byte-identical to `make_session_dedup_key_with_context` when unlabeled and non-tight.
pub fn make_session_dedup_key_for_cue(
    clean_text: &str,
    cue: &SubtitleCue,
    glossary_hash: &str,
    context_hash: &str,
) -> String {
    let base = make_session_dedup_key_with_context(
        clean_text,
        cue.speaker.as_deref(),
        glossary_hash,
        context_hash,
    );
    let with_act = match make_cue_dedup_actor_key(cue) {
        Some(act) => format!("{base}||act:{act}"),
        None => base,
    };
    match compute_cue_max_chars_hint(cue, 20.0) {
        Some(mc) if mc <= 16 => format!("{with_act}||tight:16"),
        Some(_) => format!("{with_act}||tight:24"),
        None => with_act,
    }
}

fn term_matches_text(haystack_lower: &str, needle: &str) -> bool {
    let n = needle.trim().to_ascii_lowercase();
    if n.is_empty() || haystack_lower.is_empty() {
        return false;
    }
    let is_ascii_alnum = n.is_ascii()
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || c == '-' || c == '\'');
    if !is_ascii_alnum {
        return haystack_lower.contains(&n);
    }
    let bytes = haystack_lower.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack_lower[start..].find(&n) {
        let abs = start + pos;
        let end = abs + n.len();
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn entry_matches_haystack(g: &GlossaryEntry, haystack_lower: &str) -> bool {
    if term_matches_text(haystack_lower, &g.term) {
        return true;
    }
    if let Some(ref pt) = g.plural_term {
        if term_matches_text(haystack_lower, pt) {
            return true;
        }
    }
    g.aliases
        .iter()
        .any(|alias| term_matches_text(haystack_lower, alias))
}

pub fn match_batch_glossary(
    glossary: &[GlossaryEntry],
    cues: &[SubtitleCue],
    prev_ctx: &[SubtitleCue],
    next_ctx: &[SubtitleCue],
) -> Vec<GlossaryEntry> {
    if glossary.is_empty() {
        return Vec::new();
    }

    let build_haystack = |slice: &[SubtitleCue]| -> String {
        let mut buf = String::new();
        for c in slice {
            let (clean, _) = extract_clean_dialogue(&c.text);
            if !clean.is_empty() {
                buf.push_str(&clean.to_ascii_lowercase());
                buf.push('\n');
            }
            if let Some(ref spk) = c.speaker {
                let s = spk.trim();
                if !s.is_empty() {
                    buf.push_str(&s.to_ascii_lowercase());
                    buf.push('\n');
                }
            }
        }
        buf
    };

    let cues_haystack = build_haystack(cues);
    let mut ctx_haystack = build_haystack(prev_ctx);
    ctx_haystack.push_str(&build_haystack(next_ctx));

    let mut tier_cues = Vec::new();
    let mut tier_ctx = Vec::new();
    let mut tier_pinned = Vec::new();
    let mut seen_terms = HashSet::new();

    for g in glossary {
        let key = g.term.trim().to_ascii_lowercase();
        if key.is_empty() || !seen_terms.insert(key) {
            continue;
        }
        if entry_matches_haystack(g, &cues_haystack) {
            tier_cues.push(g.clone());
        } else if entry_matches_haystack(g, &ctx_haystack) {
            tier_ctx.push(g.clone());
        } else if g.is_pinned {
            tier_pinned.push(g.clone());
        }
    }

    let mut result = Vec::with_capacity(tier_cues.len() + tier_ctx.len() + tier_pinned.len());
    result.extend(tier_cues);
    result.extend(tier_ctx);
    result.extend(tier_pinned);
    result
}

pub fn merge_series_bible_into_glossary(
    bible: &subnova_core::SeriesBible,
    glossary: &[GlossaryEntry],
) -> Vec<GlossaryEntry> {
    let mut merged: Vec<GlossaryEntry> = glossary.to_vec();
    let mut seen: HashSet<String> = glossary
        .iter()
        .map(|g| g.term.trim().to_ascii_lowercase())
        .filter(|k| !k.is_empty())
        .collect();

    for ch in &bible.characters {
        let name = ch.name.trim();
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let target = {
            let ar = ch.arabic_name.trim();
            if ar.is_empty() {
                name.to_string()
            } else {
                ar.to_string()
            }
        };
        let gender_lower = ch.gender.trim().to_ascii_lowercase();
        let gender = match gender_lower.as_str() {
            "male" | "female" | "neutral" => Some(gender_lower),
            _ => None,
        };
        let formality = {
            let reg = ch.speech_register.trim();
            (!reg.is_empty()).then(|| reg.to_string())
        };
        let address_rules = {
            let addr = ch.addressing_notes.trim();
            (!addr.is_empty()).then(|| addr.to_string())
        };
        let relationships_summary = {
            let rel = ch.relationship_notes.trim();
            (!rel.is_empty()).then(|| rel.to_string())
        };
        merged.push(GlossaryEntry {
            term: name.to_string(),
            target,
            gender,
            category: Some("character".to_string()),
            aliases: ch.aliases.clone(),
            formality,
            address_rules,
            relationships_summary,
            is_pinned: ch.is_locked,
            ..GlossaryEntry::default()
        });
    }

    merged
}

pub fn format_batch_glossary_line(g: &GlossaryEntry) -> String {
    let term = g.term.trim();
    let target = g.target.trim();
    let gender_lower = g.gender.as_deref().unwrap_or("").trim().to_ascii_lowercase();
    let cat_lower = g.category.as_deref().unwrap_or("term").trim().to_ascii_lowercase();

    if matches!(gender_lower.as_str(), "forbidden" | "ممنوع") || cat_lower == "forbidden" {
        return format!("- {term}: DO NOT USE '{target}'");
    }

    if matches!(gender_lower.as_str(), "female" | "male") {
        let tag = if gender_lower == "female" {
            "FEMALE / مؤنث"
        } else {
            "MALE / مذكر"
        };
        let form = g
            .formality
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|f| format!(" | {f}"))
            .unwrap_or_default();
        let addr = g
            .address_rules
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|a| {
                let capped: String = a.chars().take(60).collect();
                format!(" | {capped}")
            })
            .unwrap_or_default();
        if !has_arabic_letters(target) && !g.keep_original {
            return format!("- {term} [{tag}{form}{addr}] (transliterate name into Arabic)");
        }
        return format!("- {term} = {target} [{tag}{form}{addr}]");
    }

    let plural_part = match (
        g.plural_term.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        g.plural_target.as_deref().map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(pt), Some(ptgt)) => format!(" | {pt} = {ptgt}"),
        _ => String::new(),
    };
    let forbidden_alts = if g.forbidden_alternatives.is_empty() {
        String::new()
    } else {
        format!(" [NO: {}]", g.forbidden_alternatives.join("، "))
    };
    format!("- {term} = {target}{plural_part}{forbidden_alts}")
}

fn build_glossary_block(
    glossary: &[GlossaryEntry],
    is_small_local: bool,
    is_tg: bool,
) -> String {
    if glossary.is_empty() {
        return String::new();
    }
    let compact = is_small_local || is_tg;
    let mut char_lines = Vec::new();
    let mut forbidden_lines = Vec::new();
    let mut term_lines = Vec::new();

    // Sort deterministically so identical glossaries produce byte-identical system prompts for KV prefix cache hits
    let mut sorted_glossary: Vec<&GlossaryEntry> = glossary.iter().collect();
    sorted_glossary.sort_by(|a, b| {
        a.term
            .trim()
            .to_ascii_lowercase()
            .cmp(&b.term.trim().to_ascii_lowercase())
            .then_with(|| {
                a.category
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
                    .cmp(&b.category.as_deref().unwrap_or("").trim().to_ascii_lowercase())
            })
            .then_with(|| a.target.trim().cmp(b.target.trim()))
    });

    for g in sorted_glossary {
        let term = g.term.trim();
        let target = g.target.trim();
        if term.is_empty() {
            continue;
        }
        let gender_lower = g.gender.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let cat_lower = g.category.as_deref().unwrap_or("term").trim().to_ascii_lowercase();
        let notes_suffix = g
            .notes
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();

        if matches!(gender_lower.as_str(), "forbidden" | "ممنوع") || cat_lower == "forbidden" {
            forbidden_lines.push(format!(
                "- {term}: Forbidden: '{target}' (يمنع استخدام هذه الترجمة){notes_suffix}"
            ));
            continue;
        }

        if matches!(gender_lower.as_str(), "female" | "male") {
            let is_fem = gender_lower == "female";
            if compact {
                let form = g
                    .formality
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|f| format!(" | {f}"))
                    .unwrap_or_default();
                let style_trunc: String = g
                    .speech_style
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(80)
                    .collect();
                let tag = if is_fem {
                    "FEMALE / مؤنث"
                } else {
                    "MALE / مذكر"
                };
                if !has_arabic_letters(target) && !g.keep_original {
                    char_lines.push(format!(
                        "- {term} [{tag}] (transliterate name into Arabic)"
                    ));
                } else {
                    char_lines.push(format!("- {term} = {target} [{tag}{form}]: {style_trunc}"));
                }
            } else {
                let mut voice_bits = Vec::new();
                if let Some(f) = g.formality.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    voice_bits.push(format!("النبرة: {f}"));
                }
                if let Some(ss) = g.speech_style.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    voice_bits.push(format!("أسلوب الحديث: {ss}"));
                }
                if let Some(ar) = g.address_rules.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    voice_bits.push(format!("المخاطبة والضمائر: {ar}"));
                }
                if let Some(rel) = g
                    .relationships_summary
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    voice_bits.push(format!("العلاقات: {rel}"));
                }
                let voice_str = if voice_bits.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", voice_bits.join(" | "))
                };
                if is_fem {
                    char_lines.push(format!(
                        "- {term}: Female -> {target} [FEMALE - استخدمي/استخدم ضمائر وأفعال التأنيث دائمًا معها] (تأنيث تام في حديثها عن نفسها ومخاطبتها والحديث عنها){voice_str}{notes_suffix}"
                    ));
                } else {
                    char_lines.push(format!(
                        "- {term}: Male -> {target} [MALE - استخدم ضمائر وأفعال التذكير دائمًا معه] (تذكير تام في حديثه عن نفسه ومخاطبته والحديث عنه){voice_str}{notes_suffix}"
                    ));
                }
            }
            continue;
        }

        let plural_part = match (
            g.plural_term.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            g.plural_target.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        ) {
            (Some(pt), Some(ptgt)) => format!(" | {pt} -> {ptgt}"),
            _ => String::new(),
        };
        let forbidden_alts = if g.forbidden_alternatives.is_empty() {
            String::new()
        } else {
            format!(" [ممنوع تماماً: {}]", g.forbidden_alternatives.join("، "))
        };

        if compact {
            term_lines.push(format!("- {term} = {target}{plural_part}{forbidden_alts}"));
        } else {
            term_lines.push(format!(
                "- {term} -> {target}{plural_part} (التزم بهذه الكلمة حرفيًا ويُمنع استبدالها بأي مرادف آخر){forbidden_alts}{notes_suffix}"
            ));
        }
    }

    let mut out = String::new();
    if !char_lines.is_empty() {
        out.push_str("\n\nCHARACTERS & GLOSSARY (strict masculine/feminine agreement — التزم بأسلوب كل شخصية وتذكيرها/تأنيثها في: حديثها عن نفسها، ومخاطبتها أنتَ/أنتِ، والحديث عنها هو/هي):\n");
        out.push_str(&char_lines.join("\n"));
    }
    if !forbidden_lines.is_empty() {
        out.push_str("\n\nFORBIDDEN TRANSLATIONS (DO NOT USE):\n");
        out.push_str(&forbidden_lines.join("\n"));
    }
    if !term_lines.is_empty() {
        out.push_str("\n\nPROJECT GLOSSARY & CATCHPHRASES (Strict 100% Unification — No Synonyms):\n");
        out.push_str(&term_lines.join("\n"));
    }
    out
}

/// Enriches cue speaker tags using `speaker_map` and a `SeriesBible` for prompt rendering
/// (e.g., `SPEAKER_01` -> `Mikasa [female|أنتِ|stoic]`).
/// Strict no-op when `speaker_map` is empty or `bible` is `None`.
pub fn enrich_cues_with_speaker_metadata(
    cues: &[SubtitleCue],
    speaker_map: &std::collections::HashMap<String, String>,
    bible: Option<&subnova_core::SeriesBible>,
) -> Vec<SubtitleCue> {
    let Some(bible) = bible else {
        return cues.to_vec();
    };
    if speaker_map.is_empty() {
        return cues.to_vec();
    }

    cues.iter()
        .map(|cue| {
            let mut enriched = cue.clone();
            if let Some(ref raw_speaker) = cue.speaker {
                if let Some(ch) =
                    crate::continuity::resolve_speaker_character(raw_speaker, speaker_map, bible)
                {
                    let mut meta = Vec::with_capacity(3);
                    let gender = ch.gender.trim();
                    if !gender.is_empty() {
                        meta.push(gender);
                    }
                    let pronoun = ch.pronoun_lock.trim();
                    if !pronoun.is_empty() {
                        meta.push(pronoun);
                    }
                    let register = ch.speech_register.trim();
                    if !register.is_empty() {
                        meta.push(register);
                    }
                    let label = if meta.is_empty() {
                        ch.name.trim().to_string()
                    } else {
                        format!("{} [{}]", ch.name.trim(), meta.join("|"))
                    };
                    enriched.speaker = Some(label);
                }
            }
            enriched
        })
        .collect()
}

/// Enriches cue speaker tags using `SeriesBible` (even when `speaker_map` is empty,
/// matching direct ASS `Name`/speaker tags) and falls back to `glossary` entries with
/// known gender (`male`, `female`, `neutral`) when no `SeriesBible` match is found.
pub fn enrich_cues_with_speaker_context(
    cues: &[SubtitleCue],
    speaker_map: &std::collections::HashMap<String, String>,
    bible: Option<&subnova_core::SeriesBible>,
    glossary: &[GlossaryEntry],
) -> Vec<SubtitleCue> {
    if bible.is_none() && glossary.is_empty() {
        return cues.to_vec();
    }

    cues.iter()
        .map(|cue| {
            let mut enriched = cue.clone();
            let Some(raw_speaker) = cue
                .speaker
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return enriched;
            };

            if let Some(bible) = bible {
                if let Some(ch) =
                    crate::continuity::resolve_speaker_character(raw_speaker, speaker_map, bible)
                {
                    let mut meta = Vec::with_capacity(3);
                    let gender = ch.gender.trim();
                    if !gender.is_empty() {
                        meta.push(gender);
                    }
                    let pronoun = ch.pronoun_lock.trim();
                    if !pronoun.is_empty() {
                        meta.push(pronoun);
                    }
                    let register = ch.speech_register.trim();
                    if !register.is_empty() {
                        meta.push(register);
                    }
                    let label = if meta.is_empty() {
                        ch.name.trim().to_string()
                    } else {
                        format!("{} [{}]", ch.name.trim(), meta.join("|"))
                    };
                    enriched.speaker = Some(label);
                    return enriched;
                }
            }

            let lookup_name = speaker_map
                .get(raw_speaker)
                .or_else(|| {
                    speaker_map
                        .iter()
                        .find(|(k, _)| k.trim().eq_ignore_ascii_case(raw_speaker))
                        .map(|(_, v)| v)
                })
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(raw_speaker);
            let lookup_lower = lookup_name.to_ascii_lowercase();

            if let Some((entry, gender_norm)) = glossary.iter().find_map(|g| {
                let gender_norm = g.gender.as_deref()?.trim().to_ascii_lowercase();
                if !matches!(gender_norm.as_str(), "male" | "female" | "neutral") {
                    return None;
                }
                let term_trim = g.term.trim();
                let matches = (!term_trim.is_empty()
                    && term_trim.to_ascii_lowercase() == lookup_lower)
                    || g.aliases.iter().any(|a| {
                        let a_trim = a.trim();
                        !a_trim.is_empty() && a_trim.to_ascii_lowercase() == lookup_lower
                    });
                matches.then_some((g, gender_norm))
            }) {
                let term_label = entry.term.trim();
                let mut meta = vec![gender_norm.as_str()];
                if let Some(formality) = entry
                    .formality
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    meta.push(formality);
                }
                enriched.speaker = Some(format!("{term_label} [{}]", meta.join("|")));
            }

            enriched
        })
        .collect()
}

/// Builds a system prompt with an optional compact, token-bounded `SeriesBible`
/// gender/pronoun lock block appended when active.
pub fn build_system_prompt_with_bible(
    config: &TranslationConfig,
    glossary: &[GlossaryEntry],
    is_small_local: bool,
    series_bible: Option<&subnova_core::SeriesBible>,
    active_cues: &[SubtitleCue],
    max_bible_chars: usize,
) -> String {
    let mut prompt = build_system_prompt(config, glossary, is_small_local);
    if let Some(bible) = series_bible {
        let block = crate::continuity::build_compact_series_bible_context(
            bible,
            active_cues,
            max_bible_chars,
        );
        if !block.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&block);
        }
    }
    prompt
}

pub fn build_system_prompt(
    config: &TranslationConfig,
    glossary: &[GlossaryEntry],
    is_small_local: bool,
) -> String {
    let source_lang = subnova_core::languages::normalize_lang_for_prompt(&config.source_lang);
    let target_lang = subnova_core::languages::normalize_lang_for_prompt(&config.target_lang);
    let is_arabic = is_arabic_target(&target_lang);
    let is_tg = is_translategemma_model(&config.model);

    let custom_instruction_str = config
        .custom_instruction
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\n\nSPECIAL DIRECTIVE FOR THIS BATCH: {s}"))
        .unwrap_or_default();

    let custom_style_trimmed = config
        .custom_system_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let requests_dialect = (matches!(config.style_preset, StylePreset::Custom)
        && custom_style_trimmed.is_some_and(prompt_requests_dialect))
        || config
            .custom_instruction
            .as_deref()
            .is_some_and(prompt_requests_dialect)
        || prompt_requests_dialect(&target_lang);

    let default_style = if is_arabic {
        "Natural Modern Standard Arabic (العربية الفصحى السلسة)"
    } else {
        "Natural, concise subtitle dialogue"
    };
    let effective_style_desc = if matches!(config.style_preset, StylePreset::Custom) {
        custom_style_trimmed.unwrap_or(default_style)
    } else {
        let desc = style_preset_description(&config.style_preset);
        if desc.is_empty() {
            default_style
        } else {
            desc
        }
    };

    if config.isolated_retry {
        let json_contract = if is_small_local || is_tg {
            "{\"translations\": [{\"id\": 1, \"translation\": \"...\"}]}"
        } else {
            "[{\"id\": 1, \"translation\": \"...\"}]"
        };
        if requests_dialect {
            let lang_rule = if is_arabic {
                "Translate every word into Arabic with zero English words, no ASS tags, and no notes."
            } else {
                "No ASS tags and no notes."
            };
            return format!(
                "Translate this single {source_lang} subtitle line into concise, natural {target_lang}, honoring the requested style/dialect.\n\
                 Style: {effective_style_desc}\n\
                 {lang_rule} Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.{custom_instruction_str}\n\n\
                 Return ONLY valid JSON:\n{json_contract}"
            );
        }
        if is_arabic {
            return format!(
                "Translate this single {source_lang} subtitle line into concise, natural Modern Standard Arabic (العربية الفصحى المعاصرة).\n\
                 Style: {effective_style_desc}\n\
                 Translate every word into Arabic with zero English words, no dialect, no ASS tags, and no notes. Separate speaker_gender (1st-person predicates) from addressee_gender (2nd-person pronouns/verbs/imperatives). Use approved glossary character names and never output slash alternatives like «توقف/توقفي». Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.{custom_instruction_str}\n\n\
                 Return ONLY valid JSON:\n{json_contract}"
            );
        }
        return format!(
            "Translate this single {source_lang} subtitle line into concise, natural {target_lang}.\n\
             Style: {effective_style_desc}\n\
             No ASS tags and no notes. Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.{custom_instruction_str}\n\n\
             Return ONLY valid JSON:\n{json_contract}"
        );
    }

    let active_glossary = if config.glossary_injection {
        glossary
    } else {
        &[]
    };
    let glossary_str = build_glossary_block(active_glossary, is_small_local, is_tg);

    if is_small_local || is_tg {
        if !is_arabic {
            return format!(
                "Translate {source_lang} subtitles to {target_lang}.\n\
                 Style: {effective_style_desc}\n\
                 Rules:\n\
                 - MEANING & NATURAL DIALOGUE: Translate idioms, titles, and calls by contextual meaning into natural, fluent {target_lang} (distinguish attention/protest \"Hey\" from encounter greetings).\n\
                 - TIMING & LINE BUDGET: Keep lines concise (<=42 chars/line; up to 2 balanced lines separated by \\n when duration permits; strictly honor max_chars=N hints on tight cues).\n\
                 - STRICT LINE BOUNDARY: Map each [id] 1-to-1; NEVER merge lines or pull words from the next line [N+1].\n\
                 - NO CONTEXT BLEED: Reference lines are read-only; never copy or repeat prior lines.\n\
                 - SPEAKER & ADDRESSEE GENDER: Separate speaker_gender (1st-person predicates) from addressee_gender (2nd-person forms) using metadata, Glossary, vocatives, and context.\n\
                 - STRICT GLOSSARY & CLEAN TAGS: Use exact Glossary terms with zero synonym switching; emit no ASS/HTML tags or notes.\n\
                 - Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.{glossary_str}{custom_instruction_str}\n\n\
                 Return ONLY valid JSON:\n\
                 {{\"translations\": [{{\"id\": 1, \"translation\": \"translated text\"}}]}}"
            );
        }

        let dialect_rule = if requests_dialect {
            "- REGISTER: Honor the explicitly requested Arabic dialect/style while keeping natural subtitle pacing.\n"
        } else {
            "- REGISTER: Use fluent, natural Modern Standard Arabic (العربية الفصحى السلسة) with no colloquial dialect and no stiff literal calques.\n"
        };
        return format!(
            "Translate {source_lang} subtitles to {target_lang}.\n\
             Style: {effective_style_desc}\n\
             Rules:\n\
             {dialect_rule}\
             - MEANING OVER TRANSLITERATION: Translate nouns/titles/organizations by meaning (e.g. \"Commander\"->\"القائد\", \"Guild\"->\"النقابة\"); transliterate foreign names phonetically without Arabizing into Arabic/religious equivalents or using unnatural doubled letters.\n\
             - ANTI-LITERAL ARABIC & GREETINGS: Distinguish attention/protest interjections (\"Hey!\" / \"Hey, wait\" -> «مهلاً / اسمع / هيي») from encounter greetings (\"Hey, how are you?\" -> «مرحباً / أهلاً»); translate idioms naturally (\"Hold on\"->«تمهّل/انتظر»; \"We're in trouble\"->«وقعنا في ورطة»).\n\
             - CONTEXTUAL & TIMING ACCURACY: Natural dialogue, <=42 chars/line (allow 2 balanced lines with \\n when duration permits; strictly respect max_chars=N on fast cues), no filler.\n\
             - STRICT LINE BOUNDARY: Map each [id] 1-to-1; NEVER pull words or phrases from the next line [N+1].\n\
             - NO CONTEXT BLEED: Reference lines are read-only; never copy or repeat prior lines.\n\
             - SPEAKER vs ADDRESSEE GENDER: Strictly match Arabic gender & number (singular/dual/plural) and separate speaker_gender (governs 1st-person predicates: أنا مستعد vs أنا مستعدة) from addressee_gender (governs 2nd-person pronouns/verbs/imperatives: هل أنت مستعد؟/اسمع vs هل أنتِ مستعدة؟/اسمعي). Never mix masculine and feminine for the same addressee, and never project speaker gender onto the addressee.\n\
             - EVIDENCE LADDER & DEFAULT MASCULINE WHEN AMBIGUOUS: Determine gender in order: (1) cue speaker/addressee metadata, (2) Glossary/Characters, (3) direct vocatives or self-reference in the line, (4) immediate surrounding context. NO FEMININE OVER-GENERALIZATION: لا تستخدم صيغة التأنيث إلا بقرينة واضحة ولا تعمّمها على المتحدثين الذكور. Only if all 4 evidence levels are absent, default to standard Arabic masculine forms (المذكر القياسي) — never guess feminine.\n\
             - STRICT GLOSSARY: Use exact Glossary terms with zero synonym switching.\n\
             - Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
             - Zero Leaked English: Translate every word into Arabic; no ASS/HTML tags, metadata labels, or notes.\n\
             Examples: Male addressee -> «هل أنت مستعد؟ / اسمع جيداً» | Female addressee -> «هل أنتِ مستعدة؟ / اسمعي جيداً».{glossary_str}{custom_instruction_str}\n\n\
             Return ONLY valid JSON:\n\
             {{\"translations\": [{{\"id\": 1, \"translation\": \"...\"}}]}}"
        );
    }

    if !is_arabic {
        return format!(
            "You are SubNova AI, a subtitle localizer ({source_lang} -> {target_lang}).\n\n\
             RULES:\n\
             1. Style: {effective_style_desc}\n\
             2. NATURAL MEANING & IDIOMS: Translate nouns, titles, idioms, and interjections by contextual meaning into fluent {target_lang} (distinguish attention/protest \"Hey\" from encounter greetings).\n\
             3. TIMING & LINE BUDGET: Keep each line concise (<= 42 chars/line; up to 2 balanced lines separated by \\n when duration permits; strictly honor max_chars=N hints on tight cues).\n\
             4. STRICT LINE BOUNDARY: Map each [id] 1-to-1; never merge or split lines, and NEVER pull words from the next line [N+1].\n\
             5. CLEAN TEXT & TAG PROTECTION: Use exact Glossary terms with zero synonym switching. Emit no ASS tags ({{...}}), HTML tags, backslashes, or notes. Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
             6. SPEAKER & ADDRESSEE GENDER: Separate speaker_gender (1st-person predicates) from addressee_gender (2nd-person forms) using metadata, Characters/Glossary, vocatives, and surrounding context. NO CONTEXT BLEED.{glossary_str}{custom_instruction_str}\n\n\
             OUTPUT (STRICT JSON ARRAY ONLY):\n\
             [{{\"id\": 1, \"translation\": \"translated text\"}}]"
        );
    }

    let register_note = if requests_dialect {
        "Honor the requested Arabic dialect/style naturally without stiff literal phrasing."
    } else {
        "Use fluent, natural Modern Standard Arabic (العربية الفصحى السلسة) without colloquialisms or literal calques."
    };

    format!(
        "You are SubNova AI, a subtitle localizer ({source_lang} -> {target_lang}).\n\n\
         RULES:\n\
         1. Style: {effective_style_desc} ({register_note})\n\
         2. MEANING OVER TRANSLITERATION (ترجمة المعنى لا التعريب الحرفي): Translate every meaningful noun, creature, rank, title, organization, and idiom into its true contextual Arabic meaning — NEVER phonetically transliterate foreign words (e.g., \"Commander\" -> \"القائد\" NOT \"كوماندر\", \"Guild\" -> \"النقابة\" NOT \"غيلد\"). Transliterate foreign personal names phonetically without Arabizing into Arabic/religious equivalents or using unnatural doubled Arabic letters, unless listed in Glossary.\n\
         3. ANTI-LITERAL, GREETINGS & TIMING ACCURACY: Distinguish attention/protest interjections (\"Hey!\" / \"Hey, wait\" -> «مهلاً / اسمع / هيي») from encounter greetings (\"Hey, how are you?\" -> «مرحباً / أهلاً»); translate idioms naturally (\"Hold on\" -> «تمهّل/انتظر»; \"We're in trouble\" -> «وقعنا في ورطة»). Keep each line <= 42 chars/line (allow 2 balanced lines with \\n when duration permits; strictly respect max_chars=N hints on fast cues).\n\
         4. STRICT LINE BOUNDARY: Map each [id] 1-to-1; never merge or split lines. NEVER pull words or phrases from the next line [N+1].\n\
         5. Zero Leaked Source Words & Clean Text: Translate every non-Arabic word unless listed in Glossary. Use exact Glossary terms with zero synonym switching. No ASS tags ({{...}}), HTML tags, backslashes, or notes. Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
         6. Gender, Number & Context (4-Rung Evidence Ladder):\n   \
         - SEPARATE SPEAKER vs ADDRESSEE GENDER: Match exact Arabic gender & number (singular/dual/plural). `speaker_gender` governs 1st-person singular predicates (أنا مستعد vs أنا مستعدة); `addressee_gender` governs 2nd-person pronouns, verbs, and imperatives (هل أنت مستعد؟ / اسمع vs هل أنتِ مستعدة؟ / اسمعي). Never project a female speaker's gender onto a male addressee or vice versa, and NEVER mix masculine and feminine forms for the same addressee. NO CONTEXT BLEED.\n   \
         - EVIDENCE LADDER: Resolve gender strictly in order: (1) explicit cue metadata/speaker tags, (2) Glossary/Characters, (3) direct vocatives or explicit self-reference in the line, (4) immediate surrounding dialogue context.\n   \
         - NO FEMININE OVER-GENERALIZATION: لا تستخدم صيغة التأنيث إلا إذا كان السياق أو الاسم يشير بوضوح إلى الشخصية الأنثوية، ولا تعمّمها على المتحدثين الذكور في نفس المشهد.\n   \
         - DEFAULT MASCULINE WHEN AMBIGUOUS: Only when all 4 evidence levels are absent, default to standard Arabic masculine forms (المذكر القياسي) — never guess feminine.\n   \
         - Paired Examples: Male addressee -> «هل أنت مستعد للذهاب؟ / اسمعني جيداً» | Female addressee -> «هل أنتِ مستعدة للذهاب؟ / اسمعيني جيداً».{glossary_str}{custom_instruction_str}\n\n\
         OUTPUT (STRICT JSON ARRAY ONLY):\n\
         [{{\"id\": 1, \"translation\": \"النص المترجم\"}}]"
    )
}

pub fn build_user_prompt(
    config: &TranslationConfig,
    cues: &[SubtitleCue],
    context_prev: &[SubtitleCue],
    context_next: &[SubtitleCue],
    batch_glossary: &[GlossaryEntry],
    is_small_local: bool,
) -> String {
    let mut parts = Vec::new();
    let mut hint_entries: Vec<(String, &SubtitleCue)> = Vec::new();

    if config.isolated_retry {
        if !context_prev.is_empty() {
            let start = context_prev.len().saturating_sub(3);
            let lines: Vec<String> = context_prev[start..]
                .iter()
                .map(|c| {
                    let (clean, _) = extract_clean_dialogue(&c.text);
                    hint_entries.push((format!("#{}", c.id), c));
                    format!("#{} {} => {}", c.id, clean, c.translated_text.trim())
                })
                .collect();
            parts.push(format!(
                "[PREVIOUS CONTEXT — READ ONLY, DO NOT TRANSLATE]\n{}",
                lines.join("\n")
            ));
        }
        if !context_next.is_empty() {
            let lines: Vec<String> = context_next
                .iter()
                .take(2)
                .map(|c| {
                    let (clean, _) = extract_clean_dialogue(&c.text);
                    hint_entries.push((format!("#{}", c.id), c));
                    format!("#{} {}", c.id, clean)
                })
                .collect();
            parts.push(format!(
                "[UPCOMING CONTEXT — READ ONLY, DO NOT TRANSLATE]\n{}",
                lines.join("\n")
            ));
        }
        if !batch_glossary.is_empty() {
            let gl: Vec<String> = batch_glossary
                .iter()
                .map(format_batch_glossary_line)
                .collect();
            parts.push(format!("[GLOSSARY]\n{}", gl.join("\n")));
        }
        for c in cues {
            hint_entries.push((format!("[{}]", c.id), c));
        }
        if let Some(hints_sec) = format_actor_hints_section(&hint_entries) {
            parts.push(hints_sec);
        }
        let cue_lines: Vec<String> = cues
            .iter()
            .map(|c| {
                let (clean, _) = extract_clean_dialogue(&c.text);
                format!("[{}] {}", c.id, clean)
            })
            .collect();
        let tgt_label = subnova_core::languages::normalize_lang_for_prompt(&config.target_lang)
            .to_ascii_uppercase();
        parts.push(format!(
            "[TRANSLATE THIS LINE TO {tgt_label} JSON]\n{}",
            cue_lines.join("\n")
        ));
        return parts.join("\n\n");
    }

    let is_anime_ctx = matches!(
        config.translation_preset,
        Some(TranslationPresetSetting::AnimeContext)
    );

    if is_small_local && !is_anime_ctx {
        if !context_prev.is_empty() {
            let start = context_prev.len().saturating_sub(4);
            let lines: Vec<String> = context_prev[start..]
                .iter()
                .map(|c| {
                    let (clean, _) = extract_clean_dialogue(&c.text);
                    hint_entries.push((format!("#{}", c.id), c));
                    format!("#{} {} => {}", c.id, clean, c.translated_text.trim())
                })
                .collect();
            parts.push(format!(
                "[READ-ONLY REFERENCE — DO NOT TRANSLATE OR COPY]\n{}",
                lines.join("\n")
            ));
        }
        if !batch_glossary.is_empty() {
            let lines: Vec<String> = batch_glossary
                .iter()
                .map(format_batch_glossary_line)
                .collect();
            parts.push(format!("[GLOSSARY — USE EXACT TERMS]\n{}", lines.join("\n")));
        }
        for c in cues {
            hint_entries.push((format!("[{}]", c.id), c));
        }
        let next_lines: Vec<String> = context_next
            .iter()
            .take(2)
            .map(|c| {
                let (clean_next, _) = extract_clean_dialogue(&c.text);
                hint_entries.push((format!("#{}", c.id), c));
                format!("#{} {}", c.id, clean_next)
            })
            .collect();
        if let Some(hints_sec) = format_actor_hints_section(&hint_entries) {
            parts.push(hints_sec);
        }
        let cue_lines: Vec<String> = cues
            .iter()
            .map(|c| {
                let (clean, _) = extract_clean_dialogue(&c.text);
                format!("[{}] {}", c.id, clean)
            })
            .collect();
        let tgt_label = subnova_core::languages::normalize_lang_for_prompt(&config.target_lang)
            .to_ascii_uppercase();
        parts.push(format!(
            "[TRANSLATE ONLY THE LINES BELOW TO {tgt_label} JSON]\n{}",
            cue_lines.join("\n")
        ));
        if !next_lines.is_empty() {
            parts.push(format!(
                "[UPCOMING CONTEXT — READ ONLY, DO NOT TRANSLATE]\n{}",
                next_lines.join("\n")
            ));
        }
        return parts.join("\n\n");
    }

    if !context_prev.is_empty() {
        let lines: Vec<String> = context_prev
            .iter()
            .map(|c| {
                let (clean_src, _) = extract_clean_dialogue(&c.text);
                let src_t: String = clean_src.chars().take(220).collect();
                let tr_t: String = c.translated_text.trim().chars().take(220).collect();
                hint_entries.push((format!("#{}", c.id), c));
                format!("#{} {} => {}", c.id, src_t, tr_t)
            })
            .collect();
        parts.push(format!(
            "[Previous Context (Last lines for natural flow & gender) - Do NOT translate]\n{}",
            lines.join("\n")
        ));
    }

    if !batch_glossary.is_empty() {
        let lines: Vec<String> = batch_glossary
            .iter()
            .map(format_batch_glossary_line)
            .collect();
        parts.push(format!(
            "[Active Terms & Characters for This Batch]\n{}",
            lines.join("\n")
        ));
    }

    for c in cues {
        hint_entries.push((format!("[{}]", c.id), c));
    }
    let next_lines: Vec<String> = context_next
        .iter()
        .map(|c| {
            let (clean_next, _) = extract_clean_dialogue(&c.text);
            hint_entries.push((format!("#{}", c.id), c));
            format!("#{} {}", c.id, clean_next)
        })
        .collect();
    if let Some(hints_sec) = format_actor_hints_section(&hint_entries) {
        parts.push(hints_sec);
    }

    let cue_lines: Vec<String> = cues
        .iter()
        .map(|c| {
            let (clean, _) = extract_clean_dialogue(&c.text);
            format!("[{}] {}", c.id, clean)
        })
        .collect();
    parts.push(format!(
        "[Cues To Translate - Return JSON]\n{}",
        cue_lines.join("\n")
    ));

    if !next_lines.is_empty() {
        parts.push(format!(
            "[Upcoming Context - Do not translate]\n{}",
            next_lines.join("\n")
        ));
    }

    parts.join("\n\n")
}

#[derive(Debug, Clone)]
pub struct CondenseCueInput {
    pub cue: SubtitleCue,
    pub clean_source: String,
    pub clean_current_translation: String,
    pub max_chars: usize,
    pub max_cpl: usize,
}

pub fn compute_condense_char_budget(
    start_ms: i64,
    end_ms: i64,
    max_cps: f64,
    max_cpl: usize,
) -> usize {
    let dur_sec = ((end_ms - start_ms).max(500) as f64) / 1000.0;
    let cps_budget = (dur_sec * max_cps.clamp(10.0, 35.0)).floor() as usize;
    let cpl_budget = max_cpl.clamp(20, 60) * 2;
    cps_budget.min(cpl_budget).max(8)
}

pub fn build_condense_system_prompt(
    target_lang: &str,
    glossary: &[GlossaryEntry],
    max_cpl: usize,
    use_numbered_format: bool,
) -> String {
    let glossary_str = build_glossary_block(glossary, use_numbered_format, false);
    let output_rule = if use_numbered_format {
        "OUTPUT (STRICT NUMBERED LINES ONLY — ONE PER CUE, NO JSON, NO COMMENTARY):\n[id] condensed text"
    } else {
        "OUTPUT (STRICT JSON ARRAY ONLY — NO MARKDOWN, NO COMMENTARY):\n[{\"id\": 1, \"translation\": \"النص المختصر\"}]"
    };

    format!(
        "You are SubNova AI, a subtitle condensation editor for {target_lang}.\n\n\
         RULES:\n\
         1. Shorten each cue's current {target_lang} translation so it fits strictly within its stated MAX char budget (counting visible characters) and <= {max_cpl} chars per line (max 2 lines; use \\N only if splitting into 2 lines).\n\
         2. Preserve core meaning, speaker gender/pronouns, and tone. Drop filler words and verbosity.\n\
         3. Keep every matching Glossary term verbatim with zero synonym switching.\n\
         4. Do NOT emit ASS tags ({{...}}), HTML tags, backslashes other than \\N, explanations, or quotes around lines.{glossary_str}\n\n\
         {output_rule}"
    )
}

pub fn build_condense_user_prompt(
    items: &[CondenseCueInput],
    batch_glossary: &[GlossaryEntry],
    use_numbered_format: bool,
) -> String {
    let mut parts = Vec::new();
    if !batch_glossary.is_empty() {
        let gl: Vec<String> = batch_glossary
            .iter()
            .map(format_batch_glossary_line)
            .collect();
        parts.push(format!(
            "[GLOSSARY — KEEP EXACT TERMS]\n{}",
            gl.join("\n")
        ));
    }

    let lines: Vec<String> = items
        .iter()
        .map(|item| {
            format!(
                "[{}] (MAX {} chars, <= {} chars/line) Source: {} | Current: {}",
                item.cue.id,
                item.max_chars,
                item.max_cpl,
                item.clean_source.replace('\n', " "),
                item.clean_current_translation.replace('\n', "\\N"),
            )
        })
        .collect();

    let header = if use_numbered_format {
        "[CONDENSE THESE CUES — RETURN [id] text LINES ONLY]"
    } else {
        "[CONDENSE THESE CUES — RETURN JSON ARRAY ONLY]"
    };
    parts.push(format!("{header}\n{}", lines.join("\n")));
    parts.join("\n\n")
}

#[cfg(test)]
mod condense_tests {
    use super::*;

    #[test]
    fn budget_scales_with_duration_and_respects_bounds() {
        assert_eq!(compute_condense_char_budget(0, 100, 20.0, 42), 10); // min 500ms floor
        assert_eq!(compute_condense_char_budget(0, 2000, 20.0, 42), 40);
        assert_eq!(compute_condense_char_budget(0, 10000, 20.0, 42), 84); // capped by 2 * 42
    }

    #[test]
    fn condense_prompts_include_budget_glossary_and_output_mode() {
        let glossary = vec![GlossaryEntry {
            term: "Titan".to_string(),
            target: "عملاق".to_string(),
            ..Default::default()
        }];
        let item = CondenseCueInput {
            cue: SubtitleCue {
                id: 7,
                start_ms: 0,
                end_ms: 1500,
                text: "Look at the Titan!".to_string(),
                translated_text: "انظروا جميعاً إلى ذلك العملاق الضخم!".to_string(),
                ..Default::default()
            },
            clean_source: "Look at the Titan!".to_string(),
            clean_current_translation: "انظروا جميعاً إلى ذلك العملاق الضخم!".to_string(),
            max_chars: 30,
            max_cpl: 42,
        };

        let sys_json = build_condense_system_prompt("Arabic", &glossary, 42, false);
        assert!(sys_json.contains("STRICT JSON ARRAY"));
        assert!(sys_json.contains("عملاق"));

        let user_json = build_condense_user_prompt(std::slice::from_ref(&item), &glossary, false);
        assert!(user_json.contains("[7] (MAX 30 chars, <= 42 chars/line)"));
        assert!(user_json.contains("عملاق"));
        assert!(user_json.contains("RETURN JSON ARRAY ONLY"));

        let sys_num = build_condense_system_prompt("Arabic", &glossary, 42, true);
        assert!(sys_num.contains("STRICT NUMBERED LINES"));
        let user_num = build_condense_user_prompt(&[item], &glossary, true);
        assert!(user_num.contains("RETURN [id] text LINES ONLY"));
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct CueAlternative {
    pub style: String,
    pub translation: String,
}

const DEFAULT_ALT_STYLES: [&str; 3] = ["طبيعي", "مختصر", "تعبيري"];

pub fn build_alternatives_system_prompt(
    target_lang: &str,
    glossary: &[GlossaryEntry],
    use_numbered_format: bool,
) -> String {
    let glossary_str = build_glossary_block(glossary, use_numbered_format, false);
    let output_rule = if use_numbered_format {
        "OUTPUT (STRICT NUMBERED LINES ONLY — EXACTLY 3 LINES, NO JSON, NO COMMENTARY):\n\
         [1] الصياغة الطبيعية\n\
         [2] الصياغة المختصرة\n\
         [3] الصياغة التعبيرية"
    } else {
        "OUTPUT (STRICT JSON ARRAY ONLY — EXACTLY 3 ITEMS, NO MARKDOWN, NO COMMENTARY):\n\
         [{\"style\": \"طبيعي\", \"translation\": \"...\"}, {\"style\": \"مختصر\", \"translation\": \"...\"}, {\"style\": \"تعبيري\", \"translation\": \"...\"}]"
    };

    format!(
        "You are SubNova AI, a subtitle localization editor for {target_lang}.\n\n\
         TASK: Provide EXACTLY 3 distinct {target_lang} phrasing variants for the target subtitle line:\n\
         1. طبيعي (natural, faithful to source meaning and speaker tone)\n\
         2. مختصر (concise, fast to read, low CPS)\n\
         3. تعبيري (expressive, cinematic flow)\n\n\
         RULES:\n\
         - Use Previous/Upcoming Context to match speaker/addressee gender, pronouns, and continuity.\n\
         - Keep every matching Glossary term verbatim with zero synonym switching.\n\
         - Do NOT include ASS tags ({{...}}), HTML tags, explanations, or quotes.{glossary_str}\n\n\
         {output_rule}"
    )
}

pub fn build_alternatives_user_prompt(
    cue: &SubtitleCue,
    clean_source: &str,
    clean_current_translation: &str,
    prev_ctx: &[SubtitleCue],
    next_ctx: &[SubtitleCue],
    batch_glossary: &[GlossaryEntry],
    use_numbered_format: bool,
) -> String {
    let mut parts = Vec::new();
    if !batch_glossary.is_empty() {
        let gl: Vec<String> = batch_glossary
            .iter()
            .map(format_batch_glossary_line)
            .collect();
        parts.push(format!(
            "[GLOSSARY — KEEP EXACT TERMS]\n{}",
            gl.join("\n")
        ));
    }

    if !prev_ctx.is_empty() {
        let lines: Vec<String> = prev_ctx
            .iter()
            .map(|c| {
                let (s, _) = extract_clean_dialogue(&c.text);
                let spk = c
                    .speaker
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(|v| format!("{v}: "))
                    .unwrap_or_default();
                if c.translated_text.trim().is_empty() {
                    format!("#{} {}{}", c.id, spk, s.replace('\n', " "))
                } else {
                    format!(
                        "#{} {}{} => {}",
                        c.id,
                        spk,
                        s.replace('\n', " "),
                        c.translated_text.trim().replace('\n', "\\N")
                    )
                }
            })
            .collect();
        parts.push(format!("[PREVIOUS CONTEXT]\n{}", lines.join("\n")));
    }

    let spk = cue
        .speaker
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| format!("Speaker: {v}\n"))
        .unwrap_or_default();
    let cur = if clean_current_translation.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\nCurrent: {}",
            clean_current_translation.trim().replace('\n', "\\N")
        )
    };
    let header = if use_numbered_format {
        "[TARGET CUE — RETURN [1], [2], [3] ONLY]"
    } else {
        "[TARGET CUE — RETURN JSON ARRAY OF 3 ALTERNATIVES ONLY]"
    };
    parts.push(format!(
        "{header}\n{spk}Source: {}{}",
        clean_source.replace('\n', " "),
        cur
    ));

    if !next_ctx.is_empty() {
        let lines: Vec<String> = next_ctx
            .iter()
            .map(|c| {
                let (s, _) = extract_clean_dialogue(&c.text);
                let spk = c
                    .speaker
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(|v| format!("{v}: "))
                    .unwrap_or_default();
                format!("#{} {}{}", c.id, spk, s.replace('\n', " "))
            })
            .collect();
        parts.push(format!("[UPCOMING CONTEXT]\n{}", lines.join("\n")));
    }

    parts.join("\n\n")
}

fn strip_style_prefix(text: &str) -> &str {
    let trimmed = text.trim();
    for prefix in [
        "طبيعي:",
        "مختصر:",
        "تعبيري:",
        "طبيعي :",
        "مختصر :",
        "تعبيري :",
        "Natural:",
        "Concise:",
        "Expressive:",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    trimmed
}

fn parse_alternatives_json(cleaned: &str) -> Vec<CueAlternative> {
    let Some(start) = cleaned.find('[') else {
        return Vec::new();
    };
    let Some(end) = cleaned.rfind(']') else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    let slice = &cleaned[start..=end];
    let Ok(val) = serde_json::from_str::<serde_json::Value>(slice) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        let default_style = DEFAULT_ALT_STYLES.get(idx).copied().unwrap_or("بديل");
        let (style, text) = if let Some(s) = item.as_str() {
            (default_style.to_string(), s.trim().to_string())
        } else if let Some(obj) = item.as_object() {
            let st = obj
                .get("style")
                .or_else(|| obj.get("label"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .unwrap_or(default_style)
                .to_string();
            let tr = obj
                .get("translation")
                .or_else(|| obj.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            (st, tr)
        } else {
            continue;
        };
        if !text.is_empty() && !text.eq_ignore_ascii_case("null") {
            out.push(CueAlternative {
                style,
                translation: text,
            });
        }
    }
    out
}

fn parse_alternatives_numbered(cleaned: &str) -> Vec<CueAlternative> {
    let parsed = crate::gemma4_profile::parse_gemma4_numbered_response(cleaned, &[1, 2, 3]);
    let mut out = Vec::new();
    for idx in 1..=3i64 {
        if let Some(raw_line) = parsed.get(&idx) {
            let tr = strip_style_prefix(raw_line).trim().to_string();
            if !tr.is_empty() && !tr.eq_ignore_ascii_case("null") {
                out.push(CueAlternative {
                    style: DEFAULT_ALT_STYLES[(idx - 1) as usize].to_string(),
                    translation: tr,
                });
            }
        }
    }
    if !out.is_empty() {
        return out;
    }

    // Fallback for plain "1. ..." / "1) ..." lines
    for line in cleaned.lines() {
        let t = line.trim();
        for idx in 1..=3usize {
            let dot = format!("{idx}.");
            let paren = format!("{idx})");
            let rest = t.strip_prefix(&dot).or_else(|| t.strip_prefix(&paren));
            if let Some(r) = rest {
                let tr = strip_style_prefix(r).trim().to_string();
                if !tr.is_empty() && !tr.eq_ignore_ascii_case("null") {
                    out.push(CueAlternative {
                        style: DEFAULT_ALT_STYLES[idx - 1].to_string(),
                        translation: tr,
                    });
                }
                break;
            }
        }
    }
    out
}

pub fn parse_alternatives_response(raw: &str, use_numbered_format: bool) -> Vec<CueAlternative> {
    let (cleaned, _) = crate::gemma4_profile::strip_gemma4_thinking(raw);
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return Vec::new();
    }

    let candidates = if use_numbered_format {
        let n = parse_alternatives_numbered(cleaned);
        if n.is_empty() {
            parse_alternatives_json(cleaned)
        } else {
            n
        }
    } else {
        let j = parse_alternatives_json(cleaned);
        if j.is_empty() {
            parse_alternatives_numbered(cleaned)
        } else {
            j
        }
    };

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for alt in candidates {
        let norm = alt.translation.trim().to_string();
        if norm.is_empty() || !seen.insert(norm.clone()) {
            continue;
        }
        out.push(CueAlternative {
            style: alt.style,
            translation: norm,
        });
        if out.len() >= 3 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod alternatives_tests {
    use super::*;

    #[test]
    fn alternatives_prompts_include_context_and_glossary() {
        let glossary = vec![GlossaryEntry {
            term: "Titan".to_string(),
            target: "عملاق".to_string(),
            ..Default::default()
        }];
        let prev = vec![SubtitleCue {
            id: 4,
            text: "Where are they?".to_string(),
            translated_text: "أين هم؟".to_string(),
            ..Default::default()
        }];
        let cue = SubtitleCue {
            id: 5,
            text: "The Titan is coming!".to_string(),
            translated_text: "العملاق قادم!".to_string(),
            speaker: Some("Eren".to_string()),
            ..Default::default()
        };
        let next = vec![SubtitleCue {
            id: 6,
            text: "Run now!".to_string(),
            ..Default::default()
        }];

        let sys_json = build_alternatives_system_prompt("Arabic", &glossary, false);
        assert!(sys_json.contains("STRICT JSON ARRAY"));
        assert!(sys_json.contains("عملاق"));

        let user = build_alternatives_user_prompt(
            &cue,
            "The Titan is coming!",
            "العملاق قادم!",
            &prev,
            &next,
            &glossary,
            false,
        );
        assert!(user.contains("[PREVIOUS CONTEXT]"));
        assert!(user.contains("#4 Where are they? => أين هم؟"));
        assert!(user.contains("Speaker: Eren"));
        assert!(user.contains("[UPCOMING CONTEXT]"));
        assert!(user.contains("#6 Run now!"));
        assert!(user.contains("عملاق"));
    }

    #[test]
    fn parse_alternatives_handles_json_numbered_fallback_and_malformed() {
        let fenced_json = "<think>reasoning</think>\n```json\n[{\"style\":\"طبيعي\",\"translation\":\"العملاق قادم!\"},{\"style\":\"مختصر\",\"translation\":\"عملاق قادم!\"},{\"style\":\"تعبيري\",\"translation\":\"العملاق يقترب!\"}]\n```";
        let res = parse_alternatives_response(fenced_json, false);
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].style, "طبيعي");
        assert_eq!(res[1].translation, "عملاق قادم!");

        // Cross-fallback: expected JSON, received numbered Gemma 4 lines
        let numbered = "[1] طبيعي: العملاق قادم!\n[2] مختصر: العملاق!\n[3] تعبيري: ها قد أتى العملاق!";
        let res_fb = parse_alternatives_response(numbered, false);
        assert_eq!(res_fb.len(), 3);
        assert_eq!(res_fb[0].translation, "العملاق قادم!");
        assert_eq!(res_fb[2].style, "تعبيري");

        // Deduplication
        let dup = "[{\"translation\":\"نفس السطر\"},{\"translation\":\"نفس السطر\"},{\"translation\":\"بديل آخر\"}]";
        assert_eq!(parse_alternatives_response(dup, false).len(), 2);

        // Empty / malformed
        assert!(parse_alternatives_response("", false).is_empty());
        assert!(parse_alternatives_response("not valid output at all", false).is_empty());
    }
}

#[cfg(test)]
mod gender_speaker_tests {
    use super::*;
    use std::collections::HashMap;
    use subnova_core::{CharacterCard, SeriesBible};

    fn test_config() -> TranslationConfig {
        serde_json::from_str("{}").expect("default TranslationConfig")
    }

    fn test_bible() -> SeriesBible {
        SeriesBible {
            id: "b-1".to_string(),
            title: "Test Show".to_string(),
            arabic_title: "عرض".to_string(),
            description: String::new(),
            world_notes: String::new(),
            default_formality: "formal".to_string(),
            characters: vec![
                CharacterCard {
                    id: "c-eren".to_string(),
                    bible_id: "b-1".to_string(),
                    name: "Eren".to_string(),
                    arabic_name: "إيرين".to_string(),
                    aliases: vec![],
                    gender: "male".to_string(),
                    pronoun_lock: "أنتَ".to_string(),
                    speech_register: "blunt".to_string(),
                    addressing_notes: String::new(),
                    relationship_notes: String::new(),
                    is_locked: true,
                    created_at: 0.0,
                    updated_at: 0.0,
                },
                CharacterCard {
                    id: "c-mikasa".to_string(),
                    bible_id: "b-1".to_string(),
                    name: "Mikasa".to_string(),
                    arabic_name: "ميكاسا".to_string(),
                    aliases: vec!["Mikasa Ackerman".to_string()],
                    gender: "female".to_string(),
                    pronoun_lock: "أنتِ".to_string(),
                    speech_register: "stoic".to_string(),
                    addressing_notes: String::new(),
                    relationship_notes: String::new(),
                    is_locked: true,
                    created_at: 0.0,
                    updated_at: 0.0,
                },
                CharacterCard {
                    id: "c-hange".to_string(),
                    bible_id: "b-1".to_string(),
                    name: "Hange".to_string(),
                    arabic_name: "هانجي".to_string(),
                    aliases: vec!["Zoë".to_string()],
                    gender: "female".to_string(),
                    pronoun_lock: "أنتِ".to_string(),
                    speech_register: "energetic".to_string(),
                    addressing_notes: "Address Levi casually and always keep feminine verbs in Arabic dialogue without drift".to_string(),
                    relationship_notes: "Squad leader".to_string(),
                    is_locked: false,
                    created_at: 0.0,
                    updated_at: 0.0,
                },
            ],
            created_at: 0.0,
            updated_at: 0.0,
        }
    }

    #[test]
    fn local_and_isolated_user_prompts_preserve_speaker_and_upcoming_context() {
        let mut cfg = test_config();
        cfg.translation_preset = Some(TranslationPresetSetting::Balanced);

        let prev = vec![SubtitleCue {
            id: 1,
            text: "Are you okay?".to_string(),
            translated_text: "هل أنت بخير؟".to_string(),
            speaker: Some("Mikasa [female]".to_string()),
            ..Default::default()
        }];
        let cues = vec![SubtitleCue {
            id: 2,
            text: "I am fine.".to_string(),
            speaker: Some("Eren [male]".to_string()),
            ..Default::default()
        }];
        let next = vec![
            SubtitleCue {
                id: 3,
                text: "Let's move out!".to_string(),
                speaker: Some("Armin [male]".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 4,
                text: "Right behind you.".to_string(),
                speaker: Some("Mikasa [female]".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 5,
                text: "Should be capped out.".to_string(),
                speaker: Some("Jean [male]".to_string()),
                ..Default::default()
            },
        ];

        let local_user = build_user_prompt(&cfg, &cues, &prev, &next, &[], true);
        assert!(local_user.contains("#1 Are you okay? => هل أنت بخير؟"));
        assert!(local_user.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(local_user.contains("#1 speaker=Mikasa (female)"));
        assert!(local_user.contains("[2] speaker=Eren (male)"));
        assert!(local_user.contains("#3 speaker=Armin (male)"));
        assert!(local_user.contains("#4 speaker=Mikasa (female)"));
        assert!(local_user.contains("[2] I am fine."));
        assert!(local_user.contains("[UPCOMING CONTEXT — READ ONLY, DO NOT TRANSLATE]"));
        assert!(local_user.contains("#3 Let's move out!"));
        assert!(local_user.contains("#4 Right behind you."));
        assert!(!local_user.contains("#5"));

        let mut iso_cfg = cfg.clone();
        iso_cfg.isolated_retry = true;
        let iso_user = build_user_prompt(&iso_cfg, &cues, &prev, &next, &[], true);
        assert!(iso_user.contains("[PREVIOUS CONTEXT — READ ONLY, DO NOT TRANSLATE]"));
        assert!(iso_user.contains("#1 Are you okay? => هل أنت بخير؟"));
        assert!(iso_user.contains("[UPCOMING CONTEXT — READ ONLY, DO NOT TRANSLATE]"));
        assert!(iso_user.contains("#3 Let's move out!"));
        assert!(iso_user.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(iso_user.contains("#1 speaker=Mikasa (female)"));
        assert!(iso_user.contains("[2] speaker=Eren (male)"));
        assert!(iso_user.contains("#3 speaker=Armin (male)"));
        assert!(iso_user.contains("[TRANSLATE THIS LINE TO ARABIC JSON]"));
        assert!(iso_user.contains("[2] I am fine."));

        let local_sys = build_system_prompt(&cfg, &[], true);
        let cloud_sys = build_system_prompt(&cfg, &[], false);
        let iso_sys = build_system_prompt(&iso_cfg, &[], true);
        assert!(local_sys.contains("DEFAULT MASCULINE WHEN AMBIGUOUS"));
        assert!(cloud_sys.contains("DEFAULT MASCULINE WHEN AMBIGUOUS"));
        assert!(iso_sys.contains("العربية الفصحى المعاصرة"));
        assert!(iso_sys.contains("no dialect"));

        for forbidden in ["Moses", "Hannes", "All hands", "Titans"] {
            assert!(!local_sys.contains(forbidden), "local_sys contains {forbidden}");
            assert!(!cloud_sys.contains(forbidden), "cloud_sys contains {forbidden}");
            assert!(!iso_sys.contains(forbidden), "iso_sys contains {forbidden}");
        }

        let mut iso_dialect_cfg = iso_cfg.clone();
        iso_dialect_cfg.style_preset = StylePreset::Custom;
        iso_dialect_cfg.custom_system_prompt =
            Some("Translate into Egyptian Arabic dialect".to_string());
        let iso_dialect_sys = build_system_prompt(&iso_dialect_cfg, &[], true);
        assert!(!iso_dialect_sys.contains("العربية الفصحى المعاصرة"));
        assert!(!iso_dialect_sys.contains("no dialect"));
    }

    #[test]
    fn enrich_cues_with_speaker_context_handles_empty_speaker_map_and_glossary_fallback() {
        let bible = test_bible();
        let empty_map: HashMap<String, String> = HashMap::new();
        let glossary = vec![GlossaryEntry {
            term: "Historia".to_string(),
            target: "هيستوريا".to_string(),
            gender: Some("female".to_string()),
            formality: Some("royal".to_string()),
            aliases: vec!["Krista".to_string()],
            ..Default::default()
        }];
        let cues = vec![
            SubtitleCue {
                id: 1,
                text: "Stay back.".to_string(),
                speaker: Some("Mikasa".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                text: "Wait for me!".to_string(),
                speaker: Some("krista".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                text: "Open the gate.".to_string(),
                speaker: Some("Guard".to_string()),
                ..Default::default()
            },
        ];

        // Legacy helper remains a strict no-op when speaker_map is empty.
        assert_eq!(
            enrich_cues_with_speaker_metadata(&cues, &empty_map, Some(&bible)),
            cues
        );

        // New helper enriches direct ASS speakers from SeriesBible without speaker_map,
        // and falls back to glossary gender/formality.
        let enriched =
            enrich_cues_with_speaker_context(&cues, &empty_map, Some(&bible), &glossary);
        assert_eq!(
            enriched[0].speaker.as_deref(),
            Some("Mikasa [female|أنتِ|stoic]")
        );
        assert_eq!(
            enriched[1].speaker.as_deref(),
            Some("Historia [female|royal]")
        );
        assert_eq!(enriched[2].speaker.as_deref(), Some("Guard"));

        // Works Archive / glossary-only path when SeriesBible is None.
        let glossary_only =
            enrich_cues_with_speaker_context(&cues, &empty_map, None, &glossary);
        assert_eq!(glossary_only[0].speaker.as_deref(), Some("Mikasa"));
        assert_eq!(
            glossary_only[1].speaker.as_deref(),
            Some("Historia [female|royal]")
        );
    }

    #[test]
    fn merge_series_bible_into_glossary_feeds_mid_episode_characters_without_overwriting() {
        let bible = test_bible();
        let user_glossary = vec![GlossaryEntry {
            term: "eren".to_string(),
            target: "إيرين ييغر".to_string(),
            gender: Some("male".to_string()),
            ..Default::default()
        }];

        let merged = merge_series_bible_into_glossary(&bible, &user_glossary);
        let eren_entries: Vec<&GlossaryEntry> = merged
            .iter()
            .filter(|g| g.term.eq_ignore_ascii_case("eren"))
            .collect();
        assert_eq!(eren_entries.len(), 1);
        assert_eq!(eren_entries[0].target, "إيرين ييغر");

        let mid_cue = SubtitleCue {
            id: 42,
            text: "Hange found a clue!".to_string(),
            ..Default::default()
        };
        let matched = match_batch_glossary(&merged, &[mid_cue], &[], &[]);
        let hange = matched
            .iter()
            .find(|g| g.term == "Hange")
            .expect("mid-episode SeriesBible character matched for batch");
        assert_eq!(hange.target, "هانجي");
        assert_eq!(hange.category.as_deref(), Some("character"));
        assert_eq!(hange.gender.as_deref(), Some("female"));

        let line = format_batch_glossary_line(hange);
        assert!(line.contains("FEMALE / مؤنث"));
        assert!(line.contains("Address Levi casually"));
        assert!(!line.contains("without drift"));
    }

    #[test]
    fn format_cue_actor_prefix_covers_all_cases_and_precedence() {
        // 1. Speaker+gender & Addressee+gender
        let c1 = SubtitleCue {
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee: Some("Mikasa".to_string()),
            addressee_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c1), "(Eren [male] -> Mikasa [female]) ");

        // 2. Speaker+gender & Addressee gender only
        let c2 = SubtitleCue {
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee_gender: Some(GenderLabel::Plural),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c2), "(Eren [male] -> [plural]) ");

        // 3. Speaker unknown & Addressee known
        let c3 = SubtitleCue {
            speaker_gender: Some(GenderLabel::Unknown),
            addressee: Some("Mikasa".to_string()),
            addressee_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c3), "(-> Mikasa [female]) ");

        // 4. Speaker+gender only & legacy speaker with no gender
        let c4 = SubtitleCue {
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c4), "Eren [male]: ");

        let c4_legacy = SubtitleCue {
            speaker: Some("Eren".to_string()),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c4_legacy), "Eren: ");

        // 5. Speaker gender only
        let c5 = SubtitleCue {
            speaker_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c5), "([female]) ");

        // 6. All unknown/unlabeled -> 0 tokens
        let c6 = SubtitleCue {
            speaker_gender: Some(GenderLabel::Unknown),
            addressee_gender: Some(GenderLabel::Unknown),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c6), "");
        assert_eq!(format_cue_actor_prefix(&SubtitleCue::default()), "");

        // Manual source prefers classified_speaker over speaker
        let c_manual = SubtitleCue {
            speaker: Some("OldName".to_string()),
            classified_speaker: Some("Armin".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            label_source: Some(LabelSource::Manual),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c_manual), "Armin [male]: ");

        // Non-manual prefers speaker UNLESS raw SPEAKER_\d+ diarization tag
        let c_diar = SubtitleCue {
            speaker: Some("SPEAKER_02".to_string()),
            classified_speaker: Some("Levi".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            label_source: Some(LabelSource::AiPrepass),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c_diar), "Levi [male]: ");

        let c_named = SubtitleCue {
            speaker: Some("Mikasa".to_string()),
            classified_speaker: Some("Other".to_string()),
            speaker_gender: Some(GenderLabel::Female),
            label_source: Some(LabelSource::AiPrepass),
            ..Default::default()
        };
        assert_eq!(format_cue_actor_prefix(&c_named), "Mikasa [female]: ");

        // Already-bracketed speaker does not get duplicate [gender]
        let c_bracketed = SubtitleCue {
            speaker: Some("Mikasa [female|أنتِ|stoic]".to_string()),
            speaker_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        assert_eq!(
            format_cue_actor_prefix(&c_bracketed),
            "Mikasa [female|أنتِ|stoic]: "
        );
    }

    #[test]
    fn dedup_key_for_cue_is_byte_identical_when_unlabeled_and_separates_addressee_gender() {
        let base_cue = SubtitleCue {
            id: 1,
            text: "Are you ready?".to_string(),
            speaker: Some("Eren".to_string()),
            ..Default::default()
        };
        let legacy = make_session_dedup_key_with_context("Are you ready?", Some("Eren"), "g1", "c1");
        assert_eq!(
            make_session_dedup_key_for_cue("Are you ready?", &base_cue, "g1", "c1"),
            legacy
        );

        let only_unknown = SubtitleCue {
            speaker_gender: Some(GenderLabel::Unknown),
            addressee_gender: Some(GenderLabel::Unknown),
            ..base_cue.clone()
        };
        assert_eq!(
            make_session_dedup_key_for_cue("Are you ready?", &only_unknown, "g1", "c1"),
            legacy
        );

        let to_male = SubtitleCue {
            addressee_gender: Some(GenderLabel::Male),
            ..base_cue.clone()
        };
        let to_female = SubtitleCue {
            addressee_gender: Some(GenderLabel::Female),
            ..base_cue
        };
        let k_m = make_session_dedup_key_for_cue("Are you ready?", &to_male, "g1", "c1");
        let k_f = make_session_dedup_key_for_cue("Are you ready?", &to_female, "g1", "c1");
        assert_ne!(k_m, k_f);
        assert_ne!(k_m, legacy);
    }

    #[test]
    fn enrich_cues_with_speaker_context_preserves_all_six_classification_fields() {
        let bible = test_bible();
        let cue = SubtitleCue {
            id: 10,
            text: "Stay back!".to_string(),
            speaker: Some("Mikasa".to_string()),
            classified_speaker: Some("Mikasa Ackerman".to_string()),
            speaker_gender: Some(GenderLabel::Female),
            addressee: Some("Eren".to_string()),
            addressee_gender: Some(GenderLabel::Male),
            label_confidence: Some(0.92),
            label_source: Some(LabelSource::AiPrepass),
            ..Default::default()
        };
        let empty_map = std::collections::HashMap::new();
        let enriched = enrich_cues_with_speaker_context(&[cue], &empty_map, Some(&bible), &[]);
        assert_eq!(
            enriched[0].speaker.as_deref(),
            Some("Mikasa [female|أنتِ|stoic]")
        );
        assert_eq!(
            enriched[0].classified_speaker.as_deref(),
            Some("Mikasa Ackerman")
        );
        assert_eq!(enriched[0].speaker_gender, Some(GenderLabel::Female));
        assert_eq!(enriched[0].addressee.as_deref(), Some("Eren"));
        assert_eq!(enriched[0].addressee_gender, Some(GenderLabel::Male));
        assert_eq!(enriched[0].label_confidence, Some(0.92));
        assert_eq!(enriched[0].label_source, Some(LabelSource::AiPrepass));
    }

    #[test]
    fn user_prompt_branches_inject_actor_prefix_and_system_prompts_stay_byte_identical() {
        let cue = SubtitleCue {
            id: 7,
            text: "Come here.".to_string(),
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee: Some("Mikasa".to_string()),
            addressee_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        let unlabeled = SubtitleCue {
            id: 8,
            text: "Wait!".to_string(),
            ..Default::default()
        };
        let prev = SubtitleCue {
            id: 6,
            text: "Run!".to_string(),
            translated_text: "اهرب!".to_string(),
            speaker_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        let next = SubtitleCue {
            id: 9,
            text: "Now!".to_string(),
            addressee: Some("Armin".to_string()),
            addressee_gender: Some(GenderLabel::Male),
            ..Default::default()
        };

        let std_cfg = test_config();
        let std_prompt = build_user_prompt(&std_cfg, &[cue.clone(), unlabeled.clone()], std::slice::from_ref(&prev), std::slice::from_ref(&next), &[], false);
        assert!(std_prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(std_prompt.contains("#6 speaker=female"));
        assert!(std_prompt.contains("[7] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(std_prompt.contains("#9 addressee=Armin (male)"));
        assert!(!std_prompt.contains("[7] (Eren [male] -> Mikasa [female]) Come here."));
        assert!(!std_prompt.contains("[7] Eren:"));
        assert!(std_prompt.contains("[7] Come here."));
        assert!(std_prompt.contains("[8] Wait!"));
        assert!(std_prompt.contains("#6 Run! => اهرب!"));
        assert!(std_prompt.contains("#9 Now!"));

        let small_prompt = build_user_prompt(&std_cfg, &[cue.clone(), unlabeled.clone()], std::slice::from_ref(&prev), std::slice::from_ref(&next), &[], true);
        assert!(small_prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(small_prompt.contains("#6 speaker=female"));
        assert!(small_prompt.contains("[7] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(small_prompt.contains("#9 addressee=Armin (male)"));
        assert!(!small_prompt.contains("[7] (Eren [male] -> Mikasa [female]) Come here."));
        assert!(small_prompt.contains("[7] Come here."));
        assert!(small_prompt.contains("[8] Wait!"));
        assert!(small_prompt.contains("#6 Run! => اهرب!"));
        assert!(small_prompt.contains("#9 Now!"));

        let mut iso_cfg = test_config();
        iso_cfg.isolated_retry = true;
        let iso_prompt = build_user_prompt(&iso_cfg, &[cue.clone(), unlabeled.clone()], std::slice::from_ref(&prev), std::slice::from_ref(&next), &[], false);
        assert!(iso_prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(iso_prompt.contains("#6 speaker=female"));
        assert!(iso_prompt.contains("[7] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(iso_prompt.contains("#9 addressee=Armin (male)"));
        assert!(!iso_prompt.contains("[7] (Eren [male] -> Mikasa [female]) Come here."));
        assert!(iso_prompt.contains("[7] Come here."));
        assert!(iso_prompt.contains("[8] Wait!"));
        assert!(iso_prompt.contains("#6 Run! => اهرب!"));
        assert!(iso_prompt.contains("#9 Now!"));

        let iso_small_prompt = build_user_prompt(&iso_cfg, &[cue, unlabeled], &[prev], &[next], &[], true);
        assert!(iso_small_prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(iso_small_prompt.contains("#6 speaker=female"));
        assert!(iso_small_prompt.contains("[7] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(iso_small_prompt.contains("#9 addressee=Armin (male)"));
        assert!(!iso_small_prompt.contains("[7] (Eren [male] -> Mikasa [female]) Come here."));
        assert!(iso_small_prompt.contains("[7] Come here."));
        assert!(iso_small_prompt.contains("[8] Wait!"));
        assert!(iso_small_prompt.contains("#6 Run! => اهرب!"));
        assert!(iso_small_prompt.contains("#9 Now!"));

        // System prompts must be byte-identical regardless of batch speaker/addressee/gender
        let sys_std_a = build_system_prompt(&std_cfg, &[], false);
        let sys_std_b = build_system_prompt(&std_cfg, &[], false);
        assert_eq!(sys_std_a, sys_std_b);
        let sys_small_a = build_system_prompt(&std_cfg, &[], true);
        let sys_small_b = build_system_prompt(&std_cfg, &[], true);
        assert_eq!(sys_small_a, sys_small_b);
        let sys_iso_a = build_system_prompt(&iso_cfg, &[], true);
        let sys_iso_b = build_system_prompt(&iso_cfg, &[], true);
        assert_eq!(sys_iso_a, sys_iso_b);
    }

    #[test]
    fn prompt_requests_dialect_handles_negation_and_affirmation() {
        for negated in [
            "Avoid colloquial dialect",
            "Do not use slang",
            "Don't use dialect here",
            "No colloquial words",
            "Without Egyptian dialect",
            "لا تستخدم العامية",
            "بدون لهجة",
            "تجنب العامية",
            "لا عامية",
        ] {
            assert!(
                !prompt_requests_dialect(negated),
                "expected negated prompt to return false: {negated}"
            );
        }

        for affirmative in [
            "ترجم باللهجة المصرية",
            "Use Egyptian dialect",
            "Avoid slang. Use Egyptian dialect.",
            "Translate in khaleeji slang",
            "استخدم عامية شامي",
        ] {
            assert!(
                prompt_requests_dialect(affirmative),
                "expected affirmative prompt to return true: {affirmative}"
            );
        }
    }

    #[test]
    fn isolated_retry_omits_arabic_msa_for_non_arabic_targets() {
        let mut cfg = test_config();
        cfg.isolated_retry = true;
        cfg.source_lang = "Japanese".to_string();
        cfg.target_lang = "English".to_string();
        let prompt = build_system_prompt(&cfg, &[], false);
        assert!(prompt.contains("natural English"));
        assert!(!prompt.contains("العربية الفصحى المعاصرة"));
        assert!(!prompt.contains("Translate every word into Arabic"));

        cfg.target_lang = "French".to_string();
        let fr_prompt = build_system_prompt(&cfg, &[], false);
        assert!(fr_prompt.contains("natural French"));
        assert!(!fr_prompt.contains("العربية الفصحى المعاصرة"));
        assert!(!fr_prompt.contains("Translate every word into Arabic"));

        cfg.target_lang = "Arabic".to_string();
        let ar_prompt = build_system_prompt(&cfg, &[], false);
        assert!(ar_prompt.contains("العربية الفصحى المعاصرة"));
        assert!(ar_prompt.contains("Translate every word into Arabic"));
    }

    #[test]
    fn anime_context_small_local_uses_hints_and_keeps_system_prompt_static() {
        let cue = SubtitleCue {
            id: 7,
            text: "Come here.".to_string(),
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee: Some("Mikasa".to_string()),
            addressee_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        let unlabeled = SubtitleCue {
            id: 8,
            text: "Wait!".to_string(),
            ..Default::default()
        };
        let prev = SubtitleCue {
            id: 6,
            text: "Run!".to_string(),
            translated_text: "اهرب!".to_string(),
            speaker_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        let next = SubtitleCue {
            id: 9,
            text: "Now!".to_string(),
            addressee: Some("Armin".to_string()),
            addressee_gender: Some(GenderLabel::Male),
            ..Default::default()
        };

        let mut cfg = test_config();
        cfg.translation_preset = Some(TranslationPresetSetting::AnimeContext);

        let small_prompt = build_user_prompt(
            &cfg,
            &[cue.clone(), unlabeled.clone()],
            std::slice::from_ref(&prev),
            std::slice::from_ref(&next),
            &[],
            true,
        );
        assert!(small_prompt.contains("[Previous Context (Last lines for natural flow & gender) - Do NOT translate]"));
        assert!(small_prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(small_prompt.contains("[Cues To Translate - Return JSON]"));
        assert!(small_prompt.contains("[Upcoming Context - Do not translate]"));
        assert!(small_prompt.contains("#6 speaker=female"));
        assert!(small_prompt.contains("[7] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(small_prompt.contains("#9 addressee=Armin (male)"));
        assert!(!small_prompt.contains("(Eren [male] -> Mikasa [female])"));
        assert!(small_prompt.contains("[7] Come here."));
        assert!(small_prompt.contains("[8] Wait!"));
        assert!(small_prompt.contains("#6 Run! => اهرب!"));
        assert!(small_prompt.contains("#9 Now!"));

        let std_prompt = build_user_prompt(
            &cfg,
            &[cue, unlabeled],
            &[prev],
            &[next],
            &[],
            false,
        );
        assert!(std_prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(std_prompt.contains("#6 speaker=female"));
        assert!(std_prompt.contains("[7] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(std_prompt.contains("#9 addressee=Armin (male)"));
        assert!(!std_prompt.contains("[7] (Eren [male] -> Mikasa [female]) Come here."));
        assert!(std_prompt.contains("[7] Come here."));
        assert!(std_prompt.contains("[8] Wait!"));
        assert!(std_prompt.contains("#6 Run! => اهرب!"));
        assert!(std_prompt.contains("#9 Now!"));

        // System prompt must stay byte-identical across batches
        let sys_a = build_system_prompt(&cfg, &[], true);
        let sys_b = build_system_prompt(&cfg, &[], true);
        assert_eq!(sys_a, sys_b);
    }

    #[test]
    fn format_cue_actor_hint_metadata_normalizes_bracket_metadata() {
        let cue1 = SubtitleCue {
            id: 1,
            text: "Hello.".to_string(),
            speaker: Some("Mikasa [female|أنتِ|stoic]".to_string()),
            speaker_gender: Some(GenderLabel::Female),
            addressee: Some("Eren [male]".to_string()),
            addressee_gender: Some(GenderLabel::Male),
            ..Default::default()
        };
        let hint1 = format_cue_actor_hint_metadata(&cue1).unwrap_or_default();
        assert_eq!(
            hint1,
            "speaker=Mikasa (female|أنتِ|stoic); addressee=Eren (male)"
        );
        assert!(!hint1.contains('[') && !hint1.contains(']'));

        let cue2 = SubtitleCue {
            id: 2,
            text: "Hi.".to_string(),
            speaker: Some("[female]".to_string()),
            speaker_gender: None,
            ..Default::default()
        };
        let hint2 = format_cue_actor_hint_metadata(&cue2).unwrap_or_default();
        assert_eq!(hint2, "speaker=female");
        assert!(!hint2.contains('[') && !hint2.contains(']'));

        let cue3 = SubtitleCue {
            id: 3,
            text: "Go.".to_string(),
            speaker: Some("Eren []".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            ..Default::default()
        };
        let hint3 = format_cue_actor_hint_metadata(&cue3).unwrap_or_default();
        assert_eq!(hint3, "speaker=Eren (male)");
        assert!(!hint3.contains('[') && !hint3.contains(']'));
    }

    #[test]
    fn custom_style_preserves_language_pair_tags_and_anti_echo_and_ignores_empty() {
        let mut cfg = test_config();
        cfg.style_preset = StylePreset::Custom;
        cfg.custom_system_prompt = Some("   ".to_string());
        let empty_custom_cloud = build_system_prompt(&cfg, &[], false);
        assert!(empty_custom_cloud.contains("English -> Arabic"));
        assert!(empty_custom_cloud.contains("Never copy, echo, or translate"));
        assert!(empty_custom_cloud.contains("No ASS tags"));

        cfg.custom_system_prompt = Some("Keep dialogue sharp and punchy.".to_string());
        let custom_cloud = build_system_prompt(&cfg, &[], false);
        assert!(custom_cloud.contains("Keep dialogue sharp and punchy."));
        assert!(custom_cloud.contains("English -> Arabic"));
        assert!(custom_cloud.contains("STRICT LINE BOUNDARY"));
        assert!(custom_cloud.contains("Never copy, echo, or translate"));

        cfg.source_lang = "Japanese".to_string();
        cfg.target_lang = "Spanish".to_string();
        let es_cloud = build_system_prompt(&cfg, &[], false);
        assert!(es_cloud.contains("Japanese -> Spanish"));
        assert!(!es_cloud.contains("العربية الفصحى"));
        assert!(!es_cloud.contains("المذكر القياسي"));
    }

    #[test]
    fn tight_cue_emits_max_chars_hint_and_buckets_dedup_key() {
        let normal_cue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            text: "Wait!".to_string(),
            ..Default::default()
        };
        let tight_cue = SubtitleCue {
            id: 2,
            start_ms: 0,
            end_ms: 900,
            text: "Wait!".to_string(),
            ..Default::default()
        };
        assert_eq!(compute_cue_max_chars_hint(&normal_cue, 20.0), None);
        assert_eq!(compute_cue_max_chars_hint(&tight_cue, 20.0), Some(18));
        assert_eq!(
            format_cue_actor_hint_metadata(&tight_cue).as_deref(),
            Some("max_chars=18")
        );
        assert_ne!(
            make_session_dedup_key_for_cue("Wait!", &normal_cue, "g1", "c1"),
            make_session_dedup_key_for_cue("Wait!", &tight_cue, "g1", "c1")
        );
    }

    #[test]
    fn prompt_context_hash_normalizes_english_and_separates_other_langs() {
        let mut c1 = test_config();
        c1.source_lang = "en".to_string();
        c1.target_lang = "ar".to_string();
        let mut c2 = test_config();
        c2.source_lang = "English".to_string();
        c2.target_lang = "Arabic".to_string();
        let mut c3 = test_config();
        c3.source_lang = "Japanese".to_string();
        c3.target_lang = "Arabic".to_string();
        assert_eq!(
            compute_prompt_context_hash(&c1),
            compute_prompt_context_hash(&c2)
        );
        assert_ne!(
            compute_prompt_context_hash(&c1),
            compute_prompt_context_hash(&c3)
        );
    }

    #[test]
    fn translategemma_preserves_context_for_best_quality_and_anime_context_presets() {
        let mut cfg = test_config();
        cfg.model = "translategemma:4b".to_string();
        cfg.translation_preset = Some(TranslationPresetSetting::BestQuality);
        let best = apply_preset_and_model_defaults(&cfg);
        assert_eq!(best.context_prev_count, 4);
        assert_eq!(best.context_next_count, 2);

        cfg.translation_preset = Some(TranslationPresetSetting::AnimeContext);
        let anime = apply_preset_and_model_defaults(&cfg);
        assert_eq!(anime.context_prev_count, 4);
        assert_eq!(anime.context_next_count, 1);

        cfg.translation_preset = Some(TranslationPresetSetting::Balanced);
        let balanced = apply_preset_and_model_defaults(&cfg);
        assert_eq!(balanced.context_prev_count, 0);
        assert_eq!(balanced.context_next_count, 0);
    }
}
