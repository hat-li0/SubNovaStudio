use crate::translategemma_profile::is_translategemma_model;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use subnova_core::{
    static_regex, GlossaryEntry, ProfileToggle, StylePreset, SubtitleCue, TranslationConfig,
    VisualFrameAttachment,
};
use subnova_subtitles::formatting::extract_clean_dialogue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gemma4Tier {
    Edge,
    Large12B,
}

fn gemma4_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)gemma[\-_]?4")
}

fn edge_tier_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)(?:^|[\-_:/])(?:e2b|e4b|2b|4b)(?:$|[\-_:/])")
}

fn channel_thought_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)<\|channel>thought[\s\S]*?<channel\|>")
}

fn unclosed_channel_thought_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)<\|channel>thought[\s\S]*$")
}

fn thought_tag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)<(?:thought|think)>[\s\S]*?</(?:thought|think)>")
}

fn unclosed_thought_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)<(?:thought|think)>[\s\S]*$")
}

fn numbered_line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"^\s*(?:[-*•]\s*)?(?:\*\*)?(?:\[(\d+)\]|#(\d+)\s*[:\-]?|(\d+)[\.\):\-])(?:\*\*)?\s*(.*)$",
    )
}

fn header_line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?i)^\s*\[(?:Translate|Cues\s+To\s+Translate|Context|Previous\s+Context|Upcoming\s+Context|Read-Only\s+Reference|Glossary|Active\s+Terms|Speaker\s*&\s*Gender\s*Metadata)\b",
    )
}

fn actor_metadata_payload_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?i)^\s*(?:speaker|addressee|max_chars)\s*=\s*[^;\n]+(?:\s*;\s*(?:speaker|addressee|max_chars)\s*=\s*[^;\n]+)*\s*$",
    )
}

pub(crate) fn is_echoed_actor_metadata_payload(text: &str) -> bool {
    actor_metadata_payload_re().is_some_and(|re| re.is_match(text))
}

pub(crate) fn is_echoed_prompt_section_header(line: &str) -> bool {
    header_line_re().is_some_and(|re| re.is_match(line))
}

pub(crate) fn is_readonly_context_header(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    lower.starts_with("[previous context")
        || lower.starts_with("[upcoming context")
        || lower.starts_with("[context")
        || lower.starts_with("[read-only reference")
}

pub(crate) fn is_translate_section_header(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    lower.starts_with("[translate") || lower.starts_with("[cues to translate")
}

pub(crate) fn is_bracketed_target_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.contains(" => ") {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix('[') else {
        return false;
    };
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && rest.as_bytes().get(digits) == Some(&b']')
}

pub(crate) fn is_echoed_context_arrow_line(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.contains(" => ") {
        return false;
    }
    let stripped = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("• "))
        .unwrap_or(trimmed)
        .trim_start();
    if let Some(after_hash) = stripped.strip_prefix('#') {
        let digits = after_hash.bytes().take_while(|b| b.is_ascii_digit()).count();
        return digits > 0;
    }
    false
}

pub fn is_gemma4_model(model: &str) -> bool {
    if is_translategemma_model(model) {
        return false;
    }
    gemma4_re().is_some_and(|re| re.is_match(model))
}

pub fn should_use_gemma4_profile(model: &str, toggle: &ProfileToggle) -> bool {
    match toggle {
        ProfileToggle::Disabled => false,
        ProfileToggle::Enabled => !is_translategemma_model(model),
        ProfileToggle::Auto => is_gemma4_model(model),
    }
}

pub fn detect_gemma4_tier(model: &str) -> Gemma4Tier {
    if edge_tier_re().is_some_and(|re| re.is_match(model)) {
        Gemma4Tier::Edge
    } else {
        Gemma4Tier::Large12B
    }
}

pub fn get_gemma4_optimal_chunk_size(model: &str, requested: usize) -> usize {
    match detect_gemma4_tier(model) {
        Gemma4Tier::Edge => {
            if requested <= 12 {
                requested.max(1)
            } else {
                10
            }
        }
        Gemma4Tier::Large12B => {
            if requested <= 16 {
                requested.max(1)
            } else {
                14
            }
        }
    }
}

/// Deterministically sorts and caps pinned/important glossary entries so the
/// Gemma 4 system prompt is 100% identical across every batch (maximizing KV Prefix Cache hits).
pub fn extract_static_glossary(glossary: &[GlossaryEntry], max_pinned: usize) -> Vec<GlossaryEntry> {
    let mut items: Vec<GlossaryEntry> = glossary
        .iter()
        .filter(|g| !g.term.trim().is_empty() && !g.target.trim().is_empty())
        .cloned()
        .collect();

    items.sort_by(|a, b| {
        b.is_pinned
            .cmp(&a.is_pinned)
            .then_with(|| a.term.to_lowercase().cmp(&b.term.to_lowercase()))
    });
    items.truncate(max_pinned);
    items
}

pub fn build_gemma4_system_prompt(
    model: &str,
    source_lang: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
    custom_instruction: Option<&str>,
) -> String {
    build_gemma4_system_prompt_inner(
        model,
        source_lang,
        target_lang,
        None,
        None,
        glossary,
        custom_instruction,
    )
}

pub fn build_gemma4_system_prompt_for_config(
    config: &TranslationConfig,
    glossary: &[GlossaryEntry],
) -> String {
    let dialect_system_prompt = if matches!(config.style_preset, StylePreset::Custom) {
        config.custom_system_prompt.as_deref()
    } else {
        None
    };
    let style_desc = if matches!(config.style_preset, StylePreset::Custom) {
        config
            .custom_system_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    } else {
        let desc = crate::prompt_builder::style_preset_description(&config.style_preset).trim();
        if desc.is_empty() {
            None
        } else {
            Some(desc.to_string())
        }
    };
    build_gemma4_system_prompt_inner(
        &config.model,
        &config.source_lang,
        &config.target_lang,
        style_desc.as_deref(),
        dialect_system_prompt,
        glossary,
        config.custom_instruction.as_deref(),
    )
}

pub(crate) fn prompt_requests_dialect(
    custom_system_prompt: Option<&str>,
    custom_instruction: Option<&str>,
    target_lang: &str,
) -> bool {
    custom_system_prompt.is_some_and(crate::prompt_builder::prompt_requests_dialect)
        || custom_instruction.is_some_and(crate::prompt_builder::prompt_requests_dialect)
        || crate::prompt_builder::prompt_requests_dialect(target_lang)
}

fn is_arabic_target(target_lang: &str) -> bool {
    subnova_core::languages::is_arabic_language(target_lang)
}

fn build_gemma4_system_prompt_inner(
    model: &str,
    source_lang: &str,
    target_lang: &str,
    style_override: Option<&str>,
    dialect_system_prompt: Option<&str>,
    glossary: &[GlossaryEntry],
    custom_instruction: Option<&str>,
) -> String {
    let source_lang = subnova_core::languages::normalize_lang_for_prompt(source_lang);
    let target_lang = subnova_core::languages::normalize_lang_for_prompt(target_lang);
    let tier = detect_gemma4_tier(model);
    let pinned = extract_static_glossary(glossary, 8);
    let is_arabic = is_arabic_target(&target_lang);
    let requests_dialect =
        prompt_requests_dialect(dialect_system_prompt, custom_instruction, &target_lang);

    let pinned_block = if pinned.is_empty() {
        String::new()
    } else {
        let header = match tier {
            Gemma4Tier::Large12B => "\nPINNED CHARACTERS & TERMS (strict gender & naming):",
            Gemma4Tier::Edge => "\nPINNED:",
        };
        let lines: Vec<String> = pinned
            .iter()
            .map(|g| {
                let g_tag = match g.gender.as_deref() {
                    Some("female") => " [female]",
                    Some("male") => " [male]",
                    Some("forbidden") => " [FORBIDDEN]",
                    _ => "",
                };
                format!("- {} = {}{}", g.term.trim(), g.target.trim(), g_tag)
            })
            .collect();
        format!("{header}\n{}", lines.join("\n"))
    };

    let style_line = style_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\nStyle: {s}"))
        .unwrap_or_default();

    let custom_inst = custom_instruction
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\n\nSPECIAL DIRECTIVE FOR THIS BATCH: {s}"))
        .unwrap_or_default();

    let edge_register_intro = if is_arabic && !requests_dialect {
        format!("Translate {source_lang} subtitles to Modern Standard {target_lang} (العربية الفصحى المعاصرة).{style_line}\n")
    } else if requests_dialect {
        format!("Translate {source_lang} subtitles to concise, natural {target_lang}, honoring the requested style/dialect.{style_line}\n")
    } else {
        format!("Translate {source_lang} subtitles to concise, natural {target_lang}.{style_line}\n")
    };
    let edge_register_rule = if is_arabic && !requests_dialect {
        "- Register: Modern Standard Arabic (العربية الفصحى المعاصرة) only; no colloquial dialect (لا عامية).\n"
    } else {
        ""
    };
    let edge_examples = if is_arabic {
        "\nExamples:\n\
         [1] Male addressee: Are you ready to go? -> [1] هل أنت مستعد للذهاب؟\n\
         [2] Female addressee: Did you finish the report? -> [2] هل أنهيتِ التقرير؟\n\
         [3] Both of you, wait right here. -> [3] انتظرا هنا أنتما الاثنان."
    } else {
        ""
    };

    let large_register_intro = if is_arabic && !requests_dialect {
        format!("You are a professional subtitle translator ({source_lang} -> Modern Standard {target_lang} / العربية الفصحى المعاصرة).{style_line}\n")
    } else if requests_dialect {
        format!("You are a professional subtitle translator ({source_lang} -> {target_lang}, honoring the requested style/dialect).{style_line}\n")
    } else {
        format!("You are a professional subtitle translator ({source_lang} -> {target_lang}).{style_line}\n")
    };
    let large_register_rule = if is_arabic && !requests_dialect {
        "8. REGISTER: Use Modern Standard Arabic (العربية الفصحى المعاصرة) strictly; no colloquial dialect (لا عامية).\n"
    } else {
        ""
    };

    if !is_arabic {
        return match tier {
            Gemma4Tier::Edge => format!(
                "{edge_register_intro}\
                 Rules:\n\
                 - Separate speaker_gender (1st-person predicates) from addressee_gender (2nd-person pronouns/verbs) using metadata, Glossary, vocatives, and context.\n\
                 - Translate idioms naturally (distinguish attention/protest \"Hey\" from encounter greetings); obey Glossary exactly.\n\
                 - Keep lines <=42 chars/line (allow 2 balanced lines with \\n when duration permits; strictly respect max_chars=N on tight cues).\n\
                 - Keep [id] 1-to-1; no ASS/HTML tags, notes, or thinking.\n\
                 - Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
                 Output ONLY lines formatted as:\n\
                 [id] translated text{pinned_block}{custom_inst}"
            ),
            Gemma4Tier::Large12B => format!(
                "{large_register_intro}\
                 Rules:\n\
                 1. NATURAL MEANING & IDIOMS: Translate nouns, titles, and idioms by context into fluent {target_lang} (distinguish attention/protest \"Hey\" from encounter greetings).\n\
                 2. TIMING & LINE BUDGET: Keep lines <=42 chars/line (allow 2 balanced lines with \\n when duration permits; strictly respect max_chars=N on tight cues).\n\
                 3. SPEAKER vs ADDRESSEE GENDER: Separate speaker_gender (1st-person predicates) from addressee_gender (2nd-person forms) using metadata, Glossary, vocatives, and surrounding context.\n\
                 4. STRICT GLOSSARY & 1-TO-1 BOUNDARY: Use exact Glossary terms with zero synonyms; keep each [id] aligned 1-to-1; never merge lines or bleed context.\n\
                 5. CLEAN TEXT: No ASS/HTML tags, no explanations, no reasoning. Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
                 Output ONLY numbered lines in this exact format:\n\
                 [id] translated text{pinned_block}{custom_inst}"
            ),
        };
    }

    match tier {
        Gemma4Tier::Edge => format!(
            "{edge_register_intro}\
             Rules:\n\
             {edge_register_rule}\
             - Separate speaker_gender (1st-person: أنا مستعد/أنا مستعدة) from addressee_gender (2nd-person: أنت/أنتِ، اسمع/اسمعي) and match exact singular/dual/plural agreement; never mix masculine and feminine for the same addressee.\n\
             - Evidence ladder: (1) metadata/speaker tags, (2) Glossary, (3) direct vocatives/self-reference, (4) immediate context. Use feminine ONLY with clear evidence; never carry it to male speakers.\n\
             - DEFAULT MASCULINE WHEN AMBIGUOUS: if all 4 evidence levels are absent, use standard masculine forms.\n\
             - Distinguish attention/protest \"Hey!\" (->«مهلاً/اسمع/هيي») from encounter greeting \"Hey\" (->«مرحباً/أهلاً»); translate idioms naturally (\"Hold on\"->«تمهّل/انتظر», \"We're in trouble\"->«وقعنا في ورطة»).\n\
             - Translate common nouns/titles by meaning (\"Commander\"->«القائد», \"Guild\"->«النقابة»); transliterate foreign names phonetically without Arabizing or doubled letters; obey Glossary exactly.\n\
             - Keep <=42 chars/line (allow 2 balanced lines with \\n when duration permits; strictly respect max_chars=N on fast cues).\n\
             - Keep [id] 1-to-1; no English leaks, ASS/HTML tags, notes, or thinking.\n\
             - Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
             Output ONLY lines formatted as:\n\
             [id] الترجمة العربية{edge_examples}{pinned_block}{custom_inst}"
        ),
        Gemma4Tier::Large12B => format!(
            "{large_register_intro}\
             Rules:\n\
             1. MEANING OVER TRANSLITERATION: Translate nouns, titles, and organizations by meaning (e.g., \"Commander\" -> القائد, \"Guild\" -> النقابة); transliterate foreign names phonetically without Arabizing into Arabic equivalents or using unnatural doubled letters.\n\
             2. ANTI-LITERAL ARABIC & GREETINGS: Distinguish attention/protest interjections (\"Hey!\" / \"Hey, wait\" -> «مهلاً/اسمع/هيي») from encounter greetings (\"Hey, how are you?\" -> «مرحباً/أهلاً»); translate idioms naturally (\"Hold on\" -> «تمهّل/انتظر»; \"We're in trouble\" -> «وقعنا في ورطة»).\n\
             3. SPEAKER vs ADDRESSEE GENDER: Match exact Arabic gender & number (singular/dual/plural) and separate speaker_gender (1st-person predicates: أنا مستعد vs أنا مستعدة) from addressee_gender (2nd-person pronouns/verbs/imperatives: هل أنت مستعد؟ vs هل أنتِ مستعدة؟); NEVER mix masculine and feminine forms for the same addressee or project speaker gender onto the addressee.\n\
             4. NO FEMININE OVER-GENERALIZATION: Follow the 4-rung evidence ladder (metadata -> Glossary -> vocatives/self-reference -> surrounding context). Use feminine forms ONLY with clear evidence; never carry them to male speakers.\n\
             5. DEFAULT MASCULINE WHEN AMBIGUOUS: Only when all 4 evidence levels are absent, default to standard Arabic masculine forms (المذكر القياسي) — never guess feminine.\n\
             6. STRICT GLOSSARY, TIMING & 1-TO-1 BOUNDARY: Use exact Glossary terms with zero synonyms; keep each [id] aligned 1-to-1; allow 2 balanced lines with \\n when duration permits (<=42 chars/line) and honor max_chars=N on tight cues; never merge lines or bleed context.\n\
             7. CLEAN ARABIC: Zero leaked English words, no ASS/HTML tags, no explanations, no reasoning. Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags.\n\
             {large_register_rule}\
             Output ONLY numbered lines in this exact format:\n\
             [id] النص العربي{pinned_block}{custom_inst}"
        ),
    }
}

pub fn build_gemma4_user_prompt(
    model: &str,
    cues: &[SubtitleCue],
    context_prev: &[SubtitleCue],
    batch_glossary: &[GlossaryEntry],
) -> String {
    let tier = detect_gemma4_tier(model);
    let (glossary_cap, ctx_cap) = match tier {
        Gemma4Tier::Edge => (10usize, 3usize),
        Gemma4Tier::Large12B => (16usize, 4usize),
    };

    let mut sections = Vec::new();
    let mut hint_entries: Vec<(String, &SubtitleCue)> = Vec::new();

    if !batch_glossary.is_empty() {
        let lines: Vec<String> = batch_glossary
            .iter()
            .take(glossary_cap)
            .map(crate::prompt_builder::format_batch_glossary_line)
            .collect();
        sections.push(format!("[Glossary]\n{}", lines.join("\n")));
    }

    if !context_prev.is_empty() {
        let start = context_prev.len().saturating_sub(ctx_cap);
        let ctx_lines: Vec<String> = context_prev[start..]
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let (clean_src, _) = extract_clean_dialogue(&c.text);
                let src_trunc: String = clean_src.chars().take(120).collect();
                let tr_trunc: String = c.translated_text.trim().chars().take(120).collect();
                let ctx_label = if c.id > 0 {
                    format!("#{}", c.id)
                } else {
                    format!("prev#{}", idx + 1)
                };
                hint_entries.push((ctx_label.clone(), c));
                format!("- {ctx_label} {src_trunc} => {tr_trunc}")
            })
            .collect();
        sections.push(format!("[Context - Read Only]\n{}", ctx_lines.join("\n")));
    }

    for (idx, c) in cues.iter().enumerate() {
        hint_entries.push((format!("[{}]", idx + 1), c));
    }
    if let Some(hints_sec) = crate::prompt_builder::format_actor_hints_section(&hint_entries) {
        sections.push(hints_sec);
    }

    let cue_lines: Vec<String> = cues
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let (clean, _) = extract_clean_dialogue(&c.text);
            let single_line = clean.replace("\r\n", " \\N ").replace(['\n', '\r'], " \\N ");
            format!("[{}] {}", idx + 1, single_line)
        })
        .collect();
    sections.push(format!("[Translate]\n{}", cue_lines.join("\n")));

    sections.join("\n\n")
}

pub fn build_gemma4_user_prompt_with_next(
    model: &str,
    cues: &[SubtitleCue],
    context_prev: &[SubtitleCue],
    context_next: &[SubtitleCue],
    batch_glossary: &[GlossaryEntry],
) -> String {
    let tier = detect_gemma4_tier(model);
    let (glossary_cap, ctx_cap) = match tier {
        Gemma4Tier::Edge => (10usize, 3usize),
        Gemma4Tier::Large12B => (16usize, 4usize),
    };

    let mut sections = Vec::new();
    let mut hint_entries: Vec<(String, &SubtitleCue)> = Vec::new();

    if !batch_glossary.is_empty() {
        let lines: Vec<String> = batch_glossary
            .iter()
            .take(glossary_cap)
            .map(crate::prompt_builder::format_batch_glossary_line)
            .collect();
        sections.push(format!("[Glossary]\n{}", lines.join("\n")));
    }

    if !context_prev.is_empty() {
        let start = context_prev.len().saturating_sub(ctx_cap);
        let ctx_lines: Vec<String> = context_prev[start..]
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let (clean_src, _) = extract_clean_dialogue(&c.text);
                let src_trunc: String = clean_src.chars().take(120).collect();
                let tr_trunc: String = c.translated_text.trim().chars().take(120).collect();
                let ctx_label = if c.id > 0 {
                    format!("#{}", c.id)
                } else {
                    format!("prev#{}", idx + 1)
                };
                hint_entries.push((ctx_label.clone(), c));
                format!("- {ctx_label} {src_trunc} => {tr_trunc}")
            })
            .collect();
        sections.push(format!("[Context - Read Only]\n{}", ctx_lines.join("\n")));
    }

    for c in cues {
        hint_entries.push((format!("[{}]", c.id), c));
    }

    let next_slice: Vec<&SubtitleCue> = context_next.iter().take(2).collect();
    let mut next_lines = Vec::with_capacity(next_slice.len());
    for (idx, c) in next_slice.iter().enumerate() {
        let (clean_src, _) = extract_clean_dialogue(&c.text);
        let src_trunc: String = clean_src.chars().take(120).collect();
        let ctx_label = if c.id > 0 {
            format!("#{}", c.id)
        } else {
            format!("next#{}", idx + 1)
        };
        hint_entries.push((ctx_label.clone(), *c));
        next_lines.push(format!("- {ctx_label} {src_trunc}"));
    }

    if let Some(hints_sec) = crate::prompt_builder::format_actor_hints_section(&hint_entries) {
        sections.push(hints_sec);
    }

    let cue_lines: Vec<String> = cues
        .iter()
        .map(|c| {
            let (clean, _) = extract_clean_dialogue(&c.text);
            let single_line = clean.replace("\r\n", " \\N ").replace(['\n', '\r'], " \\N ");
            format!("[{}] {}", c.id, single_line)
        })
        .collect();
    sections.push(format!("[Translate]\n{}", cue_lines.join("\n")));

    if !next_lines.is_empty() {
        sections.push(format!(
            "[Upcoming Context - Read Only]\n{}",
            next_lines.join("\n")
        ));
    }

    sections.join("\n\n")
}

/// Appends a compact `[Visual Context]` note listing attached cue IDs and timestamps.
/// Returns `user_prompt` byte-identically when `frames` is empty so prompt caching stays intact.
pub fn append_vlm_frame_note(user_prompt: &str, frames: &[VisualFrameAttachment]) -> String {
    if frames.is_empty() {
        return user_prompt.to_string();
    }
    let lines: Vec<String> = frames
        .iter()
        .map(|f| format!("- cue {} @ {}ms", f.cue_id, f.timestamp_ms))
        .collect();
    format!("{user_prompt}\n\n[Visual Context]\n{}", lines.join("\n"))
}

/// Strips Gemma 4 `<|channel>thought...<channel|>` and `<think>...</think>` blocks.
/// Returns `(cleaned_text, was_truncated_by_unclosed_thinking)`.
pub fn strip_gemma4_thinking(raw: &str) -> (String, bool) {
    let s1 = channel_thought_re()
        .map(|re| re.replace_all(raw, "").into_owned())
        .unwrap_or_else(|| raw.to_string());
    let (s2, had_unclosed_channel) = match unclosed_channel_thought_re() {
        Some(re) => (re.replace_all(&s1, "").into_owned(), re.is_match(&s1)),
        None => (s1, false),
    };
    let s3 = thought_tag_re()
        .map(|re| re.replace_all(&s2, "").into_owned())
        .unwrap_or(s2);
    let (s4, had_unclosed_thought) = match unclosed_thought_re() {
        Some(re) => (re.replace_all(&s3, "").into_owned(), re.is_match(&s3)),
        None => (s3, false),
    };
    let mut cleaned = s4.trim().to_string();
    for orphan in ["<channel|>", "</think>", "</thought>"] {
        if let Some(pos) = cleaned.rfind(orphan) {
            cleaned = cleaned[pos + orphan.len()..].trim().to_string();
        }
    }
    (cleaned, had_unclosed_channel || had_unclosed_thought)
}

/// Parses Gemma 4 numbered lines, remapping 1-based `[1]..[N]` indices back to `expected_ids`.
pub fn parse_gemma4_numbered_response(
    raw: &str,
    expected_ids: &[i64],
) -> HashMap<i64, String> {
    let (cleaned, _) = strip_gemma4_thinking(raw);
    let mut parsed_pairs: Vec<(i64, String)> = Vec::new();
    let mut last_line_was_skipped = true;
    let mut in_readonly_context = false;

    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.to_ascii_lowercase().starts_with("[upcoming context") {
            if !parsed_pairs.is_empty() {
                // Everything after an echoed upcoming-context header is read-only reference.
                break;
            }
            in_readonly_context = true;
            last_line_was_skipped = true;
            continue;
        }
        if is_readonly_context_header(trimmed) {
            in_readonly_context = true;
            last_line_was_skipped = true;
            continue;
        }
        if is_translate_section_header(trimmed) {
            in_readonly_context = false;
            last_line_was_skipped = true;
            continue;
        }
        if trimmed.is_empty() || is_echoed_prompt_section_header(trimmed) {
            if trimmed
                .to_ascii_lowercase()
                .starts_with("[speaker & gender metadata")
            {
                in_readonly_context = false;
            }
            last_line_was_skipped = true;
            continue;
        }
        if in_readonly_context {
            if is_bracketed_target_line(trimmed) {
                in_readonly_context = false;
            } else {
                last_line_was_skipped = true;
                continue;
            }
        }
        if is_echoed_context_arrow_line(trimmed) {
            last_line_was_skipped = true;
            continue;
        }
        if let Some(caps) = numbered_line_re().and_then(|re| re.captures(trimmed)) {
            let id_str = caps
                .get(1)
                .or_else(|| caps.get(2))
                .or_else(|| caps.get(3))
                .map(|m| m.as_str())
                .unwrap_or("");
            let text = caps.get(4).map(|m| m.as_str().trim()).unwrap_or("");
            if is_echoed_actor_metadata_payload(text) {
                last_line_was_skipped = true;
                continue;
            }
            if let Ok(num) = id_str.parse::<i64>() {
                if !text.is_empty() {
                    parsed_pairs.push((num, text.to_string()));
                    last_line_was_skipped = false;
                }
            }
        } else if !last_line_was_skipped && !is_echoed_actor_metadata_payload(trimmed) {
            if let Some((_, last_text)) = parsed_pairs.last_mut() {
                last_text.push('\n');
                last_text.push_str(trimmed);
            }
        }
    }

    let mut out = HashMap::new();
    if parsed_pairs.is_empty() {
        return out;
    }

    let unique_exact: std::collections::HashSet<i64> = parsed_pairs
        .iter()
        .filter(|(id, _)| expected_ids.contains(id))
        .map(|(id, _)| *id)
        .collect();

    if unique_exact.len() == expected_ids.len() {
        for (id, text) in parsed_pairs {
            if expected_ids.contains(&id) {
                out.insert(id, text);
            }
        }
        return out;
    }

    let expected_is_contiguous_from_one = expected_ids
        .iter()
        .enumerate()
        .all(|(idx, id)| *id == (idx as i64 + 1));

    let all_in_one_based_range = parsed_pairs
        .iter()
        .all(|(id, _)| *id >= 1 && (*id as usize) <= expected_ids.len());
    let all_in_expected = parsed_pairs
        .iter()
        .all(|(id, _)| expected_ids.contains(id));
    let mut returned_sorted: Vec<i64> = parsed_pairs.iter().map(|(id, _)| *id).collect();
    returned_sorted.sort_unstable();
    returned_sorted.dedup();
    let forms_one_to_n = returned_sorted.len() == parsed_pairs.len()
        && returned_sorted
            .iter()
            .enumerate()
            .all(|(idx, &id)| id == (idx as i64 + 1));
    let overlaps_expected_gt_one = returned_sorted
        .iter()
        .any(|&id| id > 1 && expected_ids.contains(&id));

    // Only fall back to 1-based remapping when returned IDs form 1..=N
    // and do NOT overlap expected_ids > 1 (avoids silent subset shift).
    if !expected_is_contiguous_from_one
        && all_in_one_based_range
        && forms_one_to_n
        && !overlaps_expected_gt_one
    {
        for (id, text) in parsed_pairs {
            out.insert(expected_ids[(id - 1) as usize], text);
        }
        return out;
    }

    // Exact-ID mode when all returned IDs belong to expected_ids (e.g., partial [2, 3] for [2, 3, 4]).
    if all_in_expected {
        for (id, text) in parsed_pairs {
            out.insert(id, text);
        }
        return out;
    }

    // Positional fallback when counts match
    if parsed_pairs.len() == expected_ids.len() {
        for (idx, (_, text)) in parsed_pairs.into_iter().enumerate() {
            out.insert(expected_ids[idx], text);
        }
        return out;
    }

    // Partial fallback: exact-ID only (never mix exact-ID and 1-based in the same loop)
    for (id, text) in parsed_pairs {
        if expected_ids.contains(&id) {
            out.insert(id, text);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upcoming_context_header_is_not_appended_to_last_cue() {
        let raw = "[1] مرحبا\n[2] وداعا\n[Upcoming Context - Read Only]\n- See you later";
        let parsed = parse_gemma4_numbered_response(raw, &[1, 2]);
        assert_eq!(parsed.get(&2).map(String::as_str), Some("وداعا"));
        assert_eq!(parsed.get(&1).map(String::as_str), Some("مرحبا"));
        assert!(header_line_re().is_some_and(|re| re.is_match("[Upcoming Context - Read Only]")));
    }

    #[test]
    fn static_regexes_compile() {
        assert!(gemma4_re().is_some());
        assert!(edge_tier_re().is_some());
        assert!(channel_thought_re().is_some());
        assert!(unclosed_channel_thought_re().is_some());
        assert!(thought_tag_re().is_some());
        assert!(unclosed_thought_re().is_some());
        assert!(numbered_line_re().is_some());
        assert!(header_line_re().is_some());
        assert!(actor_metadata_payload_re().is_some());
    }

    #[test]
    fn parse_gemma4_ignores_echoed_metadata_section_and_keeps_translation() {
        let raw_exact = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
#41 speaker=female
[42] speaker=Eren (male); addressee=Mikasa (female)
[43] speaker=Mikasa (female)
#44 addressee=plural

[Translate]
[42] هل أنتِ بخير؟
[43] نعم، أنا بخير.";
        let parsed = parse_gemma4_numbered_response(raw_exact, &[42, 43]);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));
        assert_eq!(parsed.get(&43).map(String::as_str), Some("نعم، أنا بخير."));

        // Also works without a [Translate] header and with 1-based remapping
        let raw_one_based = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
#41 speaker=female
[1] speaker=Eren (male)
[2] speaker=Mikasa (female)
[1] هل أنتِ بخير؟
[2] نعم، أنا بخير.";
        let remapped = parse_gemma4_numbered_response(raw_one_based, &[42, 43]);
        assert_eq!(remapped.len(), 2);
        assert_eq!(remapped.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));
        assert_eq!(remapped.get(&43).map(String::as_str), Some("نعم، أنا بخير."));
    }

    #[test]
    fn gemma4_prompts_include_context_speakers_and_masculine_default() {
        let edge_sys = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &[], None);
        let large_sys = build_gemma4_system_prompt("gemma4:12b", "English", "Arabic", &[], None);
        assert!(edge_sys.contains("DEFAULT MASCULINE WHEN AMBIGUOUS"));
        assert!(large_sys.contains("DEFAULT MASCULINE WHEN AMBIGUOUS"));

        let prev = vec![SubtitleCue {
            id: 1,
            text: "Watch out!".to_string(),
            translated_text: "انتبه!".to_string(),
            speaker: Some("Mikasa [female]".to_string()),
            ..Default::default()
        }];
        let cues = vec![SubtitleCue {
            id: 2,
            text: "Got it.".to_string(),
            speaker: Some("Eren [male]".to_string()),
            ..Default::default()
        }];
        let next = vec![SubtitleCue {
            id: 3,
            text: "Over here!".to_string(),
            speaker: Some("Armin [male]".to_string()),
            ..Default::default()
        }];

        let user_basic = build_gemma4_user_prompt("gemma4:e4b", &cues, &prev, &[]);
        assert!(user_basic.contains("- #1 Watch out! => انتبه!"));
        assert!(user_basic.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(user_basic.contains("#1 speaker=Mikasa (female)"));
        assert!(user_basic.contains("[1] speaker=Eren (male)"));
        assert!(user_basic.contains("[1] Got it."));
        assert!(!user_basic.contains("Mikasa [female]:"));
        assert!(!user_basic.contains("Eren [male]:"));

        let user_next =
            build_gemma4_user_prompt_with_next("gemma4:e4b", &cues, &prev, &next, &[]);
        assert!(user_next.contains("- #1 Watch out! => انتبه!"));
        assert!(user_next.contains("- #3 Over here!"));
        assert!(user_next.contains("#1 speaker=Mikasa (female)"));
        assert!(user_next.contains("[2] speaker=Eren (male)"));
        assert!(user_next.contains("#3 speaker=Armin (male)"));
        assert!(user_next.contains("[2] Got it."));

        let large_next =
            build_gemma4_user_prompt_with_next("gemma4:12b", &cues, &prev, &next, &[]);
        assert!(large_next.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(large_next.contains("#1 speaker=Mikasa (female)"));
        assert!(large_next.contains("[2] speaker=Eren (male)"));
        assert!(large_next.contains("#3 speaker=Armin (male)"));
        assert!(large_next.contains("- #1 Watch out! => انتبه!"));
        assert!(large_next.contains("- #3 Over here!"));
        assert!(large_next.contains("[2] Got it."));
        assert!(!large_next.contains("Mikasa [female]:"));
        assert!(!large_next.contains("Armin [male]:"));
        assert!(!large_next.contains("Eren [male]:"));
    }

    #[test]
    fn gemma4_prompts_have_no_episode_specific_names_and_are_stable() {
        let edge_1 = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &[], None);
        let edge_2 = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &[], None);
        let large = build_gemma4_system_prompt("gemma4:12b", "English", "Arabic", &[], None);

        assert_eq!(edge_1, edge_2, "Edge system prompt must be byte-identical for KV cache stability");

        for forbidden in ["Moses", "Hannes", "All hands", "Titans"] {
            assert!(!edge_1.contains(forbidden), "Edge prompt contains {forbidden}");
            assert!(!large.contains(forbidden), "Large prompt contains {forbidden}");
        }

        // Generic masculine, feminine, and dual examples on Edge Arabic prompt
        assert!(edge_1.contains("هل أنت مستعد للذهاب؟"));
        assert!(edge_1.contains("هل أنهيتِ التقرير؟"));
        assert!(edge_1.contains("انتظرا هنا أنتما الاثنان."));
    }

    #[test]
    fn gemma4_msa_requirement_respects_dialect_opt_in() {
        assert!(!prompt_requests_dialect(None, None, "Arabic"));
        assert!(prompt_requests_dialect(
            Some("Translate into Egyptian Arabic dialect"),
            None,
            "Arabic"
        ));
        assert!(prompt_requests_dialect(None, Some("استخدم لهجة خليجية"), "Arabic"));

        let default_prompt = build_gemma4_system_prompt_inner(
            "gemma4:e4b",
            "English",
            "Arabic",
            None,
            None,
            &[],
            None,
        );
        assert!(default_prompt.contains("العربية الفصحى المعاصرة"));
        assert!(default_prompt.contains("لا عامية"));

        let dialect_prompt = build_gemma4_system_prompt_inner(
            "gemma4:e4b",
            "English",
            "Arabic",
            Some("Translate into Egyptian Arabic dialect"),
            Some("Translate into Egyptian Arabic dialect"),
            &[],
            None,
        );
        assert!(!dialect_prompt.contains("لا عامية"));
        assert!(!dialect_prompt.contains("العربية الفصحى المعاصرة"));
    }

    #[test]
    fn gemma4_builtin_presets_stay_in_msa_mode() {
        for preset in [
            StylePreset::ModernStandardArabic,
            StylePreset::FaithfulSource,
        ] {
            let mut cfg: TranslationConfig =
                serde_json::from_str("{}").expect("default TranslationConfig");
            cfg.model = "gemma4:e4b".to_string();
            cfg.source_lang = "English".to_string();
            cfg.target_lang = "Arabic".to_string();
            cfg.style_preset = preset.clone();
            cfg.custom_system_prompt = Some("Translate into Egyptian dialect".to_string());
            let prompt = build_gemma4_system_prompt_for_config(&cfg, &[]);
            assert!(
                prompt.contains("العربية الفصحى المعاصرة"),
                "preset {preset:?} must stay in MSA mode"
            );
            assert!(
                prompt.contains("لا عامية"),
                "preset {preset:?} must include MSA no-dialect rule"
            );
        }
    }

    #[test]
    fn gemma4_user_prompts_inject_actor_prefix_and_system_prompt_is_stable() {
        use subnova_core::GenderLabel;

        let labeled = SubtitleCue {
            id: 42,
            text: "Are you hurt?".to_string(),
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee: Some("Mikasa".to_string()),
            addressee_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        let unlabeled = SubtitleCue {
            id: 43,
            text: "Stop.".to_string(),
            ..Default::default()
        };
        let prev = SubtitleCue {
            id: 41,
            text: "Watch out!".to_string(),
            translated_text: "انتبه!".to_string(),
            speaker_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        let next = SubtitleCue {
            id: 44,
            text: "Go!".to_string(),
            addressee_gender: Some(GenderLabel::Plural),
            ..Default::default()
        };

        let up1 = build_gemma4_user_prompt("gemma4:e4b", &[labeled.clone(), unlabeled.clone()], std::slice::from_ref(&prev), &[]);
        assert!(up1.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(up1.contains("#41 speaker=female"));
        assert!(up1.contains("[1] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(!up1.contains("[1] (Eren [male] -> Mikasa [female]) Are you hurt?"));
        assert!(up1.contains("[1] Are you hurt?"));
        assert!(up1.contains("[2] Stop."));
        assert!(up1.contains("- #41 Watch out! => انتبه!"));

        let up_edge_next = build_gemma4_user_prompt_with_next(
            "gemma4:e4b",
            &[labeled.clone(), unlabeled.clone()],
            std::slice::from_ref(&prev),
            std::slice::from_ref(&next),
            &[],
        );
        assert!(up_edge_next.contains("#41 speaker=female"));
        assert!(up_edge_next.contains("[42] speaker=Eren (male); addressee=Mikasa (female)"));
        assert!(up_edge_next.contains("#44 addressee=plural"));
        assert!(!up_edge_next.contains("[42] (Eren [male] -> Mikasa [female]) Are you hurt?"));
        assert!(up_edge_next.contains("[42] Are you hurt?"));
        assert!(up_edge_next.contains("- #41 Watch out! => انتبه!"));
        assert!(up_edge_next.contains("- #44 Go!"));

        for large_model in ["gemma4:12b", "gemma4:26b", "gemma-4-26b-a4b"] {
            let up_large = build_gemma4_user_prompt_with_next(
                large_model,
                &[labeled.clone(), unlabeled.clone()],
                std::slice::from_ref(&prev),
                std::slice::from_ref(&next),
                &[],
            );
            assert!(
                up_large.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"),
                "model {large_model} must emit separate metadata section"
            );
            assert!(up_large.contains("#41 speaker=female"));
            assert!(up_large.contains("[42] speaker=Eren (male); addressee=Mikasa (female)"));
            assert!(up_large.contains("#44 addressee=plural"));
            assert!(up_large.contains("[42] Are you hurt?"));
            assert!(up_large.contains("[43] Stop."));
            assert!(up_large.contains("- #41 Watch out! => انتبه!"));
            assert!(up_large.contains("- #44 Go!"));
            assert!(
                !up_large.contains("[42] (Eren")
                    && !up_large.contains("[42] Eren:")
                    && !up_large.contains("Eren [male]:")
                    && !up_large.contains("([female]) Watch out!")
                    && !up_large.contains("(-> [plural]) Go!"),
                "model {large_model} must not emit inline speaker names or prefixes:\n{up_large}"
            );

            let up_large_basic = build_gemma4_user_prompt(
                large_model,
                &[labeled.clone(), unlabeled.clone()],
                std::slice::from_ref(&prev),
                &[],
            );
            assert!(up_large_basic.contains("#41 speaker=female"));
            assert!(up_large_basic.contains("[1] speaker=Eren (male); addressee=Mikasa (female)"));
            assert!(up_large_basic.contains("[1] Are you hurt?"));
            assert!(up_large_basic.contains("- #41 Watch out! => انتبه!"));
            assert!(
                !up_large_basic.contains("[1] (Eren") && !up_large_basic.contains("[1] Eren:"),
                "model {large_model} basic prompt must not emit inline speaker names:\n{up_large_basic}"
            );
        }

        let sys_edge_a = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &[], None);
        let sys_edge_b = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &[], None);
        assert_eq!(sys_edge_a, sys_edge_b);

        let sys_12b_a = build_gemma4_system_prompt("gemma4:12b", "English", "Arabic", &[], None);
        let sys_12b_b = build_gemma4_system_prompt("gemma4:12b", "English", "Arabic", &[], None);
        assert_eq!(sys_12b_a, sys_12b_b);
        assert!(sys_12b_a.contains("Never copy, echo, or translate speaker/addressee"));
    }

    #[test]
    fn parse_gemma4_ignores_echoed_max_chars_metadata() {
        let raw = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
[10] speaker=Eren (male); max_chars=18
[11] max_chars=20
[10] انتظر!
[11] هيا بنا!";
        let parsed = parse_gemma4_numbered_response(raw, &[10, 11]);
        assert_eq!(parsed.get(&10).map(String::as_str), Some("انتظر!"));
        assert_eq!(parsed.get(&11).map(String::as_str), Some("هيا بنا!"));
    }

    #[test]
    fn gemma4_custom_preset_preserves_safety_rules_and_gender_separation() {
        for model in ["gemma4:e4b", "gemma4:12b"] {
            let mut cfg: TranslationConfig =
                serde_json::from_str("{}").expect("default TranslationConfig");
            cfg.model = model.to_string();
            cfg.source_lang = "Japanese".to_string();
            cfg.target_lang = "Arabic".to_string();
            cfg.style_preset = StylePreset::Custom;
            cfg.custom_system_prompt = Some("Keep dialogue crisp and dramatic.".to_string());
            let sys = build_gemma4_system_prompt_for_config(&cfg, &[]);
            assert!(sys.contains("Keep dialogue crisp and dramatic."));
            assert!(sys.contains("Japanese"));
            assert!(sys.contains("Arabic"));
            assert!(sys.contains("speaker_gender"));
            assert!(sys.contains("addressee_gender"));
            assert!(sys.contains("Hey"));
            assert!(sys.contains("Never copy, echo, or translate speaker/addressee/max_chars"));

            // Empty custom prompt still preserves all safety rules
            cfg.custom_system_prompt = Some("   ".to_string());
            let sys_empty = build_gemma4_system_prompt_for_config(&cfg, &[]);
            assert!(sys_empty.contains("Japanese"));
            assert!(sys_empty.contains("Arabic"));
            assert!(sys_empty.contains("Never copy, echo, or translate speaker/addressee/max_chars"));
        }
    }

    #[test]
    fn parse_gemma4_ignores_echoed_previous_context_read_only_lines() {
        let raw = "\
[Previous Context - Read Only]
- #1 Hello => مرحبا
#2: Wait! => انتظر!
[Translate]
[3] كيف حالك؟
[4] أنا بخير.";
        let parsed = parse_gemma4_numbered_response(raw, &[3, 4]);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get(&3).map(String::as_str), Some("كيف حالك؟"));
        assert_eq!(parsed.get(&4).map(String::as_str), Some("أنا بخير."));

        // Also works without an explicit [Translate] header when bracketed [N] target cues follow
        let raw_no_header = "\
[Previous Context - Read Only]
- #1 Hello => مرحبا
[10] لننطلق الآن!
[11] حسناً!";
        let parsed_no_header = parse_gemma4_numbered_response(raw_no_header, &[10, 11]);
        assert_eq!(parsed_no_header.len(), 2);
        assert_eq!(
            parsed_no_header.get(&10).map(String::as_str),
            Some("لننطلق الآن!")
        );
        assert_eq!(parsed_no_header.get(&11).map(String::as_str), Some("حسناً!"));
    }
}
