use regex::Regex;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use subnova_core::{static_regex, GlossaryEntry, StylePreset};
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
    ColloquialDialect,
    MalformedArabicSpacing,
}

impl UntranslatedReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyOrMeta => "empty_or_meta",
            Self::IdenticalToSource => "identical_to_source",
            Self::NoArabicText => "no_arabic_text",
            Self::UntranslatedRemnant => "untranslated_remnant",
            Self::ForbiddenGlossaryTerm => "forbidden_glossary_term",
            Self::ColloquialDialect => "colloquial_dialect",
            Self::MalformedArabicSpacing => "malformed_arabic_spacing",
        }
    }
}

const COLLOQUIAL_DIALECT_TOKENS: [&str; 8] = [
    "ليش", "شو", "إيش", "ايش", "عشان", "علشان", "هيك", "وش",
];

/// Returns `true` when the active target language or custom instructions explicitly request
/// a colloquial Arabic dialect rather than Modern Standard Arabic.
pub fn is_dialect_selected(
    target_lang: &str,
    _style_preset: Option<&StylePreset>,
    custom_system_prompt: Option<&str>,
    custom_instruction: Option<&str>,
) -> bool {
    crate::prompt_builder::prompt_requests_dialect(target_lang)
        || custom_system_prompt.is_some_and(crate::prompt_builder::prompt_requests_dialect)
        || custom_instruction.is_some_and(crate::prompt_builder::prompt_requests_dialect)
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

fn malformed_ba_tatweel_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    // Matches `بـ` (ب + one or more tatweel) at a word start followed by whitespace and an
    // Arabic letter, skipping quotations (`«`, `"`, `'`, `“`, `”`) and digits (`بـ 50%`, `بـ 10`).
    static_regex(
        &RE,
        r"(?:^|[^\p{L}\p{N}\u{0640}])ب\u{0640}+\s+[\u{0621}-\u{063A}\u{0641}-\u{064A}\u{0671}]",
    )
}

fn is_arabic_letter_or_mark(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
        && (c.is_alphabetic() || matches!(c, '\u{0640}' | '\u{064B}'..='\u{065F}' | '\u{0670}'))
}

fn is_stutter_excluded_letter(c: char) -> bool {
    matches!(c, 'و' | 'ا' | 'أ' | 'إ' | 'آ' | 'ى' | 'ة' | 'ء')
}

fn is_forbidden_label(label: Option<&str>) -> bool {
    label
        .map(str::trim)
        .map(str::to_lowercase)
        .is_some_and(|v| v == "forbidden" || v == "ممنوع")
}

fn text_has_normalized_arabic_token(text: &str, norm_token: &str) -> bool {
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if is_arabic_letter_or_mark(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(st) = start.take() {
            if normalize_arabic_for_forbidden(&text[st..idx]) == norm_token {
                return true;
            }
        }
    }
    if let Some(st) = start {
        if normalize_arabic_for_forbidden(&text[st..]) == norm_token {
            return true;
        }
    }
    false
}

fn is_exempted_by_glossary(norm_token: &str, glossary: &[GlossaryEntry]) -> bool {
    glossary.iter().any(|entry| {
        if is_forbidden_label(entry.gender.as_deref())
            || is_forbidden_label(entry.category.as_deref())
        {
            return false;
        }
        text_has_normalized_arabic_token(&entry.target, norm_token)
            || entry
                .aliases
                .iter()
                .any(|alias| text_has_normalized_arabic_token(alias, norm_token))
    })
}

fn contains_colloquial_dialect_token(text: &str, glossary: &[GlossaryEntry]) -> bool {
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if is_arabic_letter_or_mark(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(st) = start.take() {
            let norm = normalize_arabic_for_forbidden(&text[st..idx]);
            if COLLOQUIAL_DIALECT_TOKENS.contains(&norm.as_str())
                && !is_exempted_by_glossary(&norm, glossary)
            {
                return true;
            }
        }
    }
    if let Some(st) = start {
        let norm = normalize_arabic_for_forbidden(&text[st..]);
        if COLLOQUIAL_DIALECT_TOKENS.contains(&norm.as_str())
            && !is_exempted_by_glossary(&norm, glossary)
        {
            return true;
        }
    }
    false
}

fn has_malformed_arabic_spacing(text: &str) -> bool {
    if malformed_ba_tatweel_re().is_some_and(|re| re.is_match(text)) {
        return true;
    }

    // Check orphaned single-letter Arabic consonant stutter followed by whitespace
    // and an Arabic word (len >= 2) starting with the same consonant.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if is_arabic_letter_or_mark(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(st) = start.take() {
            spans.push((st, idx));
        }
    }
    if let Some(st) = start {
        spans.push((st, text.len()));
    }

    for pair in spans.windows(2) {
        let (s1, e1) = pair[0];
        let (s2, e2) = pair[1];
        let between = &text[e1..s2];
        if between.is_empty() || !between.chars().all(char::is_whitespace) {
            continue;
        }
        let w1 = normalize_arabic_for_forbidden(&text[s1..e1]);
        let mut w1_chars = w1.chars();
        let Some(first_c) = w1_chars.next() else {
            continue;
        };
        if w1_chars.next().is_some() || is_stutter_excluded_letter(first_c) {
            continue;
        }
        let w2 = normalize_arabic_for_forbidden(&text[s2..e2]);
        let mut w2_chars = w2.chars();
        let Some(w2_first) = w2_chars.next() else {
            continue;
        };
        if w2_chars.next().is_some() && w2_first == first_c {
            return true;
        }
    }

    false
}

pub fn detect_untranslated_reason(
    source_text: &str,
    translated_text: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
) -> Option<UntranslatedReason> {
    detect_untranslated_reason_with_dialect(source_text, translated_text, target_lang, glossary, false)
}

pub fn detect_untranslated_reason_with_dialect(
    source_text: &str,
    translated_text: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
    allow_colloquial_dialect: bool,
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
        .replace("\\n", " ")
        .replace("\\h", " ")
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
        let trimmed_src = clean_src.trim();
        let exact_whitelisted = glossary
            .iter()
            .any(|g| g.keep_original && g.term.trim().eq_ignore_ascii_case(trimmed_src));
        let words_whitelisted = latin_word_re().is_some_and(|re| {
            let mut words = re.find_iter(trimmed_src).peekable();
            words.peek().is_some()
                && words.all(|m| is_whitelisted_latin_word(m.as_str(), glossary, false))
        });
        if !exact_whitelisted && !words_whitelisted {
            return Some(UntranslatedReason::IdenticalToSource);
        }
    }

    let is_arabic_target = target_lang.trim().to_ascii_lowercase().contains("arab")
        || target_lang.trim().eq_ignore_ascii_case("ar");

    if is_arabic_target && !has_arabic(&clean_tgt) {
        let all_whitelisted = latin_word_re().is_some_and(|re| {
            re.find_iter(&clean_tgt)
                .all(|m| is_whitelisted_latin_word(m.as_str(), glossary, false))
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

            let latin_alpha_count: usize = leaked_words.iter().map(|w| w.len()).sum();
            let arabic_alpha_count = clean_tgt
                .chars()
                .filter(|&c| ('\u{0600}'..='\u{06FF}').contains(&c) && c.is_alphabetic())
                .count();

            if (latin_alpha_count > arabic_alpha_count && latin_alpha_count >= 3)
                || leaked_words.len() >= 2
                || leaked_words.iter().any(|w| {
                    w.len() >= 4
                        || src_words.iter().any(|sw| sw.eq_ignore_ascii_case(w))
                })
            {
                return Some(UntranslatedReason::UntranslatedRemnant);
            }
        }

        if has_ar_tgt {
            if !allow_colloquial_dialect && contains_colloquial_dialect_token(&clean_tgt, glossary)
            {
                return Some(UntranslatedReason::ColloquialDialect);
            }
            if has_malformed_arabic_spacing(&clean_tgt) {
                return Some(UntranslatedReason::MalformedArabicSpacing);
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
        assert!(malformed_ba_tatweel_re().is_some());
    }

    #[test]
    fn detects_colloquial_dialect_only_when_disallowed() {
        let samples = [
            "ليش فعلت ذلك؟",
            "شو تريد؟",
            "إيش هذا؟",
            "ايش السالفة؟",
            "فعلت ذلك عشان صديقي",
            "علشان نصل باكرا",
            "هيك صار الوضع",
            "وش تبي؟",
            "لَيْشَ تأخرت؟",
        ];
        for s in samples {
            assert_eq!(
                detect_untranslated_reason_with_dialect("Why?", s, "Arabic", &[], false),
                Some(UntranslatedReason::ColloquialDialect),
                "expected ColloquialDialect for: {s}"
            );
            assert_eq!(
                detect_untranslated_reason_with_dialect("Why?", s, "Arabic", &[], true),
                None,
                "expected None when dialect allowed for: {s}"
            );
        }
        // Backward-compatible 4-arg version rejects colloquial dialect by default
        assert_eq!(
            detect_untranslated_reason("Why?", "ليش؟", "Arabic", &[]),
            Some(UntranslatedReason::ColloquialDialect)
        );
    }

    #[test]
    fn dialect_check_does_not_false_positive_on_msa_substrings() {
        let valid_msa = [
            "على وشك الوصول",
            "هذا هيكل قديم",
            "أشعر بالشوق إليك",
            "تلك مليشيا خطيرة",
            "لماذا فعلت ذلك؟",
        ];
        for s in valid_msa {
            assert_eq!(
                detect_untranslated_reason_with_dialect("Hello", s, "Arabic", &[], false),
                None,
                "unexpected rejection for valid MSA: {s}"
            );
        }
    }

    #[test]
    fn detects_malformed_ba_tatweel_spacing_but_allows_quotes() {
        assert_eq!(
            detect_untranslated_reason("Intruders", "قام بـ المتطفلين", "Arabic", &[]),
            Some(UntranslatedReason::MalformedArabicSpacing)
        );
        assert_eq!(
            detect_untranslated_reason("His job", "قام بـ وظيفته", "Arabic", &[]),
            Some(UntranslatedReason::MalformedArabicSpacing)
        );

        let allowed_quotes = [
            "سمي بـ «الصقر»",
            "سمي بـ \"الصقر\"",
            "سمي بـ 'الصقر'",
            "سمي بـ \u{201C}الصقر\u{201D}",
            "سمي بـ \u{201D}الصقر\u{201C}",
            "{\\i1}قام بـ«الصقر»{\\i0}",
        ];
        for s in allowed_quotes {
            assert_eq!(
                detect_untranslated_reason("The Falcon", s, "Arabic", &[]),
                None,
                "expected quote after بـ to pass: {s}"
            );
        }
    }

    #[test]
    fn detects_orphaned_single_letter_consonant_stutter() {
        assert_eq!(
            detect_untranslated_reason("Of them", "م منهم", "Arabic", &[]),
            Some(UntranslatedReason::MalformedArabicSpacing)
        );
        assert_eq!(
            detect_untranslated_reason("Stop", "ت توقف", "Arabic", &[]),
            Some(UntranslatedReason::MalformedArabicSpacing)
        );
        assert_eq!(
            detect_untranslated_reason("Why", "ل لماذا", "Arabic", &[]),
            Some(UntranslatedReason::MalformedArabicSpacing)
        );
        // Valid conjunction `و` and vowel-like excluded single letters must pass
        assert_eq!(
            detect_untranslated_reason("And then", "و وصلنا", "Arabic", &[]),
            None
        );
        // Separated by punctuation must pass
        assert_eq!(
            detect_untranslated_reason("Letter M", "م، منهم", "Arabic", &[]),
            None
        );
    }

    #[test]
    fn rejects_predominantly_latin_and_allows_whitelisted_terms() {
        assert_eq!(
            detect_untranslated_reason("Go home now", "Go home now", "Arabic", &[]),
            Some(UntranslatedReason::IdenticalToSource)
        );
        assert_eq!(
            detect_untranslated_reason("Go home now", "يا Go home", "Arabic", &[]),
            Some(UntranslatedReason::UntranslatedRemnant)
        );
        let glossary = vec![GlossaryEntry {
            term: "NERV".to_string(),
            target: "NERV".to_string(),
            keep_original: true,
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason("NERV!", "{\\i1}NERV!{\\i0}", "Arabic", &glossary),
            None
        );
        assert_eq!(
            detect_untranslated_reason("Attack NERV", "الهجوم على NERV", "Arabic", &glossary),
            None
        );
    }

    #[test]
    fn is_dialect_selected_detects_arabic_and_english_keywords() {
        assert!(is_dialect_selected("Arabic Egyptian", None, None, None));
        assert!(is_dialect_selected("Arabic", None, Some("استخدم لهجة عامية"), None));
        assert!(is_dialect_selected("Arabic", None, None, Some("Translate in gulf dialect")));
        assert!(is_dialect_selected("Arabic", None, Some("Use khaleeji slang"), None));
        assert!(!is_dialect_selected(
            "Arabic",
            Some(&StylePreset::ModernStandardArabic),
            Some("Use clear MSA"),
            None
        ));
        assert!(!is_dialect_selected(
            "Arabic",
            None,
            Some("Avoid colloquial dialect"),
            None
        ));
        assert!(!is_dialect_selected(
            "Arabic",
            None,
            None,
            Some("Do not use slang")
        ));
        assert!(!is_dialect_selected(
            "Arabic",
            None,
            Some("لا تستخدم العامية"),
            None
        ));
        assert!(!is_dialect_selected("Arabic", None, None, Some("بدون لهجة")));
    }

    #[test]
    fn ba_tatweel_allows_numbers_and_rejects_arabic_words() {
        assert_eq!(
            detect_untranslated_reason("By 50%", "ارتفع بـ 50%", "Arabic", &[]),
            None
        );
        assert_eq!(
            detect_untranslated_reason("In 10 minutes", "وصل بـ 10 دقائق", "Arabic", &[]),
            None
        );
        assert_eq!(
            detect_untranslated_reason("Intruders", "بـ المتطفلين", "Arabic", &[]),
            Some(UntranslatedReason::MalformedArabicSpacing)
        );
    }

    #[test]
    fn colloquial_token_exempted_by_approved_glossary_target_or_alias() {
        let target_glossary = vec![GlossaryEntry {
            term: "Shu".to_string(),
            target: "شو".to_string(),
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason_with_dialect("Shu", "هذا شو", "Arabic", &target_glossary, false),
            None
        );

        let alias_glossary = vec![GlossaryEntry {
            term: "Shuu".to_string(),
            target: "شوو".to_string(),
            aliases: vec!["شو".to_string()],
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason_with_dialect("Shuu", "هذا شو", "Arabic", &alias_glossary, false),
            None
        );

        assert_eq!(
            detect_untranslated_reason_with_dialect("What", "هذا شو", "Arabic", &[], false),
            Some(UntranslatedReason::ColloquialDialect)
        );

        let forbidden_glossary = vec![GlossaryEntry {
            term: "Shu".to_string(),
            target: "شو".to_string(),
            gender: Some("forbidden".to_string()),
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason_with_dialect(
                "Shu",
                "هذا شو",
                "Arabic",
                &forbidden_glossary,
                false
            ),
            Some(UntranslatedReason::ColloquialDialect)
        );

        let forbidden_cat_glossary = vec![GlossaryEntry {
            term: "Shu".to_string(),
            target: "شو".to_string(),
            category: Some("ممنوع".to_string()),
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason_with_dialect(
                "Shu",
                "هذا شو",
                "Arabic",
                &forbidden_cat_glossary,
                false
            ),
            Some(UntranslatedReason::ColloquialDialect)
        );
    }
}
