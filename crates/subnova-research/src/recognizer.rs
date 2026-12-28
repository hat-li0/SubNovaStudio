use regex::Regex;
use std::sync::OnceLock;
use subnova_subtitles::qa_linter::sequence_similarity;

fn bracket_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\[[^\]]*\]|\([^\)]*\)|【[^】]*】")
}

fn episode_marker_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"(?i)(?:^|[\s._-])(?:S\d{1,2}E\d{1,3}|E\d{1,3}|EP\s*\d{1,3}|Episode\s*\d{1,3}|-\s*\d{1,3})(?:$|[\s._-])",
    )
}

fn tech_tags_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"(?i)\b(?:2160p|1080p|720p|480p|4k|8k|x264|x265|h264|h265|hevc|av1|10bit|8bit|webrip|web-dl|webdl|bluray|bdrip|dvdrip|hdr|aac|flac|opus|ac3|eac3|dts|dual-audio|multi-sub|subbed|dubbed|ara|eng|ar|en|gemma|gemma4|translategemma|qwen|llama|gpt|claude|gemini)\b",
    )
}

fn ext_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"(?i)\.(?:mkv|mp4|webm|mov|avi|ts|m4v|srt|ass|ssa|vtt|sub|sbv)$",
    )
}

fn lang_suffix_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"(?i)\.(?:ara|eng|ar|en|sub|translated)$")
}

pub fn clean_media_title(filename: &str) -> String {
    let base = filename
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(filename)
        .trim()
        .to_string();

    let mut s = ext_re()
        .map(|re| re.replace(&base, "").to_string())
        .unwrap_or_else(|| base.clone());
    if let Some(re) = lang_suffix_re() {
        s = re.replace(&s, "").to_string();
    }
    if let Some(re) = bracket_re() {
        s = re.replace_all(&s, " ").to_string();
    }
    s = s.replace(['.', '_'], " ");
    if let Some(re) = episode_marker_re() {
        s = re.replace_all(&s, " ").to_string();
    }
    if let Some(re) = tech_tags_re() {
        s = re.replace_all(&s, " ").to_string();
    }

    s.split_whitespace()
        .filter(|w| *w != "-")
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

pub fn transliterate_to_arabic(name: &str) -> String {
    let digraphs: [(&str, &str); 13] = [
        ("sh", "ش"),
        ("ch", "تش"),
        ("th", "ث"),
        ("ph", "ف"),
        ("kh", "خ"),
        ("oo", "و"),
        ("ee", "ي"),
        ("ea", "ي"),
        ("ou", "و"),
        ("ai", "اي"),
        ("au", "او"),
        ("ck", "ك"),
        ("qu", "كو"),
    ];

    let words: Vec<&str> = name.split_whitespace().collect();
    let mut out_words = Vec::with_capacity(words.len());

    for word in words {
        let lower = word.to_ascii_lowercase();
        let chars: Vec<char> = lower.chars().collect();
        let mut out = String::new();
        let mut i = 0usize;
        while i < chars.len() {
            if i + 1 < chars.len() {
                let pair: String = [chars[i], chars[i + 1]].iter().collect();
                if let Some((_, ar)) = digraphs.iter().find(|(dg, _)| *dg == pair) {
                    out.push_str(ar);
                    i += 2;
                    continue;
                }
            }
            let mapped = match chars[i] {
                'a' => "ا",
                'b' => "ب",
                'c' => "ك",
                'd' => "د",
                'e' => "ي",
                'f' => "ف",
                'g' => "غ",
                'h' => "ه",
                'i' => "ي",
                'j' => "ج",
                'k' => "ك",
                'l' => "ل",
                'm' => "م",
                'n' => "ن",
                'o' => "و",
                'p' => "ب",
                'q' => "ق",
                'r' => "ر",
                's' => "س",
                't' => "ت",
                'u' => "و",
                'v' => "ف",
                'w' => "و",
                'x' => "كس",
                'y' => "ي",
                'z' => "ز",
                other if other.is_alphanumeric() => {
                    out.push(other);
                    i += 1;
                    continue;
                }
                _ => {
                    i += 1;
                    continue;
                }
            };
            out.push_str(mapped);
            i += 1;
        }
        if !out.is_empty() {
            out_words.push(out);
        }
    }

    out_words.join(" ")
}

pub fn generate_forbidden_transliterations(
    term: &str,
    target: &str,
    plural_term: &str,
) -> Vec<String> {
    let trimmed = term.trim();
    if trimmed.chars().count() < 4 {
        return Vec::new();
    }

    let phonetic_base = transliterate_to_arabic(trimmed);
    if phonetic_base.is_empty() {
        return Vec::new();
    }

    let target_clean = target.trim().strip_prefix("ال").unwrap_or(target.trim());
    if !target_clean.is_empty() && sequence_similarity(&phonetic_base, target_clean) >= 0.58 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut push_unique = |s: String| {
        let t = s.trim().to_string();
        if !t.is_empty() && t != target.trim() && !out.contains(&t) {
            out.push(t);
        }
    };

    push_unique(phonetic_base.clone());
    if phonetic_base.contains('ي') {
        push_unique(phonetic_base.replacen('ي', "اي", 1));
    }
    push_unique(format!("{phonetic_base}ز"));
    push_unique(format!("{phonetic_base}س"));

    if !plural_term.trim().is_empty() {
        let pl_base = transliterate_to_arabic(plural_term.trim());
        if !pl_base.is_empty() {
            push_unique(pl_base.clone());
            if pl_base.contains('ي') {
                push_unique(pl_base.replacen('ي', "اي", 1));
            }
        }
    }

    out
}

fn has_arabic_letters(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c) && c.is_alphabetic())
}

/// Deterministically proposes common Arabic spelling variants (hamza and vowel-length)
/// for a researched character name. Proposals are returned ONLY for explicit user approval
/// and are never applied or locked automatically.
pub fn propose_arabic_name_variants(arabic_name: &str, source_name: &str) -> Vec<String> {
    let canonical = arabic_name.trim();
    if canonical.chars().count() < 2 || !has_arabic_letters(canonical) {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut push_unique = |cand: String| {
        let t = cand.trim().to_string();
        if t.chars().count() >= 2 && t != canonical && has_arabic_letters(&t) && !out.contains(&t) {
            out.push(t);
        }
    };

    let src_trim = source_name.trim();
    let src_lower = src_trim.to_ascii_lowercase();

    // 1. Initial alef / hamza variants (e.g. إيلان -> ايلان / إلان, آرين -> أرين / ارين).
    let mut chars = canonical.chars();
    if let Some(first) = chars.next() {
        let rest: String = chars.collect();
        match first {
            'إ' => {
                push_unique(format!("ا{rest}"));
                if let Some(after_ya) = rest.strip_prefix('ي') {
                    if after_ya.chars().count() >= 2 {
                        push_unique(format!("إ{after_ya}"));
                    }
                }
            }
            'أ' => {
                push_unique(format!("ا{rest}"));
                if let Some(after_ya) = rest.strip_prefix('ي') {
                    if after_ya.chars().count() >= 2 {
                        push_unique(format!("أ{after_ya}"));
                    }
                }
            }
            'آ' => {
                push_unique(format!("أ{rest}"));
                push_unique(format!("ا{rest}"));
            }
            'ا' => {
                if src_lower.starts_with('e') || src_lower.starts_with('i') {
                    if let Some(after_ya) = rest.strip_prefix('ي') {
                        if after_ya.chars().count() >= 2 {
                            push_unique(format!("إي{after_ya}"));
                            push_unique(format!("إ{after_ya}"));
                        }
                    } else if rest.chars().count() >= 2 {
                        push_unique(format!("إ{rest}"));
                    }
                } else if src_lower.starts_with('a') && rest.chars().count() >= 2 {
                    push_unique(format!("أ{rest}"));
                }
            }
            _ => {}
        }
    }

    // 2. Medial diphthong shortening (e.g. كايل -> كيل when Latin name has ae/ai/ay).
    if src_lower.contains("ae") || src_lower.contains("ai") || src_lower.contains("ay") {
        let first_char_len = canonical.chars().next().map(char::len_utf8).unwrap_or(0);
        if first_char_len < canonical.len() {
            let tail = &canonical[first_char_len..];
            if let Some(pos) = tail.find("اي") {
                let abs = first_char_len + pos;
                let shortened = format!("{}ي{}", &canonical[..abs], &canonical[abs + "اي".len()..]);
                if shortened.chars().count() >= 3 {
                    push_unique(shortened);
                }
            }
        }
    }

    // 3. Deterministic phonetic transliteration candidate if same word count.
    if !src_trim.is_empty() {
        let tr = transliterate_to_arabic(src_trim);
        let tr_words = tr.split_whitespace().count();
        let can_words = canonical.split_whitespace().count();
        if tr_words == can_words && tr.chars().count() >= 3 {
            push_unique(tr);
        }
    }

    out.truncate(5);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(bracket_re().is_some());
        assert!(episode_marker_re().is_some());
        assert!(tech_tags_re().is_some());
        assert!(ext_re().is_some());
        assert!(lang_suffix_re().is_some());
    }

    #[test]
    fn propose_arabic_name_variants_generates_generic_variants_without_canonical() {
        let v_ilan = propose_arabic_name_variants("إيلان", "Elan");
        assert!(v_ilan.contains(&"ايلان".to_string()));
        assert!(v_ilan.contains(&"إلان".to_string()));
        assert!(!v_ilan.contains(&"إيلان".to_string()));

        let v_kael = propose_arabic_name_variants("كايل", "Kael");
        assert!(v_kael.contains(&"كيل".to_string()));
        assert!(!v_kael.contains(&"كايل".to_string()));

        let v_arin = propose_arabic_name_variants("آرين", "Arin");
        assert!(v_arin.contains(&"أرين".to_string()));
        assert!(v_arin.contains(&"ارين".to_string()));

        assert!(propose_arabic_name_variants("", "Kael").is_empty());
        assert!(propose_arabic_name_variants("Kael", "Kael").is_empty());
    }
}
