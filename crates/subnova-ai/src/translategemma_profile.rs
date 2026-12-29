use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use subnova_core::{static_regex, GlossaryEntry, ProfileToggle, SubtitleCue};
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
        r"(?i)^\s*(?:\((?:Terms|المصطلحات)\s*:|\[Speaker & Gender Metadata\b)",
    )
}

pub fn lang_code_lookup(lang: &str) -> (&'static str, &'static str) {
    match lang.trim().to_ascii_lowercase().as_str() {
        "english" | "en" => ("English", "en"),
        "arabic" | "ar" => ("Arabic", "ar"),
        "japanese" | "ja" => ("Japanese", "ja"),
        "spanish" | "es" => ("Spanish", "es"),
        "french" | "fr" => ("French", "fr"),
        "german" | "de" => ("German", "de"),
        "korean" | "ko" => ("Korean", "ko"),
        "chinese" | "zh" => ("Chinese", "zh"),
        "turkish" | "tr" => ("Turkish", "tr"),
        "italian" | "it" => ("Italian", "it"),
        "portuguese" | "pt" => ("Portuguese", "pt"),
        "russian" | "ru" => ("Russian", "ru"),
        _ => ("English", "en"),
    }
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
    let (src_name, src_code) = lang_code_lookup(source_lang);
    let (tgt_name, tgt_code) = lang_code_lookup(target_lang);
    let arabic_rules = if tgt_code == "ar" {
        "Use Modern Standard Arabic (العربية الفصحى المعاصرة) with no colloquial dialect. \
         Keep speaker/addressee gender & number consistent (never mix masculine/feminine). \
         Default to masculine Arabic when speaker/addressee gender is genuinely ambiguous. \
         Transliterate foreign names phonetically without Arabizing or unnatural doubled letters. \
         Translate idioms naturally (Hey->مهلاً/اسمع; Hold on->تمهّل/انتظر; We're in trouble->وقعنا في ورطة).\n"
    } else {
        ""
    };
    format!(
        "You are a professional {src_name} ({src_code}) to {tgt_name} ({tgt_code}) translator. \
         Your goal is to accurately convey the meaning and nuances of the original {src_name} text \
         while adhering to {tgt_name} grammar, vocabulary, and cultural sensitivities.\n\
         {arabic_rules}\
         Produce only the {tgt_name} translation, without any additional explanations or commentary. \
         Never copy, echo, or translate speaker/addressee metadata or gender tags. \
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

    let hint_entries: Vec<(String, &SubtitleCue)> = cues
        .iter()
        .map(|c| (format!("[{}]", c.id), c))
        .collect();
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

    format!("{prefix}{terms_block}{hints_block}{}", cue_lines.join("\n"))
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

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || tg_terms_header_re().is_some_and(|re| re.is_match(trimmed))
            || crate::gemma4_profile::is_echoed_prompt_section_header(trimmed)
        {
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
}
