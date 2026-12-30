use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use subnova_core::{static_regex, GlossaryEntry, ProfileToggle, StylePreset, SubtitleCue, TranslationConfig};
use subnova_subtitles::formatting::extract_clean_dialogue;

pub const TRANSLATEGEMMA_OPTIMAL_CHUNK_SIZE: usize = 5;

fn translategemma_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?i)translate[\-_]?gemma")
}

fn tg_numbered_line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"^\s*(?:\[(\d+)\]|#?(\d+)[\.\):\-])\s*(.+?)\s*$")
}

fn tg_terms_header_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?i)^\s*(?:\((?:Terms|المصطلحات)\s*:|\[(?:Speaker & Gender Metadata|Previous Context)\b)",
    )
}

pub fn lang_code_lookup(lang: &str) -> (&'static str, &'static str) {
    if let Some(spec) = subnova_core::languages::resolve_language(lang) {
        return (spec.english_name, spec.id);
    }
    ("English", "en")
}

pub fn is_translategemma_model(model: &str) -> bool {
    translategemma_re().is_some_and(|re| re.is_match(model))
}

pub fn should_use_translategemma_fast_profile(model: &str, toggle: &ProfileToggle) -> bool {
    if !is_translategemma_model(model) {
        return false;
    }
    !matches!(toggle, ProfileToggle::Disabled)
}

pub fn build_static_translategemma_prefix(source_lang: &str, target_lang: &str) -> String {
    build_static_translategemma_prefix_inner(source_lang, target_lang, None, None)
}

pub fn build_static_translategemma_prefix_for_config(config: &TranslationConfig) -> String {
    let custom_style = if matches!(config.style_preset, StylePreset::Custom) {
        config
            .custom_system_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    build_static_translategemma_prefix_inner(
        &config.source_lang,
        &config.target_lang,
        custom_style,
        config.custom_instruction.as_deref(),
    )
}

fn build_static_translategemma_prefix_inner(
    source_lang: &str,
    target_lang: &str,
    custom_style: Option<&str>,
    custom_instruction: Option<&str>,
) -> String {
    let (src_name, src_code) = lang_code_lookup(source_lang);
    let (tgt_name, tgt_code) = lang_code_lookup(target_lang);
    let requests_dialect = custom_style.is_some_and(crate::prompt_builder::prompt_requests_dialect)
        || custom_instruction.is_some_and(crate::prompt_builder::prompt_requests_dialect)
        || crate::prompt_builder::prompt_requests_dialect(target_lang);

    let style_line = custom_style
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("Style: {s}\n"))
        .unwrap_or_default();
    let custom_inst = custom_instruction
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("Directive: {s}\n"))
        .unwrap_or_default();

    let lang_rules = if tgt_code == "ar" {
        let reg = if requests_dialect {
            "Honor the requested Arabic dialect/style naturally. "
        } else {
            "Use fluent Modern Standard Arabic (العربية الفصحى المعاصرة) with no colloquial dialect. "
        };
        format!(
            "{reg}\
             Separate speaker_gender (1st-person: أنا مستعد/أنا مستعدة) from addressee_gender (2nd-person: هل أنت مستعد؟/اسمع vs هل أنتِ مستعدة؟/اسمعي); never mix masculine/feminine. \
             Follow the 4-rung evidence ladder (metadata -> Glossary -> vocatives/self-reference -> context); default to masculine Arabic only when all 4 are absent. \
             Transliterate foreign names phonetically without Arabizing or unnatural doubled letters. \
             Distinguish attention/protest Hey (->مهلاً/اسمع/هيي) from encounter greeting Hey (->مرحباً/أهلاً); Hold on->تمهّل/انتظر; We're in trouble->وقعنا في ورطة. \
             Keep lines <=42 chars/line (allow 2 balanced lines with \\n when duration permits; respect max_chars=N on tight cues).\n"
        )
    } else {
        "Separate speaker_gender (1st-person) from addressee_gender (2nd-person) using metadata, Glossary, vocatives, and context. \
         Distinguish attention/protest \"Hey\" from encounter greetings. \
         Keep lines <=42 chars/line (allow 2 balanced lines with \\n when duration permits; respect max_chars=N on tight cues).\n"
            .to_string()
    };
    format!(
        "You are a professional {src_name} ({src_code}) to {tgt_name} ({tgt_code}) translator. \
         Your goal is to accurately convey the meaning and nuances of the original {src_name} text \
         while adhering to {tgt_name} grammar, vocabulary, and cultural sensitivities.\n\
         {style_line}{custom_inst}{lang_rules}\
         Keep [id] 1-to-1 with no ASS/HTML tags. \
         Produce only the {tgt_name} translation, without any additional explanations or commentary. \
         Never copy, echo, or translate speaker/addressee/max_chars metadata or gender tags. \
         Please translate the following {src_name} text into {tgt_name}:\n\n"
    )
}

pub fn build_translategemma_user_prompt(
    source_lang: &str,
    target_lang: &str,
    cues: &[SubtitleCue],
    glossary: &[GlossaryEntry],
) -> String {
    let prefix = build_static_translategemma_prefix(source_lang, target_lang);
    build_translategemma_user_prompt_inner(&prefix, cues, &[], glossary)
}

pub fn build_translategemma_user_prompt_with_context(
    config: &TranslationConfig,
    cues: &[SubtitleCue],
    context_prev: &[SubtitleCue],
    glossary: &[GlossaryEntry],
) -> String {
    let prefix = build_static_translategemma_prefix_for_config(config);
    let prev_slice = if config.context_prev_count > 0 && !context_prev.is_empty() {
        let start = context_prev.len().saturating_sub(config.context_prev_count.min(4));
        &context_prev[start..]
    } else {
        &[]
    };
    build_translategemma_user_prompt_inner(&prefix, cues, prev_slice, glossary)
}

fn build_translategemma_user_prompt_inner(
    prefix: &str,
    cues: &[SubtitleCue],
    context_prev: &[SubtitleCue],
    glossary: &[GlossaryEntry],
) -> String {
    let mut term_hints = Vec::new();
    for g in glossary {
        if g.gender.as_deref() == Some("forbidden") {
            continue;
        }
        let term = g.term.trim();
        let target = g.target.trim();
        if term.is_empty() || target.is_empty() {
            continue;
        }
        let g_hint = match g.gender.as_deref() {
            Some("male") => " [male]",
            Some("female") => " [female]",
            _ => "",
        };
        term_hints.push(format!("{term}={target}{g_hint}"));
        if term_hints.len() >= 10 {
            break;
        }
    }

    let terms_block = if term_hints.is_empty() {
        String::new()
    } else {
        format!("(Terms: {})\n", term_hints.join(", "))
    };

    let mut hint_entries: Vec<(String, &SubtitleCue)> = Vec::new();
    let prev_block = if context_prev.is_empty() {
        String::new()
    } else {
        let lines: Vec<String> = context_prev
            .iter()
            .map(|c| {
                let (clean_src, _) = extract_clean_dialogue(&c.text);
                let src_t: String = clean_src.chars().take(120).collect();
                let tr_t: String = c.translated_text.trim().chars().take(120).collect();
                hint_entries.push((format!("#{}", c.id), c));
                format!("- #{} {src_t} => {tr_t}", c.id)
            })
            .collect();
        format!("[Previous Context - Read Only]\n{}\n\n", lines.join("\n"))
    };

    for c in cues {
        hint_entries.push((format!("[{}]", c.id), c));
    }
    let hints_block = crate::prompt_builder::format_actor_hints_section(&hint_entries)
        .map(|s| format!("{s}\n\n"))
        .unwrap_or_default();

    let cue_lines: Vec<String> = cues
        .iter()
        .map(|c| {
            let (clean, _) = extract_clean_dialogue(&c.text);
            let single_line = clean.replace("\r\n", " \\N ").replace(['\n', '\r'], " \\N ");
            format!("[{}] {}", c.id, single_line)
        })
        .collect();

    format!("{prefix}{terms_block}{prev_block}{hints_block}{}", cue_lines.join("\n"))
}

pub fn is_prompt_echo(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("you are a professional ")
        || lower.contains("please translate the following ")
        || lower.contains("translate english subtitles to")
}

pub fn parse_translategemma_response(
    raw: &str,
    expected_ids: &[i64],
) -> Result<HashMap<i64, String>, String> {
    if is_prompt_echo(raw) {
        return Err("TranslateGemma prompt echo detected".to_string());
    }

    let mut out = HashMap::new();
    let mut parsed_pairs: Vec<(i64, String)> = Vec::new();
    let mut last_line_was_skipped = true;
    let mut in_readonly_context = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.to_ascii_lowercase().starts_with("[upcoming context") {
            if !parsed_pairs.is_empty() {
                break;
            }
            in_readonly_context = true;
            last_line_was_skipped = true;
            continue;
        }
        if crate::gemma4_profile::is_readonly_context_header(trimmed) {
            in_readonly_context = true;
            last_line_was_skipped = true;
            continue;
        }
        if crate::gemma4_profile::is_translate_section_header(trimmed) {
            in_readonly_context = false;
            last_line_was_skipped = true;
            continue;
        }
        if trimmed.is_empty()
            || tg_terms_header_re().is_some_and(|re| re.is_match(trimmed))
            || crate::gemma4_profile::is_echoed_prompt_section_header(trimmed)
        {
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
            if crate::gemma4_profile::is_bracketed_target_line(trimmed) {
                in_readonly_context = false;
            } else {
                last_line_was_skipped = true;
                continue;
            }
        }
        if crate::gemma4_profile::is_echoed_context_arrow_line(trimmed) {
            last_line_was_skipped = true;
            continue;
        }
        if let Some(caps) = tg_numbered_line_re().and_then(|re| re.captures(trimmed)) {
            let id_str = caps
                .get(1)
                .or_else(|| caps.get(2))
                .map(|m| m.as_str())
                .unwrap_or("");
            let text = caps.get(3).map(|m| m.as_str().trim()).unwrap_or("");
            if crate::gemma4_profile::is_echoed_actor_metadata_payload(text) {
                last_line_was_skipped = true;
                continue;
            }
            if let Ok(id) = id_str.parse::<i64>() {
                if !text.is_empty() {
                    parsed_pairs.push((id, text.to_string()));
                    last_line_was_skipped = false;
                }
            }
        } else if !last_line_was_skipped
            && !crate::gemma4_profile::is_echoed_actor_metadata_payload(trimmed)
        {
            if let Some((_, last_text)) = parsed_pairs.last_mut() {
                last_text.push('\n');
                last_text.push_str(trimmed);
            }
        }
    }

    if parsed_pairs.is_empty() && expected_ids.len() == 1 {
        let plain = raw.trim();
        if !plain.is_empty() {
            out.insert(expected_ids[0], plain.to_string());
            return Ok(out);
        }
    }

    let expected_is_contiguous_from_one = expected_ids
        .iter()
        .enumerate()
        .all(|(i, id)| *id == (i as i64 + 1));

    if parsed_pairs.len() == expected_ids.len()
        && !expected_is_contiguous_from_one
        && parsed_pairs
            .iter()
            .enumerate()
            .all(|(i, (id, _))| *id == (i as i64 + 1))
    {
        for (i, (_, text)) in parsed_pairs.into_iter().enumerate() {
            out.insert(expected_ids[i], text);
        }
        return Ok(out);
    }

    for (id, text) in parsed_pairs {
        if expected_ids.contains(&id) {
            out.insert(id, text);
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(translategemma_re().is_some());
        assert!(tg_numbered_line_re().is_some());
        assert!(tg_terms_header_re().is_some());
    }

    #[test]
    fn translategemma_prefix_has_no_episode_specific_names_and_requires_msa() {
        let prefix = build_static_translategemma_prefix("English", "Arabic");
        assert!(prefix.contains("العربية الفصحى المعاصرة"));
        for forbidden in ["Moses", "Hannes", "All hands", "Titans"] {
            assert!(!prefix.contains(forbidden), "prefix contains {forbidden}");
        }
    }

    #[test]
    fn translategemma_user_prompt_injects_actor_prefix_and_prefix_is_stable() {
        use subnova_core::GenderLabel;

        let labeled = SubtitleCue {
            id: 5,
            text: "Follow me.".to_string(),
            speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee_gender: Some(GenderLabel::Plural),
            ..Default::default()
        };
        let unlabeled = SubtitleCue {
            id: 6,
            text: "Quiet!".to_string(),
            ..Default::default()
        };

        let prompt = build_translategemma_user_prompt(
            "English",
            "Arabic",
            &[labeled, unlabeled],
            &[],
        );
        assert!(prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
        assert!(prompt.contains("[5] speaker=Eren (male); addressee=plural"));
        assert!(prompt.contains("[5] Follow me."));
        assert!(prompt.contains("[6] Quiet!"));
        assert!(!prompt.contains("[5] (Eren"));
        assert!(!prompt.contains("[5] Eren:"));

        let p1 = build_static_translategemma_prefix("English", "Arabic");
        let p2 = build_static_translategemma_prefix("English", "Arabic");
        assert_eq!(p1, p2);
    }

    #[test]
    fn parse_translategemma_ignores_echoed_metadata_section_and_keeps_translation() {
        let raw = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
#41 speaker=female
[42] speaker=Eren (male); addressee=Mikasa (female)
[43] speaker=Mikasa (female)

[42] هل أنتِ بخير؟
[43] نعم، أنا بخير.";
        let parsed = parse_translategemma_response(raw, &[42, 43]).expect("parse ok");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));
        assert_eq!(parsed.get(&43).map(String::as_str), Some("نعم، أنا بخير."));

        let raw_one_based = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
[1] speaker=Eren (male)
[2] speaker=Mikasa (female)
[1] هل أنتِ بخير؟
[2] نعم، أنا بخير.";
        let remapped =
            parse_translategemma_response(raw_one_based, &[42, 43]).expect("remap ok");
        assert_eq!(remapped.len(), 2);
        assert_eq!(remapped.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));
        assert_eq!(remapped.get(&43).map(String::as_str), Some("نعم، أنا بخير."));
    }

    #[test]
    fn translategemma_with_context_includes_prev_and_custom_style_and_strips_max_chars() {
        let mut cfg: TranslationConfig = serde_json::from_str("{}").expect("default cfg");
        cfg.source_lang = "Japanese".to_string();
        cfg.target_lang = "Arabic".to_string();
        cfg.style_preset = StylePreset::Custom;
        cfg.custom_system_prompt = Some("Concise theatrical subtitles.".to_string());
        cfg.context_prev_count = 2;

        let prev = vec![SubtitleCue {
            id: 1,
            text: "行くぞ！".to_string(),
            translated_text: "لننطلق!".to_string(),
            ..Default::default()
        }];
        let cues = vec![SubtitleCue {
            id: 2,
            start_ms: 1000,
            end_ms: 1900,
            text: "待って！".to_string(),
            ..Default::default()
        }];
        let prompt = build_translategemma_user_prompt_with_context(&cfg, &cues, &prev, &[]);
        assert!(prompt.contains("Japanese (ja) to Arabic (ar)"));
        assert!(prompt.contains("Style: Concise theatrical subtitles."));
        assert!(prompt.contains("[Previous Context - Read Only]"));
        assert!(prompt.contains("[2] max_chars=18"));

        let echoed = "[Speaker & Gender Metadata - Read Only]\n[2] max_chars=18\n[2] انتظر!";
        let parsed = parse_translategemma_response(echoed, &[2]).expect("parse ok");
        assert_eq!(parsed.get(&2).map(String::as_str), Some("انتظر!"));
    }

    #[test]
    fn parse_translategemma_ignores_echoed_previous_context_read_only_lines() {
        let raw = "\
[Previous Context - Read Only]
- #1 Hello => مرحبا
#2: Wait => انتظر
[3] هل أنت مستعد؟
[4] نعم، لنذهب!";
        let parsed = parse_translategemma_response(raw, &[3, 4]).expect("parse ok");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.get(&3).map(String::as_str), Some("هل أنت مستعد؟"));
        assert_eq!(parsed.get(&4).map(String::as_str), Some("نعم، لنذهب!"));

        // Remapping 1..=N still works cleanly without echoed context lines shifting indices
        let raw_remapped = "\
[Previous Context - Read Only]
- #10 Hello => مرحبا
[Translate]
[1] سأساعدك.
[2] شكراً لك.";
        let remapped = parse_translategemma_response(raw_remapped, &[11, 12]).expect("remap ok");
        assert_eq!(remapped.len(), 2);
        assert_eq!(remapped.get(&11).map(String::as_str), Some("سأساعدك."));
        assert_eq!(remapped.get(&12).map(String::as_str), Some("شكراً لك."));
    }
}
