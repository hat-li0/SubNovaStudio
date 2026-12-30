use crate::formatting::{
    balance_arabic_lines, canonicalize_arabic_bidi, clean_corrupted_backslashes,
    extract_clean_dialogue, is_bidi_control, sanitize_ass_tags,
    strip_raw_byte_tokens_and_stray_html,
};
use crate::sync_engine::enforce_minimum_gap;
use crate::tag_guardian::{protect_ass_tags, restore_and_repair_ass_tags};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;
use subnova_core::languages::{
    has_arabic_char as core_has_arabic_char, is_arabic_language, resolve_language, ScriptFamily,
};
use subnova_core::{
    BatchEpisodeQaSummary, CueReviewStatus, GenderLabel, GlossaryEntry, QASeverity, QAWarning,
    QAWarningType, QcAutoFixSummary, QcIssue, QcIssueCategory, SubtitleCue,
};

fn ass_tag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\{[^}]*\}")
}

fn latin_word_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"[A-Za-z]{2,}")
}

fn raw_byte_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"<0x[0-9A-Fa-f]{2}>")
}

fn corrupted_bs_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\\[\u{0600}-\u{06FF}]")
}

fn is_sign_cue(cue: &SubtitleCue) -> bool {
    let style = cue.style.as_deref().unwrap_or("").to_ascii_lowercase();
    matches!(style.as_str(), "sign" | "signs" | "typeset" | "title" | "titles")
        || cue.text.contains("\\pos(")
        || cue.text.contains("\\move(")
}

fn visible_arabic_text(s: &str) -> String {
    let no_tags = ass_tag_re()
        .map_or(std::borrow::Cow::Borrowed(s), |re| re.replace_all(s, ""));
    no_tags
        .chars()
        .filter(|&c| {
            !matches!(c, '\u{200F}' | '\u{200E}' | '\u{0640}' | '\u{0670}')
                && !('\u{064B}'..='\u{065F}').contains(&c)
        })
        .collect::<String>()
        .replace("\\N", "\n")
}

fn is_cjk_char(c: char) -> bool {
    ('\u{3040}'..='\u{30FF}').contains(&c)
        || ('\u{4E00}'..='\u{9FFF}').contains(&c)
        || ('\u{AC00}'..='\u{D7AF}').contains(&c)
}

fn is_cyrillic_char(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

const THIRD_PERSON_SUBORDINATION: &[&str] = &[
    "قال", "قالت", "يقول", "تقول", "أنه", "أنها", "انه", "انها", "بأنه", "بأنها", "بانه",
    "بانها", "إنه", "إنها", "لكنه", "لكنها",
];

const VOCALIZED_FEM_CLITICS: &[&str] = &[
    "أنتِ", "أَنتِ", "انتِ", "لكِ", "لَكِ", "بكِ", "بِكِ", "معكِ", "مَعَكِ", "عنكِ", "عَنكِ",
    "منكِ", "مِنكِ", "إليكِ", "اليكِ", "عليكِ", "عَلَيكِ", "فيكِ", "فِيكِ", "عندكِ", "عِندَكِ",
    "لديكِ", "لَدَيكِ", "إنكِ", "انكِ", "أنكِ",
];

const VOCALIZED_MASC_CLITICS: &[&str] = &[
    "أنتَ", "أَنتَ", "انتَ", "لكَ", "لَكَ", "بكَ", "بِكَ", "معكَ", "مَعَكَ", "عنكَ", "عَنكَ",
    "منكَ", "مِنكَ", "إليكَ", "اليكَ", "عليكَ", "عَلَيكَ", "فيكَ", "فِيكَ", "عندكَ", "عِندَكَ",
    "لديكَ", "لَدَيكَ", "إنكَ", "انكَ", "أنكَ",
];

const FEMININE_IMPERATIVES: &[&str] = &[
    "اسمعي", "انتظري", "انظري", "توقفي", "اذهبي", "تعالي", "اهربي", "اركضي", "اصمتي", "اهدئي",
    "اجلسي", "انهضي", "افتحي", "اغلقي", "أغلقي", "اخبريني", "أخبريني", "ساعديني", "اتركيني",
    "سامحيني", "صدقيني", "ثقي", "احذري", "استمعي", "تكلمي", "تحدثي", "قولي", "خذي", "اعطيني",
    "أعطيني", "اتبعيني", "انتبهي", "انصرفي", "ارحلي", "تراجعي", "تقدمي", "ابقي", "عودي",
    "استيقظي", "استعدي", "تذكري", "فكري", "تفضلي", "ادخلي", "اخرجي",
];

const IMPERFECT_TRIGGERS: &[&str] = &[
    "لا", "هل", "لماذا", "ماذا", "كيف", "أين", "اين", "متى",
];

const ROOT_NUN_IMPERFECT_EXCLUSIONS: &[&str] = &[
    "تكون", "تظن", "تؤمن", "تضمن", "تحزن", "تسكن", "تخون", "تصون", "تهون", "تدين", "تزين",
    "تلين", "تحين", "تبين", "تعين", "تهين", "تعاون", "تستهين", "تستعين",
];

const MASCULINE_VOCATIVE_BIGRAMS: &[(&str, &str)] = &[
    ("يا", "رجل"),
    ("يا", "صاح"),
    ("يا", "صاحبي"),
    ("يا", "فتى"),
    ("يا", "سيدي"),
    ("يا", "أخي"),
    ("يا", "اخي"),
    ("يا", "بني"),
    ("يا", "ولد"),
    ("يا", "صديقي"),
    ("يا", "عزيزي"),
];

const MASC_SINGULAR_PREDICATES: &[&str] = &[
    "متأكد", "متاكد", "آسف", "اسف", "مستعد", "مخطئ", "محق", "مجنون", "غبي", "أحمق", "احمق",
    "ذكي", "شجاع", "جبان", "قوي", "ضعيف", "سعيد", "حزين", "غاضب", "خائف", "متعب", "مرهق",
    "جائع", "مريض", "مصاب", "ميت", "حي", "حر", "وحيد", "عالق", "جيد", "سيئ", "رائع", "عظيم",
    "لطيف", "قاس", "بارد", "صادق", "كاذب", "بريء", "مذنب", "آمن", "امن", "أعمى", "صغير", "كبير",
    "جميل", "وسيم", "بطيء", "سريع", "جاهز", "موافق", "متأخر", "متاخر", "مبكر", "غريب", "مختلف",
    "محظوظ", "مضطر", "عاجز", "قادر", "واثق", "فخور", "مهتم", "منزعج", "مندهش", "متفاجئ",
    "مصدوم", "مرتبك", "متوتر", "هادئ", "صامت", "نائم", "مستيقظ", "مختبئ", "مسؤول", "مخلص",
    "وفي", "كريم", "بخيل", "عنيد", "متهور",
];

const FEM_SINGULAR_PREDICATES: &[&str] = &[
    "متأكدة", "متاكدة", "آسفة", "اسفة", "مستعدة", "مخطئة", "محقة", "مجنونة", "غبية", "حمقاء",
    "ذكية", "شجاعة", "جبانة", "قوية", "ضعيفة", "سعيدة", "حزينة", "غاضبة", "خائفة", "متعبة",
    "مرهقة", "جائعة", "مريضة", "مصابة", "ميتة", "حية", "حرة", "وحيدة", "عالقة", "جيدة", "سيئة",
    "رائعة", "عظيمة", "لطيفة", "قاسية", "باردة", "صادقة", "كاذبة", "بريئة", "مذنبة", "آمنة",
    "امنة", "عمياء", "صغيرة", "كبيرة", "جميلة", "بطيئة", "سريعة", "جاهزة", "موافقة", "متأخرة",
    "متاخرة", "مبكرة", "غريبة", "مختلفة", "محظوظة", "مضطرة", "عاجزة", "قادرة", "واثقة",
    "فخورة", "مهتمة", "منزعجة", "مندهشة", "متفاجئة", "مصدومة", "مرتبكة", "متوترة", "هادئة",
    "صامتة", "نائمة", "مستيقظة", "مختبئة", "مسؤولة", "مخلصة", "وفية", "كريمة", "بخيلة",
    "عنيدة", "متهورة",
];

fn strip_arabic_punct_keep_diacritics(tok: &str) -> &str {
    tok.trim_matches(|c: char| {
        is_bidi_control(c)
            || matches!(
                c,
                '.' | '!'
                    | '؟'
                    | '?'
                    | '،'
                    | '؛'
                    | '…'
                    | ':'
                    | ','
                    | ';'
                    | '-'
                    | '—'
                    | '('
                    | ')'
                    | '['
                    | ']'
            )
    })
}

fn strip_diacritics_and_tatweel(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            c != '\u{0640}'
                && c != '\u{0670}'
                && !('\u{064B}'..='\u{065F}').contains(&c)
                && !is_bidi_control(c)
        })
        .collect()
}

fn has_quote_chars(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '"' | '\'' | '«' | '»' | '“' | '”' | '‘' | '’'))
}

fn is_single_clause_arabic_line(raw: &str) -> bool {
    if has_quote_chars(raw) {
        return false;
    }
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() >= 2 && lines.iter().any(|l| l.starts_with('-') || l.starts_with('—')) {
        return false;
    }
    // Reject multiple distinct sentences (internal sentence terminator followed by Arabic letters)
    let trimmed = raw.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if matches!(c, '.' | '!' | '؟' | '?' | '؛' | ';') {
            if chars[i + 1..].iter().any(|&nc| ('\u{0600}'..='\u{06FF}').contains(&nc)) {
                return false;
            }
        }
    }
    true
}

/// Deterministic morphological Arabic gender mismatch detector shared by QA linter and AI verifier.
/// Operates strictly on quote-free single-clause lines without 3rd-person subordination.
pub fn detect_arabic_gender_mismatch(cue: &SubtitleCue, translated: &str) -> Option<String> {
    let speaker_gender = cue.speaker_gender.filter(|g| g.is_known());
    let addressee_gender = cue.addressee_gender.filter(|g| g.is_known());
    if speaker_gender.is_none() && addressee_gender.is_none() {
        return None;
    }

    let no_tags = ass_tag_re()
        .map_or(std::borrow::Cow::Borrowed(translated), |re| {
            re.replace_all(translated, "")
        })
        .replace("\\N", "\n");
    let plain = no_tags.trim();
    if plain.is_empty() || !core_has_arabic_char(plain) || !is_single_clause_arabic_line(plain) {
        return None;
    }

    let raw_tokens: Vec<&str> = plain
        .split_whitespace()
        .map(strip_arabic_punct_keep_diacritics)
        .filter(|t| !t.is_empty())
        .collect();
    if raw_tokens.is_empty() {
        return None;
    }
    let norm_tokens: Vec<String> = raw_tokens
        .iter()
        .map(|t| strip_diacritics_and_tatweel(t))
        .collect();

    if norm_tokens
        .iter()
        .any(|t| THIRD_PERSON_SUBORDINATION.contains(&t.as_str()))
    {
        return None;
    }

    // 1. Addressee checks
    match addressee_gender {
        Some(GenderLabel::Male) => {
            for &raw_tok in &raw_tokens {
                if VOCALIZED_FEM_CLITICS.contains(&raw_tok) {
                    return Some(format!(
                        "Feminine vocalized addressee form '{raw_tok}' used for confirmed Male addressee"
                    ));
                }
            }
            for norm in &norm_tokens {
                if FEMININE_IMPERATIVES.contains(&norm.as_str()) {
                    return Some(format!(
                        "Feminine imperative '{norm}' used for confirmed Male addressee"
                    ));
                }
            }
            for i in 0..norm_tokens.len() {
                if !IMPERFECT_TRIGGERS.contains(&norm_tokens[i].as_str()) {
                    continue;
                }
                let mut next_idx = i + 1;
                if next_idx < norm_tokens.len()
                    && matches!(norm_tokens[next_idx].as_str(), "أنت" | "انت")
                {
                    next_idx += 1;
                }
                if let Some(verb) = norm_tokens.get(next_idx) {
                    if verb.starts_with('ت')
                        && verb.ends_with("ين")
                        && verb.chars().count() >= 5
                        && !ROOT_NUN_IMPERFECT_EXCLUSIONS.contains(&verb.as_str())
                    {
                        return Some(format!(
                            "Feminine imperfect verb '{verb}' used for confirmed Male addressee"
                        ));
                    }
                }
            }
        }
        Some(GenderLabel::Female) => {
            for &raw_tok in &raw_tokens {
                if VOCALIZED_MASC_CLITICS.contains(&raw_tok) {
                    return Some(format!(
                        "Masculine vocalized addressee form '{raw_tok}' used for confirmed Female addressee"
                    ));
                }
            }
            for pair in norm_tokens.windows(2) {
                if MASCULINE_VOCATIVE_BIGRAMS
                    .iter()
                    .any(|&(a, b)| pair[0] == a && pair[1] == b)
                {
                    return Some(format!(
                        "Masculine vocative '{} {}' used for confirmed Female addressee",
                        pair[0], pair[1]
                    ));
                }
            }
            if let Some(first) = norm_tokens.first() {
                if matches!(first.as_str(), "عزيزي" | "صديقي")
                    && (norm_tokens.len() == 1 || plain.contains('،') || plain.contains(','))
                {
                    return Some(format!(
                        "Masculine vocative '{first}' used for confirmed Female addressee"
                    ));
                }
            }
            if let Some(last) = norm_tokens.last() {
                if matches!(last.as_str(), "عزيزي" | "صديقي")
                    && (plain.contains('،') || plain.contains(','))
                {
                    return Some(format!(
                        "Masculine vocative '{last}' used for confirmed Female addressee"
                    ));
                }
            }
            for i in 0..norm_tokens.len() {
                if !matches!(norm_tokens[i].as_str(), "أنت" | "انت") {
                    continue;
                }
                let mut adj_idx = i + 1;
                while adj_idx < norm_tokens.len()
                    && matches!(
                        norm_tokens[adj_idx].as_str(),
                        "لست" | "غير" | "حقا" | "حقاً" | "فعلا" | "فعلاً" | "جدا" | "جداً"
                    )
                {
                    adj_idx += 1;
                }
                if let Some(adj) = norm_tokens.get(adj_idx) {
                    if adj != "بخير" && MASC_SINGULAR_PREDICATES.contains(&adj.as_str()) {
                        return Some(format!(
                            "Masculine predicate '{adj}' after 'أنت' used for confirmed Female addressee"
                        ));
                    }
                }
            }
        }
        _ => {}
    }

    // 2. Speaker 1st-person predicate checks (clause-initial ^أنا (?:لستُ? |غير )?<pred>)
    if matches!(norm_tokens.first().map(String::as_str), Some("أنا" | "انا")) {
        let mut pred_idx = 1usize;
        if let Some(mid) = norm_tokens.get(pred_idx) {
            if matches!(mid.as_str(), "لست" | "غير") {
                pred_idx += 1;
            }
        }
        if let Some(pred) = norm_tokens.get(pred_idx) {
            match speaker_gender {
                Some(GenderLabel::Female) => {
                    if MASC_SINGULAR_PREDICATES.contains(&pred.as_str()) {
                        return Some(format!(
                            "Masculine 1st-person predicate '{pred}' used for confirmed Female speaker"
                        ));
                    }
                }
                Some(GenderLabel::Male) => {
                    if FEM_SINGULAR_PREDICATES.contains(&pred.as_str()) {
                        return Some(format!(
                            "Feminine 1st-person predicate '{pred}' used for confirmed Male speaker"
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    None
}

fn normalize_for_forbidden(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            c != '\u{0640}' && c != '\u{0670}' && !('\u{064B}'..='\u{065F}').contains(&c)
        })
        .collect()
}

pub fn sequence_similarity(a: &str, b: &str) -> f64 {
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    if ca.is_empty() && cb.is_empty() {
        return 1.0;
    }
    if ca.is_empty() || cb.is_empty() {
        return 0.0;
    }
    let mut prev = (0..=cb.len()).collect::<Vec<_>>();
    let mut curr = vec![0usize; cb.len() + 1];
    for (i, &ac) in ca.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in cb.iter().enumerate() {
            let cost = if ac == bc { 0 } else { 1 };
            curr[j + 1] = (curr[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    let dist = prev[cb.len()];
    let max_len = ca.len().max(cb.len());
    1.0 - (dist as f64 / max_len as f64)
}

fn has_unbalanced_braces_or_html(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return true;
    }
    for tag in ["i", "b", "u"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        if s.matches(&open).count() != s.matches(&close).count() {
            return true;
        }
    }
    false
}

struct CompiledGlossaryEntry<'a> {
    term: &'a str,
    target: &'a str,
    is_forbidden_entry: bool,
    forbidden_target_re: Option<Regex>,
    forbidden_alt_res: Vec<(&'a str, Regex)>,
    source_term_re: Option<Regex>,
}

fn compile_forbidden_re(term: &str) -> Option<Regex> {
    let norm_t = normalize_for_forbidden(term.trim());
    if norm_t.is_empty() {
        return None;
    }
    let escaped = regex::escape(&norm_t);
    let pat = format!(r"(?:^|[\s\p{{P}}])(?:وال|بال|كال|فال|لل|ال|و|ف|ب|ل|ك)?{escaped}(?:$|[\s\p{{P}}])");
    Regex::new(&pat).ok()
}

fn compile_source_term_re(term: &str) -> Option<Regex> {
    let trimmed = term.trim();
    if trimmed.is_empty() {
        return None;
    }
    let escaped = regex::escape(trimmed);
    let pat = format!(r"(?i)(?:^|[^\p{{L}}\p{{N}}_]){escaped}(?:$|[^\p{{L}}\p{{N}}_])");
    Regex::new(&pat).ok()
}

pub fn lint_cues(
    cues: &[SubtitleCue],
    glossary: &[GlossaryEntry],
    cps_limit: f64,
    cpl_limit: usize,
) -> Vec<QAWarning> {
    lint_cues_for_langs(cues, glossary, cps_limit, cpl_limit, "en", "ar")
}

pub fn lint_cues_for_langs(
    cues: &[SubtitleCue],
    glossary: &[GlossaryEntry],
    cps_limit: f64,
    cpl_limit: usize,
    source_lang: &str,
    target_lang: &str,
) -> Vec<QAWarning> {
    let mut warnings = Vec::new();
    let mut ordered: Vec<&SubtitleCue> = cues.iter().collect();
    ordered.sort_by_key(|c| (c.start_ms, c.id));

    let src_family = resolve_language(source_lang).map(|s| s.script_family);
    let tgt_family = resolve_language(target_lang)
        .map(|s| s.script_family)
        .unwrap_or(ScriptFamily::Arabic);
    let is_arabic_target = is_arabic_language(target_lang);

    let compiled_glossary: Vec<CompiledGlossaryEntry<'_>> = glossary
        .iter()
        .filter_map(|g| {
            let term = g.term.trim();
            let target = g.target.trim();
            if term.is_empty() || target.is_empty() {
                return None;
            }
            let is_forbidden_entry = g.gender.as_deref() == Some("forbidden");
            let forbidden_target_re = if is_forbidden_entry {
                compile_forbidden_re(target)
            } else {
                None
            };
            let forbidden_alt_res = if is_forbidden_entry {
                Vec::new()
            } else {
                g.forbidden_alternatives
                    .iter()
                    .filter_map(|alt| compile_forbidden_re(alt).map(|re| (alt.as_str(), re)))
                    .collect()
            };
            let source_term_re = if is_forbidden_entry {
                None
            } else {
                compile_source_term_re(term)
            };
            Some(CompiledGlossaryEntry {
                term,
                target,
                is_forbidden_entry,
                forbidden_target_re,
                forbidden_alt_res,
                source_term_re,
            })
        })
        .collect();

    for (idx, cue) in ordered.iter().enumerate() {
        if cue.end_ms <= cue.start_ms {
            warnings.push(QAWarning {
                cue_id: cue.id,
                warning_type: QAWarningType::InvalidTiming,
                severity: QASeverity::Error,
                message: "End time must be greater than start time".to_string(),
                auto_fixable: true,
            });
        }

        if idx > 0 {
            let prev = ordered[idx - 1];
            if prev.layer == cue.layer && !is_sign_cue(prev) && !is_sign_cue(cue) && cue.start_ms < prev.end_ms {
                warnings.push(QAWarning {
                    cue_id: cue.id,
                    warning_type: QAWarningType::Overlap,
                    severity: QASeverity::Warning,
                    message: format!("Overlaps with previous cue #{}", prev.id),
                    auto_fixable: true,
                });
            }
        }

        let (clean_src, _) = extract_clean_dialogue(&cue.text);
        let src_has_letters = clean_src.chars().any(|c| c.is_alphabetic());
        let tr = cue.translated_text.trim();

        if tr.is_empty() {
            if src_has_letters {
                warnings.push(QAWarning {
                    cue_id: cue.id,
                    warning_type: QAWarningType::EmptyTarget,
                    severity: QASeverity::Error,
                    message: "Translated text is empty".to_string(),
                    auto_fixable: false,
                });
            }
            continue;
        }

        if has_unbalanced_braces_or_html(tr)
            || raw_byte_re().is_some_and(|re| re.is_match(tr))
            || corrupted_bs_re().is_some_and(|re| re.is_match(tr))
        {
            warnings.push(QAWarning {
                cue_id: cue.id,
                warning_type: QAWarningType::BrokenTag,
                severity: QASeverity::Error,
                message: "Broken ASS/HTML tag, raw byte token, or corrupted backslash".to_string(),
                auto_fixable: true,
            });
        }

        let visible = visible_arabic_text(tr);
        let dur_sec = ((cue.end_ms - cue.start_ms).max(1) as f64) / 1000.0;
        let visible_chars = visible.chars().filter(|c| !c.is_whitespace()).count();
        let cps = visible_chars as f64 / dur_sec;
        if cps > cps_limit {
            warnings.push(QAWarning {
                cue_id: cue.id,
                warning_type: QAWarningType::CpsTooHigh,
                severity: QASeverity::Warning,
                message: format!("Reading speed too high ({cps:.1} CPS > {cps_limit:.1})"),
                auto_fixable: false,
            });
        }

        let lines: Vec<&str> = visible.lines().collect();
        if lines.len() > 2 || lines.iter().any(|l| l.chars().count() > cpl_limit) {
            warnings.push(QAWarning {
                cue_id: cue.id,
                warning_type: QAWarningType::LineTooLong,
                severity: QASeverity::Warning,
                message: format!("Line exceeds {cpl_limit} chars or 2 lines"),
                auto_fixable: true,
            });
        }

        let leaked_latin: Vec<&str> = if tgt_family == ScriptFamily::Latin {
            Vec::new()
        } else {
            latin_word_re()
                .into_iter()
                .flat_map(|re| re.find_iter(&visible))
                .map(|m| m.as_str())
                .filter(|w| {
                    !glossary
                        .iter()
                        .any(|g| g.keep_original && g.term.trim().eq_ignore_ascii_case(w))
                })
                .collect()
        };
        let target_allows_cjk = matches!(
            tgt_family,
            ScriptFamily::Japanese | ScriptFamily::Korean | ScriptFamily::Chinese
        );
        let leaked_cjk = !target_allows_cjk && visible.chars().any(is_cjk_char);
        let leaked_arabic = tgt_family != ScriptFamily::Arabic
            && src_family == Some(ScriptFamily::Arabic)
            && core_has_arabic_char(&visible);
        let leaked_cyrillic = tgt_family != ScriptFamily::Cyrillic
            && src_family == Some(ScriptFamily::Cyrillic)
            && visible.chars().any(is_cyrillic_char);
        if !leaked_latin.is_empty() || leaked_cjk || leaked_arabic || leaked_cyrillic {
            warnings.push(QAWarning {
                cue_id: cue.id,
                warning_type: QAWarningType::LeakedEnglish,
                severity: QASeverity::Error,
                message: "Untranslated source-script characters leaked into target".to_string(),
                auto_fixable: false,
            });
        }

        if is_arabic_target {
            if let Some(reason) = detect_arabic_gender_mismatch(cue, tr) {
                warnings.push(QAWarning {
                    cue_id: cue.id,
                    warning_type: QAWarningType::GenderMismatch,
                    severity: QASeverity::Warning,
                    message: reason,
                    auto_fixable: false,
                });
            }
        }

        if idx > 0 {
            let prev = ordered[idx - 1];
            let prev_tr = visible_arabic_text(prev.translated_text.trim());
            let (prev_src, _) = extract_clean_dialogue(&prev.text);
            if !prev_tr.is_empty() && !clean_src.is_empty() && !prev_src.is_empty() {
                let tr_sim = sequence_similarity(&prev_tr, &visible);
                let src_sim = sequence_similarity(&prev_src, &clean_src);
                if tr_sim >= 0.65 && src_sim < 0.60 {
                    warnings.push(QAWarning {
                        cue_id: cue.id,
                        warning_type: QAWarningType::LineShift,
                        severity: QASeverity::Warning,
                        message: "Target matches previous cue despite different source (possible line shift or bleed)".to_string(),
                        auto_fixable: false,
                    });
                }
            }
        }

        let src_words = clean_src.split_whitespace().count();
        let tgt_words = visible.split_whitespace().count();
        if src_words > 0 && src_words <= 4 && tgt_words >= src_words * 5 + 6 {
            warnings.push(QAWarning {
                cue_id: cue.id,
                warning_type: QAWarningType::ContextBleed,
                severity: QASeverity::Warning,
                message: "Suspicious sentence expansion / context bleed".to_string(),
                auto_fixable: false,
            });
        }

        if idx >= 2 {
            let p1 = visible_arabic_text(ordered[idx - 1].translated_text.trim());
            let p2 = visible_arabic_text(ordered[idx - 2].translated_text.trim());
            if !visible.is_empty() && visible == p1 && visible == p2 {
                let s0 = clean_src.to_ascii_lowercase();
                let s1 = extract_clean_dialogue(&ordered[idx - 1].text).0.to_ascii_lowercase();
                if s0 != s1 {
                    warnings.push(QAWarning {
                        cue_id: cue.id,
                        warning_type: QAWarningType::ContextBleed,
                        severity: QASeverity::Error,
                        message: "Batch repetition detected across distinct source lines".to_string(),
                        auto_fixable: false,
                    });
                }
            }
        }

        let norm_visible = if compiled_glossary.is_empty() {
            String::new()
        } else {
            normalize_for_forbidden(&visible)
        };
        for g in &compiled_glossary {
            if g.is_forbidden_entry {
                if g.forbidden_target_re
                    .as_ref()
                    .is_some_and(|re| re.is_match(&norm_visible))
                {
                    warnings.push(QAWarning {
                        cue_id: cue.id,
                        warning_type: QAWarningType::ForbiddenTerm,
                        severity: QASeverity::Error,
                        message: format!(
                            "Forbidden translation '{}' used for '{}'",
                            g.target, g.term
                        ),
                        auto_fixable: false,
                    });
                }
                continue;
            }
            for (alt, re) in &g.forbidden_alt_res {
                if re.is_match(&norm_visible) {
                    warnings.push(QAWarning {
                        cue_id: cue.id,
                        warning_type: QAWarningType::ForbiddenTerm,
                        severity: QASeverity::Error,
                        message: format!("Forbidden alternative '{alt}' used for '{}'", g.term),
                        auto_fixable: false,
                    });
                }
            }
            let src_contains_term = g
                .source_term_re
                .as_ref()
                .is_some_and(|re| re.is_match(&clean_src));
            if src_contains_term && !visible.contains(g.target) {
                warnings.push(QAWarning {
                    cue_id: cue.id,
                    warning_type: QAWarningType::GlossaryMismatch,
                    severity: QASeverity::Warning,
                    message: format!(
                        "Expected glossary target '{}' for '{}'",
                        g.target, g.term
                    ),
                    auto_fixable: false,
                });
            }
        }
    }

    warnings
}

pub fn summarize_qa_warnings(
    warnings: &[QAWarning],
    auto_fix_applied: bool,
    auto_fixes_count: usize,
) -> BatchEpisodeQaSummary {
    let mut error_count = 0usize;
    let mut warning_count = 0usize;
    let mut info_count = 0usize;
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for w in warnings {
        match w.severity {
            QASeverity::Error => error_count += 1,
            QASeverity::Warning => warning_count += 1,
            QASeverity::Info => info_count += 1,
        }
        let key = match w.warning_type {
            QAWarningType::Overlap => "overlap",
            QAWarningType::CpsTooHigh => "cps_too_high",
            QAWarningType::LineTooLong => "line_too_long",
            QAWarningType::EmptyTarget => "empty_target",
            QAWarningType::BrokenTag => "broken_tag",
            QAWarningType::InvalidTiming => "invalid_timing",
            QAWarningType::LineShift => "line_shift",
            QAWarningType::LeakedEnglish => "leaked_english",
            QAWarningType::ContextBleed => "context_bleed",
            QAWarningType::GlossaryMismatch => "glossary_mismatch",
            QAWarningType::ForbiddenTerm => "forbidden_term",
            QAWarningType::GenderMismatch => "gender_mismatch",
        }
        .to_string();
        *counts.entry(key).or_insert(0) += 1;
    }

    let mut top_issues: Vec<(String, usize)> = counts.into_iter().collect();
    top_issues.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_issues.truncate(4);

    BatchEpisodeQaSummary {
        total_warnings: warnings.len(),
        error_count,
        warning_count,
        info_count,
        auto_fix_applied,
        auto_fixes_count,
        top_issues,
    }
}

pub fn auto_fix_all(cues: &mut [SubtitleCue], min_gap_ms: i64) -> usize {
    auto_fix_all_for_lang(cues, min_gap_ms, "ar")
}

pub fn auto_fix_all_for_lang(
    cues: &mut [SubtitleCue],
    min_gap_ms: i64,
    target_lang: &str,
) -> usize {
    let is_arabic_target = is_arabic_language(target_lang);
    let locked_timings: std::collections::HashMap<i64, (i64, i64)> = cues
        .iter()
        .filter(|c| c.review_status.is_locked())
        .map(|c| (c.id, (c.start_ms, c.end_ms)))
        .collect();

    let mut fixes = 0usize;
    for cue in cues.iter_mut() {
        if cue.review_status.is_locked() {
            continue;
        }
        if cue.end_ms <= cue.start_ms {
            cue.end_ms = cue.start_ms + 1000;
            fixes += 1;
        }
        let orig = cue.translated_text.clone();
        if orig.trim().is_empty() {
            continue;
        }
        let mut fixed = clean_corrupted_backslashes(&orig);
        fixed = strip_raw_byte_tokens_and_stray_html(&fixed);
        fixed = sanitize_ass_tags(&fixed);
        if is_arabic_target {
            let vis = visible_arabic_text(&fixed);
            if vis.lines().any(|l| l.chars().count() > 42) {
                fixed = balance_arabic_lines(&fixed, 2);
            }
        }
        if fixed != orig {
            cue.translated_text = fixed;
            fixes += 1;
        }
    }
    let before: Vec<(i64, i64)> = cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
    enforce_minimum_gap(cues, min_gap_ms);
    if !locked_timings.is_empty() {
        for cue in cues.iter_mut() {
            if let Some(&(s, e)) = locked_timings.get(&cue.id) {
                cue.start_ms = s;
                cue.end_ms = e;
            }
        }
    }
    for (i, c) in cues.iter().enumerate() {
        if (c.start_ms, c.end_ms) != before[i] && !c.review_status.is_locked() {
            fixes += 1;
        }
    }
    fixes
}

pub fn normalize_glossary_terms(cues: &mut [SubtitleCue], glossary: &[GlossaryEntry]) -> usize {
    let mut updated = 0usize;
    let stopwords: HashSet<&str> = ["في", "من", "على", "إلى", "عن", "أن", "إن", "لا", "ما"]
        .into_iter()
        .collect();

    let compiled: Vec<(Regex, &str, Vec<&str>)> = glossary
        .iter()
        .filter_map(|g| {
            let term = g.term.trim();
            let target = g.target.trim();
            if term.is_empty() || target.is_empty() || g.gender.as_deref() == Some("forbidden") {
                return None;
            }
            let alts: Vec<&str> = g
                .forbidden_alternatives
                .iter()
                .map(|a| a.trim())
                .filter(|a| !a.is_empty() && !stopwords.contains(*a))
                .collect();
            if alts.is_empty() {
                return None;
            }
            let re = compile_source_term_re(term)?;
            Some((re, target, alts))
        })
        .collect();

    if compiled.is_empty() {
        return 0;
    }

    for cue in cues.iter_mut() {
        if cue.review_status.is_locked() {
            continue;
        }
        let mut tr = cue.translated_text.clone();
        if tr.trim().is_empty() {
            continue;
        }
        let (clean_src, _) = extract_clean_dialogue(&cue.text);
        let mut changed = false;

        for (source_re, target, alts) in &compiled {
            if !source_re.is_match(&clean_src) {
                continue;
            }
            for alt_t in alts {
                if tr.contains(*alt_t) {
                    tr = tr.replace(*alt_t, target);
                    changed = true;
                }
            }
        }

        if changed {
            cue.translated_text = tr;
            updated += 1;
        }
    }

    updated
}

fn has_arabic_char(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

fn is_qc_protected_status(status: CueReviewStatus) -> bool {
    matches!(status, CueReviewStatus::Locked | CueReviewStatus::Reviewed)
}

const AMBIGUOUS_ARABIC_HOMOGRAPHS: &[&str] = &[
    "أنت", "علم", "شعر", "ملك", "قبل", "بعد", "كتب", "قتل", "سلم", "دين", "علي",
];

#[derive(Debug, Clone, Copy, Default)]
pub struct QcScanOptions {
    pub check_diacritics: bool,
}

fn find_undiacritized_homographs(masked: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for raw_tok in masked.split(|c: char| {
        c.is_whitespace()
            || is_bidi_control(c)
            || matches!(
                c,
                '.' | '!'
                    | '؟'
                    | '?'
                    | '،'
                    | '؛'
                    | '…'
                    | ':'
                    | ','
                    | ';'
                    | '-'
                    | '—'
                    | '"'
                    | '\''
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '«'
                    | '»'
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
            )
    }) {
        if raw_tok.is_empty() || raw_tok.contains("__SNTAG") {
            continue;
        }
        if let Some(&word) = AMBIGUOUS_ARABIC_HOMOGRAPHS.iter().find(|&&w| w == raw_tok) {
            if !found.contains(&word) {
                found.push(word);
            }
        }
    }
    found
}

fn has_bidi_control_clutter(masked: &str) -> bool {
    let mut prev_bidi: Option<char> = None;
    let mut rle_depth = 0i32;
    let mut lre_depth = 0i32;
    for ch in masked.chars() {
        match ch {
            '\u{200F}' | '\u{200E}' => {
                if prev_bidi == Some(ch) {
                    return true;
                }
                prev_bidi = Some(ch);
            }
            '\u{202B}' => {
                rle_depth += 1;
                prev_bidi = None;
            }
            '\u{202A}' => {
                lre_depth += 1;
                prev_bidi = None;
            }
            '\u{202C}' => {
                if rle_depth > 0 {
                    rle_depth -= 1;
                } else if lre_depth > 0 {
                    lre_depth -= 1;
                } else {
                    return true;
                }
                prev_bidi = None;
            }
            _ => prev_bidi = None,
        }
    }
    rle_depth != 0 || lre_depth != 0 || masked.contains('\u{200E}') || masked.contains('\u{202A}')
}

fn normalize_arabic_punctuation_outside_tags(text: &str) -> (String, usize) {
    if !has_arabic_char(text) {
        return (text.to_string(), 0);
    }

    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut fixes = 0usize;

    for i in 0..chars.len() {
        let ch = chars[i];
        let prev_is_ar = i > 0 && ('\u{0600}'..='\u{06FF}').contains(&chars[i - 1]);
        let next_is_ar = i + 1 < chars.len() && ('\u{0600}'..='\u{06FF}').contains(&chars[i + 1]);
        let prev_is_latin_or_digit = i > 0 && chars[i - 1].is_ascii_alphanumeric();
        let next_is_latin_or_digit = i + 1 < chars.len() && chars[i + 1].is_ascii_alphanumeric();

        match ch {
            '?' if (prev_is_ar || next_is_ar) && !prev_is_latin_or_digit => {
                out.push('؟');
                fixes += 1;
            }
            ',' if (prev_is_ar || next_is_ar) && !(prev_is_latin_or_digit && next_is_latin_or_digit) => {
                out.push('،');
                fixes += 1;
            }
            ';' if (prev_is_ar || next_is_ar) && !prev_is_latin_or_digit => {
                out.push('؛');
                fixes += 1;
            }
            _ => out.push(ch),
        }
    }

    if out.contains(')') && out.contains('(') {
        if let (Some(c_pos), Some(o_pos)) = (out.find(')'), out.find('(')) {
            if c_pos < o_pos && out.matches('(').count() == out.matches(')').count() {
                let swapped: String = out
                    .chars()
                    .map(|c| match c {
                        '(' => ')',
                        ')' => '(',
                        other => other,
                    })
                    .collect();
                if swapped != out {
                    out = swapped;
                    fixes += 1;
                }
            }
        }
    }

    (out, fixes)
}

fn has_arabic_ascii_punctuation(masked: &str) -> bool {
    if !has_arabic_char(masked) {
        return false;
    }
    let (_, fixes) = normalize_arabic_punctuation_outside_tags(masked);
    fixes > 0
}

/// Scans cues for commercial Auto-QC issues across CPS, CPL, overlaps, negative durations,
/// corrupted ASS tags, Arabic RTL/BiDi punctuation & marks, line balance, and glossary rules.
pub fn scan_qc_issues(
    cues: &[SubtitleCue],
    glossary: &[GlossaryEntry],
    cps_limit: f64,
    cpl_limit: usize,
) -> Vec<QcIssue> {
    scan_qc_issues_with_options(cues, glossary, cps_limit, cpl_limit, QcScanOptions::default())
}

/// Scans cues with optional lint rules such as disambiguation diacritics checking.
pub fn scan_qc_issues_with_options(
    cues: &[SubtitleCue],
    glossary: &[GlossaryEntry],
    cps_limit: f64,
    cpl_limit: usize,
    opts: QcScanOptions,
) -> Vec<QcIssue> {
    scan_qc_issues_for_langs(cues, glossary, cps_limit, cpl_limit, "en", "ar", opts)
}

pub fn scan_qc_issues_for_langs(
    cues: &[SubtitleCue],
    glossary: &[GlossaryEntry],
    cps_limit: f64,
    cpl_limit: usize,
    source_lang: &str,
    target_lang: &str,
    opts: QcScanOptions,
) -> Vec<QcIssue> {
    let mut issues = Vec::new();
    let is_arabic_target = is_arabic_language(target_lang);
    let legacy = lint_cues_for_langs(cues, glossary, cps_limit, cpl_limit, source_lang, target_lang);

    for w in legacy {
        let (category, auto_fixable, code) = match w.warning_type {
            QAWarningType::CpsTooHigh => (QcIssueCategory::Cps, false, "cps_high"),
            QAWarningType::LineTooLong => (QcIssueCategory::Cpl, true, "cpl_high"),
            QAWarningType::Overlap => (QcIssueCategory::TimingOverlap, true, "timing_overlap"),
            QAWarningType::InvalidTiming => {
                (QcIssueCategory::NegativeDuration, true, "invalid_timing")
            }
            QAWarningType::BrokenTag => (QcIssueCategory::AssTag, true, "broken_ass_tag"),
            QAWarningType::GlossaryMismatch => (QcIssueCategory::Glossary, true, "glossary_mismatch"),
            QAWarningType::ForbiddenTerm => (QcIssueCategory::Glossary, true, "forbidden_term"),
            QAWarningType::GenderMismatch => {
                (QcIssueCategory::GenderMismatch, false, "gender_mismatch")
            }
            _ => (QcIssueCategory::Other, false, "qa_warning"),
        };
        issues.push(QcIssue {
            cue_id: w.cue_id,
            category,
            severity: w.severity,
            code: code.to_string(),
            message: w.message,
            auto_fixable,
            suggested_fix: None,
        });
    }

    for cue in cues {
        let tr = cue.translated_text.trim();
        if tr.is_empty() {
            continue;
        }
        let protected = protect_ass_tags(&cue.translated_text);
        if protected.is_vector_drawing {
            continue;
        }

        if is_arabic_target {
            let (canonical_bidi, bidi_fixes) = canonicalize_arabic_bidi(&protected.masked);
            if bidi_fixes > 0 {
                let had_controls = protected.masked.chars().any(is_bidi_control);
                let (code, message) = if has_bidi_control_clutter(&protected.masked)
                    || (had_controls && canonical_bidi.chars().count() < protected.masked.chars().count())
                {
                    (
                        "bidi_control_clutter",
                        "Duplicate, unbalanced, or stray BiDi control marks detected.",
                    )
                } else {
                    (
                        "bidi_player_compat",
                        "Missing player-compatibility BiDi anchors (RLM/RLE) for Arabic text.",
                    )
                };
                issues.push(QcIssue {
                    cue_id: cue.id,
                    category: QcIssueCategory::ArabicRtlBidi,
                    severity: QASeverity::Info,
                    code: code.to_string(),
                    message: message.to_string(),
                    auto_fixable: true,
                    suggested_fix: None,
                });
            }

            if has_arabic_ascii_punctuation(&protected.masked) {
                issues.push(QcIssue {
                    cue_id: cue.id,
                    category: QcIssueCategory::ArabicRtlBidi,
                    severity: QASeverity::Warning,
                    code: "arabic_punctuation_bidi".to_string(),
                    message: "ASCII punctuation or inverted brackets inside Arabic text.".to_string(),
                    auto_fixable: true,
                    suggested_fix: None,
                });
            }

            if opts.check_diacritics {
                let ambiguous = find_undiacritized_homographs(&protected.masked);
                if !ambiguous.is_empty() {
                    issues.push(QcIssue {
                        cue_id: cue.id,
                        category: QcIssueCategory::ArabicDiacritics,
                        severity: QASeverity::Info,
                        code: "arabic_diacritics_ambiguity".to_string(),
                        message: format!(
                            "Consider disambiguation diacritics for: {}",
                            ambiguous.join("، ")
                        ),
                        auto_fixable: false,
                        suggested_fix: None,
                    });
                }
            }
        }

        let vis = visible_arabic_text(&cue.translated_text);
        let lines: Vec<&str> = vis.lines().collect();
        if lines.len() == 2 {
            let l0 = lines[0].chars().count();
            let l1 = lines[1].chars().count();
            if l0.abs_diff(l1) > 22 && l0.max(l1) > 32 {
                issues.push(QcIssue {
                    cue_id: cue.id,
                    category: QcIssueCategory::LineBalance,
                    severity: QASeverity::Info,
                    code: "unbalanced_lines".to_string(),
                    message: format!("Unbalanced 2-line wrap ({l0} / {l1} chars)."),
                    auto_fixable: true,
                    suggested_fix: None,
                });
            }
        }
    }

    issues
}

/// Runs a deterministic, strictly idempotent Auto-Fix pass on safe QC issues.
///
/// - Skips `Locked` and `Reviewed` cues.
/// - Protects `.ass` override tags via `TagGuardian` before text transforms and verifies restoration.
/// - Never duplicates RLM/LRM BiDi marks, so a second run produces 0 additional changes.
/// - Returns `(summary, modified_cue_ids)`.
pub fn auto_fix_safe_issues(
    project_id: &str,
    cues: &mut [SubtitleCue],
    glossary: &[GlossaryEntry],
    min_gap_ms: i64,
    cps_limit: f64,
    cpl_limit: usize,
) -> (QcAutoFixSummary, Vec<i64>) {
    auto_fix_safe_issues_for_langs(
        project_id,
        cues,
        glossary,
        min_gap_ms,
        cps_limit,
        cpl_limit,
        "en",
        "ar",
    )
}

#[allow(clippy::too_many_arguments)]
pub fn auto_fix_safe_issues_for_langs(
    project_id: &str,
    cues: &mut [SubtitleCue],
    glossary: &[GlossaryEntry],
    min_gap_ms: i64,
    cps_limit: f64,
    cpl_limit: usize,
    source_lang: &str,
    target_lang: &str,
) -> (QcAutoFixSummary, Vec<i64>) {
    let is_arabic_target = is_arabic_language(target_lang);
    let mut summary = QcAutoFixSummary {
        project_id: project_id.to_string(),
        scanned_cues: cues.len(),
        ..Default::default()
    };
    let mut modified_ids = HashSet::new();

    let protected_timings: std::collections::HashMap<i64, (i64, i64)> = cues
        .iter()
        .filter(|c| is_qc_protected_status(c.review_status))
        .map(|c| (c.id, (c.start_ms, c.end_ms)))
        .collect();

    for cue in cues.iter_mut() {
        if is_qc_protected_status(cue.review_status) {
            summary.skipped_locked_cues += 1;
            continue;
        }

        let mut cue_changed = false;

        if cue.end_ms <= cue.start_ms {
            cue.end_ms = cue.start_ms + 1000;
            summary.timing_fixes += 1;
            summary.total_fixes += 1;
            cue_changed = true;
        }

        let orig = cue.translated_text.clone();
        if !orig.trim().is_empty() {
            let tr_protected = protect_ass_tags(&orig);

            if !tr_protected.is_vector_drawing {
                let mut masked = tr_protected.masked.clone();

                let cleaned_bs = clean_corrupted_backslashes(&masked);
                if cleaned_bs != masked {
                    masked = cleaned_bs;
                    summary.tag_repairs += 1;
                    summary.total_fixes += 1;
                }
                let cleaned_html = strip_raw_byte_tokens_and_stray_html(&masked);
                if cleaned_html != masked {
                    masked = cleaned_html;
                    summary.tag_repairs += 1;
                    summary.total_fixes += 1;
                }

                if is_arabic_target {
                    let (punct_clean, punct_fixes) =
                        normalize_arabic_punctuation_outside_tags(&masked);
                    if punct_fixes > 0 {
                        masked = punct_clean;
                        summary.punctuation_fixes += punct_fixes;
                        summary.total_fixes += punct_fixes;
                    }

                    let (bidi_clean, bidi_fixes) = canonicalize_arabic_bidi(&masked);
                    if bidi_fixes > 0 {
                        masked = bidi_clean;
                        summary.bidi_fixes += bidi_fixes;
                        summary.total_fixes += bidi_fixes;
                    }
                }

                let (mut restored, tr_report) = restore_and_repair_ass_tags(&tr_protected, &masked);
                if tr_report.repaired_tag_count > 0 {
                    summary.tag_repairs += tr_report.repaired_tag_count;
                    summary.total_fixes += tr_report.repaired_tag_count;
                }

                if is_arabic_target {
                    let vis = visible_arabic_text(&restored);
                    let too_long = vis.lines().any(|l| l.chars().count() > cpl_limit);
                    let lines: Vec<&str> = vis.lines().collect();
                    let unbalanced = lines.len() == 2
                        && lines[0].chars().count().abs_diff(lines[1].chars().count()) > 22
                        && lines[0].chars().count().max(lines[1].chars().count()) > 32;
                    if (too_long || unbalanced)
                        && !restored.contains("\\pos(")
                        && !restored.contains("\\move(")
                    {
                        let balanced = balance_arabic_lines(&restored, 2);
                        let after_protected = protect_ass_tags(&balanced);
                        let tags_ok = tr_protected
                            .tokens
                            .iter()
                            .filter(|t| t.starts_with('{'))
                            .all(|t| after_protected.tokens.contains(t));
                        if tags_ok && balanced != restored {
                            restored = balanced;
                            summary.line_wrap_fixes += 1;
                            summary.total_fixes += 1;
                        }
                    }
                }

                let sanitized = sanitize_ass_tags(&restored);
                if sanitized != restored {
                    let check_prot = protect_ass_tags(&sanitized);
                    let orig_blocks_ok = tr_protected
                        .tokens
                        .iter()
                        .filter(|t| t.starts_with('{'))
                        .all(|t| check_prot.tokens.contains(t));
                    if orig_blocks_ok {
                        restored = sanitized;
                        summary.tag_repairs += 1;
                        summary.total_fixes += 1;
                    }
                }

                if restored != orig {
                    cue.translated_text = restored;
                    cue_changed = true;
                }
            }
        }

        if cue_changed {
            modified_ids.insert(cue.id);
        }
    }

    let before: Vec<(i64, i64)> = cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
    enforce_minimum_gap(cues, min_gap_ms);
    if !protected_timings.is_empty() {
        for cue in cues.iter_mut() {
            if let Some(&(s, e)) = protected_timings.get(&cue.id) {
                cue.start_ms = s;
                cue.end_ms = e;
            }
        }
    }
    for (i, c) in cues.iter().enumerate() {
        if (c.start_ms, c.end_ms) != before[i] && !is_qc_protected_status(c.review_status) {
            summary.timing_fixes += 1;
            summary.total_fixes += 1;
            modified_ids.insert(c.id);
        }
    }

    let mut ordered_ids: Vec<i64> = modified_ids.into_iter().collect();
    ordered_ids.sort_unstable();
    summary.fixed_cues = ordered_ids.len();
    summary.remaining_issues = scan_qc_issues_for_langs(
        cues,
        glossary,
        cps_limit,
        cpl_limit,
        source_lang,
        target_lang,
        QcScanOptions::default(),
    )
    .len();

    (summary, ordered_ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lint_cues_uses_word_boundary_for_glossary_source_terms() {
        let cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 2000,
                text: "Please catch the army truck.".to_string(),
                translated_text: "أمسك بشاحنة الجيش.".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2500,
                end_ms: 4500,
                text: "The cat hurt its arm!".to_string(),
                translated_text: "تألم الحيوان!".to_string(),
                ..Default::default()
            },
        ];
        let glossary = vec![
            GlossaryEntry {
                term: "cat".to_string(),
                target: "قطة".to_string(),
                ..Default::default()
            },
            GlossaryEntry {
                term: "arm".to_string(),
                target: "ذراع".to_string(),
                ..Default::default()
            },
        ];
        let warnings = lint_cues(&cues, &glossary, 25.0, 42);
        let mismatches: Vec<(i64, String)> = warnings
            .into_iter()
            .filter(|w| w.warning_type == QAWarningType::GlossaryMismatch)
            .map(|w| (w.cue_id, w.message))
            .collect();
        // No false positives on "catch" / "army" in cue 1.
        assert!(mismatches.iter().all(|(id, _)| *id != 1));
        // Real matches for "cat" and "arm" in cue 2.
        assert_eq!(mismatches.len(), 2);
    }

    #[test]
    fn normalize_glossary_terms_uses_word_boundary_for_source_terms() {
        let mut cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 2000,
                text: "Please catch the army truck.".to_string(),
                translated_text: "أمسك بهرة وساعد الجيش.".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2500,
                end_ms: 4500,
                text: "The cat hurt its arm!".to_string(),
                translated_text: "أصابت الهرة ساعدها!".to_string(),
                ..Default::default()
            },
        ];
        let glossary = vec![
            GlossaryEntry {
                term: "cat".to_string(),
                target: "قطة".to_string(),
                forbidden_alternatives: vec!["هرة".to_string()],
                ..Default::default()
            },
            GlossaryEntry {
                term: "arm".to_string(),
                target: "ذراع".to_string(),
                forbidden_alternatives: vec!["ساعد".to_string()],
                ..Default::default()
            },
        ];

        let updated = normalize_glossary_terms(&mut cues, &glossary);
        assert_eq!(updated, 1);
        // Cue 1 must remain untouched: "catch" and "army" are partial-word non-matches.
        assert_eq!(cues[0].translated_text, "أمسك بهرة وساعد الجيش.");
        // Cue 2 has exact word-boundary matches for "cat" and "arm" and must be normalized.
        assert_eq!(cues[1].translated_text, "أصابت القطة ذراعها!");
    }

    #[test]
    fn static_regexes_compile() {
        assert!(ass_tag_re().is_some());
        assert!(latin_word_re().is_some());
        assert!(raw_byte_re().is_some());
        assert!(corrupted_bs_re().is_some());
    }

    #[test]
    fn diacritics_lint_is_opt_in_and_consolidated_per_cue() {
        let cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 2000,
                text: "Who are you?".to_string(),
                translated_text: "أنت تعرف علم الكتب".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2500,
                end_ms: 4500,
                text: "Already vocalized".to_string(),
                translated_text: "أَنتَ بخير".to_string(),
                ..Default::default()
            },
        ];

        let default_issues = scan_qc_issues(&cues, &[], 20.0, 42);
        assert!(default_issues
            .iter()
            .all(|i| i.category != QcIssueCategory::ArabicDiacritics));

        let opts_issues = scan_qc_issues_with_options(
            &cues,
            &[],
            20.0,
            42,
            QcScanOptions {
                check_diacritics: true,
            },
        );
        let diacritic_issues: Vec<_> = opts_issues
            .iter()
            .filter(|i| i.category == QcIssueCategory::ArabicDiacritics)
            .collect();
        assert_eq!(diacritic_issues.len(), 1);
        assert_eq!(diacritic_issues[0].cue_id, 1);
        assert_eq!(diacritic_issues[0].code, "arabic_diacritics_ambiguity");
        assert!(!diacritic_issues[0].auto_fixable);
    }

    #[test]
    fn anchored_arabic_bidi_produces_zero_bidi_qc_warnings() {
        use crate::formatting::anchor_arabic_bidi;

        let samples = vec![
            r"{\an8}مرحبا!",
            r"{\an8}مرحبا بكم{\i0}",
            r"{\pos(640,120)}وصل Goku!",
            "مرحبا بكم في عالم جديد",
        ];
        let cues: Vec<SubtitleCue> = samples
            .into_iter()
            .enumerate()
            .map(|(i, s)| SubtitleCue {
                id: i as i64 + 1,
                start_ms: (i as i64) * 3000,
                end_ms: (i as i64) * 3000 + 2500,
                text: "Hello world".to_string(),
                translated_text: anchor_arabic_bidi(s),
                ..Default::default()
            })
            .collect();

        let issues = scan_qc_issues_with_options(&cues, &[], 25.0, 42, QcScanOptions::default());
        let bidi_issues: Vec<_> = issues
            .iter()
            .filter(|i| i.category == QcIssueCategory::ArabicRtlBidi)
            .collect();
        assert!(
            bidi_issues.is_empty(),
            "Expected zero ArabicRtlBidi warnings for anchored output, got: {bidi_issues:?}"
        );
    }

    #[test]
    fn lint_cues_for_langs_respects_latin_and_cjk_targets() {
        let es_cues = vec![SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            text: "Hello there!".to_string(),
            translated_text: "¡Hola! ¿Cómo estás?".to_string(),
            ..Default::default()
        }];
        let es_warnings = lint_cues_for_langs(&es_cues, &[], 25.0, 42, "en", "es");
        assert!(
            es_warnings.iter().all(|w| w.warning_type != QAWarningType::LeakedEnglish),
            "Spanish target should not trigger LeakedEnglish: {es_warnings:?}"
        );

        let ja_to_en_leaked = vec![SubtitleCue {
            id: 2,
            start_ms: 0,
            end_ms: 3000,
            text: "こんにちは".to_string(),
            translated_text: "Hello こんにちは".to_string(),
            ..Default::default()
        }];
        let leaked_warnings = lint_cues_for_langs(&ja_to_en_leaked, &[], 25.0, 42, "ja", "en");
        assert!(
            leaked_warnings
                .iter()
                .any(|w| w.warning_type == QAWarningType::LeakedEnglish),
            "Expected leaked Japanese in English target to be flagged"
        );
    }

    #[test]
    fn detect_arabic_gender_mismatch_enforces_strict_closed_lists() {
        let male_addr = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 3000,
            text: "Listen to me!".to_string(),
            addressee_gender: Some(GenderLabel::Male),
            ..Default::default()
        };
        assert!(detect_arabic_gender_mismatch(&male_addr, "اسمعي جيداً").is_some());
        assert!(detect_arabic_gender_mismatch(&male_addr, "ماذا تفعلين؟").is_some());
        assert!(detect_arabic_gender_mismatch(&male_addr, "أنتِ على حق").is_some());
        // Root-nun stems must NOT trigger false positives
        assert!(detect_arabic_gender_mismatch(&male_addr, "هل تستهين بي؟").is_none());
        assert!(detect_arabic_gender_mismatch(&male_addr, "كيف تستعين به؟").is_none());
        // Quoted or 3rd-person subordination must NOT trigger false positives
        assert!(detect_arabic_gender_mismatch(&male_addr, "قالت: اسمعي جيداً").is_none());
        assert!(detect_arabic_gender_mismatch(&male_addr, "«اسمعي جيداً»").is_none());
        assert!(detect_arabic_gender_mismatch(&male_addr, "\"اسمعي جيداً\"").is_none());
        // Ambiguous verb "تكون" must NOT trigger false positives
        assert!(detect_arabic_gender_mismatch(&male_addr, "لن تكون وحيداً").is_none());

        let female_addr = SubtitleCue {
            id: 2,
            start_ms: 0,
            end_ms: 3000,
            text: "Are you sure?".to_string(),
            addressee_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        assert!(detect_arabic_gender_mismatch(&female_addr, "هل أنت متأكد؟").is_some());
        assert!(detect_arabic_gender_mismatch(&female_addr, "انتظر يا رجل").is_some());
        assert!(detect_arabic_gender_mismatch(&female_addr, "أنتَ محق").is_some());
        // Neutral 'بخير' must NOT trigger
        assert!(detect_arabic_gender_mismatch(&female_addr, "هل أنت بخير؟").is_none());

        let female_spk = SubtitleCue {
            id: 3,
            start_ms: 0,
            end_ms: 3000,
            text: "I am sorry".to_string(),
            speaker_gender: Some(GenderLabel::Female),
            ..Default::default()
        };
        assert!(detect_arabic_gender_mismatch(&female_spk, "أنا آسف").is_some());
        assert!(detect_arabic_gender_mismatch(&female_spk, "أنا لست متأكد").is_some());
        assert!(detect_arabic_gender_mismatch(&female_spk, "أنا آسفة").is_none());

        let male_spk = SubtitleCue {
            id: 4,
            start_ms: 0,
            end_ms: 3000,
            text: "I am ready".to_string(),
            translated_text: "أنا مستعدة".to_string(),
            speaker_gender: Some(GenderLabel::Male),
            ..Default::default()
        };
        assert!(detect_arabic_gender_mismatch(&male_spk, "أنا مستعدة").is_some());
        assert!(detect_arabic_gender_mismatch(&male_spk, "أنا مستعد").is_none());

        let qc = scan_qc_issues_for_langs(
            &[male_spk],
            &[],
            25.0,
            42,
            "en",
            "ar",
            QcScanOptions::default(),
        );
        let gm_issue = qc
            .iter()
            .find(|i| i.code == "gender_mismatch")
            .expect("expected gender_mismatch QC issue");
        assert_eq!(gm_issue.category, QcIssueCategory::GenderMismatch);
    }
}
