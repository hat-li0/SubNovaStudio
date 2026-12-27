use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;
use subnova_core::TagGuardianReport;

const DEFAULT_PLACEHOLDER_PREFIX: &str = "__SNTAG_";

fn vector_drawing_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\{[^}]*\\p[1-9]\d*[^}]*\}")
}

fn ass_token_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\{[^}]*\}|\\N|\\n|\\h")
}

fn stray_placeholder_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"__SNTAG[A-Z]*_\d+__")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedAssText {
    pub original: String,
    pub masked: String,
    pub prefix: String,
    pub tokens: Vec<String>,
    pub is_vector_drawing: bool,
}

impl ProtectedAssText {
    pub fn placeholder_for(&self, index: usize) -> String {
        format!("{}{index}__", self.prefix)
    }

    pub fn has_tags(&self) -> bool {
        !self.tokens.is_empty()
    }
}

pub fn is_vector_drawing_cue(text: &str) -> bool {
    vector_drawing_re().is_some_and(|re| re.is_match(text))
}

fn choose_safe_prefix(source: &str) -> String {
    let mut prefix = DEFAULT_PLACEHOLDER_PREFIX.to_string();
    let mut attempt = 0usize;
    while source.contains(&prefix) && attempt < 16 {
        prefix = format!("__SNTAG{}__", "X".repeat(attempt + 1)).replace("__", "_");
        if !prefix.starts_with("__") {
            prefix = format!("__SNTAG{}_", "X".repeat(attempt + 1));
        }
        attempt += 1;
    }
    if !prefix.starts_with("__") {
        prefix = format!("__SNTAG{}_", "Z".repeat(attempt + 1));
    }
    prefix
}

/// Extracts all ASS override blocks (`{...}`) and line-break/hard-space tokens (`\N`, `\n`, `\h`)
/// into collision-safe ASCII placeholders before AI translation.
///
/// ASS vector drawing cues (`\p1`..`\p9`) are detected and passed through verbatim so drawing
/// coordinates are never sent to LLMs or altered.
pub fn protect_ass_tags(source: &str) -> ProtectedAssText {
    if is_vector_drawing_cue(source) {
        return ProtectedAssText {
            original: source.to_string(),
            masked: source.to_string(),
            prefix: DEFAULT_PLACEHOLDER_PREFIX.to_string(),
            tokens: Vec::new(),
            is_vector_drawing: true,
        };
    }

    let prefix = choose_safe_prefix(source);
    let Some(re) = ass_token_re() else {
        return ProtectedAssText {
            original: source.to_string(),
            masked: source.to_string(),
            prefix,
            tokens: Vec::new(),
            is_vector_drawing: false,
        };
    };

    let mut tokens = Vec::new();
    let mut masked = String::with_capacity(source.len());
    let mut last_end = 0usize;

    for m in re.find_iter(source) {
        masked.push_str(&source[last_end..m.start()]);
        let idx = tokens.len();
        tokens.push(m.as_str().to_string());
        masked.push_str(&format!("{prefix}{idx}__"));
        last_end = m.end();
    }
    masked.push_str(&source[last_end..]);

    ProtectedAssText {
        original: source.to_string(),
        masked,
        prefix,
        tokens,
        is_vector_drawing: false,
    }
}

fn repair_unbalanced_braces(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    let mut repairs = 0usize;

    for ch in text.chars() {
        match ch {
            '{' => {
                depth += 1;
                out.push(ch);
            }
            '}' => {
                if depth == 0 {
                    repairs += 1;
                } else {
                    depth -= 1;
                    out.push(ch);
                }
            }
            _ => out.push(ch),
        }
    }

    if depth > 0 {
        // Close any unclosed override blocks without leaving dangling braces.
        repairs += depth;
        for _ in 0..depth {
            out.push('}');
        }
    }

    (out, repairs)
}

const LEADING_VISUAL_TAGS: &[&str] = &["pos", "move", "an", "org", "fad", "fade"];

fn block_contains_tag(token: &str, names: &[&str]) -> bool {
    let Some(inner) = token.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                end += 1;
            }
            if end > start {
                let tag_name = &inner[start..end];
                if names.iter().any(|n| tag_name.eq_ignore_ascii_case(n)) {
                    return true;
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    false
}

fn is_leading_visual_tag(token: &str) -> bool {
    block_contains_tag(token, LEADING_VISUAL_TAGS)
}

fn is_closing_style_tag(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.contains("\\i0")
        || lower.contains("\\b0")
        || lower.contains("\\u0")
        || lower.contains("\\s0")
        || lower.contains("\\r")
}

fn find_placeholder_with_ws(working: &str, prefix: &str, idx: usize) -> Option<(usize, usize)> {
    let pattern = format!(r"{}\s*{idx}\s*__", regex::escape(prefix));
    let re = Regex::new(&pattern).ok()?;
    let m = re.find(working)?;
    Some((m.start(), m.end()))
}

/// Restores all protected ASS override blocks and line-break tokens, repairs missing/duplicated
/// placeholders and unbalanced braces injected by LLMs, and returns a lossless integrity report.
pub fn restore_and_repair_ass_tags(
    protected: &ProtectedAssText,
    translated: &str,
) -> (String, TagGuardianReport) {
    if protected.is_vector_drawing {
        return (
            protected.original.clone(),
            TagGuardianReport {
                original_tag_count: 0,
                restored_tag_count: 0,
                repaired_tag_count: 0,
                missing_tags_repaired: 0,
                unclosed_braces_repaired: 0,
                is_lossless: true,
                is_vector_drawing: true,
            },
        );
    }

    let original_tag_count = protected.tokens.len();
    let mut working = translated.to_string();
    let mut seen = HashSet::new();
    let mut missing_indices = Vec::new();
    let mut restored_tag_count = 0usize;
    let mut repaired_tag_count = 0usize;

    // 1. Replace valid placeholders once; strip duplicate occurrences.
    //    Also recover placeholders where an LLM injected whitespace/newlines inside the token.
    for (idx, token) in protected.tokens.iter().enumerate() {
        let ph = protected.placeholder_for(idx);
        if let Some(pos) = working.find(&ph) {
            seen.insert(idx);
            let mut rebuilt = String::with_capacity(working.len() + token.len());
            rebuilt.push_str(&working[..pos]);
            rebuilt.push_str(token);
            let rest = &working[pos + ph.len()..];
            if rest.contains(&ph) {
                let dup_count = rest.matches(&ph).count();
                repaired_tag_count += dup_count;
                rebuilt.push_str(&rest.replace(&ph, ""));
            } else {
                rebuilt.push_str(rest);
            }
            working = rebuilt;
            restored_tag_count += 1;
        } else if let Some((start, end)) = find_placeholder_with_ws(&working, &protected.prefix, idx) {
            seen.insert(idx);
            let mut rebuilt = String::with_capacity(working.len() + token.len());
            rebuilt.push_str(&working[..start]);
            rebuilt.push_str(token);
            rebuilt.push_str(&working[end..]);
            working = rebuilt;
            restored_tag_count += 1;
            repaired_tag_count += 1;
        } else {
            missing_indices.push(idx);
        }
    }

    // 2. Strip any unknown/corrupted leftover placeholder tokens invented by the LLM
    //    (skipping tokens that literally appeared in the original source text).
    if let Some(re) = stray_placeholder_re() {
        let mut removed = 0usize;
        working = re
            .replace_all(&working, |caps: &regex::Captures| {
                let m = &caps[0];
                if protected.original.contains(m) {
                    m.to_string()
                } else {
                    removed += 1;
                    String::new()
                }
            })
            .into_owned();
        repaired_tag_count += removed;
    }

    // 3. Re-insert missing original tags at safe boundaries so none are lost.
    let no_placeholders_present = seen.is_empty();
    let last_idx = protected.tokens.len().saturating_sub(1);
    let mut missing_tags_repaired = 0usize;
    let mut prepend_buf = String::new();
    let mut append_buf = String::new();

    for idx in missing_indices {
        let token = &protected.tokens[idx];
        // If LLM already preserved the exact raw tag verbatim, keep it.
        if working.contains(token) && !seen.contains(&idx) {
            restored_tag_count += 1;
            seen.insert(idx);
            continue;
        }

        if token == "\\N" || token == "\\n" {
            // Preserve hard line break count conservatively only when not already present.
            if !working.contains(token) {
                append_buf.push_str(token);
            } else {
                restored_tag_count += 1;
                seen.insert(idx);
                continue;
            }
        } else if token == "\\h" {
            if !working.contains("\\h") {
                append_buf.push_str(token);
            } else {
                restored_tag_count += 1;
                seen.insert(idx);
                continue;
            }
        } else if no_placeholders_present {
            // When translated text came from tag-stripped LLM output (no __SNTAG_ placeholders),
            // only keep leading visual/positioning/opening blocks and a final closing style tag.
            // Do not append orphaned mid-line inline override blocks onto the start/end of the line.
            let starts_line = idx == 0 && protected.original.trim_start().starts_with(token.as_str());
            if starts_line || is_leading_visual_tag(token) {
                prepend_buf.push_str(token);
            } else if idx == last_idx && is_closing_style_tag(token) {
                append_buf.push_str(token);
            } else {
                continue;
            }
        } else if is_leading_visual_tag(token) {
            prepend_buf.push_str(token);
        } else if is_closing_style_tag(token) {
            append_buf.push_str(token);
        } else if idx == 0 || !protected.tokens[..idx].iter().any(|t| !is_closing_style_tag(t)) {
            prepend_buf.push_str(token);
        } else {
            // Mid-sentence missing tag: check if it should sit at the start or end relative to neighbors.
            let has_later_closing = protected.tokens[idx + 1..].iter().any(|t| is_closing_style_tag(t));
            if has_later_closing {
                prepend_buf.push_str(token);
            } else {
                append_buf.push_str(token);
            }
        }

        missing_tags_repaired += 1;
        repaired_tag_count += 1;
        restored_tag_count += 1;
    }

    if !prepend_buf.is_empty() || !append_buf.is_empty() {
        working = format!("{prepend_buf}{working}{append_buf}");
    }

    // 4. Repair any unclosed `{` or stray `}` braces injected by the LLM.
    let (repaired_braces, unclosed_braces_repaired) = repair_unbalanced_braces(&working);
    working = repaired_braces;
    repaired_tag_count += unclosed_braces_repaired;

    // 5. Verify final state has no leftover placeholders and all original tokens are accounted for.
    let has_leftover_placeholder = stray_placeholder_re().is_some_and(|re| {
        re.find_iter(&working)
            .any(|m| !protected.original.contains(m.as_str()))
    });
    let is_lossless = !has_leftover_placeholder
        && restored_tag_count == original_tag_count
        && protected.tokens.iter().all(|tok| working.contains(tok));

    (
        working,
        TagGuardianReport {
            original_tag_count,
            restored_tag_count,
            repaired_tag_count,
            missing_tags_repaired,
            unclosed_braces_repaired,
            is_lossless,
            is_vector_drawing: false,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(vector_drawing_re().is_some());
        assert!(ass_token_re().is_some());
        assert!(stray_placeholder_re().is_some());
    }

    #[test]
    fn vector_drawing_passes_through_verbatim() {
        let src = r"{\pos(100,200)\p1}m 0 0 l 100 0 100 100 0 100{\p0}";
        let protected = protect_ass_tags(src);
        assert!(protected.is_vector_drawing);
        assert_eq!(protected.masked, src);

        let (restored, report) = restore_and_repair_ass_tags(&protected, "translated garbage");
        assert_eq!(restored, src);
        assert!(report.is_vector_drawing);
        assert!(report.is_lossless);
    }

    #[test]
    fn preserves_complex_inline_tags_and_breaks() {
        let src = r"{\an8\pos(640,120)\fad(200,200)}Hello {\i1\c&H00FFFF&}world{\i0}!\NNext\hline";
        let protected = protect_ass_tags(src);
        assert!(!protected.is_vector_drawing);
        assert_eq!(protected.tokens.len(), 5);
        assert!(!protected.masked.contains("{\\an8"));
        assert!(!protected.masked.contains("\\N"));
        assert!(!protected.masked.contains("\\h"));

        let llm_out = format!(
            "{}مرحبا {}بالعالم{}!سطر",
            protected.placeholder_for(0),
            protected.placeholder_for(1),
            protected.placeholder_for(2),
        );
        // Simulate LLM omitting trailing tokens 3 and 4 (\N and \h) to test auto-repair too.
        let (restored, report) = restore_and_repair_ass_tags(&protected, &llm_out);
        assert!(restored.contains(r"{\an8\pos(640,120)\fad(200,200)}"));
        assert!(restored.contains(r"{\i1\c&H00FFFF&}"));
        assert!(restored.contains(r"{\i0}"));
        assert!(restored.contains(r"\N"));
        assert!(restored.contains(r"\h"));
        assert!(report.is_lossless);
        assert_eq!(report.original_tag_count, 5);
        assert_eq!(report.restored_tag_count, 5);
    }

    #[test]
    fn collision_safe_prefix_avoids_source_literal_tokens() {
        let src = r"{\i1}Literal __SNTAG_0__ text{\i0}";
        let protected = protect_ass_tags(src);
        assert_ne!(protected.prefix, DEFAULT_PLACEHOLDER_PREFIX);
        assert!(protected.masked.contains("__SNTAG_0__"));

        let llm_out = format!(
            "{}نص __SNTAG_0__ حرفي{}",
            protected.placeholder_for(0),
            protected.placeholder_for(1)
        );
        let (restored, report) = restore_and_repair_ass_tags(&protected, &llm_out);
        assert_eq!(restored, r"{\i1}نص __SNTAG_0__ حرفي{\i0}");
        assert!(report.is_lossless);
        assert_eq!(report.repaired_tag_count, 0);
    }

    #[test]
    fn repairs_corrupted_llm_tags_duplicates_and_unclosed_braces() {
        let src = r"{\i1}Hello world{\i0}";
        let protected = protect_ass_tags(src);
        // LLM duplicates placeholder 0, drops placeholder 1, invents __SNTAG_99__, and leaves unclosed `{`.
        let llm_out = format!(
            "{}{}مرحبا {{بالعالم}} {{خطأ __SNTAG_99__",
            protected.placeholder_for(0),
            protected.placeholder_for(0)
        );
        let (restored, report) = restore_and_repair_ass_tags(&protected, &llm_out);
        assert!(restored.contains(r"{\i1}"));
        assert!(restored.contains(r"{\i0}"));
        assert!(!restored.contains("__SNTAG_"));
        assert!(report.missing_tags_repaired >= 1);
        assert!(report.unclosed_braces_repaired >= 1);
        assert!(report.is_lossless);
    }

    #[test]
    fn tag_stripped_output_keeps_leading_and_final_closing_without_orphaned_inline_overrides() {
        let src = r"{\an8\pos(640,120)}Hello {\fnArial\fs24\c&H00FFFF&\b1\i1}world{\i0}";
        let protected = protect_ass_tags(src);
        let (restored, report) = restore_and_repair_ass_tags(&protected, "مرحبا بالعالم");
        assert_eq!(restored, r"{\an8\pos(640,120)}مرحبا بالعالم{\i0}");
        assert!(!restored.contains(r"\fnArial"));
        assert!(!restored.contains(r"\fs24"));
        assert!(!restored.contains(r"\c&H00FFFF&"));
        assert!(!restored.contains(r"\b1"));
        assert!(!restored.contains(r"\i1"));
        assert!(!report.is_lossless);
    }

    #[test]
    fn tag_stripped_output_drops_mid_line_override_at_index_zero() {
        let src = r"Hello {\fnArial\fs24}world";
        let protected = protect_ass_tags(src);
        let (restored, _report) = restore_and_repair_ass_tags(&protected, "مرحبا بالعالم");
        assert_eq!(restored, "مرحبا بالعالم");
    }
}
