use crate::gemma4_profile::{
    is_echoed_actor_metadata_payload, is_echoed_prompt_section_header, strip_gemma4_thinking,
};
use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;
use subnova_core::static_regex;

#[derive(Debug, Deserialize)]
struct RawTranslationItem {
    id: Option<serde_json::Value>,
    translation: Option<serde_json::Value>,
    text: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct RawTranslationsWrapper {
    translations: Vec<RawTranslationItem>,
}

fn code_fence_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?s)^```(?:json)?\s*|\s*```$")
}

fn trailing_comma_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r",\s*([\]}])")
}

fn array_extract_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?s)\[\s*\{.*\}\s*\]")
}

fn numbered_line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(
        &RE,
        r"^\s*(?:[-*•]\s*)?(?:\[(\d+)\]|#(\d+)\s*[:\-]?|(\d+)[\.\):\-])\s*(.+?)\s*$",
    )
}

fn parse_item_id(val: Option<&serde_json::Value>) -> Option<i64> {
    let v = val?;
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    if let Some(s) = v.as_str() {
        return s.trim().trim_start_matches('#').parse::<i64>().ok();
    }
    None
}

fn extract_items_to_map(
    items: Vec<RawTranslationItem>,
    expected_ids: &[i64],
) -> HashMap<i64, String> {
    let mut pairs: Vec<(Option<i64>, String)> = Vec::new();
    for item in items {
        let tr_val = item.translation.or(item.text);
        let Some(tr_str) = tr_val.and_then(|v| v.as_str().map(str::to_string)) else {
            continue;
        };
        let trimmed = tr_str.trim().to_string();
        if trimmed.is_empty() || is_echoed_actor_metadata_payload(&trimmed) {
            continue;
        }
        let id = parse_item_id(item.id.as_ref());
        pairs.push((id, trimmed));
    }

    let mut out = HashMap::new();
    if pairs.is_empty() {
        return out;
    }

    // Case 1: All items have IDs in expected_ids AND all IDs are unique -> map exact IDs.
    let mut seen_ids = std::collections::HashSet::with_capacity(pairs.len());
    let all_have_unique_expected_ids = pairs.iter().all(|(id, _)| match id {
        Some(x) => expected_ids.contains(x) && seen_ids.insert(*x),
        None => false,
    });

    if all_have_unique_expected_ids {
        for (id, tr) in pairs {
            if let Some(i) = id {
                out.insert(i, tr);
            }
        }
        return out;
    }

    // Case 2: Count matches expected_ids and IDs are 1-based (1..=N) or all None -> map positionally.
    if pairs.len() == expected_ids.len() {
        let is_one_based_seq = pairs
            .iter()
            .enumerate()
            .all(|(idx, (id, _))| *id == Some(idx as i64 + 1));
        let all_none = pairs.iter().all(|(id, _)| id.is_none());
        if is_one_based_seq || all_none {
            for (idx, (_, tr)) in pairs.into_iter().enumerate() {
                out.insert(expected_ids[idx], tr);
            }
            return out;
        }
    }

    // Case 3: Partial results (or non-unique/out-of-order) -> choose EITHER exact-ID mode OR 1-based mode, never both.
    let non_none_ids: Vec<i64> = pairs.iter().filter_map(|(id, _)| *id).collect();
    if non_none_ids.is_empty() {
        return out;
    }
    let all_in_expected = non_none_ids.iter().all(|id| expected_ids.contains(id));
    if all_in_expected {
        for (id, tr) in pairs {
            if let Some(i) = id {
                out.insert(i, tr);
            }
        }
        return out;
    }
    let has_one = non_none_ids.contains(&1);
    let all_in_one_based_range = non_none_ids
        .iter()
        .all(|&id| id >= 1 && (id as usize) <= expected_ids.len());
    if has_one && all_in_one_based_range {
        for (id, tr) in pairs {
            if let Some(i) = id {
                out.insert(expected_ids[(i - 1) as usize], tr);
            }
        }
        return out;
    }
    out
}

fn try_parse_json_items(raw: &str) -> Option<Vec<RawTranslationItem>> {
    if let Ok(vec) = serde_json::from_str::<Vec<RawTranslationItem>>(raw) {
        return Some(vec);
    }
    if let Ok(wrap) = serde_json::from_str::<RawTranslationsWrapper>(raw) {
        return Some(wrap.translations);
    }
    if let Ok(single) = serde_json::from_str::<RawTranslationItem>(raw) {
        return Some(vec![single]);
    }
    None
}

fn fenced_block_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"(?s)```(?:json)?\s*(.*?)\s*```")
}

fn sanitize_json_string_escapes(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 16);
    let mut in_str = false;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if !in_str {
            if c == '"' {
                in_str = true;
            }
            out.push(c);
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = false;
                out.push(c);
                i += 1;
            }
            '\n' => {
                out.push_str("\\n");
                i += 1;
            }
            '\r' => {
                i += 1;
            }
            '\\' => {
                if i + 1 < chars.len() {
                    let next = chars[i + 1];
                    if matches!(next, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' | 'u') {
                        out.push('\\');
                        out.push(next);
                        i += 2;
                    } else {
                        out.push_str("\\\\");
                        out.push(next);
                        i += 2;
                    }
                } else {
                    out.push_str("\\\\");
                    i += 1;
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    out
}

fn fix_common_syntax_errors(raw: &str) -> String {
    let trimmed = raw.trim();
    let extracted = if let Some(caps) = fenced_block_re().and_then(|re| re.captures(trimmed)) {
        caps.get(1).map(|m| m.as_str()).unwrap_or(raw).trim().to_string()
    } else if let Some(re) = code_fence_re() {
        re.replace_all(trimmed, "").trim().to_string()
    } else {
        trimmed.to_string()
    };
    let s = trailing_comma_re()
        .map(|re| re.replace_all(&extracted, "$1").into_owned())
        .unwrap_or(extracted);
    sanitize_json_string_escapes(&s)
}

/// Stage 4: String-aware brace-depth scanner for `{...}` JSON objects even when
/// ASS override tags (`{\an8}`) appear inside JSON string values.
fn scan_json_objects(raw: &str) -> Vec<RawTranslationItem> {
    let mut items = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' {
            let start = i;
            let mut depth = 0usize;
            let mut in_str = false;
            let mut escaped = false;
            let mut j = i;
            while j < chars.len() {
                let c = chars[j];
                if in_str {
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        in_str = false;
                    }
                } else if c == '"' {
                    in_str = true;
                } else if c == '{' {
                    depth += 1;
                } else if c == '}' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let slice: String = chars[start..=j].iter().collect();
                        if let Ok(wrapper) = serde_json::from_str::<RawTranslationsWrapper>(&slice) {
                            if !wrapper.translations.is_empty() {
                                items.extend(wrapper.translations);
                                i = j;
                                break;
                            }
                        }
                        if let Ok(item) = serde_json::from_str::<RawTranslationItem>(&slice) {
                            if item.translation.is_some() || item.text.is_some() {
                                items.push(item);
                                i = j;
                                break;
                            }
                        }
                        // Wrapper failed or empty: descend into nested `{...}` objects.
                        break;
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }
    items
}

pub fn repair_and_parse_translations(
    raw_response: &str,
    expected_ids: &[i64],
) -> HashMap<i64, String> {
    if expected_ids.is_empty() {
        return HashMap::new();
    }
    let (cleaned, _) = strip_gemma4_thinking(raw_response);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return HashMap::new();
    }

    // Stage 1: Direct JSON
    if let Some(items) = try_parse_json_items(trimmed) {
        let map = extract_items_to_map(items, expected_ids);
        if !map.is_empty() {
            return map;
        }
    }

    // Stage 2: Syntax/fence/backslash repair
    let repaired = fix_common_syntax_errors(trimmed);
    if let Some(items) = try_parse_json_items(&repaired) {
        let map = extract_items_to_map(items, expected_ids);
        if !map.is_empty() {
            return map;
        }
    }

    // Stage 3: Regex array extraction
    if let Some(m) = array_extract_re().and_then(|re| re.find(&repaired)) {
        if let Some(items) = try_parse_json_items(m.as_str()) {
            let map = extract_items_to_map(items, expected_ids);
            if !map.is_empty() {
                return map;
            }
        }
    }

    // Stage 4: String-aware brace-depth object scanner
    let scanned = scan_json_objects(&repaired);
    if !scanned.is_empty() {
        let map = extract_items_to_map(scanned, expected_ids);
        if !map.is_empty() {
            return map;
        }
    }

    // Stage 5: Numbered-line fallback ([id], #id, id.) with continuation line support
    let mut parsed_lines: Vec<(i64, String)> = Vec::new();
    let mut last_line_was_skipped = true;
    for line in trimmed.lines() {
        let line_trimmed = line.trim();
        if line_trimmed.is_empty() || is_echoed_prompt_section_header(line_trimmed) {
            last_line_was_skipped = true;
            continue;
        }
        if let Some(caps) = numbered_line_re().and_then(|re| re.captures(line_trimmed)) {
            let id_str = caps
                .get(1)
                .or_else(|| caps.get(2))
                .or_else(|| caps.get(3))
                .map(|m| m.as_str())
                .unwrap_or("");
            let text = caps.get(4).map(|m| m.as_str().trim()).unwrap_or("");
            if is_echoed_actor_metadata_payload(text) {
                last_line_was_skipped = true;
                continue;
            }
            if let Ok(id) = id_str.parse::<i64>() {
                if !text.is_empty() {
                    parsed_lines.push((id, text.to_string()));
                    last_line_was_skipped = false;
                }
            }
        } else if !last_line_was_skipped && !is_echoed_actor_metadata_payload(line_trimmed) {
            if let Some((_, last_text)) = parsed_lines.last_mut() {
                last_text.push('\n');
                last_text.push_str(line_trimmed);
            }
        }
    }
    let numbered: Vec<RawTranslationItem> = parsed_lines
        .into_iter()
        .map(|(id, text)| RawTranslationItem {
            id: Some(serde_json::json!(id)),
            translation: Some(serde_json::json!(text)),
            text: None,
        })
        .collect();
    if !numbered.is_empty() {
        let map = extract_items_to_map(numbered, expected_ids);
        if !map.is_empty() {
            return map;
        }
    }

    // Stage 6: Single-cue plain-text fallback
    if expected_ids.len() == 1 {
        let plain = code_fence_re()
            .map(|re| re.replace_all(trimmed, "").trim().to_string())
            .unwrap_or_else(|| trimmed.to_string());
        if !plain.is_empty() && !plain.starts_with('{') && !plain.starts_with('[') {
            let mut out = HashMap::new();
            out.insert(expected_ids[0], plain);
            return out;
        }
    }

    HashMap::new()
}

pub fn is_valid_json_or_structured(raw: &str, expected_count: usize) -> bool {
    let (cleaned, _) = strip_gemma4_thinking(raw);
    let trimmed = cleaned.trim();
    if let Some(items) = try_parse_json_items(trimmed) {
        return items.len() >= expected_count;
    }
    let repaired = fix_common_syntax_errors(trimmed);
    if let Some(items) = try_parse_json_items(&repaired) {
        return items.len() >= expected_count;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(code_fence_re().is_some());
        assert!(trailing_comma_re().is_some());
        assert!(array_extract_re().is_some());
        assert!(numbered_line_re().is_some());
        assert!(fenced_block_re().is_some());
    }

    #[test]
    fn repair_and_parse_ignores_echoed_metadata_before_json_and_numbered_output() {
        let raw_json = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
#41 speaker=female
[42] speaker=Eren (male)

[{\"id\": 42, \"translation\": \"هل أنتِ بخير؟\"}]";
        let parsed_json = repair_and_parse_translations(raw_json, &[42]);
        assert_eq!(parsed_json.len(), 1);
        assert_eq!(parsed_json.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));

        let raw_wrapped = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
[42] speaker=Eren (male); addressee=Mikasa (female)

{\"translations\": [{\"id\": 42, \"translation\": \"هل أنتِ بخير؟\"}]}";
        let parsed_wrapped = repair_and_parse_translations(raw_wrapped, &[42]);
        assert_eq!(parsed_wrapped.len(), 1);
        assert_eq!(parsed_wrapped.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));

        let raw_numbered = "\
[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]
#41 speaker=female
[42] speaker=Eren (male)
[43] speaker=Mikasa (female)

[Cues To Translate - Return JSON]
[42] هل أنتِ بخير؟
[43] نعم، أنا بخير.";
        let parsed_numbered = repair_and_parse_translations(raw_numbered, &[42, 43]);
        assert_eq!(parsed_numbered.len(), 2);
        assert_eq!(parsed_numbered.get(&42).map(String::as_str), Some("هل أنتِ بخير؟"));
        assert_eq!(parsed_numbered.get(&43).map(String::as_str), Some("نعم، أنا بخير."));
    }
}
