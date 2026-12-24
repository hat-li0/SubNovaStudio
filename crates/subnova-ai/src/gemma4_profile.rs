use crate::translategemma_profile::is_translategemma_model;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use subnova_core::{static_regex, GlossaryEntry, ProfileToggle, SubtitleCue, VisualFrameAttachment};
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
    static_regex(&RE, r"(?i)^\s*\[(?:Translate|Context|Glossary|Active Terms)\b")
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
    let tier = detect_gemma4_tier(model);
    let pinned = extract_static_glossary(glossary, 8);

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

    let custom_inst = custom_instruction
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\n\nSPECIAL DIRECTIVE FOR THIS BATCH: {s}"))
        .unwrap_or_default();

    match tier {
        Gemma4Tier::Edge => format!(
            "Translate {source_lang} subtitles to concise, natural Modern Standard {target_lang} (الفصحى السلسة).\n\
             Rules:\n\
             - Match speaker/addressee gender (مذكر/مؤنث) and singular/dual/plural; NEVER mix masculine and feminine forms for the same addressee.\n\
             - NO FEMININE OVER-GENERALIZATION: Use feminine verbs/pronouns ONLY when the speaker or addressee is clearly female; never carry feminine forms over to male speakers in the same scene.\n\
             - ANTI-LITERAL: Never translate idioms/calls literally (\"Hey\"->«مهلاً/اسمع» not «مرحباً»; \"All hands\"->«يا رجال/استعدوا جميعاً» not «جميع الأيدي»; \"We're screwed\"->«انتهى أمرنا/وقعنا في ورطة»).\n\
             - Translate meaning for common nouns; transliterate foreign names phonetically (\"Moses\"->«موزيس» not «موسى», \"Hannes\"->«هانيس» not «هاننيس»); use exact Glossary terms with zero synonyms.\n\
             - Keep each [id] 1-to-1; no ASS tags, notes, or thinking.\n\
             Output ONLY lines formatted as:\n\
             [id] الترجمة العربية{pinned_block}{custom_inst}"
        ),
        Gemma4Tier::Large12B => format!(
            "You are a professional subtitle translator ({source_lang} -> Modern Standard {target_lang} / الفصحى السلسة).\n\
             Rules:\n\
             1. MEANING OVER TRANSLITERATION: Translate nouns, titles, and organizations by meaning (e.g., Titans -> العمالقة); transliterate foreign names phonetically—never Arabize into Arabic equivalents (\"Moses\" -> «موزيس» not «موسى») and avoid doubled letters (\"Hannes\" -> «هانيس» not «هاننيس»).\n\
             2. ANTI-LITERAL ARABIC: Translate idioms and urgent/military calls by context, never literally (\"Hey\" -> «مهلاً/اسمع» not «مرحباً»; \"All hands\" -> «يا رجال/استعدوا جميعاً» not «جميع الأيدي»; \"We're screwed\" -> «انتهى أمرنا/وقعنا في ورطة» not «لقد حطمنا!»).\n\
             3. GENDER & NUMBER: Strictly preserve masculine/feminine agreement (مذكر/مؤنث) and singular/dual/plural; NEVER mix masculine and feminine forms for the same addressee within a cue or across consecutive turns.\n\
             4. NO FEMININE OVER-GENERALIZATION: Use feminine verbs/pronouns ONLY when the speaker or addressee is clearly female; never carry feminine forms over to male speakers in the same scene.\n\
             5. STRICT GLOSSARY & 1-TO-1 BOUNDARY: Use exact Glossary terms with zero synonyms; keep each [id] aligned 1-to-1; never merge lines or bleed context.\n\
             6. CLEAN ARABIC: Zero leaked English words, no ASS tags, no explanations, no reasoning.\n\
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
            .map(|c| {
                let (clean_src, _) = extract_clean_dialogue(&c.text);
                let src_trunc: String = clean_src.chars().take(120).collect();
                let tr_trunc: String = c.translated_text.trim().chars().take(120).collect();
                format!("- {src_trunc} => {tr_trunc}")
            })
            .collect();
        sections.push(format!("[Context - Read Only]\n{}", ctx_lines.join("\n")));
    }

    let cue_lines: Vec<String> = cues
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let (clean, _) = extract_clean_dialogue(&c.text);
            let single_line = clean.replace("\r\n", " \\N ").replace(['\n', '\r'], " \\N ");
            let spk = c
                .speaker
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{v}: "))
                .unwrap_or_default();
            format!("[{}] {}{}", idx + 1, spk, single_line)
        })
        .collect();
    sections.push(format!("[Translate]\n{}", cue_lines.join("\n")));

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

    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || header_line_re().is_some_and(|re| re.is_match(trimmed)) {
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
            if let Ok(num) = id_str.parse::<i64>() {
                if !text.is_empty() {
                    parsed_pairs.push((num, text.to_string()));
                }
            }
        } else if let Some((_, last_text)) = parsed_pairs.last_mut() {
            last_text.push('\n');
            last_text.push_str(trimmed);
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
    let starts_at_one = parsed_pairs
        .first()
        .map(|(id, _)| *id == 1)
        .unwrap_or(false);
    let unique_ids: std::collections::HashSet<i64> =
        parsed_pairs.iter().map(|(id, _)| *id).collect();
    let is_strict_subset_not_from_one =
        all_in_expected && !starts_at_one && unique_ids.len() < expected_ids.len();

    // Prioritize 1-based mapping when IDs are in 1..=N and either start at 1
    // or are not a strict subset of expected_ids starting > 1.
    if !expected_is_contiguous_from_one
        && all_in_one_based_range
        && (starts_at_one || !is_strict_subset_not_from_one)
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
    fn static_regexes_compile() {
        assert!(gemma4_re().is_some());
        assert!(edge_tier_re().is_some());
        assert!(channel_thought_re().is_some());
        assert!(unclosed_channel_thought_re().is_some());
        assert!(thought_tag_re().is_some());
        assert!(unclosed_thought_re().is_some());
        assert!(numbered_line_re().is_some());
        assert!(header_line_re().is_some());
    }
}
