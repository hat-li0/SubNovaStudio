use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use subnova_core::{static_regex, GlossaryEntry, SeriesBible, StylePreset, SubtitleCue};
use subnova_subtitles::formatting::{
    anchor_arabic_bidi, extract_clean_dialogue, restore_formatting_for_lang, FormatMetadata,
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
    ActorPrefixLeak,
    MissingApprovedName,
    SlashAlternative,
    GenderMismatch,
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
            Self::ActorPrefixLeak => "actor_prefix_leak",
            Self::MissingApprovedName => "missing_approved_name",
            Self::SlashAlternative => "slash_alternative",
            Self::GenderMismatch => "gender_mismatch",
        }
    }
}

const COLLOQUIAL_DIALECT_TOKENS: [&str; 15] = [
    "ليش", "شو", "إيش", "ايش", "عشان", "علشان", "هيك", "وش",
    "خلينا", "هون", "لسه", "يلا", "اللي", "تسوي", "سيبوا",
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

fn leading_arrow_prefix_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"^\s*\(\s*(?:(?:->|→|<-|←)[^)\n]{0,80}|[^)\n]{1,60}(?:->|→)[^)\n]{0,60})\)\s*[:：\-]?\s*",
    )
}

fn leading_ar_addressee_prefix_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"^\s*\(\s*(?:إلى|الى)\s+[^)\n]{1,80}\)\s*[:：\-]?\s*")
}

fn leading_standalone_gender_paren_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?i)^\s*\(\s*\[(?:ذكر|مذكر|أنثى|انثى|مؤنث|مؤنّث|جمع|male|female|plural)\]\s*\)\s*",
    )
}

fn leading_name_gender_colon_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?i)^[^(\n:]{1,40}\[(?:ذكر|مذكر|أنثى|انثى|مؤنث|مؤنّث|جمع|male|female|plural)(?:\|[^\]]*)?\]\s*[:：]\s*",
    )
}

fn bracketed_gender_tag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"(?i)\[(?:ذكر|مذكر|أنثى|انثى|مؤنث|مؤنّث|جمع|male|female|plural)\]",
    )
}

fn paren_arrow_detect_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"\(\s*(?:->|→|<-|←)|\([^)\n]{0,80}(?:->|→)[^)\n]{0,80}\)",
    )
}

fn leading_ar_addressee_detect_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"^\(\s*(?:إلى|الى)\s+[^)\n]{1,80}\)")
}

fn multi_space_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"[ \t]{2,}")
}

fn strip_leaked_gender_tags_inline(text: &str, src_lower: &str) -> String {
    let Some(re) = bracketed_gender_tag_re() else {
        return text.to_string();
    };
    let mut removed = false;
    let out = re.replace_all(text, |caps: &regex::Captures<'_>| {
        let matched = caps.get(0).map(|m| m.as_str()).unwrap_or("");
        if !matched.is_empty() && src_lower.contains(&matched.to_lowercase()) {
            matched.to_string()
        } else {
            removed = true;
            " ".to_string()
        }
    });
    if !removed {
        return text.to_string();
    }
    let collapsed = multi_space_re()
        .map(|sre| sre.replace_all(&out, " ").into_owned())
        .unwrap_or_else(|| out.into_owned());
    collapsed
}

fn normalize_actor_name_key(name: &str) -> String {
    let trimmed = name.trim();
    let base = if let Some(without_close) = trimmed.strip_suffix(']') {
        if let Some(open_idx) = without_close.rfind('[') {
            without_close[..open_idx].trim()
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    base.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|&c| {
                    c != '\u{0640}' && !('\u{064B}'..='\u{065F}').contains(&c) && c != '\u{0670}'
                })
                .map(fold_hamza_char)
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn push_known_actor_variants(out: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let norm = normalize_actor_name_key(trimmed);
    if norm.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return;
    }
    out.push(norm.clone());
    let mut parts = norm.split_whitespace();
    if let (Some(first), Some(_second)) = (parts.next(), parts.next()) {
        if first.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
            out.push(first.to_string());
        }
    }
}

/// Collects known actor names (Latin and Arabic) from the active cue, approved glossary
/// character entries, optional `SeriesBible`, and optional diarization `speaker_map`.
pub fn collect_known_actor_names(
    cue: Option<&SubtitleCue>,
    glossary: &[GlossaryEntry],
    series_bible: Option<&SeriesBible>,
    speaker_map: Option<&HashMap<String, String>>,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(c) = cue {
        if let Some(s) = c.speaker.as_deref() {
            push_known_actor_variants(&mut out, s);
        }
        if let Some(s) = c.classified_speaker.as_deref() {
            push_known_actor_variants(&mut out, s);
        }
        if let Some(a) = c.addressee.as_deref() {
            push_known_actor_variants(&mut out, a);
        }
    }
    for g in glossary {
        if is_forbidden_label(g.gender.as_deref()) || is_forbidden_label(g.category.as_deref()) {
            continue;
        }
        if !crate::glossary_normalizer::is_glossary_name_entry(g) {
            continue;
        }
        push_known_actor_variants(&mut out, &g.term);
        push_known_actor_variants(&mut out, &g.target);
        for alias in &g.aliases {
            push_known_actor_variants(&mut out, alias);
        }
    }
    if let Some(sb) = series_bible {
        for ch in &sb.characters {
            push_known_actor_variants(&mut out, &ch.name);
            push_known_actor_variants(&mut out, &ch.arabic_name);
            for alias in &ch.aliases {
                push_known_actor_variants(&mut out, alias);
            }
        }
    }
    if let Some(sm) = speaker_map {
        for v in sm.values() {
            push_known_actor_variants(&mut out, v);
        }
    }
    out.sort();
    out.dedup();
    out
}

fn build_known_actor_key_set(known_actors: &[String]) -> HashSet<String> {
    let mut set = HashSet::new();
    for raw in known_actors {
        let mut variants = Vec::new();
        push_known_actor_variants(&mut variants, raw);
        for v in variants {
            set.insert(v);
        }
    }
    set
}

fn extract_plain_colon_prefix(visible: &str) -> Option<(&str, &str)> {
    let (colon_idx, colon_len) = visible
        .char_indices()
        .find(|&(_, c)| c == ':' || c == '：')
        .map(|(i, c)| (i, c.len_utf8()))?;
    let prefix = visible[..colon_idx].trim();
    let after = visible[colon_idx + colon_len..].trim_start();
    if prefix.is_empty() || after.is_empty() {
        return None;
    }
    if prefix.chars().any(char::is_numeric) {
        return None;
    }
    if prefix.chars().any(|c| {
        matches!(
            c,
            '.' | '!'
                | '?'
                | '؟'
                | ','
                | '،'
                | ';'
                | '؛'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '"'
                | '«'
                | '»'
                | '/'
                | '／'
                | '\\'
                | '—'
                | '–'
                | '…'
                | '\n'
                | '\r'
        )
    }) {
        return None;
    }
    if prefix.split_whitespace().next().is_none() {
        return None;
    }
    Some((prefix, after))
}

fn is_real_arabic_colon_introducer(prefix: &str) -> bool {
    let norm = normalize_actor_name_key(prefix);
    let words: Vec<&str> = norm.split_whitespace().collect();
    if words.is_empty() || words.len() > 2 {
        return false;
    }

    const SINGLE_WORD_INTRODUCERS: &[&str] = &[
        "قال", "قالت", "قالا", "قالوا", "قلن", "يقول", "تقول", "اقول", "نقول", "قل", "قولي",
        "سال", "سالت", "يسال", "تسال", "اجاب", "اجابت", "يجيب", "تجيب", "رد", "ردت",
        "صرخ", "صرخت", "همس", "همست", "هتف", "هتفت", "صاح", "صاحت", "تمتم", "تمتمت",
        "اضاف", "اضافت", "تابع", "تابعت", "اردف", "اردفت", "ملاحظة", "تحذير", "تنبيه",
        "تذكير", "نصيحة", "رسالة", "خبر", "اعلان", "ملخص", "خلاصة", "الخلاصة", "نتيجة",
        "النتيجة", "سبب", "السبب", "سؤال", "السؤال", "جواب", "الجواب", "اجابة", "الاجابة",
        "حقيقة", "الحقيقة", "مشكلة", "المشكلة", "حل", "الحل", "هدف", "الهدف", "شرط",
        "الشرط", "قاعدة", "القاعدة", "خطة", "الخطة", "مثال", "مثلا", "المعنى", "يعني",
        "اقصد", "بمعنى", "اولا", "ثانيا", "ثالثا", "اخيرا", "باختصار", "ببساطة", "بصراحة",
        "تحديدا", "خصوصا", "عموما", "اسمع", "اسمعي", "اسمعوا", "انظر", "انظري", "انظروا",
        "تذكر", "تذكري", "تذكروا", "انتظر", "انتظري", "انتظروا", "توقف", "توقفي", "توقفوا",
        "حسنا", "اذن", "اذا", "لذلك", "الوقت", "الساعة", "المكان", "الموقع", "التاريخ",
        "اليوم", "الحالة", "المهمة", "الامر", "القرار", "الوعد", "العنوان", "الاسم",
        "الفصل", "الحلقة", "المشهد", "الجزء", "القسم", "البند", "النقطة", "المطلوب",
        "توضيح", "تفسير", "دليل", "برهان", "شعار", "حكمة", "مثل",
    ];
    const REPORTING_VERBS: &[&str] = &[
        "قال", "قالت", "قالوا", "يقول", "تقول", "اقول", "نقول", "سال", "سالت", "اجاب",
        "اجابت", "رد", "ردت", "صرخ", "صرخت", "همس", "همست", "هتف", "هتفت", "صاح", "صاحت",
        "تمتم", "تمتمت", "اضاف", "اضافت", "اردف", "اردفت",
    ];
    const LABEL_FIRST_WORDS: &[&str] = &[
        "القاعدة", "السبب", "المشكلة", "السؤال", "الجواب", "النقطة", "الخطوة", "الدرس",
        "الفصل", "الحلقة", "المشهد", "اليوم", "الجزء", "الشرط", "الامر", "الحل", "الهدف",
        "النتيجة", "الخطة", "المهمة", "تحذير", "ملاحظة", "تنبيه", "الخلاصة",
    ];

    let first = words[0];
    let first_unpref = first
        .strip_prefix('و')
        .or_else(|| first.strip_prefix('ف'))
        .unwrap_or(first);

    if words.len() == 1 {
        return SINGLE_WORD_INTRODUCERS.contains(&first)
            || SINGLE_WORD_INTRODUCERS.contains(&first_unpref);
    }

    REPORTING_VERBS.contains(&first)
        || REPORTING_VERBS.contains(&first_unpref)
        || LABEL_FIRST_WORDS.contains(&first)
}

fn strip_leading_actor_prefixes_from_segment(
    visible: &str,
    src_lower: &str,
    src_has_arrow: bool,
    src_has_paren: bool,
    src_has_colon: bool,
    known_actor_keys: &HashSet<String>,
) -> String {
    let mut cur = visible.to_string();
    for _ in 0..3 {
        let before = cur.clone();
        if !src_has_arrow {
            if let Some(re) = leading_arrow_prefix_re() {
                if let Some(m) = re.find(&cur) {
                    cur = cur[m.end()..].to_string();
                }
            }
        }
        if let Some(re) = leading_ar_addressee_prefix_re() {
            if let Some(m) = re.find(&cur) {
                let prefix = m.as_str();
                let has_gender_tag =
                    bracketed_gender_tag_re().is_some_and(|gre| gre.is_match(prefix));
                if !src_has_paren || has_gender_tag {
                    cur = cur[m.end()..].to_string();
                }
            }
        }
        if let Some(re) = leading_standalone_gender_paren_re() {
            if let Some(m) = re.find(&cur) {
                let matched_lower = m.as_str().trim().to_lowercase();
                if let Some(gre) = bracketed_gender_tag_re() {
                    let tag_in_src = gre
                        .find(&matched_lower)
                        .is_some_and(|tm| src_lower.contains(tm.as_str()));
                    if !tag_in_src {
                        cur = cur[m.end()..].to_string();
                    }
                }
            }
        }
        if let Some(re) = leading_name_gender_colon_re() {
            if let Some(m) = re.find(&cur) {
                let matched_lower = m.as_str().trim().to_lowercase();
                if !src_lower.contains(&matched_lower) {
                    cur = cur[m.end()..].to_string();
                }
            }
        }
        if !src_has_colon && !known_actor_keys.is_empty() {
            if let Some((prefix, after)) = extract_plain_colon_prefix(&cur) {
                let word_count = prefix.split_whitespace().count();
                if (1..=3).contains(&word_count) {
                    let key = normalize_actor_name_key(prefix);
                    if known_actor_keys.contains(&key) {
                        cur = after.to_string();
                    }
                }
            }
        }
        if cur == before {
            break;
        }
    }
    cur
}

fn sanitize_line_segment_preserving_ass_tags(
    segment: &str,
    src_lower: &str,
    src_has_arrow: bool,
    src_has_paren: bool,
    src_has_colon: bool,
    known_actor_keys: &HashSet<String>,
) -> String {
    let mut tokens: Vec<(bool, String)> = Vec::new(); // (is_tag, slice)
    if let Some(re) = ass_tag_re() {
        let mut last = 0usize;
        for m in re.find_iter(segment) {
            if m.start() > last {
                tokens.push((false, segment[last..m.start()].to_string()));
            }
            tokens.push((true, m.as_str().to_string()));
            last = m.end();
        }
        if last < segment.len() {
            tokens.push((false, segment[last..].to_string()));
        }
    } else {
        tokens.push((false, segment.to_string()));
    }

    let last_non_empty_text_idx = tokens
        .iter()
        .rposition(|(is_tag, chunk)| !*is_tag && !chunk.is_empty());
    let mut did_leading_strip = false;
    let mut out = String::with_capacity(segment.len());
    for (idx, (is_tag, chunk)) in tokens.into_iter().enumerate() {
        if is_tag {
            out.push_str(&chunk);
            continue;
        }
        let mut text = chunk;
        if !did_leading_strip
            && !text
                .trim_matches(|c: char| c.is_whitespace() || c == '\u{200F}')
                .is_empty()
        {
            let after_rlm = text.trim_start_matches('\u{200F}');
            let leading_rlm = &text[..text.len() - after_rlm.len()];
            let trimmed = after_rlm.trim_start();
            let (effective_rlm, candidate) = if leading_rlm.is_empty() {
                let after_inner_rlm = trimmed.trim_start_matches('\u{200F}');
                let inner_rlm = &trimmed[..trimmed.len() - after_inner_rlm.len()];
                (inner_rlm, after_inner_rlm.trim_start())
            } else {
                (leading_rlm, trimmed)
            };
            let stripped = strip_leading_actor_prefixes_from_segment(
                candidate,
                src_lower,
                src_has_arrow,
                src_has_paren,
                src_has_colon,
                known_actor_keys,
            );
            did_leading_strip = true;
            if stripped != candidate {
                let updated = format!("{effective_rlm}{}", stripped.trim_start());
                text = updated;
            }
        }
        let cleaned = strip_leaked_gender_tags_inline(&text, src_lower);
        let final_chunk = if cleaned != text {
            let t = if out.is_empty() || out.ends_with('}') {
                cleaned.trim_start_matches(' ')
            } else {
                cleaned.as_str()
            };
            if last_non_empty_text_idx.is_some_and(|last| idx >= last) {
                t.trim_end_matches(' ').to_string()
            } else {
                t.to_string()
            }
        } else {
            cleaned
        };
        out.push_str(&final_chunk);
    }
    out
}

/// Deterministically strips leaked speaker/addressee/gender prompt prefixes from model output
/// while preserving ASS `{...}` override tags, `\N`/`\n` line breaks, vector drawings, and
/// legitimate source parentheticals (e.g. `(laughing)` -> `(ضاحكاً)`).
pub fn strip_leaked_actor_prefixes(translated: &str, source_text: &str) -> String {
    strip_leaked_actor_prefixes_with_actors(translated, source_text, &[])
}

/// Like [`strip_leaked_actor_prefixes`], and additionally strips a plain leading `Name:`
/// prefix when `Name` matches a known actor and `source_text` has no colon.
/// Unknown leading `Word:` prefixes are never deleted.
pub fn strip_leaked_actor_prefixes_with_actors(
    translated: &str,
    source_text: &str,
    known_actors: &[String],
) -> String {
    if translated.is_empty()
        || subnova_subtitles::tag_guardian::is_vector_drawing_cue(translated)
    {
        return translated.to_string();
    }

    let (clean_src, _) = extract_clean_dialogue(source_text);
    let src_lower = clean_src.to_lowercase();
    let src_has_arrow = clean_src.contains("->") || clean_src.contains('→');
    let src_has_paren = clean_src.contains('(');
    let src_has_colon = clean_src.contains(':') || clean_src.contains('：');
    let known_actor_keys = build_known_actor_key_set(known_actors);

    let mut out = String::with_capacity(translated.len());
    let mut rest = translated;
    while !rest.is_empty() {
        let next_cap_n = rest.find("\\N");
        let next_low_n = rest.find("\\n");
        let next_nl = rest.find('\n');
        let sep_pos = [
            next_cap_n.map(|i| (i, "\\N")),
            next_low_n.map(|i| (i, "\\n")),
            next_nl.map(|i| (i, "\n")),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(i, _)| *i);

        if let Some((idx, sep)) = sep_pos {
            let seg = &rest[..idx];
            out.push_str(&sanitize_line_segment_preserving_ass_tags(
                seg,
                &src_lower,
                src_has_arrow,
                src_has_paren,
                src_has_colon,
                &known_actor_keys,
            ));
            out.push_str(sep);
            rest = &rest[idx + sep.len()..];
        } else {
            out.push_str(&sanitize_line_segment_preserving_ass_tags(
                rest,
                &src_lower,
                src_has_arrow,
                src_has_paren,
                src_has_colon,
                &known_actor_keys,
            ));
            break;
        }
    }

    out
}

/// Returns `true` if `translated_text` contains leaked speaker/addressee/gender markers
/// or a suspicious leading 1-2 word `Name:` prefix when `source_text` contains no colon.
pub fn has_leaked_actor_prefix(source_text: &str, translated_text: &str) -> bool {
    let (clean_src, _) = extract_clean_dialogue(source_text);
    let src_lower = clean_src.to_lowercase();
    let src_has_arrow = clean_src.contains("->") || clean_src.contains('→');
    let src_has_paren = clean_src.contains('(');
    let src_has_colon = clean_src.contains(':') || clean_src.contains('：');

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

    if clean_tgt.is_empty() {
        return false;
    }

    if !src_has_arrow && paren_arrow_detect_re().is_some_and(|re| re.is_match(&clean_tgt)) {
        return true;
    }

    if let Some(re) = bracketed_gender_tag_re() {
        for m in re.find_iter(&clean_tgt) {
            if !src_lower.contains(&m.as_str().to_lowercase()) {
                return true;
            }
        }
    }

    let normalized_breaks = stripped
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ")
        .replace('\u{200F}', "");

    if !src_has_paren {
        if let Some(re) = leading_ar_addressee_detect_re() {
            if normalized_breaks
                .split('\n')
                .map(str::trim)
                .filter(|seg| !seg.is_empty())
                .any(|seg| re.is_match(seg))
            {
                return true;
            }
        }
    }

    if !src_has_colon {
        for seg in normalized_breaks
            .split('\n')
            .map(str::trim)
            .filter(|seg| !seg.is_empty())
        {
            if let Some((prefix, _after)) = extract_plain_colon_prefix(seg) {
                let words: Vec<&str> = prefix.split_whitespace().collect();
                if (1..=2).contains(&words.len())
                    && prefix.chars().count() <= 32
                    && words
                        .iter()
                        .all(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
                    && !is_real_arabic_colon_introducer(prefix)
                {
                    return true;
                }
            }
        }
    }

    false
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

fn arabic_slash_alternative_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    // Matches Arabic slash alternatives such as «توقف/توقفي», «أنت/أنتِ», «مستعد/ة»,
    // «مستعد/ـة», or «توقف / توقفي» without matching numeric fractions or dates.
    static_regex(
        &RE,
        r"[\u{0621}-\u{063A}\u{0641}-\u{064A}\u{0671}][\u{0640}\u{064B}-\u{065F}\u{0670}]*\s*[/／]\s*[\-\u{0640}]*[\u{0621}-\u{063A}\u{0641}-\u{064A}\u{0671}]",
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

fn fold_hamza_char(c: char) -> char {
    match c {
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        other => other,
    }
}

fn normalize_arabic_word_folded(word: &str) -> String {
    word.chars()
        .filter(|&c| {
            c != '\u{0640}' && !('\u{064B}'..='\u{065F}').contains(&c) && c != '\u{0670}'
        })
        .map(fold_hamza_char)
        .collect()
}

fn extract_normalized_arabic_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if is_arabic_letter_or_mark(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(st) = start.take() {
            let norm = normalize_arabic_word_folded(&text[st..idx]);
            if !norm.is_empty() {
                words.push(norm);
            }
        }
    }
    if let Some(st) = start {
        let norm = normalize_arabic_word_folded(&text[st..]);
        if !norm.is_empty() {
            words.push(norm);
        }
    }
    words
}

fn source_contains_whole_name(src_lower: &str, candidate: &str) -> bool {
    let needle = candidate.trim().to_lowercase();
    if needle.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return false;
    }
    let mut search_from = 0usize;
    while let Some(rel) = src_lower[search_from..].find(&needle) {
        let start = search_from + rel;
        let end = start + needle.len();
        let before_ok = src_lower[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = src_lower[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        let step = src_lower[start..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        search_from = start + step;
    }
    false
}

fn arabic_first_word_matches(word: &str, target_first: &str) -> bool {
    if word == target_first {
        return true;
    }
    const PROCLITICS: [&str; 11] = [
        "وال", "بال", "كال", "فال", "لل", "ال", "و", "ف", "ب", "ل", "ك",
    ];
    for prefix in PROCLITICS {
        if let Some(rest) = word.strip_prefix(prefix) {
            if rest == target_first {
                return true;
            }
        }
    }
    false
}

fn arabic_words_contain_phrase(tgt_words: &[String], phrase_words: &[String]) -> bool {
    if phrase_words.is_empty() || tgt_words.len() < phrase_words.len() {
        return false;
    }
    let last_start = tgt_words.len() - phrase_words.len();
    for i in 0..=last_start {
        if !arabic_first_word_matches(&tgt_words[i], &phrase_words[0]) {
            continue;
        }
        if phrase_words[1..]
            .iter()
            .enumerate()
            .all(|(k, pw)| tgt_words[i + 1 + k] == *pw)
        {
            return true;
        }
    }
    false
}

/// Returns `true` when `translated_text` contains an explicit Arabic 2nd- or 3rd-person
/// pronoun (independent, prepositional/particle-attached, or verb/noun-attached),
/// allowing natural pronoun-only renderings to pass after an isolated retry for
/// `MissingApprovedName`.
pub fn is_pronoun_only_arabic_rendering(translated_text: &str) -> bool {
    let stripped = ass_tag_re()
        .map(|re| re.replace_all(translated_text, "").into_owned())
        .unwrap_or_else(|| translated_text.to_string());
    let clean = stripped
        .replace("\\N", " ")
        .replace("\\n", " ")
        .replace("\\h", " ")
        .replace('\u{200F}', "");
    let words = extract_normalized_arabic_words(&clean);

    const INDEPENDENT_PRONOUNS: [&str; 9] = [
        "هو", "هي", "هما", "هم", "هن", "انت", "انتما", "انتم", "انتن",
    ];
    const PARTICLE_STEMS: [&str; 27] = [
        "ل", "ب", "في", "من", "عن", "علي", "الي", "مع", "عند", "ان", "لكن", "كان",
        "لعل", "ايا", "لدي", "سوا", "دون", "بين", "امام", "خلف", "فوق", "تحت",
        "حول", "ضد", "نحو", "وراء", "تجاه",
    ];
    const ATTACHED_SUFFIXES: [&str; 9] = [
        "هما", "كما", "ها", "هم", "هن", "كم", "كن", "ه", "ك",
    ];
    const NON_PRONOUN_WORDS: &[&str] = &[
        "الله", "بالله", "تالله", "والله", "لله", "اله", "وجه", "توجيه", "اتجاه",
        "يتجه", "اتجه", "متجه", "انتبه", "ينتبه", "تنبه", "منبه", "شبه", "يشبه",
        "تشبه", "متشابه", "مشابه", "مشتبه", "مياه", "شفاه", "فواكه", "مكروه",
        "مشبوه", "تافه", "فقه", "نبيه", "نزيه", "وجيه", "كريه", "بديه", "رفاه",
        "هذه", "وهذه", "فهذه", "ذلك", "كذلك", "لذلك", "ولذلك", "تلك", "وتلك",
        "فتلك", "ذاك", "هناك", "وهناك", "فهناك", "هنالك", "اولئك", "ملك", "يملك",
        "تملك", "نملك", "املك", "مالك", "ملاك", "سمك", "اسماك", "ترك", "يترك",
        "تترك", "نترك", "اترك", "حرك", "يحرك", "تحرك", "يتحرك", "شرك", "يشرك",
        "مشرك", "ادرك", "يدرك", "تدرك", "ندرك", "اشترك", "يشترك", "مشترك", "مبارك",
        "هالك", "سالك", "سلك", "يسلك", "مسلك", "شك", "يشك", "تشك", "نشك", "اشك",
        "ضحك", "يضحك", "تضحك", "نضحك", "اضحك", "امسك", "يمسك", "تمسك", "نمسك",
        "شبك", "اشتبك", "برك", "تبارك", "بارك", "شريك", "مهم", "اهم", "فهم",
        "وهم", "سهم", "متهم", "تفهم", "استفهم", "درهم", "مرهم", "ملهم", "حكم",
        "يحكم", "احكم", "تحكم", "محكم", "لكن", "ولكن", "ممكن", "امكن",
        "يمكن", "سكن", "يسكن", "اسكن", "مسكن", "ركن", "تمكن", "يتمكن", "تكن",
        "اكن", "يكن", "نكن", "اماكن", "ساكن", "داكن", "مهن", "ذهن", "رهن",
        "دهن", "صحن", "وهن", "راهن",
    ];

    for word in &words {
        if NON_PRONOUN_WORDS.contains(&word.as_str()) {
            continue;
        }
        let unprefixed = word
            .strip_prefix('و')
            .or_else(|| word.strip_prefix('ف'))
            .unwrap_or(word.as_str());
        if NON_PRONOUN_WORDS.contains(&unprefixed) {
            continue;
        }

        if INDEPENDENT_PRONOUNS.contains(&word.as_str())
            || INDEPENDENT_PRONOUNS.contains(&unprefixed)
        {
            return true;
        }

        for candidate in [word.as_str(), unprefixed] {
            for stem in PARTICLE_STEMS {
                if let Some(rest) = candidate.strip_prefix(stem) {
                    if ATTACHED_SUFFIXES.contains(&rest) {
                        return true;
                    }
                }
            }
        }

        if word.starts_with("ال") {
            continue;
        }

        for suffix in ATTACHED_SUFFIXES {
            if let Some(stem) = word.strip_suffix(suffix) {
                if stem.chars().count() >= 2 {
                    return true;
                }
            }
        }
    }

    false
}

/// Returns `true` when `translated_text` contains an Arabic slash alternative such as
/// «توقف/توقفي» while `source_text` itself contains no slash.
pub fn has_slash_alternative(
    source_text: &str,
    translated_text: &str,
    glossary: &[GlossaryEntry],
) -> bool {
    let (clean_src, _) = extract_clean_dialogue(source_text);
    if clean_src.contains('/') || clean_src.contains('／') {
        return false;
    }

    let stripped = ass_tag_re()
        .map(|re| re.replace_all(translated_text, "").into_owned())
        .unwrap_or_else(|| translated_text.to_string());
    let clean_tgt = stripped
        .replace("\\N", " ")
        .replace("\\n", " ")
        .replace("\\h", " ")
        .replace('\u{200F}', "");

    let Some(re) = arabic_slash_alternative_re() else {
        return false;
    };
    for m in re.find_iter(&clean_tgt) {
        let matched = m.as_str();
        let exempted = glossary.iter().any(|g| {
            !is_forbidden_label(g.gender.as_deref())
                && !is_forbidden_label(g.category.as_deref())
                && g.target.contains(matched)
        });
        if !exempted {
            return true;
        }
    }
    false
}

fn has_missing_approved_name(
    clean_src: &str,
    clean_tgt: &str,
    glossary: &[GlossaryEntry],
    allow_pronoun_only: bool,
) -> bool {
    if glossary.is_empty() {
        return false;
    }
    let src_lower = clean_src.to_lowercase();
    let tgt_words = extract_normalized_arabic_words(clean_tgt);

    for g in glossary {
        if g.keep_original
            || is_forbidden_label(g.gender.as_deref())
            || is_forbidden_label(g.category.as_deref())
            || !crate::glossary_normalizer::is_glossary_name_entry(g)
        {
            continue;
        }
        let target_trimmed = g.target.trim();
        if target_trimmed.is_empty() || !has_arabic(target_trimmed) {
            continue;
        }

        let source_matched = (!has_arabic(g.term.trim())
            && source_contains_whole_name(&src_lower, g.term.trim()))
            || g.aliases
                .iter()
                .any(|a| !has_arabic(a.trim()) && source_contains_whole_name(&src_lower, a.trim()));
        if !source_matched {
            continue;
        }

        let mut approved_forms: Vec<Vec<String>> = Vec::new();
        let target_words = extract_normalized_arabic_words(target_trimmed);
        if !target_words.is_empty() {
            approved_forms.push(target_words);
        }
        for alias in &g.aliases {
            let alias_trimmed = alias.trim();
            if has_arabic(alias_trimmed) {
                let alias_words = extract_normalized_arabic_words(alias_trimmed);
                if !alias_words.is_empty() {
                    approved_forms.push(alias_words);
                }
            }
        }
        if approved_forms.is_empty() {
            continue;
        }

        let present = approved_forms
            .iter()
            .any(|phrase| arabic_words_contain_phrase(&tgt_words, phrase));
        if !present {
            if allow_pronoun_only && is_pronoun_only_arabic_rendering(clean_tgt) {
                continue;
            }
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
    detect_untranslated_reason_with_options(
        source_text,
        translated_text,
        target_lang,
        glossary,
        false,
        false,
    )
}

pub fn detect_untranslated_reason_with_dialect(
    source_text: &str,
    translated_text: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
    allow_colloquial_dialect: bool,
) -> Option<UntranslatedReason> {
    detect_untranslated_reason_with_options(
        source_text,
        translated_text,
        target_lang,
        glossary,
        allow_colloquial_dialect,
        false,
    )
}

pub fn detect_untranslated_reason_with_options(
    source_text: &str,
    translated_text: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
    allow_colloquial_dialect: bool,
    allow_pronoun_only_for_missing_name: bool,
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

    if has_leaked_actor_prefix(&clean_src, &clean_tgt) {
        return Some(UntranslatedReason::ActorPrefixLeak);
    }

    let is_arabic_target = subnova_core::languages::is_arabic_language(target_lang);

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
            if has_slash_alternative(&clean_src, &clean_tgt, glossary) {
                return Some(UntranslatedReason::SlashAlternative);
            }
        }
    } else {
        let has_target_letters = clean_tgt.chars().any(char::is_alphabetic);
        let exact_glossary_whitelisted = glossary.iter().any(|g| {
            (g.keep_original && g.term.trim().eq_ignore_ascii_case(clean_tgt.trim()))
                || (!g.target.trim().is_empty()
                    && g.target.trim().eq_ignore_ascii_case(clean_tgt.trim()))
        });
        let all_latin_whitelisted = latin_word_re().is_some_and(|re| {
            let mut saw_any = false;
            let all_ok = re.find_iter(&clean_tgt).all(|m| {
                saw_any = true;
                is_whitelisted_latin_word(m.as_str(), glossary, false)
            });
            saw_any && all_ok
        });
        if has_target_letters
            && !exact_glossary_whitelisted
            && !all_latin_whitelisted
            && !subnova_core::languages::text_matches_target_script(&clean_tgt, target_lang)
        {
            return Some(UntranslatedReason::UntranslatedRemnant);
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

    if is_arabic_target
        && has_arabic(&clean_tgt)
        && has_missing_approved_name(
            &clean_src,
            &clean_tgt,
            glossary,
            allow_pronoun_only_for_missing_name,
        )
    {
        return Some(UntranslatedReason::MissingApprovedName);
    }

    None
}

/// Cue-aware verifier combining standard untranslated/quality checks with deterministic
/// morphological Arabic gender mismatch detection when speaker/addressee gender is confirmed.
pub fn detect_untranslated_reason_for_cue(
    cue: &SubtitleCue,
    translated_text: &str,
    target_lang: &str,
    glossary: &[GlossaryEntry],
    allow_colloquial_dialect: bool,
    allow_pronoun_only_for_missing_name: bool,
) -> Option<UntranslatedReason> {
    if let Some(reason) = detect_untranslated_reason_with_options(
        &cue.text,
        translated_text,
        target_lang,
        glossary,
        allow_colloquial_dialect,
        allow_pronoun_only_for_missing_name,
    ) {
        return Some(reason);
    }

    if subnova_core::languages::is_arabic_language(target_lang)
        && subnova_subtitles::qa_linter::detect_arabic_gender_mismatch(cue, translated_text)
            .is_some()
    {
        return Some(UntranslatedReason::GenderMismatch);
    }

    None
}

/// Builds an explicit speaker/addressee grammatical gender correction instruction for an
/// isolated retry when `UntranslatedReason::GenderMismatch` is detected.
pub fn build_gender_correction_directive(cue: &SubtitleCue) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(sg) = cue.speaker_gender.filter(|g| g.is_known()) {
        match sg {
            subnova_core::GenderLabel::Female => parts.push(
                "Speaker is FEMALE: use feminine 1st-person Arabic predicates (e.g. أنا مستعدة / أنا متأكدة / أنا آسفة).",
            ),
            subnova_core::GenderLabel::Male => parts.push(
                "Speaker is MALE: use masculine 1st-person Arabic predicates (e.g. أنا مستعد / أنا متأكد / أنا آسف).",
            ),
            subnova_core::GenderLabel::Plural => {
                parts.push("Speaker is PLURAL: use plural 1st-person forms.")
            }
            subnova_core::GenderLabel::Unknown => {}
        }
    }
    if let Some(ag) = cue.addressee_gender.filter(|g| g.is_known()) {
        match ag {
            subnova_core::GenderLabel::Female => parts.push(
                "Addressee is FEMALE: use feminine 2nd-person Arabic pronouns, verbs, imperatives, and adjectives (e.g. أنتِ، اسمعي، هل أنتِ مستعدة؟).",
            ),
            subnova_core::GenderLabel::Male => parts.push(
                "Addressee is MALE: use masculine 2nd-person Arabic pronouns, verbs, imperatives, and adjectives (e.g. أنتَ، اسمع، هل أنت مستعد؟).",
            ),
            subnova_core::GenderLabel::Plural => parts.push(
                "Addressee is PLURAL: use plural 2nd-person Arabic forms (أنتم / اسمعوا).",
            ),
            subnova_core::GenderLabel::Unknown => {}
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("GENDER CORRECTION REQUIRED: {}", parts.join(" ")))
    }
}

pub fn postprocess_translation(
    raw_tr: &str,
    source_text: &str,
    meta: &FormatMetadata,
    bidi_rlm_anchor: bool,
) -> String {
    postprocess_translation_for_lang(raw_tr, source_text, meta, bidi_rlm_anchor, &[], "ar")
}

pub fn postprocess_translation_with_actors(
    raw_tr: &str,
    source_text: &str,
    meta: &FormatMetadata,
    bidi_rlm_anchor: bool,
    known_actors: &[String],
) -> String {
    postprocess_translation_for_lang(raw_tr, source_text, meta, bidi_rlm_anchor, known_actors, "ar")
}

pub fn postprocess_translation_for_lang(
    raw_tr: &str,
    source_text: &str,
    meta: &FormatMetadata,
    bidi_rlm_anchor: bool,
    known_actors: &[String],
    target_lang: &str,
) -> String {
    let sanitized = strip_leaked_actor_prefixes_with_actors(raw_tr, source_text, known_actors);
    let mut restored = restore_formatting_for_lang(&sanitized, source_text, meta, target_lang);
    if bidi_rlm_anchor
        && !restored.is_empty()
        && subnova_core::languages::is_rtl_language(target_lang)
    {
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
        assert!(arabic_slash_alternative_re().is_some());
        assert!(leading_arrow_prefix_re().is_some());
        assert!(leading_ar_addressee_prefix_re().is_some());
        assert!(leading_standalone_gender_paren_re().is_some());
        assert!(leading_name_gender_colon_re().is_some());
        assert!(bracketed_gender_tag_re().is_some());
        assert!(paren_arrow_detect_re().is_some());
        assert!(leading_ar_addressee_detect_re().is_some());
        assert!(multi_space_re().is_some());
    }

    #[test]
    fn strips_and_rejects_leaked_actor_prefixes() {
        assert_eq!(
            strip_leaked_actor_prefixes("(-> إرين [ذكر]) عمَّ تبكي؟", "Why are you crying?"),
            "عمَّ تبكي؟"
        );
        assert_eq!(
            strip_leaked_actor_prefixes("(إلى ميكاسا [مؤنث]) مهلاً!", "Hey!"),
            "مهلاً!"
        );
        assert_eq!(
            strip_leaked_actor_prefixes("(-> كارلا ييغر [أنثى]) كارلا...", "Carla..."),
            "كارلا..."
        );
        assert_eq!(
            strip_leaked_actor_prefixes("(-> ارمين نو وجييسان)", "Armin's grandpa"),
            ""
        );
        assert_eq!(
            strip_leaked_actor_prefixes("{\\an8}(-> إرين [ذكر]) عمَّ تبكي؟{\\i0}", "Why are you crying?"),
            "{\\an8}عمَّ تبكي؟{\\i0}"
        );
        assert_eq!(
            strip_leaked_actor_prefixes("(ضاحكاً) مهلاً!", "(laughing) Hey!"),
            "(ضاحكاً) مهلاً!"
        );

        // Raw unstripped leaks are rejected with ActorPrefixLeak
        for leaked in [
            "(-> إرين [ذكر]) عمَّ تبكي؟",
            "(إلى ميكاسا [مؤنث]) مهلاً!",
            "(-> كارلا ييغر [أنثى]) كارلا...",
            "مرحباً [male]",
            "مرحباً [female]",
        ] {
            assert_eq!(
                detect_untranslated_reason("Hey!", leaked, "Arabic", &[]),
                Some(UntranslatedReason::ActorPrefixLeak),
                "expected ActorPrefixLeak for: {leaked}"
            );
        }

        // Stripping prefix-only output yields EmptyOrMeta
        let empty_after = strip_leaked_actor_prefixes("(-> ارمين نو وجييسان)", "Armin's grandpa");
        assert_eq!(
            detect_untranslated_reason("Armin's grandpa", &empty_after, "Arabic", &[]),
            Some(UntranslatedReason::EmptyOrMeta)
        );

        // Legitimate source parentheticals remain untouched and pass verification
        assert_eq!(
            detect_untranslated_reason("(laughing) Hey!", "(ضاحكاً) مهلاً!", "Arabic", &[]),
            None
        );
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

    #[test]
    fn leading_whitespace_and_rlm_arrow_prefixes_strip_cleanly() {
        let cases = [
            ("Hey!", " (-> ميكاسا) مهلاً!", "مهلاً!"),
            ("Hey!", "\u{00A0}(-> ميكاسا) مهلاً!", "مهلاً!"),
            ("Hey!", "\u{200F} (-> ميكاسا) مهلاً!", "\u{200F}مهلاً!"),
            ("Hey!", " \u{200F} (-> ميكاسا) مهلاً!", "\u{200F}مهلاً!"),
        ];
        for (src, raw, expected) in cases {
            assert!(
                has_leaked_actor_prefix(src, raw),
                "expected leak detection on raw: {raw:?}"
            );
            let stripped = strip_leaked_actor_prefixes(raw, src);
            assert_eq!(stripped, expected, "unexpected strip result for {raw:?}");
            assert!(
                !has_leaked_actor_prefix(src, &stripped),
                "expected no leak after stripping: {stripped:?}"
            );
        }
    }

    #[test]
    fn post_break_arabic_addressee_leaks_are_detected_and_stripped() {
        let cases = [
            (
                "Hello\\NHey!",
                "مرحباً\\N(إلى ميكاسا) مهلاً!",
                "مرحباً\\Nمهلاً!",
            ),
            (
                "Hello\\NHey!",
                "مرحباً\\N (إلى ميكاسا [مؤنث]) مهلاً!",
                "مرحباً\\Nمهلاً!",
            ),
            (
                "Hello\\nStop!",
                "مرحباً\\n (إلى إرين) توقف!",
                "مرحباً\\nتوقف!",
            ),
            (
                "Hello\nStop!",
                "مرحباً\n (إلى إرين) توقف!",
                "مرحباً\nتوقف!",
            ),
        ];
        for (src, raw, expected) in cases {
            assert!(
                has_leaked_actor_prefix(src, raw),
                "expected leak detection on raw: {raw:?}"
            );
            let stripped = strip_leaked_actor_prefixes(raw, src);
            assert_eq!(stripped, expected, "unexpected strip result for {raw:?}");
            assert!(
                !has_leaked_actor_prefix(src, &stripped),
                "expected no leak after stripping: {stripped:?}"
            );
        }
    }

    #[test]
    fn source_parenthetical_preserved_when_leading_space_addressee_stripped() {
        let src = "(laughing) Hey!";
        let cases = [
            " (إلى ميكاسا [مؤنث]) (ضاحكاً) مهلاً!",
            " (-> ميكاسا [أنثى]) (ضاحكاً) مهلاً!",
        ];
        for raw in cases {
            let stripped = strip_leaked_actor_prefixes(raw, src);
            assert_eq!(stripped, "(ضاحكاً) مهلاً!");
            assert_eq!(
                detect_untranslated_reason(src, &stripped, "Arabic", &[]),
                None
            );
        }
    }

    #[test]
    fn legitimate_leading_space_without_leaked_prefix_is_preserved() {
        assert_eq!(strip_leaked_actor_prefixes("  مهلاً!", "Hey!"), "  مهلاً!");
    }

    #[test]
    fn detects_extended_colloquial_dialect_tokens_only_when_disallowed() {
        let samples = [
            "خلينا نرجع",
            "وقف هون",
            "لسه ما وصل",
            "يلا نذهب",
            "اللي قاله صحيح",
            "ماذا تسوي هنا؟",
            "سيبوا المكان",
            "خَلِّينَا نبدأ",
        ];
        for s in samples {
            assert_eq!(
                detect_untranslated_reason_with_dialect("Line", s, "Arabic", &[], false),
                Some(UntranslatedReason::ColloquialDialect),
                "expected ColloquialDialect for: {s}"
            );
            assert_eq!(
                detect_untranslated_reason_with_dialect("Line", s, "Arabic", &[], true),
                None,
                "expected None when dialect allowed for: {s}"
            );
        }
    }

    #[test]
    fn extended_dialect_tokens_respect_glossary_exemption() {
        let approved_glossary = vec![GlossaryEntry {
            term: "Hon".to_string(),
            target: "هون".to_string(),
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason_with_dialect("Stop here", "وقف هون", "Arabic", &approved_glossary, false),
            None
        );

        let forbidden_glossary = vec![GlossaryEntry {
            term: "Hon".to_string(),
            target: "هون".to_string(),
            gender: Some("forbidden".to_string()),
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason_with_dialect("Stop here", "وقف هون", "Arabic", &forbidden_glossary, false),
            Some(UntranslatedReason::ColloquialDialect)
        );
    }

    #[test]
    fn extended_dialect_tokens_do_not_false_positive_on_msa() {
        let valid_msa = [
            "يمشون على الأرض هوناً",
            "هذا أهون علينا ولن تهون عزيمتنا",
            "في الهون والسكينة",
            "دخلنا الخلية السرية",
            "جلسنا في جلسة طويلة",
            "سلسلة الجبال العالية",
            "يلاحظ الجميع هذا الأمر",
            "يلاقي صديقه كل يوم",
            "جاء الليل الهادئ في هذه الليلة",
            "تمت تسوية الخلاف بالكامل",
            "لا يستوي الأمران",
            "سيبقى الحق ظاهراً وسيبلغ الجميع",
        ];
        for s in valid_msa {
            assert_eq!(
                detect_untranslated_reason_with_dialect("Line", s, "Arabic", &[], false),
                None,
                "unexpected rejection for valid MSA: {s}"
            );
        }
    }

    #[test]
    fn missing_approved_name_detects_missing_and_accepts_target_variants_and_proclitics() {
        let glossary = vec![
            GlossaryEntry {
                term: "Kael".to_string(),
                target: "كايل".to_string(),
                category: Some("character".to_string()),
                aliases: vec!["كيل".to_string()],
                ..Default::default()
            },
            GlossaryEntry {
                term: "Eren".to_string(),
                target: "إيرين".to_string(),
                gender: Some("male".to_string()),
                ..Default::default()
            },
            GlossaryEntry {
                term: "Survey Corps".to_string(),
                target: "فيلق الاستطلاع".to_string(),
                category: Some("term".to_string()),
                ..Default::default()
            },
            GlossaryEntry {
                term: "NOVA".to_string(),
                target: "NOVA".to_string(),
                category: Some("character".to_string()),
                keep_original: true,
                ..Default::default()
            },
        ];

        // Missing approved character name (mistransliterated or omitted)
        assert_eq!(
            detect_untranslated_reason("Help Kael now!", "ساعد كاييل الآن!", "Arabic", &glossary),
            Some(UntranslatedReason::MissingApprovedName)
        );
        assert_eq!(
            UntranslatedReason::MissingApprovedName.as_str(),
            "missing_approved_name"
        );

        // Canonical target, approved variant, proclitic, and hamza-folded spellings pass
        assert_eq!(
            detect_untranslated_reason("Help Kael now!", "ساعد كايل الآن!", "Arabic", &glossary),
            None
        );
        assert_eq!(
            detect_untranslated_reason("Help Kael now!", "ساعد كيل الآن!", "Arabic", &glossary),
            None
        );
        assert_eq!(
            detect_untranslated_reason("Tell Kael!", "أخبر وكايل!", "Arabic", &glossary),
            None
        );
        assert_eq!(
            detect_untranslated_reason("Eren is here.", "ايرين هنا.", "Arabic", &glossary),
            None
        );

        // Whole-word boundary check: "Kaelen" does not trigger "Kael"
        assert_eq!(
            detect_untranslated_reason("Kaelen arrived.", "وصل كايلن.", "Arabic", &glossary),
            None
        );

        // Non-character glossary terms do not trigger MissingApprovedName
        assert_eq!(
            detect_untranslated_reason(
                "The Survey Corps moved out.",
                "تحرك الفيلق إلى الخارج.",
                "Arabic",
                &glossary
            ),
            None
        );
    }

    #[test]
    fn missing_approved_name_allows_pronoun_only_only_after_retry() {
        let glossary = vec![GlossaryEntry {
            term: "Kael".to_string(),
            target: "كايل".to_string(),
            category: Some("character".to_string()),
            aliases: vec!["كيل".to_string()],
            forbidden_alternatives: vec!["كاييل".to_string()],
            ..Default::default()
        }];

        // Pronoun-only renderings trigger MissingApprovedName before retry, pass after retry
        for pronoun_tr in [
            "أخبره أن يسرع.",
            "هو قادم الآن.",
            "قل له أن ينتظر.",
            "لا تثق به أبداً.",
            "إنه خلفك مباشرة!",
        ] {
            assert_eq!(
                detect_untranslated_reason_with_options(
                    "Tell Kael to hurry.",
                    pronoun_tr,
                    "Arabic",
                    &glossary,
                    false,
                    false
                ),
                Some(UntranslatedReason::MissingApprovedName),
                "initial pass must flag pronoun-only for retry: {pronoun_tr}"
            );
            assert_eq!(
                detect_untranslated_reason_with_options(
                    "Tell Kael to hurry.",
                    pronoun_tr,
                    "Arabic",
                    &glossary,
                    false,
                    true
                ),
                None,
                "post-retry must allow pronoun-only rendering: {pronoun_tr}"
            );
        }

        // Non-pronoun missing-name renderings still fail even after retry
        for non_pronoun_tr in [
            "توقف الآن!",
            "انتبه من الغريب!",
            "هذا خطأ فادح.",
            "أسرع يا فتى!",
        ] {
            assert_eq!(
                detect_untranslated_reason_with_options(
                    "Tell Kael to hurry.",
                    non_pronoun_tr,
                    "Arabic",
                    &glossary,
                    false,
                    true
                ),
                Some(UntranslatedReason::MissingApprovedName),
                "post-retry must still reject non-pronoun omission: {non_pronoun_tr}"
            );
        }

        // Forbidden glossary term still fails as ForbiddenGlossaryTerm even with a pronoun
        assert_eq!(
            detect_untranslated_reason_with_options(
                "Tell Kael to hurry.",
                "أخبر كاييل أنه متأخر.",
                "Arabic",
                &glossary,
                false,
                true
            ),
            Some(UntranslatedReason::ForbiddenGlossaryTerm)
        );
    }

    #[test]
    fn slash_alternative_detects_arabic_alternatives_only_when_source_has_no_slash() {
        for bad in [
            "«توقف/توقفي»",
            "توقف/توقفي!",
            "انتظر / انتظري قليلاً.",
            "هل أنت/أنتِ مستعد/ة؟",
            "كن جاهز/ـة الآن.",
            "{\\i1}توقف/توقفي{\\i0}",
        ] {
            assert_eq!(
                detect_untranslated_reason("Stop right now!", bad, "Arabic", &[]),
                Some(UntranslatedReason::SlashAlternative),
                "expected SlashAlternative for: {bad}"
            );
        }
        assert_eq!(
            UntranslatedReason::SlashAlternative.as_str(),
            "slash_alternative"
        );

        // Source already contains a slash -> allowed
        assert_eq!(
            detect_untranslated_reason("Stop/Wait!", "توقف/انتظر!", "Arabic", &[]),
            None
        );

        // Numeric fractions / dates -> not slash alternatives
        assert_eq!(
            detect_untranslated_reason("Three quarters left.", "بقي 3/4 فقط.", "Arabic", &[]),
            None
        );

        // Explicit approved glossary target containing slash -> exempted
        let slash_glossary = vec![GlossaryEntry {
            term: "yes or no".to_string(),
            target: "نعم/لا".to_string(),
            ..Default::default()
        }];
        assert_eq!(
            detect_untranslated_reason(
                "Answer yes or no.",
                "أجب بنعم/لا.",
                "Arabic",
                &slash_glossary
            ),
            None
        );
    }

    #[test]
    fn known_actor_plain_colon_prefix_stripped_unknown_flagged_and_real_arabic_colon_unchanged() {
        let glossary = vec![GlossaryEntry {
            term: "Eren".to_string(),
            target: "إيرين".to_string(),
            category: Some("character".to_string()),
            aliases: vec!["إرين".to_string()],
            ..Default::default()
        }];
        let known = collect_known_actor_names(None, &glossary, None, None);

        // Known actor plain prefix with no colon in source -> stripped cleanly
        let stripped_known =
            strip_leaked_actor_prefixes_with_actors("إيرين: أعلم!", "I know!", &known);
        assert_eq!(stripped_known, "أعلم!");
        assert_eq!(
            detect_untranslated_reason("I know!", &stripped_known, "Arabic", &glossary),
            None
        );

        // Preserves ASS tags when stripping known actor prefix
        assert_eq!(
            strip_leaked_actor_prefixes_with_actors("{\\an8}إيرين: أعلم!", "I know!", &known),
            "{\\an8}أعلم!"
        );

        // Known actor prefix when source ALREADY has a colon -> untouched
        assert_eq!(
            strip_leaked_actor_prefixes_with_actors("إيرين: أعلم!", "Eren: I know!", &known),
            "إيرين: أعلم!"
        );
        assert_eq!(
            detect_untranslated_reason("Eren: I know!", "إيرين: أعلم!", "Arabic", &glossary),
            None
        );

        // Unknown 1-2 word prefix -> NEVER deleted by sanitizer, flagged by verifier
        for unknown in ["مجهول: أعلم!", "رجل غريب: أعلم!"] {
            assert_eq!(
                strip_leaked_actor_prefixes_with_actors(unknown, "I know!", &known),
                unknown,
                "unknown prefix must never be deleted: {unknown}"
            );
            assert_eq!(
                detect_untranslated_reason("I know!", unknown, "Arabic", &glossary),
                Some(UntranslatedReason::ActorPrefixLeak),
                "unknown 1-2 word prefix must trigger ActorPrefixLeak: {unknown}"
            );
        }

        // Real Arabic lines with a colon stay unchanged and pass validation
        let real_colon_cases = [
            ("Warning: stay back!", "تحذير: ابقَ بعيداً!"),
            (
                "There is only one thing, we will not surrender.",
                "هناك أمر واحد فقط: لن نستسلم.",
            ),
            (
                "He said he would never give up.",
                "قال: لن أستسلم أبداً.",
            ),
            ("Note, the door is locked.", "ملاحظة: الباب مغلق."),
            ("It is ten thirty now.", "الساعة 10:30 الآن."),
        ];
        for (src, tr) in real_colon_cases {
            assert_eq!(
                strip_leaked_actor_prefixes_with_actors(tr, src, &known),
                tr,
                "real Arabic colon line must stay unchanged: {tr}"
            );
            assert_eq!(
                detect_untranslated_reason(src, tr, "Arabic", &glossary),
                None,
                "real Arabic colon line must not be flagged: {tr}"
            );
        }
    }

    #[test]
    fn detect_untranslated_reason_for_cue_flags_arabic_gender_mismatch_and_builds_directive() {
        let male_addr_cue = SubtitleCue {
            id: 1,
            text: "Listen to me!".to_string(),
            addressee_gender: Some(subnova_core::GenderLabel::Male),
            ..Default::default()
        };
        assert_eq!(
            detect_untranslated_reason_for_cue(&male_addr_cue, "اسمعي جيداً!", "Arabic", &[], false, true),
            Some(UntranslatedReason::GenderMismatch)
        );
        // Zero false positives on ambiguous verb forms ("تكون"), neutral ("بخير"), quotes, and 3rd-person
        assert_eq!(
            detect_untranslated_reason_for_cue(&male_addr_cue, "هل تكون جاهزاً؟", "Arabic", &[], false, true),
            None
        );
        assert_eq!(
            detect_untranslated_reason_for_cue(&male_addr_cue, "هل أنت بخير؟", "Arabic", &[], false, true),
            None
        );
        assert_eq!(
            detect_untranslated_reason_for_cue(&male_addr_cue, "قالت: «اسمعي جيداً!»", "Arabic", &[], false, true),
            None
        );
        // Non-Arabic targets bypass Arabic morphological gender check
        assert_eq!(
            detect_untranslated_reason_for_cue(&male_addr_cue, "Escúchame bien.", "Spanish", &[], false, true),
            None
        );

        let female_spk_cue = SubtitleCue {
            id: 2,
            text: "I am ready.".to_string(),
            speaker_gender: Some(subnova_core::GenderLabel::Female),
            addressee_gender: Some(subnova_core::GenderLabel::Male),
            ..Default::default()
        };
        assert_eq!(
            detect_untranslated_reason_for_cue(&female_spk_cue, "أنا مستعد.", "Arabic", &[], false, true),
            Some(UntranslatedReason::GenderMismatch)
        );
        let dir = build_gender_correction_directive(&female_spk_cue).expect("directive");
        assert!(dir.contains("Speaker is FEMALE"));
        assert!(dir.contains("Addressee is MALE"));
    }

    #[test]
    fn non_arabic_target_rejects_wrong_script_and_respects_keep_original_glossary() {
        let glossary = vec![GlossaryEntry {
            term: "SubNova".to_string(),
            target: "SubNova".to_string(),
            keep_original: true,
            ..Default::default()
        }];

        // Arabic target using native/dialect name still uses Arabic validation via is_arabic_language
        assert_eq!(
            detect_untranslated_reason("Hello world", "Hello there", "العربية", &[]),
            Some(UntranslatedReason::NoArabicText)
        );
        // Non-Arabic target (Japanese/Russian) rejects wrong-script output
        assert_eq!(
            detect_untranslated_reason("Good morning", "Good day", "ja", &[]),
            Some(UntranslatedReason::UntranslatedRemnant)
        );
        assert_eq!(
            detect_untranslated_reason("Good morning", "おはようございます", "ja", &[]),
            None
        );
        assert_eq!(
            detect_untranslated_reason("Hello world", "Hola mundo", "ru", &[]),
            Some(UntranslatedReason::UntranslatedRemnant)
        );
        assert_eq!(
            detect_untranslated_reason("Hello world", "Привет мир", "ru", &[]),
            None
        );
        // Whitelisted keep_original glossary term is allowed on non-Arabic target
        assert_eq!(
            detect_untranslated_reason("Welcome to SubNova", "SubNova", "ja", &glossary),
            None
        );
    }
}
