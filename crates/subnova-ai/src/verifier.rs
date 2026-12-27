use regex::Regex;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use subnova_core::{static_regex, GlossaryEntry};
use subnova_subtitles::formatting::{
    anchor_arabic_bidi, extract_clean_dialogue, restore_formatting, FormatMetadata,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntranslatedReason {
    EmptyOrMeta,
    IdenticalToSource,
    NoArabicText,
    UntranslatedRemnant,
    ForbiddenGlossaryTerm,
}

impl UntranslatedReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyOrMeta => "empty_or_meta",
            Self::IdenticalToSource => "identical_to_source",
            Self::NoArabicText => "no_arabic_text",
            Self::UntranslatedRemnant => "untranslated_remnant",
            Self::ForbiddenGlossaryTerm => "forbidden_glossary_term",
        }
    }
}

fn latin_word_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"[A-Za-z]{2,}")
}

fn numeric_unit_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"\b\d+[A-Za-z]{1,3}\b")
}

fn is_short_all_caps_acronym(word: &str) -> bool {
    let len = word.len();
    (2..=4).contains(&len) && word.chars().all(|c| c.is_ascii_uppercase())
}

fn is_whitelisted_latin_word(word: &str, glossary: &[GlossaryEntry], has_ar_tgt: bool) -> bool {
    if has_ar_tgt && is_short_all_caps_acronym(word) {
        return true;
    }
    glossary.iter().any(|g| {
        if g.keep_original && g.term.trim().eq_ignore_ascii_case(word) {
            return true;
        }
        let tgt = g.target.trim();
        if !tgt.is_empty() && !has_arabic(tgt) {
            return latin_word_re()
                .is_some_and(|re| re.find_iter(tgt).any(|m| m.as_str().eq_ignore_ascii_case(word)));
        }
        false
    })
}

fn ass_tag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"\{[^}]*\}")
}

fn has_arabic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

fn normalize_arabic_for_forbidden(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            c != '\u{0640}' && !('\u{064B}'..='\u{065F}').contains(&c) && c != '\u{0670}'
        })
        .collect()
}

const MAX_FORBIDDEN_REGEX_CACHE: usize = 512;

fn forbidden_term_regex_cache() -> &'static Mutex<HashMap<String, Regex>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Regex>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn contains_forbidden_arabic_term(haystack: &str, forbidden_term: &str) -> bool {
    let norm_hay = normalize_arabic_for_forbidden(haystack);
    let norm_term = normalize_arabic_for_forbidden(forbidden_term.trim());
    if norm_term.is_empty() {
        return false;
    }

    if let Ok(cache) = forbidden_term_regex_cache().lock() {
        if let Some(re) = cache.get(&norm_term) {
            return re.is_match(&norm_hay);
        }
    }

    let escaped = regex::escape(&norm_term);
    let pattern = format!(
        r"(?:^|[\s\p{{P}}])(?:وال|بال|كال|فال|لل|ال|و|ف|ب|ل|ك)?{escaped}(?:$|[\s\p{{P}}])"
    );
    let Ok(re) = Regex::new(&pattern) else {
        return false;
    };
    let matched = re.is_match(&norm_hay);
    if let Ok(mut cache) = forbidden_term_regex_cache().lock() {
        if cache.len() >= MAX_FORBIDDEN_REGEX_CACHE {
            cache.clear();
        }
        cache.entry(norm_term).or_insert(re);
    }
    matched
}

pub fn detect_untranslated_reason(
    source_text: &str,
    translated_text: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
) -> Option<UntranslatedReason> {
    let (clean_src, _) = extract_clean_dialogue(source_text);
    if !clean_src.chars().any(|c| c.is_alphabetic()) {
        return None;
    }

    let stripped = ass_tag_re()
        .map(|re| re.replace_all(translated_text, "").into_owned())
        .unwrap_or_else(|| translated_text.to_string());
    let clean_tgt = stripped
        .replace("\\N", " ")
        .replace('\u{200F}', "")
        .trim()
        .to_string();

    if clean_tgt.is_empty()
        || clean_tgt.eq_ignore_ascii_case("null")
        || clean_tgt == "..."
    {
        return Some(UntranslatedReason::EmptyOrMeta);
    }

    if clean_src.trim().eq_ignore_ascii_case(&clean_tgt) {
        let whitelisted = glossary
            .iter()
            .any(|g| g.keep_original && g.term.trim().eq_ignore_ascii_case(clean_src.trim()));
        if !whitelisted {
            return Some(UntranslatedReason::IdenticalToSource);
        }
    }

    let is_arabic_target = target_lang.trim().to_ascii_lowercase().contains("arab")
        || target_lang.trim().eq_ignore_ascii_case("ar");

    if is_arabic_target && !has_arabic(&clean_tgt) {
        let all_whitelisted = latin_word_re().is_some_and(|re| {
            re.find_iter(&clean_tgt).all(|m| {
                let w = m.as_str();
                glossary.iter().any(|g| {
                    g.keep_original && g.term.trim().eq_ignore_ascii_case(w)
                })
            })
        });
        if !all_whitelisted {
            return Some(UntranslatedReason::NoArabicText);
        }
    }

    if is_arabic_target {
        let has_ar_tgt = has_arabic(&clean_tgt);
        let remnant_tgt = if has_ar_tgt {
            numeric_unit_re()
                .map(|re| re.replace_all(&clean_tgt, "").into_owned())
                .unwrap_or_else(|| clean_tgt.clone())
        } else {
            clean_tgt.clone()
        };
        if let Some(re) = latin_word_re() {
            let src_words: Vec<&str> = re.find_iter(&clean_src).map(|m| m.as_str()).collect();
            let leaked_words: Vec<&str> = re
                .find_iter(&remnant_tgt)
                .map(|m| m.as_str())
                .filter(|w| !is_whitelisted_latin_word(w, glossary, has_ar_tgt))
                .collect();

            if leaked_words.len() >= 2
                || leaked_words.iter().any(|w| {
                    w.len() >= 4
                        || src_words.iter().any(|sw| sw.eq_ignore_ascii_case(w))
                })
            {
                return Some(UntranslatedReason::UntranslatedRemnant);
            }
        }
    }

    for g in glossary {
        if g.gender.as_deref() == Some("forbidden") && contains_forbidden_arabic_term(&clean_tgt, &g.target) {
            return Some(UntranslatedReason::ForbiddenGlossaryTerm);
        }
        for alt in &g.forbidden_alternatives {
            if contains_forbidden_arabic_term(&clean_tgt, alt) {
                return Some(UntranslatedReason::ForbiddenGlossaryTerm);
            }
        }
    }

    None
}

pub fn postprocess_translation(
    raw_tr: &str,
    source_text: &str,
    meta: &FormatMetadata,
    bidi_rlm_anchor: bool,
) -> String {
    let mut restored = restore_formatting(raw_tr, source_text, meta);
    if bidi_rlm_anchor && !restored.is_empty() {
        restored = anchor_arabic_bidi(&restored);
    }
    restored
}

/// Restores/repairs ASS tags via `TagGuardian` and checks obvious Arabic gender/pronoun lock
/// violations against matched locked characters in the active `SeriesBible`.
pub fn verify_series_bible_and_tags(
    source: &str,
    translated: &str,
    bible: Option<&subnova_core::SeriesBible>,
    protected: &subnova_subtitles::tag_guardian::ProtectedAssText,
) -> (String, subnova_core::TagGuardianReport, Vec<String>) {
    let (repaired, report) =
        subnova_subtitles::tag_guardian::restore_and_repair_ass_tags(protected, translated);
    let mut warnings = Vec::new();

    if !report.is_lossless {
        warnings.push("tag_guardian_incomplete_restore".to_string());
    }
    if report.missing_tags_repaired > 0 {
        warnings.push(format!("missing_tags_repaired:{}", report.missing_tags_repaired));
    }
    if report.unclosed_braces_repaired > 0 {
        warnings.push(format!("unclosed_braces_repaired:{}", report.unclosed_braces_repaired));
    }

    if let Some(sb) = bible {
        let src_lower = source.to_ascii_lowercase();
        let tr = repaired.trim();
        for ch in &sb.characters {
            if !ch.is_locked {
                continue;
            }
            let name_l = ch.name.trim().to_ascii_lowercase();
            let matched = (!name_l.is_empty() && src_lower.contains(&name_l))
                || ch.aliases.iter().any(|a| {
                    let al = a.trim().to_ascii_lowercase();
                    !al.is_empty() && src_lower.contains(&al)
                });
            if !matched {
                continue;
            }
            let gender = ch.gender.trim().to_ascii_lowercase();
            let has_masc_self = tr.contains("أنا متأكد") || tr.contains("أنا مستعد");
            let has_fem_self = tr.contains("أنا متأكدة") || tr.contains("أنا مستعدة");
            if (gender == "female" && has_masc_self && !has_fem_self)
                || (gender == "male" && has_fem_self && !has_masc_self)
            {
                warnings.push(format!("gender_lock_mismatch:{}", ch.name));
            }
        }
    }

    (repaired, report, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(latin_word_re().is_some());
        assert!(numeric_unit_re().is_some());
        assert!(ass_tag_re().is_some());
    }
}
