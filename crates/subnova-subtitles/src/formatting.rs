use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormatMetadata {
    pub leading_tags: String,
    pub trailing_tags: String,
    pub bracket_pair: Option<(String, String)>,
    pub line_count: usize,
    pub has_hard_space: bool,
    pub has_italic_block: bool,
    pub is_symbol_font: bool,
    pub is_vector_drawing: bool,
}

fn symbol_font_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"(?i)\\fn(?:Webdings|Wingdings(?:\s*[23])?|Marlett|Symbol)\b",
    )
}

fn vector_span_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"\{[^}]*\\p[1-9]\d*[^}]*\}[\s\S]*?(?:\{[^}]*\\p0[^}]*\}|$)",
    )
}

fn leading_tags_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"^(?:\{[^}]+\})+")
}

fn trailing_tags_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"(?:\{[^}]+\})+$")
}

fn any_ass_tag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\{[^}]*\}")
}

fn sntag_placeholder_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"__SNTAG[A-Z]*_\d+__")
}

fn raw_byte_token_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"<0x[0-9A-Fa-f]{2}>")
}

fn stray_block_html_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"(?i)</?(?:div|p|span|br)\b[^>]*/?>")
}

fn corrupted_arabic_backslash_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\\([\u{0600}-\u{06FF}])")
}

fn stutter_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\b([A-Za-z]{1,2})(?:-[A-Za-z]{1,2})*-([A-Za-z]{2,})\b")
}

fn karaoke_tag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"(?i)\{[^}]*\\(?:kf|ko|kt|k)(?:\d+|[\\}\s]|$)[^}]*\}")
}

const BRACKET_PAIRS: [(&str, &str); 6] = [
    ("(", ")"),
    ("[", "]"),
    ("【", "】"),
    ("「", "」"),
    ("『", "』"),
    ("（", "）"),
];

pub fn extract_clean_dialogue(source_text: &str) -> (String, FormatMetadata) {
    let mut meta = FormatMetadata::default();
    if symbol_font_re().is_some_and(|re| re.is_match(source_text)) {
        meta.is_symbol_font = true;
        return (String::new(), meta);
    }

    let without_vec = vector_span_re()
        .map_or_else(|| source_text.to_string(), |re| re.replace_all(source_text, "").into_owned());
    if without_vec.trim().is_empty() && source_text.contains("\\p") {
        meta.is_vector_drawing = true;
        return (String::new(), meta);
    }

    let mut work = without_vec;
    if let Some(m) = leading_tags_re().and_then(|re| re.find(&work)) {
        meta.leading_tags = m.as_str().to_string();
        work = work[m.end()..].to_string();
    }
    if let Some(m) = trailing_tags_re().and_then(|re| re.find(&work)) {
        meta.trailing_tags = m.as_str().to_string();
        work = work[..m.start()].to_string();
    }

    meta.has_hard_space = work.contains("\\h");
    meta.has_italic_block = work.contains("{\\i1}");

    let normalized_breaks = work.replace("\\N", "\n").replace("\\n", "\n");
    meta.line_count = normalized_breaks.lines().count().max(1);

    let stripped_tags = any_ass_tag_re()
        .map_or_else(|| normalized_breaks.clone(), |re| re.replace_all(&normalized_breaks, "").into_owned())
        .replace("\\h", " ");
    let mut clean = stripped_tags.trim().to_string();

    for (open, close) in BRACKET_PAIRS {
        if clean.starts_with(open) && clean.ends_with(close) && clean.len() > open.len() + close.len() {
            let inner = clean[open.len()..clean.len() - close.len()].trim();
            if !inner.is_empty() {
                meta.bracket_pair = Some((open.to_string(), close.to_string()));
                clean = inner.to_string();
                break;
            }
        }
    }

    (clean, meta)
}

pub fn normalize_stutter(text: &str, glossary: &[String]) -> String {
    let Some(re) = stutter_re() else {
        return text.to_string();
    };
    let mut current = text.to_string();
    for _ in 0..3 {
        let next = re
            .replace_all(&current, |caps: &regex::Captures| {
                let prefix = &caps[1];
                let word = &caps[2];
                let full = &caps[0];
                if glossary.iter().any(|g| g.eq_ignore_ascii_case(full)) {
                    return full.to_string();
                }
                if word
                    .chars()
                    .next()
                    .zip(prefix.chars().next())
                    .map(|(a, b)| a.eq_ignore_ascii_case(&b))
                    .unwrap_or(false)
                {
                    word.to_string()
                } else {
                    full.to_string()
                }
            })
            .to_string();
        if next == current {
            break;
        }
        current = next;
    }
    current
}

pub fn clean_corrupted_backslashes(text: &str) -> String {
    let mut out = if subnova_core::languages::has_arabic_char(text) {
        text.replace(['¿', '¡'], "")
    } else {
        text.to_string()
    };
    out = out.replace("\\\\N", "\\N").replace("\\\\n", "\\n").replace("\\\\h", "\\h");
    if let Some(re) = corrupted_arabic_backslash_re() {
        out = re.replace_all(&out, "$1").into_owned();
    }
    out
}

pub fn strip_raw_byte_tokens_and_stray_html(text: &str) -> String {
    let no_bytes = raw_byte_token_re()
        .map_or(std::borrow::Cow::Borrowed(text), |re| re.replace_all(text, ""));
    let no_stray = stray_block_html_re()
        .map_or(std::borrow::Cow::Borrowed(no_bytes.as_ref()), |re| {
            re.replace_all(&no_bytes, "")
        });
    no_stray.trim().to_string()
}

fn balance_ass_braces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_brace = false;
    for ch in text.chars() {
        match ch {
            '{' => {
                if !in_brace {
                    in_brace = true;
                    out.push('{');
                }
            }
            '}' => {
                if in_brace {
                    in_brace = false;
                    out.push('}');
                }
            }
            _ => out.push(ch),
        }
    }
    if in_brace {
        out.push('}');
    }
    out
}

fn split_ass_override_tags(inner: &str) -> Vec<String> {
    let mut collapsed = String::with_capacity(inner.len());
    let mut prev_bs = false;
    for ch in inner.chars() {
        if ch == '\\' {
            if !prev_bs {
                collapsed.push('\\');
                prev_bs = true;
            }
        } else {
            prev_bs = false;
            collapsed.push(ch);
        }
    }

    let mut tags = Vec::new();
    let mut cur = String::new();
    let mut paren_depth = 0usize;
    for ch in collapsed.chars() {
        if ch == '(' {
            paren_depth += 1;
            cur.push(ch);
        } else if ch == ')' {
            paren_depth = paren_depth.saturating_sub(1);
            cur.push(ch);
        } else if ch == '\\' && paren_depth == 0 {
            if !cur.is_empty() {
                tags.push(std::mem::take(&mut cur));
            }
            cur.push('\\');
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tags.push(cur);
    }
    tags
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToggleKind {
    Italic,
    Bold,
    Underline,
    Strikeout,
}

fn classify_toggle_tag(tag: &str) -> Option<(ToggleKind, bool)> {
    let t = tag.trim();
    match t {
        "\\i1" => Some((ToggleKind::Italic, true)),
        "\\i0" => Some((ToggleKind::Italic, false)),
        "\\u1" => Some((ToggleKind::Underline, true)),
        "\\u0" => Some((ToggleKind::Underline, false)),
        "\\s1" => Some((ToggleKind::Strikeout, true)),
        "\\s0" => Some((ToggleKind::Strikeout, false)),
        "\\b0" => Some((ToggleKind::Bold, false)),
        _ => {
            if let Some(rest) = t.strip_prefix("\\b") {
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(val) = rest.parse::<u32>() {
                        return Some((ToggleKind::Bold, val > 0));
                    }
                }
            }
            None
        }
    }
}

fn is_reset_tag(tag: &str) -> bool {
    let t = tag.trim();
    t == "\\r" || (t.starts_with("\\r") && !t[2..].starts_with(|c: char| c.is_ascii_alphabetic()))
}

enum AssSegment {
    Block(Vec<String>),
    Text(String),
}

pub fn sanitize_ass_tags(text: &str) -> String {
    if vector_span_re().is_some_and(|re| re.is_match(text)) {
        return text.to_string();
    }

    let balanced = balance_ass_braces(text);
    let mut segments: Vec<AssSegment> = Vec::new();
    let mut rest = balanced.as_str();
    while let Some(open_idx) = rest.find('{') {
        if open_idx > 0 {
            segments.push(AssSegment::Text(rest[..open_idx].to_string()));
        }
        let after_open = &rest[open_idx + 1..];
        if let Some(close_idx) = after_open.find('}') {
            let inner = &after_open[..close_idx];
            let tags = split_ass_override_tags(inner);
            if !tags.is_empty() {
                segments.push(AssSegment::Block(tags));
            }
            rest = &after_open[close_idx + 1..];
        } else {
            break;
        }
    }
    if !rest.is_empty() {
        segments.push(AssSegment::Text(rest.to_string()));
    }

    // Pass A: Strip empty/redundant adjacent override toggle pairs
    loop {
        let mut changed = false;
        segments.retain(|seg| match seg {
            AssSegment::Block(tags) => !tags.is_empty(),
            AssSegment::Text(t) => !t.is_empty(),
        });

        for segment in &mut segments {
            if let AssSegment::Block(tags) = segment {
                let mut k = 0;
                while k + 1 < tags.len() {
                    if let (Some((k1, true)), Some((k2, false))) =
                        (classify_toggle_tag(&tags[k]), classify_toggle_tag(&tags[k + 1]))
                    {
                        if k1 == k2 {
                            tags.remove(k + 1);
                            tags.remove(k);
                            changed = true;
                            continue;
                        }
                    }
                    k += 1;
                }
            }
        }

        for i in 0..segments.len().saturating_sub(1) {
            let (left_slice, right_slice) = segments.split_at_mut(i + 1);
            if let (AssSegment::Block(left_tags), AssSegment::Block(right_tags)) =
                (&mut left_slice[i], &mut right_slice[0])
            {
                let mut li = 0;
                while li < left_tags.len() {
                    if let Some((kind, true)) = classify_toggle_tag(&left_tags[li]) {
                        if let Some(ri) = right_tags
                            .iter()
                            .position(|rt| classify_toggle_tag(rt) == Some((kind, false)))
                        {
                            left_tags.remove(li);
                            right_tags.remove(ri);
                            changed = true;
                            continue;
                        }
                    }
                    li += 1;
                }
            }
        }

        if !changed {
            break;
        }
    }

    // Pass B: Remove orphaned closing tags with no matching opener
    let mut i_open = false;
    let mut b_open = false;
    let mut u_open = false;
    let mut s_open = false;

    for seg in &mut segments {
        if let AssSegment::Block(tags) = seg {
            tags.retain(|tag| {
                if is_reset_tag(tag) {
                    i_open = false;
                    b_open = false;
                    u_open = false;
                    s_open = false;
                    return true;
                }
                if let Some((kind, is_open_tag)) = classify_toggle_tag(tag) {
                    let state = match kind {
                        ToggleKind::Italic => &mut i_open,
                        ToggleKind::Bold => &mut b_open,
                        ToggleKind::Underline => &mut u_open,
                        ToggleKind::Strikeout => &mut s_open,
                    };
                    if is_open_tag {
                        *state = true;
                        true
                    } else if *state {
                        *state = false;
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            });
        }
    }

    let mut out = String::with_capacity(balanced.len());
    for seg in segments {
        match seg {
            AssSegment::Block(tags) if !tags.is_empty() => {
                out.push('{');
                for t in tags {
                    out.push_str(&t);
                }
                out.push('}');
            }
            AssSegment::Text(t) => out.push_str(&t),
            _ => {}
        }
    }
    out
}

const ARABIC_ORPHAN_CONNECTORS: &[&str] = &[
    "في", "من", "على", "إلى", "الى", "عن", "مع", "لا", "ما", "لم", "لن", "قد", "أن", "إن", "ان",
    "أو", "او", "يا", "هل", "بل", "ثم", "لو", "إذا", "اذا", "كي", "لكي", "حتى", "عند", "بين",
    "فوق", "تحت", "أمام", "خلف", "ضد", "نحو", "دون", "بدون", "الذي", "التي", "الذين", "هذا",
    "هذه", "ذلك", "تلك", "كل", "بعض", "غير", "و", "ب", "ل", "ك", "ف",
];

pub(crate) fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200F}' | '\u{200E}' | '\u{202A}' | '\u{202B}' | '\u{202C}')
}

fn strip_tags_bidi_and_punct(word: &str) -> String {
    let no_tags = any_ass_tag_re()
        .map_or(std::borrow::Cow::Borrowed(word), |re| re.replace_all(word, ""));
    no_tags
        .chars()
        .filter(|&c| {
            !is_bidi_control(c)
                && !c.is_whitespace()
                && !matches!(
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
        })
        .collect()
}

fn visible_len(s: &str) -> usize {
    let no_tags = any_ass_tag_re()
        .map_or(std::borrow::Cow::Borrowed(s), |re| re.replace_all(s, ""));
    no_tags.chars().filter(|&c| !is_bidi_control(c)).count()
}

fn tokenize_preserving_ass_tags(s: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let mut in_brace = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '{' => {
                if start.is_none() {
                    start = Some(i);
                }
                in_brace = true;
            }
            '}' => {
                in_brace = false;
            }
            _ if ch.is_whitespace() && !in_brace => {
                if let Some(st) = start.take() {
                    tokens.push(&s[st..i]);
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
    }
    if let Some(st) = start {
        tokens.push(&s[st..]);
    }
    tokens
}

pub fn balance_arabic_lines(text: &str, target_line_count: usize) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let single_line = trimmed.replace("\\N", " ").replace('\n', " ");
    let lead_end = leading_tags_re()
        .and_then(|re| re.find(&single_line))
        .map(|m| m.end())
        .unwrap_or(0);
    let trail_start = if lead_end < single_line.len() {
        trailing_tags_re()
            .and_then(|re| re.find(&single_line[lead_end..]))
            .map(|m| lead_end + m.start())
            .unwrap_or(single_line.len())
    } else {
        single_line.len()
    };
    let leading = &single_line[..lead_end];
    let core = single_line[lead_end..trail_start].trim();
    let trailing = &single_line[trail_start..];

    let words = tokenize_preserving_ass_tags(core);
    if words.len() < 2 {
        return trimmed.to_string();
    }

    let need_two_lines = target_line_count >= 2 || visible_len(core) > 42;
    if !need_two_lines {
        return format!("{leading}{core}{trailing}");
    }

    let mut best_idx = 1usize;
    let mut best_score = i64::MAX;

    for i in 1..words.len() {
        let left = words[..i].join(" ");
        let right = words[i..].join(" ");
        let diff = (visible_len(&left) as i64 - visible_len(&right) as i64).abs();
        let last_vis_char = any_ass_tag_re()
            .map_or(std::borrow::Cow::Borrowed(left.as_str()), |re| {
                re.replace_all(&left, "")
            })
            .chars()
            .rev()
            .find(|c| !is_bidi_control(*c) && !c.is_whitespace());
        let punct_bonus = if last_vis_char
            .map(|c| matches!(c, '،' | '؛' | '؟' | '.' | '!' | ':' | '-' | '—'))
            .unwrap_or(false)
        {
            8
        } else {
            0
        };
        let left_end_clean = strip_tags_bidi_and_punct(words[i - 1]);
        let connector_penalty = if ARABIC_ORPHAN_CONNECTORS.contains(&left_end_clean.as_str()) {
            24
        } else {
            0
        };
        let orphan_penalty = if words.len() >= 4 {
            let single_left_orphan =
                i == 1 && strip_tags_bidi_and_punct(words[0]).chars().count() <= 3;
            let single_right_orphan = i == words.len() - 1
                && strip_tags_bidi_and_punct(words[words.len() - 1])
                    .chars()
                    .count()
                    <= 3;
            if single_left_orphan || single_right_orphan {
                14
            } else {
                0
            }
        } else {
            0
        };
        let score = diff - punct_bonus + connector_penalty + orphan_penalty;
        if score < best_score {
            best_score = score;
            best_idx = i;
        }
    }

    format!(
        "{leading}{}\n{}{trailing}",
        words[..best_idx].join(" "),
        words[best_idx..].join(" ")
    )
}

fn balance_html_inline_tags(text: &str) -> String {
    let mut out = text.to_string();
    for tag in ["i", "b", "u"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let opens = out.matches(&open).count();
        let closes = out.matches(&close).count();
        if opens > closes {
            for _ in 0..(opens - closes) {
                out.push_str(&close);
            }
        }
    }
    out
}

fn taa_marbuta_pronoun_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r#"([\u{0621}-\u{064A}])ة(هم|ها|هن|كم|كن|نا|ه|ي)($|[\s،؛؟!.,:;\-—…\u{200F}\u{200E}»"'()\[\]])"#,
    )
}

fn multi_space_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r" {2,}")
}

fn space_before_punct_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r" ([،؛؟!.,])")
}

fn is_arabic_base_letter(c: char) -> bool {
    matches!(
        c,
        '\u{0621}'..='\u{063A}'
            | '\u{0641}'..='\u{064A}'
            | '\u{066E}'..='\u{066F}'
            | '\u{0671}'..='\u{06D3}'
    )
}

fn is_arabic_diacritic(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}')
}

pub fn strip_intraword_tatweel(seg: &str) -> String {
    if !seg.contains('\u{0640}') {
        return seg.to_string();
    }
    let chars: Vec<char> = seg.chars().collect();
    let mut out = String::with_capacity(seg.len());
    for (idx, &ch) in chars.iter().enumerate() {
        if ch == '\u{0640}' {
            let mut left_is_letter = false;
            let mut l = idx;
            while l > 0 {
                l -= 1;
                let lc = chars[l];
                if lc == '\u{0640}' || is_arabic_diacritic(lc) {
                    continue;
                }
                left_is_letter = is_arabic_base_letter(lc);
                break;
            }
            let mut right_is_letter = false;
            let mut r = idx + 1;
            while r < chars.len() {
                let rc = chars[r];
                if rc == '\u{0640}' || is_arabic_diacritic(rc) {
                    r += 1;
                    continue;
                }
                right_is_letter = is_arabic_base_letter(rc);
                break;
            }
            if left_is_letter && right_is_letter {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn fix_arabic_orthography_segment(seg: &str) -> String {
    if !seg.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)) {
        return seg.to_string();
    }
    let mut s = seg.to_string();
    s = strip_intraword_tatweel(&s);
    if let Some(re) = taa_marbuta_pronoun_re() {
        s = re.replace_all(&s, "${1}ت${2}${3}").into_owned();
        s = re.replace_all(&s, "${1}ت${2}${3}").into_owned();
    }
    if let Some(re) = multi_space_re() {
        s = re.replace_all(&s, " ").into_owned();
    }
    if let Some(re) = space_before_punct_re() {
        s = re.replace_all(&s, "$1").into_owned();
    }
    s
}

pub fn fix_arabic_orthography(text: &str) -> String {
    if vector_span_re().is_some_and(|re| re.is_match(text))
        || !text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
    {
        return text.to_string();
    }

    let Some(tag_re) = any_ass_tag_re() else {
        return fix_arabic_orthography_segment(text);
    };

    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for m in tag_re.find_iter(text) {
        if m.start() > last {
            let plain = &text[last..m.start()];
            out.push_str(&fix_arabic_orthography_segment(plain));
        }
        out.push_str(m.as_str());
        last = m.end();
    }
    if last < text.len() {
        out.push_str(&fix_arabic_orthography_segment(&text[last..]));
    }
    out
}

pub fn restore_formatting(
    clean_translation: &str,
    source_text: &str,
    meta: &FormatMetadata,
) -> String {
    restore_formatting_for_lang(clean_translation, source_text, meta, "ar")
}

pub fn restore_formatting_for_lang(
    clean_translation: &str,
    _source_text: &str,
    meta: &FormatMetadata,
    target_lang: &str,
) -> String {
    let mut work = clean_corrupted_backslashes(clean_translation);
    work = strip_raw_byte_tokens_and_stray_html(&work);

    if let Some(m) = leading_tags_re().and_then(|re| re.find(&work)) {
        work = work[m.end()..].to_string();
    }
    if let Some(m) = trailing_tags_re().and_then(|re| re.find(&work)) {
        work = work[..m.start()].to_string();
    }
    work = work.trim().to_string();

    if work.is_empty() {
        return String::new();
    }

    let is_arabic = subnova_core::languages::is_arabic_language(target_lang);
    if is_arabic {
        work = balance_arabic_lines(&work, meta.line_count);
    }

    if let Some((open, close)) = &meta.bracket_pair {
        if !work.starts_with(open) && !work.ends_with(close) {
            work = format!("{open}{work}{close}");
        }
    }

    work = balance_html_inline_tags(&work);
    if is_arabic {
        work = fix_arabic_orthography(&work);
    }

    sanitize_ass_tags(&format!("{}{}{}", meta.leading_tags, work, meta.trailing_tags))
}

fn is_sentence_end_punct(c: char) -> bool {
    matches!(c, '.' | '!' | '؟' | '?' | '،' | '؛' | '…')
}

fn leading_sntag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"^(?:__SNTAG[A-Z]*_\d+__)+")
}

fn trailing_sntag_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"(?:__SNTAG[A-Z]*_\d+__)+$")
}

/// Canonicalizes Arabic BiDi controls on TagGuardian-masked text line-by-line.
///
/// Preserves valid `anchor_arabic_bidi` output (single leading `\u{200F}` on Arabic lines,
/// plus trailing `\u{200F}` after sentence-end punctuation, between leading/trailing
/// TagGuardian placeholders) with zero fixes, while canonicalizing unanchored mixed-LTR
/// lines with `RLE`/`PDF` and collapsing duplicate or unbalanced BiDi controls.
///
/// Guarantees strict idempotency: `canonicalize_arabic_bidi(&canonical).1 == 0` always.
pub fn canonicalize_arabic_bidi(masked: &str) -> (String, usize) {
    const RLM: char = '\u{200F}';
    const RLE: char = '\u{202B}';
    const PDF: char = '\u{202C}';

    let mut out_lines = Vec::new();
    let mut fix_count = 0usize;

    for line in masked.split('\n') {
        let no_placeholders = sntag_placeholder_re()
            .map_or(std::borrow::Cow::Borrowed(line), |re| {
                re.replace_all(line, "")
            });
        let has_arabic = no_placeholders
            .chars()
            .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
        if !has_arabic {
            out_lines.push(line.to_string());
            continue;
        }

        let lead_end = leading_sntag_re()
            .and_then(|re| re.find(line))
            .map(|m| m.end())
            .unwrap_or(0);
        let trail_start = if lead_end < line.len() {
            trailing_sntag_re()
                .and_then(|re| re.find(&line[lead_end..]))
                .map(|m| lead_end + m.start())
                .unwrap_or(line.len())
        } else {
            line.len()
        };
        let lead_ph = &line[..lead_end];
        let trail_ph = &line[trail_start..];
        let mid = &line[lead_end..trail_start];

        let stripped: String = mid.chars().filter(|&c| !is_bidi_control(c)).collect();
        let lead_ws_len = stripped.len() - stripped.trim_start().len();
        let trail_ws_start = stripped.trim_end().len();
        let lead_ws = &stripped[..lead_ws_len];
        let core = &stripped[lead_ws_len..trail_ws_start];
        let trail_ws = &stripped[trail_ws_start..];

        let ends_with_sentence_punct = core
            .chars()
            .last()
            .is_some_and(is_sentence_end_punct);

        // Already valid `anchor_arabic_bidi` output: single leading RLM on Arabic lines
        // plus trailing RLM after sentence-end punctuation (no extra BiDi controls).
        let anchored_form = if ends_with_sentence_punct {
            format!("{lead_ph}{lead_ws}{RLM}{core}{RLM}{trail_ws}{trail_ph}")
        } else {
            format!("{lead_ph}{lead_ws}{RLM}{core}{trail_ws}{trail_ph}")
        };
        if line == anchored_form {
            out_lines.push(line.to_string());
            continue;
        }

        let core_no_ph = sntag_placeholder_re()
            .map_or(std::borrow::Cow::Borrowed(core), |re| {
                re.replace_all(core, "")
            });
        let core_visible = core_no_ph.trim();
        let has_mixed_ltr = core_visible
            .chars()
            .any(|c| c.is_ascii_alphabetic() || c.is_ascii_digit());

        let rebuilt = if has_mixed_ltr {
            if ends_with_sentence_punct {
                format!("{lead_ph}{lead_ws}{RLE}{core}{RLM}{PDF}{trail_ws}{trail_ph}")
            } else {
                format!("{lead_ph}{lead_ws}{RLE}{core}{PDF}{trail_ws}{trail_ph}")
            }
        } else {
            anchored_form
        };

        if rebuilt != line {
            fix_count += 1;
        }
        out_lines.push(rebuilt);
    }

    let canonical = out_lines.join("\n");
    if canonical == masked {
        (canonical, 0)
    } else {
        (canonical, fix_count.max(1))
    }
}

fn anchor_single_arabic_segment(seg: &str) -> String {
    let rlm = '\u{200F}';
    if let Some(vec_re) = vector_span_re() {
        if vec_re.is_match(seg) {
            let remainder = vec_re.replace_all(seg, "");
            let stripped = any_ass_tag_re().map_or(
                std::borrow::Cow::Borrowed(remainder.as_ref()),
                |re| re.replace_all(&remainder, ""),
            );
            if stripped.trim().is_empty() {
                return seg.to_string();
            }
        }
    }
    let visible_line = any_ass_tag_re()
        .map_or(std::borrow::Cow::Borrowed(seg), |re| re.replace_all(seg, ""));
    let has_rtl = subnova_core::languages::has_rtl_script_char(&visible_line);
    if !has_rtl {
        return seg.to_string();
    }

    let cleaned = seg.trim_start_matches(rlm);
    let lead_end = leading_tags_re()
        .and_then(|re| re.find(cleaned))
        .map(|m| m.end())
        .unwrap_or(0);
    let trail_start = if lead_end < cleaned.len() {
        trailing_tags_re()
            .and_then(|re| re.find(&cleaned[lead_end..]))
            .map(|m| lead_end + m.start())
            .unwrap_or(cleaned.len())
    } else {
        cleaned.len()
    };
    let leading = &cleaned[..lead_end];
    let trailing = &cleaned[trail_start..];
    let mut mid = cleaned[lead_end..trail_start].to_string();

    if !mid.starts_with(rlm) {
        mid.insert(0, rlm);
    }
    let trimmed_mid = mid.trim_end();
    if let Some(last) = trimmed_mid.chars().last() {
        if is_sentence_end_punct(last) {
            let trailing_ws = &mid[trimmed_mid.len()..];
            mid = format!("{trimmed_mid}{rlm}{trailing_ws}");
        }
    }
    format!("{leading}{mid}{trailing}")
}

pub fn anchor_arabic_bidi(text: &str) -> String {
    let mut lines_out = Vec::new();
    for line in text.lines() {
        if line.contains("\\N") {
            let segs_out: Vec<String> = line
                .split("\\N")
                .map(anchor_single_arabic_segment)
                .collect();
            lines_out.push(segs_out.join("\\N"));
        } else {
            lines_out.push(anchor_single_arabic_segment(line));
        }
    }
    lines_out.join("\n")
}

fn is_cjk_or_kana(c: char) -> bool {
    ('\u{3040}'..='\u{30FF}').contains(&c) || ('\u{4E00}'..='\u{9FFF}').contains(&c)
}

fn is_song_style_name(style_lower: &str) -> bool {
    for tok in style_lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if tok.is_empty() {
            continue;
        }
        let base = tok.trim_end_matches(|c: char| c.is_ascii_digit());
        if matches!(
            tok,
            "op" | "ed"
                | "opep"
                | "opening"
                | "ending"
                | "karaoke"
                | "romaji"
                | "kanji"
                | "lyric"
                | "lyrics"
                | "song"
                | "songs"
                | "kfx"
                | "chorus"
        ) || matches!(
            base,
            "op" | "ed"
                | "opep"
                | "opening"
                | "ending"
                | "karaoke"
                | "romaji"
                | "kanji"
                | "lyric"
                | "lyrics"
                | "song"
                | "songs"
                | "kfx"
                | "chorus"
        ) {
            return true;
        }
    }
    style_lower.contains("karaoke")
        || style_lower.contains("romaji")
        || style_lower.contains("kanji")
        || style_lower.contains("lyric")
        || style_lower.contains("song")
        || style_lower.contains("opening")
        || style_lower.contains("ending")
}

pub fn is_non_translatable_cue(cue: &SubtitleCue, skip_songs: bool, skip_signs: bool) -> bool {
    is_non_translatable_cue_for_lang(cue, skip_songs, skip_signs, "en")
}

pub fn is_non_translatable_cue_for_lang(
    cue: &SubtitleCue,
    skip_songs: bool,
    skip_signs: bool,
    source_lang: &str,
) -> bool {
    if symbol_font_re().is_some_and(|re| re.is_match(&cue.text)) {
        return true;
    }
    if let Some(vec_re) = vector_span_re() {
        if vec_re.is_match(&cue.text) {
            let remainder = vec_re.replace_all(&cue.text, "");
            let stripped = any_ass_tag_re().map_or(
                std::borrow::Cow::Borrowed(remainder.as_ref()),
                |re| re.replace_all(&remainder, ""),
            );
            if stripped.trim().is_empty() {
                return true;
            }
        }
    }

    let (clean, _) = extract_clean_dialogue(&cue.text);
    if !clean.chars().any(|c| c.is_alphabetic()) {
        return true;
    }

    let dur = cue.end_ms - cue.start_ms;
    if dur > 0 && dur < 120 && clean.chars().count() <= 2 {
        return true;
    }

    let style_lower = cue
        .style
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    // Always protect multi-syllable timed karaoke lines so per-syllable timing is never corrupted
    if karaoke_tag_re().is_some_and(|re| re.find_iter(&cue.text).count() >= 2) {
        return true;
    }

    if skip_songs {
        if karaoke_tag_re().is_some_and(|re| re.is_match(&cue.text)) {
            return true;
        }
        if cue.effect.to_ascii_lowercase().contains("karaoke") {
            return true;
        }
        if is_song_style_name(&style_lower) {
            return true;
        }
        if clean.contains('♪') || clean.contains('♫') {
            return true;
        }
        if !subnova_core::languages::is_cjk_or_japanese_language(source_lang) {
            let has_latin = clean.chars().any(|c| c.is_ascii_alphabetic());
            let has_kana = clean.chars().any(is_cjk_or_kana);
            if has_kana && !has_latin {
                return true;
            }
        }
    }

    if skip_signs {
        if matches!(style_lower.as_str(), "sign" | "signs" | "typeset" | "title" | "titles") {
            return true;
        }
        if cue.text.contains("\\pos(") || cue.text.contains("\\move(") {
            return true;
        }
    }

    false
}

#[derive(Debug, Clone)]
pub struct DeduplicatedCueGroup {
    pub representative_cue_id: i64,
    pub clean_text: String,
    pub members: Vec<(i64, String, FormatMetadata)>,
}

pub fn deduplicate_cues_for_translation(cues: &[SubtitleCue]) -> Vec<DeduplicatedCueGroup> {
    let mut index_by_clean: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<DeduplicatedCueGroup> = Vec::new();

    for cue in cues {
        let (clean, meta) = extract_clean_dialogue(&cue.text);
        if clean.is_empty() {
            continue;
        }
        if let Some(&idx) = index_by_clean.get(&clean) {
            groups[idx].members.push((cue.id, cue.text.clone(), meta));
        } else {
            let idx = groups.len();
            index_by_clean.insert(clean.clone(), idx);
            groups.push(DeduplicatedCueGroup {
                representative_cue_id: cue.id,
                clean_text: clean,
                members: vec![(cue.id, cue.text.clone(), meta)],
            });
        }
    }

    groups
}

pub fn restore_deduplicated_translations(
    groups: &[DeduplicatedCueGroup],
    translated_by_rep_id: &HashMap<i64, String>,
) -> HashMap<i64, String> {
    let mut out = HashMap::new();
    for group in groups {
        let Some(clean_tr) = translated_by_rep_id.get(&group.representative_cue_id) else {
            continue;
        };
        for (cue_id, source_text, meta) in &group.members {
            let restored = restore_formatting(clean_tr, source_text, meta);
            out.insert(*cue_id, restored);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_arabic_bidi_preserves_leading_and_trailing_override_tags() {
        let input = r"{\an8}مرحبا!{\i0}";
        let anchored = anchor_arabic_bidi(input);
        assert_eq!(anchored, "{\\an8}\u{200F}مرحبا!\u{200F}{\\i0}");
        // Idempotent when called twice.
        assert_eq!(anchor_arabic_bidi(&anchored), anchored);
    }

    #[test]
    fn anchor_arabic_bidi_skips_pure_vector_drawings() {
        let drawing = r"{\p1}m 0 0 l 100 0 100 100 0 100{\p0}";
        assert_eq!(anchor_arabic_bidi(drawing), drawing);
    }

    #[test]
    fn anchor_arabic_bidi_handles_literal_breaks_and_stray_leading_rlm() {
        let stray = "\u{200F}{\\an8}مرحبا!";
        let anchored_stray = anchor_arabic_bidi(stray);
        assert_eq!(anchored_stray, "{\\an8}\u{200F}مرحبا!\u{200F}");
        assert_eq!(anchor_arabic_bidi(&anchored_stray), anchored_stray);

        let multiline = r"{\an8}مرحبا!{\i0}\Nكيف حالك؟";
        let anchored_multi = anchor_arabic_bidi(multiline);
        assert_eq!(
            anchored_multi,
            "{\\an8}\u{200F}مرحبا!\u{200F}{\\i0}\\N\u{200F}كيف حالك؟\u{200F}"
        );
        assert_eq!(anchor_arabic_bidi(&anchored_multi), anchored_multi);

        let sign = r"{\pos(100,50)}Sign Title";
        assert_eq!(anchor_arabic_bidi(sign), sign);
    }

    #[test]
    fn fix_arabic_orthography_repairs_taa_marbuta_with_ya_pronoun() {
        assert_eq!(fix_arabic_orthography("مجموعةي"), "مجموعتي");
        assert_eq!(fix_arabic_orthography("هذه قصةي."), "هذه قصتي.");
        assert_eq!(fix_arabic_orthography("«مدينةي»"), "«مدينتي»");
        assert_eq!(
            fix_arabic_orthography(r"{\i1}مجموعةي{\i0}"),
            r"{\i1}مجموعتي{\i0}"
        );

        assert_eq!(fix_arabic_orthography("مجموعة كبيرة"), "مجموعة كبيرة");
        assert_eq!(
            fix_arabic_orthography("فكرة يشاركها الجميع"),
            "فكرة يشاركها الجميع"
        );
        assert_eq!(fix_arabic_orthography("هذه مدينة."), "هذه مدينة.");
        assert_eq!(fix_arabic_orthography("مجموعتي"), "مجموعتي");
    }

    #[test]
    fn static_regexes_compile() {
        assert!(symbol_font_re().is_some());
        assert!(vector_span_re().is_some());
        assert!(leading_tags_re().is_some());
        assert!(trailing_tags_re().is_some());
        assert!(any_ass_tag_re().is_some());
        assert!(sntag_placeholder_re().is_some());
        assert!(raw_byte_token_re().is_some());
        assert!(stray_block_html_re().is_some());
        assert!(corrupted_arabic_backslash_re().is_some());
        assert!(stutter_re().is_some());
        assert!(karaoke_tag_re().is_some());
        assert!(taa_marbuta_pronoun_re().is_some());
        assert!(multi_space_re().is_some());
        assert!(space_before_punct_re().is_some());
    }

    #[test]
    fn balance_arabic_lines_never_splits_ass_tag_with_spaces() {
        let input = r"{\an8}كلمة أولى {\fnTimes New Roman}مرحبا بكم في هذا العرض الرائع{\r}";
        let wrapped = balance_arabic_lines(input, 2);
        assert!(wrapped.starts_with(r"{\an8}"));
        assert!(wrapped.ends_with(r"{\r}"));
        assert!(wrapped.contains(r"{\fnTimes New Roman}"));
        assert_eq!(wrapped.lines().count(), 2);
    }

    #[test]
    fn balance_arabic_lines_avoids_orphan_preposition_split() {
        let input = "لقد ذهبت إلى المدرسة الكبيرة اليوم مبكرا جدا";
        let wrapped = balance_arabic_lines(input, 2);
        let lines: Vec<&str> = wrapped.lines().collect();
        assert_eq!(lines.len(), 2);
        let left_last = lines[0].split_whitespace().last().unwrap_or("");
        assert!(
            !ARABIC_ORPHAN_CONNECTORS.contains(&strip_tags_bidi_and_punct(left_last).as_str()),
            "left line should not end with orphan connector '{left_last}': {wrapped:?}"
        );
    }

    #[test]
    fn canonicalize_arabic_bidi_handles_mixed_pure_and_is_idempotent() {
        let mixed = "وصل __SNTAG_0__Goku!";
        let (c1, f1) = canonicalize_arabic_bidi(mixed);
        assert_eq!(f1, 1);
        assert_eq!(c1, "\u{202B}وصل __SNTAG_0__Goku!\u{200F}\u{202C}");
        assert_eq!(canonicalize_arabic_bidi(&c1).1, 0);

        let anchored_mixed = "\u{200F}وصل __SNTAG_0__Goku!\u{200F}";
        let (cm, fm) = canonicalize_arabic_bidi(anchored_mixed);
        assert_eq!(fm, 0);
        assert_eq!(cm, anchored_mixed);

        let pure_punct = "مرحبا بكم!";
        let (c2, f2) = canonicalize_arabic_bidi(pure_punct);
        assert_eq!(f2, 1);
        assert_eq!(c2, "\u{200F}مرحبا بكم!\u{200F}");
        assert_eq!(canonicalize_arabic_bidi(&c2).1, 0);

        let clean = "\u{200F}\u{200F}مرحبا بكم__SNTAG_0__";
        let (c3, f3) = canonicalize_arabic_bidi(clean);
        assert_eq!(f3, 1);
        assert_eq!(c3, "\u{200F}مرحبا بكم__SNTAG_0__");
        assert_eq!(canonicalize_arabic_bidi(&c3).1, 0);

        let anchored_tagged = "__SNTAG_0__\u{200F}مرحبا!\u{200F}__SNTAG_1__";
        let (c4, f4) = canonicalize_arabic_bidi(anchored_tagged);
        assert_eq!(f4, 0);
        assert_eq!(c4, anchored_tagged);

        let english = "Hello world 123!";
        let (c5, f5) = canonicalize_arabic_bidi(english);
        assert_eq!(f5, 0);
        assert_eq!(c5, english);
    }

    #[test]
    fn fix_arabic_orthography_strips_intraword_tatweel_and_preserves_intentional() {
        assert_eq!(fix_arabic_orthography("ميـكاسا"), "ميكاسا");
        assert_eq!(fix_arabic_orthography("ميــكاسا"), "ميكاسا");
        assert_eq!(fix_arabic_orthography("يـيـغر"), "ييغر");
        assert_eq!(
            fix_arabic_orthography(r"{\i1}ميـكاسا{\i0}"),
            r"{\i1}ميكاسا{\i0}"
        );
        assert_eq!(fix_arabic_orthography("بـ \"كلمة\""), "بـ \"كلمة\"");
        assert_eq!(fix_arabic_orthography("بـ 50%"), "بـ 50%");
        assert_eq!(fix_arabic_orthography("بـ«النص»"), "بـ«النص»");
        let vec_drawing = r"{\p1}m 0 0 l 100 0 100 100{\p0} ميـكاسا";
        assert_eq!(fix_arabic_orthography(vec_drawing), vec_drawing);
    }

    #[test]
    fn is_non_translatable_cue_skips_op_ed_and_karaoke_styles() {
        let skipped_styles = [
            "OP_Rom",
            "OP_Eng",
            "ED_Rom",
            "ED_Eng",
            "ED_Eng2",
            "OP1",
            "ED2",
            "Opening_Eng",
            "Ending_Rom",
            "Lyric",
        ];
        for style in skipped_styles {
            let cue = SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 3000,
                text: "Some sung lyric".to_string(),
                style: Some(style.to_string()),
                ..Default::default()
            };
            assert!(
                is_non_translatable_cue(&cue, true, false),
                "expected style '{style}' to be skipped when skip_songs=true"
            );
        }

        let k_cue = SubtitleCue {
            id: 2,
            start_ms: 0,
            end_ms: 3000,
            text: r"{\k40}Shine on".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        assert!(is_non_translatable_cue(&k_cue, true, false));

        let cap_k_cue = SubtitleCue {
            id: 3,
            start_ms: 0,
            end_ms: 3000,
            text: r"{\K40}Shine on".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        assert!(is_non_translatable_cue(&cap_k_cue, true, false));

        let kept_styles = ["Default", "Dialogue", "Default_Open", "Main_Edited"];
        for style in kept_styles {
            let cue = SubtitleCue {
                id: 4,
                start_ms: 0,
                end_ms: 3000,
                text: "Normal spoken dialogue".to_string(),
                style: Some(style.to_string()),
                ..Default::default()
            };
            assert!(
                !is_non_translatable_cue(&cue, true, false),
                "expected style '{style}' to be kept when skip_songs=true"
            );
        }
    }

    #[test]
    fn is_non_translatable_cue_for_lang_keeps_japanese_and_chinese_dialogue_and_skips_music_notes() {
        let ja_dialogue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 2500,
            text: "こんにちは、元気ですか？".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        assert!(is_non_translatable_cue_for_lang(&ja_dialogue, true, false, "en"));
        assert!(!is_non_translatable_cue_for_lang(&ja_dialogue, true, false, "ja"));
        assert!(!is_non_translatable_cue_for_lang(&ja_dialogue, true, false, "Japanese"));

        let zh_dialogue = SubtitleCue {
            id: 2,
            start_ms: 0,
            end_ms: 2500,
            text: "我们一起去学校吧。".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        assert!(!is_non_translatable_cue_for_lang(&zh_dialogue, true, false, "zh"));

        let ja_song_note = SubtitleCue {
            id: 3,
            start_ms: 0,
            end_ms: 2500,
            text: "♪ 夢を追いかけて ♪".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        assert!(is_non_translatable_cue_for_lang(&ja_song_note, true, false, "ja"));

        let ja_karaoke = SubtitleCue {
            id: 4,
            start_ms: 0,
            end_ms: 2500,
            text: r"{\k30}夢を".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        assert!(is_non_translatable_cue_for_lang(&ja_karaoke, true, false, "ja"));
    }

    #[test]
    fn clean_corrupted_backslashes_preserves_spanish_inverted_punctuation() {
        assert_eq!(clean_corrupted_backslashes("¿Qué pasa? ¡Hola!"), "¿Qué pasa? ¡Hola!");
        assert_eq!(clean_corrupted_backslashes("¿مرحبا¡"), "مرحبا");
    }

    #[test]
    fn anchor_arabic_bidi_supports_general_rtl_scripts() {
        let hebrew = "שלום עולם!";
        let anchored = anchor_arabic_bidi(hebrew);
        assert_eq!(anchored, "\u{200F}שלום עולם!\u{200F}");
    }
}
