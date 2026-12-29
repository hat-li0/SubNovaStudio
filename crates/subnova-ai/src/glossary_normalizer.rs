//! Deterministic post-translation Arabic glossary/name normalizer.
//!
//! Uses only explicitly approved entries from `glossary` and `series_bible`.
//! Never locks or infers new terms automatically from model output.

use std::collections::HashSet;
use subnova_core::{GlossaryEntry, SeriesBible};

const ARABIC_PROCLITICS: [char; 5] = ['و', 'ف', 'ب', 'ل', 'ك'];

#[derive(Debug, Clone)]
struct NormRule {
    /// Diacritic/tatweel-stripped words; also hamza-folded when `hamza_insensitive` is true.
    variant_keys: Vec<String>,
    /// Total character length of all variant words (for longest-first tie-breaking).
    variant_char_len: usize,
    /// Exact canonical Arabic target string.
    canonical: String,
    /// Words of the canonical target (used to avoid redundant/self replacements).
    canonical_words: Vec<String>,
    /// When true, `أ`/`إ`/`آ`/`ٱ` are folded to `ا` during matching.
    hamza_insensitive: bool,
    /// When true, rule applies only if the matched source span contains tatweel (`\u{0640}`).
    only_when_has_tatweel: bool,
}

#[derive(Debug, Clone, Copy)]
enum Segment<'a> {
    Protected(&'a str),
    Plain(&'a str),
}

fn has_arabic(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c) && c.is_alphabetic())
}

fn is_arabic_letter_or_mark(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
        && (c.is_alphabetic() || matches!(c, '\u{0640}' | '\u{064B}'..='\u{065F}' | '\u{0670}'))
}

fn strip_diacritics_and_tatweel(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            c != '\u{0640}' && !('\u{064B}'..='\u{065F}').contains(&c) && c != '\u{0670}'
        })
        .collect()
}

fn fold_hamza(c: char) -> char {
    match c {
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        other => other,
    }
}

fn normalize_key_word(word: &str, hamza_insensitive: bool) -> String {
    word.chars()
        .filter(|&c| {
            c != '\u{0640}' && !('\u{064B}'..='\u{065F}').contains(&c) && c != '\u{0670}'
        })
        .map(|c| if hamza_insensitive { fold_hamza(c) } else { c })
        .collect()
}

fn split_arabic_words(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in s.char_indices() {
        if is_arabic_letter_or_mark(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(st) = start.take() {
            words.push(s[st..idx].to_string());
        }
    }
    if let Some(st) = start {
        words.push(s[st..].to_string());
    }
    words
}

fn find_arabic_word_spans(segment: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in segment.char_indices() {
        if is_arabic_letter_or_mark(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(st) = start.take() {
            spans.push((st, idx));
        }
    }
    if let Some(st) = start {
        spans.push((st, segment.len()));
    }
    spans
}

fn split_ass_segments(text: &str) -> Vec<Segment<'_>> {
    let mut segments = Vec::new();
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let mut plain_start = 0usize;

    while pos < bytes.len() {
        if bytes[pos] == b'{' {
            if let Some(rel_end) = text[pos + 1..].find('}') {
                if plain_start < pos {
                    segments.push(Segment::Plain(&text[plain_start..pos]));
                }
                let end = pos + 1 + rel_end + 1;
                segments.push(Segment::Protected(&text[pos..end]));
                pos = end;
                plain_start = pos;
                continue;
            }
            // Unclosed brace: treat the rest as protected so tags are never corrupted.
            if plain_start < pos {
                segments.push(Segment::Plain(&text[plain_start..pos]));
            }
            segments.push(Segment::Protected(&text[pos..]));
            return segments;
        }
        if bytes[pos] == b'\\' && pos + 1 < bytes.len() {
            let next = bytes[pos + 1];
            if matches!(next, b'N' | b'n' | b'h') {
                if plain_start < pos {
                    segments.push(Segment::Plain(&text[plain_start..pos]));
                }
                segments.push(Segment::Protected(&text[pos..pos + 2]));
                pos += 2;
                plain_start = pos;
                continue;
            }
        }
        pos += 1;
    }

    if plain_start < bytes.len() {
        segments.push(Segment::Plain(&text[plain_start..]));
    }
    segments
}

pub(crate) fn is_glossary_name_entry(g: &GlossaryEntry) -> bool {
    matches!(
        g.category
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("character" | "person" | "name" | "proper_noun")
    ) || matches!(
        g.gender
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("male" | "female")
    ) || g.role.as_deref().is_some_and(|r| !r.trim().is_empty())
}

fn push_rule(
    rules: &mut Vec<NormRule>,
    seen: &mut HashSet<(Vec<String>, bool, bool)>,
    variant: &str,
    canonical: &str,
    hamza_insensitive: bool,
    only_when_has_tatweel: bool,
) {
    let variant_trimmed = variant.trim();
    let canonical_trimmed = canonical.trim();
    if variant_trimmed.is_empty() || canonical_trimmed.is_empty() {
        return;
    }
    if !has_arabic(variant_trimmed) || !has_arabic(canonical_trimmed) {
        return;
    }
    let variant_words = split_arabic_words(variant_trimmed);
    let canonical_words = split_arabic_words(canonical_trimmed);
    if variant_words.is_empty() || canonical_words.is_empty() {
        return;
    }
    let variant_keys: Vec<String> = variant_words
        .iter()
        .map(|w| normalize_key_word(w, hamza_insensitive))
        .filter(|k| !k.is_empty())
        .collect();
    if variant_keys.is_empty() {
        return;
    }
    // For non-hamza rules, skip trivial self-identity rules unless folding tatweel.
    if !hamza_insensitive && !only_when_has_tatweel && variant_trimmed == canonical_trimmed {
        return;
    }

    let dedup_key = (variant_keys.clone(), hamza_insensitive, only_when_has_tatweel);
    if !seen.insert(dedup_key) {
        return;
    }

    let variant_char_len = variant_keys.iter().map(|k| k.chars().count()).sum();
    rules.push(NormRule {
        variant_keys,
        variant_char_len,
        canonical: canonical_trimmed.to_string(),
        canonical_words,
        hamza_insensitive,
        only_when_has_tatweel,
    });
}

fn build_rules(glossary: &[GlossaryEntry], series_bible: Option<&SeriesBible>) -> Vec<NormRule> {
    let mut rules = Vec::new();
    let mut seen: HashSet<(Vec<String>, bool, bool)> = HashSet::new();

    // 1. SeriesBible character entries take precedence.
    if let Some(sb) = series_bible {
        for ch in &sb.characters {
            let canonical = ch.arabic_name.trim();
            if canonical.is_empty() || !has_arabic(canonical) {
                continue;
            }
            push_rule(&mut rules, &mut seen, canonical, canonical, true, false);
            for alias in &ch.aliases {
                let alias_trimmed = alias.trim();
                if has_arabic(alias_trimmed) {
                    push_rule(&mut rules, &mut seen, alias_trimmed, canonical, true, false);
                }
            }
        }
    }

    // 2. Approved glossary entries.
    for g in glossary {
        if g.keep_original
            || g.gender
                .as_deref()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("forbidden"))
        {
            continue;
        }
        let canonical = g.target.trim();
        if canonical.is_empty() || !has_arabic(canonical) {
            continue;
        }
        let is_name = is_glossary_name_entry(g);
        if is_name {
            push_rule(&mut rules, &mut seen, canonical, canonical, true, false);
        } else {
            push_rule(&mut rules, &mut seen, canonical, canonical, false, true);
        }
        for alias in &g.aliases {
            let alias_trimmed = alias.trim();
            if has_arabic(alias_trimmed) {
                push_rule(&mut rules, &mut seen, alias_trimmed, canonical, is_name, false);
            }
        }
        for forbidden in &g.forbidden_alternatives {
            let forb_trimmed = forbidden.trim();
            if has_arabic(forb_trimmed) {
                push_rule(&mut rules, &mut seen, forb_trimmed, canonical, is_name, false);
            }
        }
    }

    // Sort longest-first by word count, then by character count.
    rules.sort_by(|a, b| {
        b.variant_keys
            .len()
            .cmp(&a.variant_keys.len())
            .then_with(|| b.variant_char_len.cmp(&a.variant_char_len))
    });
    rules
}

fn match_first_word(tok: &str, rule: &NormRule) -> Option<Option<char>> {
    let key = normalize_key_word(tok, rule.hamza_insensitive);
    if key == rule.variant_keys[0] {
        return Some(None);
    }

    // Try attached single-letter Arabic proclitic prefix on the first word,
    // only when the full token does not already equal the canonical target.
    let stripped_tok = strip_diacritics_and_tatweel(tok);
    let canonical_first = rule
        .canonical_words
        .first()
        .map(String::as_str)
        .unwrap_or(rule.canonical.as_str());
    if stripped_tok == strip_diacritics_and_tatweel(&rule.canonical)
        || stripped_tok == strip_diacritics_and_tatweel(canonical_first)
    {
        return None;
    }

    let mut chars = tok.chars();
    let first = chars.next()?;
    if !ARABIC_PROCLITICS.contains(&first) {
        return None;
    }
    let rest = chars.as_str();
    if rest.is_empty() {
        return None;
    }
    let rest_key = normalize_key_word(rest, rule.hamza_insensitive);
    if rest_key == rule.variant_keys[0] {
        return Some(Some(first));
    }
    None
}

fn normalize_plain_segment(segment: &str, rules: &[NormRule]) -> String {
    let spans = find_arabic_word_spans(segment);
    if spans.is_empty() {
        return segment.to_string();
    }

    let mut out = String::with_capacity(segment.len());
    let mut cursor = 0usize;
    let mut i = 0usize;

    while i < spans.len() {
        let mut matched: Option<(&NormRule, usize, Option<char>)> = None;

        for rule in rules {
            let k = rule.variant_keys.len();
            if i + k > spans.len() {
                continue;
            }
            // For multi-word rules, ensure only whitespace separates adjacent words.
            let mut sep_ok = true;
            for j in 0..(k - 1) {
                let between = &segment[spans[i + j].1..spans[i + j + 1].0];
                if between.is_empty() || !between.chars().all(char::is_whitespace) {
                    sep_ok = false;
                    break;
                }
            }
            if !sep_ok {
                continue;
            }

            let first_tok = &segment[spans[i].0..spans[i].1];
            let Some(prefix) = match_first_word(first_tok, rule) else {
                continue;
            };

            let mut rest_ok = true;
            for j in 1..k {
                let tok = &segment[spans[i + j].0..spans[i + j].1];
                let key = normalize_key_word(tok, rule.hamza_insensitive);
                if key != rule.variant_keys[j] {
                    rest_ok = false;
                    break;
                }
            }
            if rest_ok {
                if rule.only_when_has_tatweel
                    && !segment[spans[i].0..spans[i + k - 1].1].contains('\u{0640}')
                {
                    continue;
                }
                matched = Some((rule, k, prefix));
                break;
            }
        }

        if let Some((rule, k, prefix)) = matched {
            let match_start = spans[i].0;
            let match_end = spans[i + k - 1].1;
            let orig = &segment[match_start..match_end];
            out.push_str(&segment[cursor..match_start]);
            match prefix {
                Some(p) => {
                    out.push(p);
                    out.push_str(&rule.canonical);
                }
                None => {
                    // Preserve original only if it already equals canonical exactly.
                    if orig == rule.canonical {
                        out.push_str(orig);
                    } else {
                        out.push_str(&rule.canonical);
                    }
                }
            }
            cursor = match_end;
            i += k;
        } else {
            i += 1;
        }
    }

    out.push_str(&segment[cursor..]);
    out
}

/// Deterministically normalizes approved Arabic glossary and `SeriesBible` character terms
/// in translated text while preserving ASS override tags (`{...}`), `\N`/`\n`/`\h` escapes,
/// and non-Arabic or vector drawing cues.
pub fn normalize_glossary_terms(
    translated: &str,
    glossary: &[GlossaryEntry],
    series_bible: Option<&SeriesBible>,
) -> String {
    if translated.is_empty()
        || !has_arabic(translated)
        || subnova_subtitles::tag_guardian::is_vector_drawing_cue(translated)
    {
        return translated.to_string();
    }

    let rules = build_rules(glossary, series_bible);
    if rules.is_empty() {
        return translated.to_string();
    }

    let mut out = String::with_capacity(translated.len());
    for seg in split_ass_segments(translated) {
        match seg {
            Segment::Protected(raw) => out.push_str(raw),
            Segment::Plain(plain) => out.push_str(&normalize_plain_segment(plain, &rules)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::CharacterCard;

    fn make_name_entry(term: &str, target: &str, aliases: &[&str]) -> GlossaryEntry {
        GlossaryEntry {
            term: term.to_string(),
            target: target.to_string(),
            category: Some("character".to_string()),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    fn make_term_entry(
        term: &str,
        target: &str,
        aliases: &[&str],
        forbidden: &[&str],
    ) -> GlossaryEntry {
        GlossaryEntry {
            term: term.to_string(),
            target: target.to_string(),
            category: Some("term".to_string()),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            forbidden_alternatives: forbidden.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn normalizes_hamza_variants_for_names() {
        let glossary = vec![
            make_name_entry("Eren", "إيرين", &[]),
            make_name_entry("Armin", "أرمين", &[]),
        ];
        assert_eq!(
            normalize_glossary_terms("ايرين وأيرين وارمين", &glossary, None),
            "إيرين وإيرين وأرمين"
        );
    }

    #[test]
    fn normalizes_explicit_alias_variants() {
        let glossary = vec![make_name_entry("Eren", "إيرين", &["إرين"])];
        assert_eq!(
            normalize_glossary_terms("قال إرين ذلك.", &glossary, None),
            "قال إيرين ذلك."
        );
    }

    #[test]
    fn preserves_arabic_proclitic_prefixes() {
        let glossary = vec![
            make_name_entry("Eren", "إيرين", &["إرين"]),
            make_name_entry("Armin", "أرمين", &[]),
        ];
        assert_eq!(
            normalize_glossary_terms("وإرين وايرين لارمين بايرين", &glossary, None),
            "وإيرين وإيرين لأرمين بإيرين"
        );
    }

    #[test]
    fn preserves_ass_tags_and_line_breaks() {
        let glossary = vec![make_name_entry("Eren", "إيرين", &["إرين"])];
        let input = r"{\i1}وايرين{\i0}\Nإرين";
        assert_eq!(
            normalize_glossary_terms(input, &glossary, None),
            r"{\i1}وإيرين{\i0}\Nإيرين"
        );
    }

    #[test]
    fn skips_vector_drawing_cues() {
        let glossary = vec![make_name_entry("Eren", "إيرين", &["إرين"])];
        let input = r"{\p1}m 0 0 l 100 0 100 100 0 100{\p0} ايرين";
        assert_eq!(normalize_glossary_terms(input, &glossary, None), input);
    }

    #[test]
    fn respects_whole_word_boundaries_no_substring_corruption() {
        let glossary = vec![make_name_entry("Eren", "إيرين", &["إرين"])];
        assert_eq!(
            normalize_glossary_terms("سيرين و إيرينان في الغابة", &glossary, None),
            "سيرين و إيرينان في الغابة"
        );
    }

    #[test]
    fn leaves_non_glossary_names_untouched() {
        let glossary = vec![make_name_entry("Eren", "إيرين", &[])];
        assert_eq!(
            normalize_glossary_terms("ذهب ليفي وهاينز مع ايرين", &glossary, None),
            "ذهب ليفي وهاينز مع إيرين"
        );
    }

    #[test]
    fn non_name_entries_are_exact_not_hamza_insensitive() {
        let glossary = vec![make_term_entry("Organization", "إدارة", &["ادارة خاصة"], &[])];
        assert_eq!(
            normalize_glossary_terms("ادارة وإدارة خاصة", &glossary, None),
            "ادارة وإدارة خاصة"
        );
        assert_eq!(
            normalize_glossary_terms("ادارة خاصة هنا", &glossary, None),
            "إدارة هنا"
        );
    }

    #[test]
    fn uses_series_bible_characters_with_hamza_folding() {
        let bible = SeriesBible {
            id: "sb-1".to_string(),
            title: "Test Show".to_string(),
            arabic_title: String::new(),
            description: String::new(),
            world_notes: String::new(),
            default_formality: "casual".to_string(),
            characters: vec![CharacterCard {
                id: "c-1".to_string(),
                bible_id: "sb-1".to_string(),
                name: "Armin".to_string(),
                arabic_name: "أرمين".to_string(),
                aliases: vec!["آرمين".to_string()],
                gender: "male".to_string(),
                pronoun_lock: String::new(),
                speech_register: "casual".to_string(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: true,
                created_at: 0.0,
                updated_at: 0.0,
            }],
            created_at: 0.0,
            updated_at: 0.0,
        };
        assert_eq!(
            normalize_glossary_terms("قال آرمين لارمين", &[], Some(&bible)),
            "قال أرمين لأرمين"
        );
    }

    #[test]
    fn folds_intraword_tatweel_for_names_and_non_name_terms() {
        let glossary = vec![
            make_name_entry("Mikasa", "ميكاسا", &[]),
            make_term_entry("Organization", "إدارة", &[], &[]),
        ];
        assert_eq!(
            normalize_glossary_terms("ميـكاسا", &glossary, None),
            "ميكاسا"
        );
        assert_eq!(
            normalize_glossary_terms("وميـكاسا", &glossary, None),
            "وميكاسا"
        );
        assert_eq!(
            normalize_glossary_terms(r"{\i1}ميـكاسا{\i0}", &glossary, None),
            r"{\i1}ميكاسا{\i0}"
        );
        assert_eq!(
            normalize_glossary_terms("إداـرة", &glossary, None),
            "إدارة"
        );
        assert_eq!(
            normalize_glossary_terms("بـ \"كلمة\"", &glossary, None),
            "بـ \"كلمة\""
        );
    }

    #[test]
    fn normalizes_approved_research_variants_with_proclitics_and_ass_tags() {
        let glossary = vec![
            make_name_entry("Ilan", "إيلان", &["ايلان", "إلان"]),
            make_name_entry("Kael", "كايل", &["كيل"]),
        ];
        let input = r"قال إلان وكيل و{\i1}ايلان{\i0}\Nلبيل";
        assert_eq!(
            normalize_glossary_terms(input, &glossary, None),
            r"قال إيلان وكايل و{\i1}إيلان{\i0}\Nلبيل"
        );
        let drawing = r"{\p1}m 0 0 l 10 10 إلان{\p0}";
        assert_eq!(normalize_glossary_terms(drawing, &glossary, None), drawing);
    }

    #[test]
    fn rejects_fuzzy_replacement_on_unapproved_near_miss_words() {
        let glossary = vec![
            make_name_entry("Ilan", "إيلان", &["إلان"]),
            make_name_entry("Kael", "كايل", &["كيل"]),
        ];
        let near_misses = "كول وكابل وكايلون وإيلون وبيلان وإيلانة";
        assert_eq!(
            normalize_glossary_terms(near_misses, &glossary, None),
            near_misses
        );
    }

    #[test]
    fn compiled_work_character_aliases_normalize_deterministically() {
        use subnova_core::{
            compile_work_context, CharacterGender, CharacterRole, EntryOrigin, MediaWorkType,
            SpeechFormality, WorkArchiveItem, WorkCharacter,
        };
        let work = WorkArchiveItem {
            id: "w-t4".to_string(),
            canonical_title: "Synthetic".to_string(),
            arabic_title: "تجريبي".to_string(),
            media_type: MediaWorkType::Anime,
            aliases: vec![],
            synopsis: String::new(),
            world_rules: String::new(),
            default_style_preset: None,
            cover_url: String::new(),
            sources: vec![],
            origin: EntryOrigin::Internet,
            characters: vec![WorkCharacter {
                id: "ch-1".to_string(),
                work_id: "w-t4".to_string(),
                source_name: "Kael".to_string(),
                arabic_name: "كايل".to_string(),
                aliases: vec!["كيل".to_string()],
                gender: CharacterGender::Male,
                role: CharacterRole::Main,
                is_pinned: false,
                personality: String::new(),
                speech_style: String::new(),
                formality: SpeechFormality::Formal,
                address_rules: String::new(),
                relationships: vec![],
                catchphrases: vec![],
                notes: String::new(),
                origin: EntryOrigin::Internet,
                is_locked: false,
                created_at: 0.0,
                updated_at: 0.0,
            }],
            terms: vec![],
            created_at: 0.0,
            updated_at: 0.0,
            last_researched_at: None,
        };
        let compiled = compile_work_context(&work, &[]);
        assert_eq!(
            normalize_glossary_terms("كيل وكول", &compiled.glossary, None),
            "كايل وكول"
        );
    }
}
