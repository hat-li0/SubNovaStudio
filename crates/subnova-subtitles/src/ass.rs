use crate::formatting::{anchor_arabic_bidi, fix_arabic_orthography, sanitize_ass_tags};
use crate::{ExportMode, SerializeOptions};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

const SUBNOVA_SOURCE_STYLE: &str = "Style: SubNova_Source,Arial,28,&H00AAAAAA,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,40,40,75,1";
const PRESERVED_EVENTS_COMMENTS_MARKER: &str = "\n; [SubNova Preserved Event Comments]\n";
const PRESERVED_TRAILING_SECTIONS_MARKER: &str = "\n; [SubNova Preserved Trailing Sections]\n";

fn override_block_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\{[^}]*\}")
}

fn inline_fn_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\\fn([^\\}]+)")
}

fn split_preserved_header_parts(raw: &str) -> (&str, &str, &str) {
    let (before_trailing, trailing) = match raw.split_once(PRESERVED_TRAILING_SECTIONS_MARKER) {
        Some((head, tail)) => (head, tail),
        None => (raw, ""),
    };
    let (header, comments) = match before_trailing.split_once(PRESERVED_EVENTS_COMMENTS_MARKER) {
        Some((head, comms)) => (head, comms),
        None => (before_trailing, ""),
    };
    (header, comments, trailing)
}

fn join_preserved_header_parts(header: &str, comments: &str, trailing: &str) -> String {
    let mut out = header.trim_end().to_string();
    if !comments.is_empty() {
        out.push_str(PRESERVED_EVENTS_COMMENTS_MARKER);
        out.push_str(comments);
    }
    if !trailing.is_empty() {
        out.push_str(PRESERVED_TRAILING_SECTIONS_MARKER);
        out.push_str(trailing);
    }
    out
}

pub fn is_arabic_capable_font(font_name: &str) -> bool {
    let norm = font_name.trim().trim_start_matches('@').to_ascii_lowercase();
    if norm.is_empty() {
        return false;
    }
    if norm.contains("arabic")
        || norm.contains("naskh")
        || norm.contains("kufi")
        || norm.contains("nastaliq")
    {
        return true;
    }
    matches!(
        norm.as_str(),
        "cairo"
            | "tajawal"
            | "amiri"
            | "almarai"
            | "readex pro"
            | "changa"
            | "el messiri"
            | "lateef"
            | "scheherazade"
            | "scheherazade new"
            | "harmattan"
            | "markazi text"
            | "lalezar"
            | "dubai"
            | "tahoma"
            | "arial"
            | "segoe ui"
            | "geeza pro"
            | "sakkal majalla"
            | "andalus"
            | "vazirmatn"
            | "rubik"
            | "baloo bhaijaan"
            | "baloo bhaijaan 2"
            | "alexandria"
            | "marhey"
            | "zain"
            | "ibm plex sans arabic"
            | "noto sans arabic"
            | "noto naskh arabic"
            | "noto kufi arabic"
    )
}

pub fn is_source_default_font(font_name: &str) -> bool {
    let norm = font_name.trim().to_ascii_lowercase();
    norm.is_empty() || norm == "__source_default__" || norm == "source_default"
}

pub fn has_arabic_script(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{0600}'..='\u{06FF}').contains(&c)
            || ('\u{0750}'..='\u{077F}').contains(&c)
            || ('\u{08A0}'..='\u{08FF}').contains(&c)
            || ('\u{FB50}'..='\u{FDFF}').contains(&c)
            || ('\u{FE70}'..='\u{FEFF}').contains(&c)
    })
}

pub fn is_symbol_font_name(font_name: &str) -> bool {
    let norm = font_name.trim().trim_start_matches('@').to_ascii_lowercase();
    matches!(
        norm.as_str(),
        "webdings" | "wingdings" | "wingdings 2" | "wingdings 3" | "marlett" | "symbol"
    )
}

pub fn is_cjk_or_special_font_name(font_name: &str) -> bool {
    if is_symbol_font_name(font_name) {
        return true;
    }
    let norm = font_name.trim().trim_start_matches('@').to_ascii_lowercase();
    norm.contains("mincho")
        || norm.contains("gothic")
        || norm.contains("meiryo")
        || norm.contains("hiragino")
        || norm.contains("kozuka")
        || norm.contains("simsun")
        || norm.contains("simhei")
        || norm.contains("batang")
        || norm.contains("gulim")
        || norm.contains("dotum")
}

pub fn remap_ass_header_fonts(header: &str, target_arabic_font: &str) -> String {
    remap_ass_header_fonts_for_styles(header, target_arabic_font, None)
}

pub fn remap_ass_header_fonts_for_styles(
    header: &str,
    target_arabic_font: &str,
    arabic_styles: Option<&HashSet<String>>,
) -> String {
    let target = target_arabic_font.trim();
    if is_source_default_font(target) {
        return header.to_string();
    }
    let (header_body, comments, trailing) = split_preserved_header_parts(header);
    let mut in_styles = false;
    let mut font_col_idx: usize = 1;
    let mut out = Vec::new();

    for line in header_body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_styles = trimmed.eq_ignore_ascii_case("[V4+ Styles]")
                || trimmed.eq_ignore_ascii_case("[V4 Styles]");
            out.push(line.to_string());
            continue;
        }
        if in_styles {
            if let Some(fmt_rest) = trimmed.strip_prefix("Format:") {
                for (idx, col) in fmt_rest.split(',').enumerate() {
                    if col.trim().eq_ignore_ascii_case("fontname") {
                        font_col_idx = idx;
                        break;
                    }
                }
                out.push(line.to_string());
                continue;
            }
            if let Some(style_rest) = line.strip_prefix("Style:") {
                let mut cols: Vec<String> = style_rest.split(',').map(|s| s.to_string()).collect();
                let style_name = cols.first().map(|s| s.trim()).unwrap_or("");
                let style_has_arabic = arabic_styles
                    .map(|set| set.contains(&style_name.to_ascii_lowercase()))
                    .unwrap_or(true);
                if style_name != "SubNova_Source" && style_has_arabic {
                    if let Some(font_cell) = cols.get_mut(font_col_idx) {
                        let raw_font = font_cell.trim();
                        if !raw_font.is_empty()
                            && !is_arabic_capable_font(raw_font)
                            && !is_cjk_or_special_font_name(raw_font)
                        {
                            let prefix = if raw_font.starts_with('@') { "@" } else { "" };
                            *font_cell = format!("{prefix}{target}");
                        }
                    }
                }
                out.push(format!("Style:{}", cols.join(",")));
                continue;
            }
        }
        out.push(line.to_string());
    }
    join_preserved_header_parts(&out.join("\n"), comments, trailing)
}

fn block_has_reset(block: &str) -> bool {
    let mut idx = 0;
    while let Some(pos) = block[idx..].find("\\r") {
        let abs = idx + pos + 2;
        let next = block[abs..].chars().next();
        if next.map(|c| !c.is_ascii_alphabetic()).unwrap_or(true) {
            return true;
        }
        idx = abs;
    }
    false
}

pub fn remap_inline_fn_tags(text: &str, target_arabic_font: &str) -> String {
    let target = target_arabic_font.trim();
    if target.is_empty() || !text.contains("\\fn") {
        return text.to_string();
    }
    if text.contains("\\p1")
        || text.contains("\\p2")
        || text.contains("\\p3")
        || text.contains("\\p4")
    {
        return text.to_string();
    }

    enum Seg<'a> {
        Block(&'a str),
        Text(&'a str),
    }

    let Some(block_re) = override_block_re() else {
        return text.to_string();
    };
    let mut segs: Vec<Seg<'_>> = Vec::new();
    let mut last = 0usize;
    for m in block_re.find_iter(text) {
        if m.start() > last {
            segs.push(Seg::Text(&text[last..m.start()]));
        }
        segs.push(Seg::Block(m.as_str()));
        last = m.end();
    }
    if last < text.len() {
        segs.push(Seg::Text(&text[last..]));
    }

    let mut out = String::with_capacity(text.len());
    for i in 0..segs.len() {
        match segs[i] {
            Seg::Text(t) => out.push_str(t),
            Seg::Block(block) => {
                if !block.contains("\\fn") {
                    out.push_str(block);
                    continue;
                }
                let mut governed = String::new();
                for seg in &segs[i + 1..] {
                    match seg {
                        Seg::Text(t) => governed.push_str(t),
                        Seg::Block(b) => {
                            if b.contains("\\fn") || block_has_reset(b) {
                                break;
                            }
                        }
                    }
                }
                if !has_arabic_script(&governed) {
                    out.push_str(block);
                    continue;
                }
                let replaced = match inline_fn_re() {
                    Some(fn_re) => fn_re
                        .replace_all(block, |fc: &regex::Captures| {
                            let fname = fc[1].trim();
                            if fname.is_empty()
                                || is_arabic_capable_font(fname)
                                || is_cjk_or_special_font_name(fname)
                            {
                                fc[0].to_string()
                            } else {
                                let prefix = if fname.starts_with('@') { "@" } else { "" };
                                format!("\\fn{prefix}{target}")
                            }
                        })
                        .to_string(),
                    None => block.to_string(),
                };
                out.push_str(&replaced);
            }
        }
    }
    out
}

pub fn normalize_text_newlines(raw: &str) -> String {
    raw.trim_start_matches('\u{FEFF}').replace("\r\n", "\n").replace('\r', "\n")
}

pub fn extract_header(content: &str) -> Option<String> {
    let norm = normalize_text_newlines(content);
    let mut header_lines = Vec::new();
    let mut event_comment_lines = Vec::new();
    let mut trailing_section_lines = Vec::new();
    let mut state = 0u8; // 0 = header, 1 = inside [Events], 2 = after [Events] (trailing sections)
    let mut found_events_or_dialogue = false;

    for line in norm.lines() {
        let trimmed = line.trim();
        match state {
            0 => {
                if trimmed.eq_ignore_ascii_case("[Events]") || trimmed.starts_with("Dialogue:") {
                    found_events_or_dialogue = true;
                    state = 1;
                    continue;
                }
                header_lines.push(line);
            }
            1 => {
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    if !trimmed.eq_ignore_ascii_case("[Events]") {
                        state = 2;
                        trailing_section_lines.push(line);
                    }
                    continue;
                }
                if trimmed.starts_with("Comment:") || trimmed.starts_with(';') {
                    event_comment_lines.push(line);
                }
            }
            _ => {
                trailing_section_lines.push(line);
            }
        }
    }

    let header_joined = header_lines.join("\n").trim_end().to_string();
    let comments_joined = event_comment_lines.join("\n");
    let trailing_joined = trailing_section_lines.join("\n").trim_end().to_string();

    if (header_joined.is_empty() && comments_joined.is_empty() && trailing_joined.is_empty())
        || (!found_events_or_dialogue && header_joined.is_empty())
    {
        None
    } else {
        Some(join_preserved_header_parts(
            &header_joined,
            &comments_joined,
            &trailing_joined,
        ))
    }
}

pub fn parse_ass_timestamp_ms(ts: &str) -> Option<i64> {
    let trimmed = ts.trim();
    let parts: Vec<&str> = trimmed.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let hours: i64 = parts[0].trim().parse().ok()?;
    let mins: i64 = parts[1].trim().parse().ok()?;

    let (secs, sub_ms) = if let Some((s, frac)) = parts[2].trim().split_once('.') {
        let s_val: i64 = s.parse().ok()?;
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
        let ms_val: i64 = match digits.len() {
            0 => 0,
            1 => digits.parse::<i64>().ok()?.checked_mul(100)?,
            2 => digits.parse::<i64>().ok()?.checked_mul(10)?,
            _ => digits[..3].parse::<i64>().ok()?,
        };
        (s_val, ms_val)
    } else {
        (parts[2].trim().parse::<i64>().ok()?, 0)
    };

    hours
        .checked_mul(3600)?
        .checked_add(mins.checked_mul(60)?)?
        .checked_add(secs)?
        .checked_mul(1000)?
        .checked_add(sub_ms)
}

pub fn format_ass_timestamp(ms: i64) -> String {
    let clamped = ms.max(0);
    let total_cs = (clamped + 5) / 10;
    let cs = total_cs % 100;
    let total_secs = total_cs / 100;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours}:{mins:02}:{secs:02}.{cs:02}")
}

pub fn parse_ass(content: &str) -> Vec<SubtitleCue> {
    let norm = normalize_text_newlines(content);
    let mut in_events = false;
    let mut col_map: HashMap<String, usize> = HashMap::new();
    let mut cues = Vec::new();
    let mut next_id = 1i64;

    for line in norm.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_events = trimmed.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events && !trimmed.starts_with("Dialogue:") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Format:") {
            col_map.clear();
            for (idx, col) in rest.split(',').enumerate() {
                col_map.insert(col.trim().to_ascii_lowercase(), idx);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Dialogue:") {
            let num_cols = if col_map.is_empty() { 10 } else { col_map.len() };
            let fields: Vec<&str> = rest.trim_start().splitn(num_cols, ',').collect();
            if fields.len() < 4 {
                continue;
            }

            let get_field = |name: &str, default_idx: usize| -> &str {
                let idx = col_map.get(name).copied().unwrap_or(default_idx);
                fields.get(idx).copied().unwrap_or("").trim()
            };

            let start_str = get_field("start", 1);
            let end_str = get_field("end", 2);
            let Some(start_ms) = parse_ass_timestamp_ms(start_str) else {
                continue;
            };
            let Some(end_ms) = parse_ass_timestamp_ms(end_str) else {
                continue;
            };

            let layer = get_field("layer", 0).parse::<i64>().unwrap_or(0).max(0);
            let style = {
                let s = get_field("style", 3);
                if s.is_empty() {
                    Some("Default".to_string())
                } else {
                    Some(s.to_string())
                }
            };
            let speaker = {
                let s = get_field("name", 4);
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_string())
                }
            };
            let margin_l = get_field("marginl", 5).parse::<i64>().unwrap_or(0).max(0);
            let margin_r = get_field("marginr", 6).parse::<i64>().unwrap_or(0).max(0);
            let margin_v = get_field("marginv", 7).parse::<i64>().unwrap_or(0).max(0);
            let effect = get_field("effect", 8).to_string();

            let text_idx = col_map.get("text").copied().unwrap_or(num_cols - 1);
            let raw_text = fields.get(text_idx).copied().unwrap_or("");
            let raw_tags: String = override_block_re()
                .map(|re| re.find_iter(raw_text).map(|m| m.as_str()).collect())
                .unwrap_or_default();

            let normalized_text = raw_text.replace("\\N", "\n").replace("\\n", "\n");

            cues.push(
                SubtitleCue {
                    id: next_id,
                    start_ms,
                    end_ms,
                    text: normalized_text,
                    translated_text: String::new(),
                    speaker,
                    style,
                    layer,
                    margin_l,
                    margin_r,
                    margin_v,
                    effect,
                    raw_tags,
                    ..Default::default()
                }
                .normalized(),
            );
            next_id += 1;
        }
    }

    cues
}

fn inject_bilingual_style_into_header(header: &str) -> String {
    let (header_body, comments, trailing) = split_preserved_header_parts(header);
    if header_body.contains("SubNova_Source") {
        return header.to_string();
    }
    let lines: Vec<&str> = header_body.lines().collect();
    let last_style_idx = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("Style:"));

    let mut out = Vec::with_capacity(lines.len() + 1);
    for (idx, line) in lines.iter().enumerate() {
        out.push((*line).to_string());
        if Some(idx) == last_style_idx {
            out.push(SUBNOVA_SOURCE_STYLE.to_string());
        }
    }
    if last_style_idx.is_none() {
        out.push(SUBNOVA_SOURCE_STYLE.to_string());
    }
    join_preserved_header_parts(&out.join("\n"), comments, trailing)
}

fn default_ass_header(
    font_name: &str,
    font_size: u32,
    bilingual: bool,
    is_arabic_target: bool,
) -> String {
    let effective_font = if is_source_default_font(font_name)
        || (!is_arabic_target && font_name.trim().eq_ignore_ascii_case("cairo"))
    {
        if is_arabic_target { "Cairo" } else { "Arial" }
    } else {
        font_name.trim()
    };
    let mut h = format!(
        "[Script Info]\nTitle: SubNova Studio Export\nScriptType: v4.00+\nPlayResX: 1920\nPlayResY: 1080\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,{effective_font},{font_size},&H00FFFFFF,&H000000FF,&H00000000,&H90000000,-1,0,0,0,100,100,0,0,1,3.2,1.8,2,40,40,42,1"
    );
    if bilingual {
        h.push('\n');
        h.push_str(SUBNOVA_SOURCE_STYLE);
    }
    h
}

pub fn serialize_ass(cues: &[SubtitleCue], opts: &SerializeOptions) -> String {
    let is_bilingual = opts.mode == ExportMode::Bilingual;
    let is_arabic_target = opts.should_apply_arabic_processing();
    let do_bidi = opts.should_anchor_bidi();
    let use_source_default = is_source_default_font(&opts.font_name);
    let should_remap_fonts = opts.remap_latin_fonts
        && is_arabic_target
        && opts.mode != ExportMode::Source
        && !use_source_default;
    let should_fix_arabic = is_arabic_target && opts.mode != ExportMode::Source;

    let mut used_default_header = false;
    let mut header = match (&opts.raw_ass_header, opts.preserve_source_style) {
        (Some(raw), true) => {
            let (raw_header_body, _, _) = split_preserved_header_parts(raw);
            let lower = raw_header_body.to_ascii_lowercase();
            if lower.contains("[v4+ styles]") || lower.contains("[v4 styles]") {
                if is_bilingual {
                    inject_bilingual_style_into_header(raw)
                } else {
                    raw.trim_end().to_string()
                }
            } else {
                used_default_header = true;
                default_ass_header(
                    &opts.font_name,
                    opts.font_size,
                    is_bilingual,
                    is_arabic_target,
                )
            }
        }
        _ => {
            used_default_header = true;
            default_ass_header(
                &opts.font_name,
                opts.font_size,
                is_bilingual,
                is_arabic_target,
            )
        }
    };
    if should_remap_fonts {
        let mut arabic_styles: HashSet<String> = HashSet::new();
        for cue in cues {
            let exported = if cue.translated_text.trim().is_empty() {
                &cue.text
            } else {
                &cue.translated_text
            };
            if has_arabic_script(exported) {
                let st = cue.style.as_deref().unwrap_or("Default").trim().to_ascii_lowercase();
                arabic_styles.insert(st);
            }
        }
        header = remap_ass_header_fonts_for_styles(&header, &opts.font_name, Some(&arabic_styles));
    }

    let (header_body, preserved_comments, preserved_trailing) =
        split_preserved_header_parts(&header);
    let mut out = String::new();
    out.push_str(header_body);
    out.push_str("\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    if !preserved_comments.is_empty() {
        out.push_str(preserved_comments);
        if !preserved_comments.ends_with('\n') {
            out.push('\n');
        }
    }

    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    for cue in sorted {
        let start = format_ass_timestamp(cue.start_ms);
        let end = format_ass_timestamp(cue.end_ms.max(cue.start_ms));
        let style = if used_default_header {
            "Default"
        } else {
            cue.style.as_deref().unwrap_or("Default")
        };
        let speaker = cue.speaker.as_deref().unwrap_or("");
        let effect = if cue.effect.starts_with("vtt:") {
            ""
        } else {
            cue.effect.as_str()
        };

        let format_line = |raw: &str, attach_tags: bool, bidi: bool, remap_fonts: bool, fix_orthography: bool| -> String {
            let mut text = raw.to_string();
            if attach_tags && !cue.raw_tags.is_empty() && !text.contains('{') {
                text = format!("{}{}", cue.raw_tags, text);
            }
            if remap_fonts {
                text = remap_inline_fn_tags(&text, &opts.font_name);
            }
            if fix_orthography {
                text = fix_arabic_orthography(&text);
            }
            text = sanitize_ass_tags(&text);
            if bidi {
                text = text.replace("\\N", "\n");
                text = anchor_arabic_bidi(&text);
            }
            text.replace('\n', "\\N")
        };

        match opts.mode {
            ExportMode::Source => {
                let text = format_line(&cue.text, false, false, false, false);
                out.push_str(&format!(
                    "Dialogue: {},{},{},{},{},{},{},{},{},{}\n",
                    cue.layer, start, end, style, speaker, cue.margin_l, cue.margin_r, cue.margin_v, effect, text
                ));
            }
            ExportMode::Translated => {
                let chosen = if cue.translated_text.trim().is_empty() {
                    &cue.text
                } else {
                    &cue.translated_text
                };
                let text = format_line(chosen, true, do_bidi, should_remap_fonts, should_fix_arabic);
                out.push_str(&format!(
                    "Dialogue: {},{},{},{},{},{},{},{},{},{}\n",
                    cue.layer, start, end, style, speaker, cue.margin_l, cue.margin_r, cue.margin_v, effect, text
                ));
            }
            ExportMode::Bilingual => {
                if cue.translated_text.trim().is_empty() {
                    let src_text = format_line(&cue.text, false, false, false, false);
                    out.push_str(&format!(
                        "Dialogue: {},{},{},{},{},{},{},{},{},{}\n",
                        cue.layer, start, end, style, speaker, cue.margin_l, cue.margin_r, cue.margin_v, effect, src_text
                    ));
                } else {
                    let tr_text = format_line(
                        &cue.translated_text,
                        true,
                        do_bidi,
                        should_remap_fonts,
                        should_fix_arabic,
                    );
                    out.push_str(&format!(
                        "Dialogue: {},{},{},{},{},{},{},{},{},{}\n",
                        cue.layer, start, end, style, speaker, cue.margin_l, cue.margin_r, cue.margin_v, effect, tr_text
                    ));
                    if !cue.text.trim().is_empty() {
                        let src_text = format_line(&cue.text, false, false, false, false);
                        out.push_str(&format!(
                            "Dialogue: {},{},{},SubNova_Source,{},{},{},{},{},{}\n",
                            cue.layer, start, end, speaker, cue.margin_l, cue.margin_r, cue.margin_v, effect, src_text
                        ));
                    }
                }
            }
        }
    }

    if !preserved_trailing.is_empty() {
        out.push('\n');
        out.push_str(preserved_trailing);
        if !preserved_trailing.ends_with('\n') {
            out.push('\n');
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(override_block_re().is_some());
        assert!(inline_fn_re().is_some());
    }

    #[test]
    fn serialize_ass_anchors_multiline_literal_breaks_and_preserves_rlm() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 4000,
            text: "Hello\\NWorld!".to_string(),
            translated_text: r"{\an8}مرحبا!{\i0}\Nكيف حالك؟".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Translated,
            bidi_rlm_anchor: true,
            ..Default::default()
        };
        let ass = serialize_ass(&[cue], &opts);
        let dialogue = ass
            .lines()
            .find(|l| l.starts_with("Dialogue:"))
            .expect("expected dialogue line");
        assert!(
            dialogue.contains("{\\an8}\u{200F}مرحبا!\u{200F}\\N\u{200F}كيف حالك؟\u{200F}"),
            "unexpected dialogue line: {dialogue}"
        );
    }

    #[test]
    fn serialize_ass_falls_back_when_styles_only_in_trailing_section() {
        let raw_header = format!(
            "[Script Info]\nTitle: NonStandard{PRESERVED_TRAILING_SECTIONS_MARKER}[V4+ Styles]\nStyle: TrailingOnly,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,10,10,10,1\n"
        );
        let cue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "Hello".to_string(),
            translated_text: "مرحبا".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Translated,
            preserve_source_style: true,
            raw_ass_header: Some(raw_header),
            ..Default::default()
        };
        let ass = serialize_ass(&[cue], &opts);
        let styles_pos = ass.find("[V4+ Styles]").expect("expected [V4+ Styles] section");
        let events_pos = ass.find("[Events]").expect("expected [Events] section");
        assert!(
            styles_pos < events_pos,
            "expected [V4+ Styles] before [Events], got:\n{ass}"
        );
        assert!(
            ass[styles_pos..events_pos].contains("Style: Default,"),
            "expected default style before [Events], got:\n{ass}"
        );
    }

    #[test]
    fn serialize_ass_uses_default_style_when_header_falls_back_or_not_preserved() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "Hello".to_string(),
            translated_text: "مرحبا".to_string(),
            style: Some("Fancy".to_string()),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Translated,
            preserve_source_style: false,
            bidi_rlm_anchor: false,
            ..Default::default()
        };
        let ass = serialize_ass(&[cue], &opts);
        let dialogue = ass
            .lines()
            .find(|l| l.starts_with("Dialogue:"))
            .expect("expected dialogue line");
        assert!(
            dialogue.contains(",Default,"),
            "expected Default style in dialogue line: {dialogue}"
        );
        assert!(
            !dialogue.contains(",Fancy,"),
            "did not expect undefined Fancy style: {dialogue}"
        );
    }

    #[test]
    fn serialize_ass_bilingual_does_not_duplicate_untranslated_source() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "Hello world".to_string(),
            translated_text: String::new(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Bilingual,
            bidi_rlm_anchor: false,
            ..Default::default()
        };
        let ass = serialize_ass(&[cue], &opts);
        let dialogues: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue:")).collect();
        assert_eq!(dialogues.len(), 1, "expected 1 dialogue line, got {dialogues:?}");
        assert!(dialogues[0].ends_with(",Hello world"));
        assert!(!dialogues[0].contains("SubNova_Source"));
    }

    #[test]
    fn serialize_ass_strips_internal_vtt_metadata_from_effect() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "Hello".to_string(),
            effect: "vtt:id=NOTEBOOK\x1fsettings=line:10%".to_string(),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Source,
            ..Default::default()
        };
        let ass = serialize_ass(&[cue], &opts);
        let dialogue = ass
            .lines()
            .find(|l| l.starts_with("Dialogue:"))
            .expect("expected dialogue line");
        assert!(!dialogue.contains("vtt:"), "VTT metadata leaked: {dialogue}");
        assert!(dialogue.ends_with(",0,0,0,,Hello"), "unexpected dialogue: {dialogue}");
    }

    #[test]
    fn e2e_restore_formatting_and_export_ass_preserves_rlm_orthography_and_tags() {
        use crate::formatting::{extract_clean_dialogue, restore_formatting};

        let (_, meta1) = extract_clean_dialogue(r"{\an8}{\i1}Hello\Nworld!{\i0}");
        let restored1 = restore_formatting(r"مرحبا\Nبالعالم!", r"{\an8}{\i1}Hello\Nworld!{\i0}", &meta1);

        let (_, meta2) = extract_clean_dialogue("My group.");
        let restored2 = restore_formatting("مجموعةي.", "My group.", &meta2);

        let cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 1000,
                end_ms: 4000,
                text: r"{\an8}{\i1}Hello\Nworld!{\i0}".to_string(),
                translated_text: restored1,
                style: Some("Default".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 4500,
                end_ms: 7000,
                text: "My group.".to_string(),
                translated_text: restored2,
                style: Some("Default".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                start_ms: 7500,
                end_ms: 9000,
                text: r"{\pos(100,50)}Sign Title".to_string(),
                translated_text: String::new(),
                style: Some("Default".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 4,
                start_ms: 9500,
                end_ms: 11000,
                text: r"{\p1}m 0 0 l 100 0 100 100{\p0}".to_string(),
                translated_text: String::new(),
                style: Some("Default".to_string()),
                ..Default::default()
            },
        ];

        let ass = crate::serialize_subtitles(
            crate::SubtitleFormat::Ass,
            &cues,
            &SerializeOptions::default(),
        );
        let dialogues: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue:")).collect();
        assert_eq!(dialogues.len(), 4, "expected 4 dialogue lines, got:\n{ass}");

        let d1 = dialogues[0];
        assert!(d1.contains("0:00:01.00,0:00:04.00,Default,"), "d1 timing/style: {d1}");
        assert!(d1.contains(r"{\an8}{\i1}"), "d1 leading tags missing: {d1}");
        assert!(d1.contains(r"{\i0}"), "d1 trailing tag missing: {d1}");
        assert!(d1.contains(r"\N"), "d1 line break missing: {d1}");
        assert!(
            d1.contains("{\\an8}{\\i1}\u{200F}"),
            "d1 RLM must follow leading tags: {d1}"
        );
        assert!(
            !d1.contains("{\u{200F}") && !d1.contains("\u{200F}}"),
            "d1 RLM leaked inside override tag: {d1}"
        );

        let d2 = dialogues[1];
        assert!(d2.contains("0:00:04.50,0:00:07.00,Default,"), "d2 timing/style: {d2}");
        assert!(d2.contains("مجموعتي."), "d2 orthography repair missing: {d2}");
        assert!(!d2.contains("مجموعةي"), "d2 unfixed taa marbuta: {d2}");
        assert!(d2.contains("\u{200F}مجموعتي.\u{200F}"), "d2 RLM missing: {d2}");

        let d3 = dialogues[2];
        assert!(d3.contains("0:00:07.50,0:00:09.00,Default,"), "d3 timing/style: {d3}");
        assert!(d3.ends_with(r",{\pos(100,50)}Sign Title"), "d3 sign altered: {d3}");
        assert!(!d3.contains('\u{200F}'), "d3 sign cue must not carry RLM: {d3}");

        let d4 = dialogues[3];
        assert!(d4.contains("0:00:09.50,0:00:11.00,Default,"), "d4 timing/style: {d4}");
        assert!(
            d4.ends_with(r",{\p1}m 0 0 l 100 0 100 100{\p0}"),
            "d4 vector drawing altered: {d4}"
        );
        assert!(!d4.contains('\u{200F}'), "d4 vector drawing must not carry RLM: {d4}");
    }

    #[test]
    fn serialize_ass_non_arabic_target_skips_cairo_remap_and_rlm() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 3000,
            text: "Hello!".to_string(),
            translated_text: "¡Hola! ¿Cómo estás?".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Translated,
            target_lang: Some("Spanish".to_string()),
            ..Default::default()
        };
        let ass = serialize_ass(&[cue], &opts);
        assert!(ass.contains("Style: Default,Arial,54"), "got:\n{ass}");
        assert!(ass.contains("¡Hola! ¿Cómo estás?"), "got:\n{ass}");
        assert!(!ass.contains('\u{200F}'), "did not expect RLM for Spanish");
    }
}
