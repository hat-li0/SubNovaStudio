use serde::{Deserialize, Serialize};

pub const AUTO_LANG_ID: &str = "auto";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TextDirection {
    Ltr,
    Rtl,
}

impl TextDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ScriptFamily {
    Latin,
    Arabic,
    Japanese,
    Korean,
    Chinese,
    Cyrillic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageSpec {
    pub id: &'static str,
    pub english_name: &'static str,
    pub arabic_name: &'static str,
    pub native_name: &'static str,
    pub iso639_2: &'static str,
    pub default_suffix: &'static str,
    pub direction: TextDirection,
    pub script_family: ScriptFamily,
}

pub const SUPPORTED_LANGUAGES: [LanguageSpec; 12] = [
    LanguageSpec {
        id: "en",
        english_name: "English",
        arabic_name: "الإنجليزية",
        native_name: "English",
        iso639_2: "eng",
        default_suffix: ".eng",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
    LanguageSpec {
        id: "ar",
        english_name: "Arabic",
        arabic_name: "العربية",
        native_name: "العربية",
        iso639_2: "ara",
        default_suffix: ".ara",
        direction: TextDirection::Rtl,
        script_family: ScriptFamily::Arabic,
    },
    LanguageSpec {
        id: "ja",
        english_name: "Japanese",
        arabic_name: "اليابانية",
        native_name: "日本語",
        iso639_2: "jpn",
        default_suffix: ".jpn",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Japanese,
    },
    LanguageSpec {
        id: "ko",
        english_name: "Korean",
        arabic_name: "الكورية",
        native_name: "한국어",
        iso639_2: "kor",
        default_suffix: ".kor",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Korean,
    },
    LanguageSpec {
        id: "zh",
        english_name: "Chinese",
        arabic_name: "الصينية",
        native_name: "中文",
        iso639_2: "zho",
        default_suffix: ".zho",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Chinese,
    },
    LanguageSpec {
        id: "es",
        english_name: "Spanish",
        arabic_name: "الإسبانية",
        native_name: "Español",
        iso639_2: "spa",
        default_suffix: ".spa",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
    LanguageSpec {
        id: "fr",
        english_name: "French",
        arabic_name: "الفرنسية",
        native_name: "Français",
        iso639_2: "fra",
        default_suffix: ".fra",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
    LanguageSpec {
        id: "de",
        english_name: "German",
        arabic_name: "الألمانية",
        native_name: "Deutsch",
        iso639_2: "deu",
        default_suffix: ".deu",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
    LanguageSpec {
        id: "it",
        english_name: "Italian",
        arabic_name: "الإيطالية",
        native_name: "Italiano",
        iso639_2: "ita",
        default_suffix: ".ita",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
    LanguageSpec {
        id: "pt",
        english_name: "Portuguese",
        arabic_name: "البرتغالية",
        native_name: "Português",
        iso639_2: "por",
        default_suffix: ".por",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
    LanguageSpec {
        id: "ru",
        english_name: "Russian",
        arabic_name: "الروسية",
        native_name: "Русский",
        iso639_2: "rus",
        default_suffix: ".rus",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Cyrillic,
    },
    LanguageSpec {
        id: "tr",
        english_name: "Turkish",
        arabic_name: "التركية",
        native_name: "Türkçe",
        iso639_2: "tur",
        default_suffix: ".tur",
        direction: TextDirection::Ltr,
        script_family: ScriptFamily::Latin,
    },
];

pub fn find_language_by_id(id: &str) -> Option<&'static LanguageSpec> {
    SUPPORTED_LANGUAGES.iter().find(|spec| spec.id == id)
}

pub fn is_auto_language(raw: &str) -> bool {
    let norm = raw.trim().to_ascii_lowercase();
    matches!(
        norm.as_str(),
        "" | "auto" | "auto-detect" | "autodetect" | "und" | "unknown"
    ) || raw.trim() == "تلقائي"
        || raw.trim() == "كشف تلقائي"
}

fn match_token_to_id(token: &str) -> Option<&'static str> {
    match token {
        "en" | "eng" | "english" => Some("en"),
        "ar" | "ara" | "arb" | "arabic" => Some("ar"),
        "ja" | "jp" | "jpn" | "japanese" => Some("ja"),
        "ko" | "kr" | "kor" | "korean" => Some("ko"),
        "zh" | "cn" | "zho" | "chi" | "cmn" | "chinese" | "mandarin" | "cantonese" => Some("zh"),
        "es" | "spa" | "spanish" | "espanol" | "castilian" => Some("es"),
        "fr" | "fra" | "fre" | "french" | "francais" => Some("fr"),
        "de" | "deu" | "ger" | "german" | "deutsch" => Some("de"),
        "it" | "ita" | "italian" | "italiano" => Some("it"),
        "pt" | "por" | "portuguese" | "portugues" => Some("pt"),
        "ru" | "rus" | "russian" => Some("ru"),
        "tr" | "tur" | "turkish" | "turkce" => Some("tr"),
        _ => None,
    }
}

pub fn resolve_language(raw: &str) -> Option<&'static LanguageSpec> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_auto_language(trimmed) {
        return None;
    }

    // Native / Arabic display names
    match trimmed {
        "الإنجليزية" | "الانجليزية" | "إنجليزي" | "انجليزي" => return find_language_by_id("en"),
        "العربية" | "عربي" | "عربية" => return find_language_by_id("ar"),
        "اليابانية" | "ياباني" | "日本語" => return find_language_by_id("ja"),
        "الكورية" | "كوري" | "한국어" => return find_language_by_id("ko"),
        "الصينية" | "صيني" | "中文" | "汉语" | "漢語" => return find_language_by_id("zh"),
        "الإسبانية" | "الاسبانية" | "إسباني" | "اسباني" | "Español" | "español" => {
            return find_language_by_id("es")
        }
        "الفرنسية" | "فرنسي" | "Français" | "français" => return find_language_by_id("fr"),
        "الألمانية" | "الالمانية" | "ألماني" | "الماني" => return find_language_by_id("de"),
        "الإيطالية" | "الايطالية" | "إيطالي" | "ايطالي" => return find_language_by_id("it"),
        "البرتغالية" | "برتغالي" | "Português" | "português" => return find_language_by_id("pt"),
        "الروسية" | "روسي" | "Русский" | "русский" => return find_language_by_id("ru"),
        "التركية" | "تركي" | "Türkçe" | "türkçe" => return find_language_by_id("tr"),
        _ => {}
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(id) = match_token_to_id(&lower) {
        return find_language_by_id(id);
    }

    // BCP-47 primary subtag (e.g. en-US, ar-EG, pt-BR, zh-Hans, es-419)
    if let Some(primary) = lower.split(['-', '_']).next() {
        if let Some(id) = match_token_to_id(primary) {
            return find_language_by_id(id);
        }
    }

    // Dialect / compound labels (preserve full string for prompt dialect detection while resolving canonical ID)
    if lower.contains("arabic")
        || trimmed.contains("عرب")
        || trimmed.contains("مصري")
        || trimmed.contains("شامي")
        || trimmed.contains("خليجي")
        || trimmed.contains("مغربي")
        || lower.starts_with("ar ")
    {
        return find_language_by_id("ar");
    }
    if lower.contains("chinese") || lower.contains("mandarin") || lower.contains("cantonese") {
        return find_language_by_id("zh");
    }
    if lower.contains("portuguese") {
        return find_language_by_id("pt");
    }
    if lower.contains("spanish") || lower.contains("castilian") || lower.contains("español") {
        return find_language_by_id("es");
    }
    if lower.contains("english") {
        return find_language_by_id("en");
    }
    if lower.contains("japanese") {
        return find_language_by_id("ja");
    }
    if lower.contains("korean") {
        return find_language_by_id("ko");
    }
    if lower.contains("french") || lower.contains("français") {
        return find_language_by_id("fr");
    }
    if lower.contains("german") || lower.contains("deutsch") {
        return find_language_by_id("de");
    }
    if lower.contains("italian") || lower.contains("italiano") {
        return find_language_by_id("it");
    }
    if lower.contains("russian") {
        return find_language_by_id("ru");
    }
    if lower.contains("turkish") || lower.contains("türkçe") {
        return find_language_by_id("tr");
    }

    None
}

pub fn canonical_lang_id_opt(raw: &str) -> Option<&'static str> {
    resolve_language(raw).map(|spec| spec.id)
}

pub fn canonical_lang_id_or<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    if is_auto_language(raw) {
        return fallback;
    }
    canonical_lang_id_opt(raw).unwrap_or(fallback)
}

/// Preserves explicit dialect qualifiers (e.g. "Arabic Egyptian") for prompt dialect detection
/// while expanding bare language codes (e.g. "ar" -> "Arabic", "ja" -> "Japanese").
pub fn normalize_lang_for_prompt(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_auto_language(trimmed) {
        return "English".to_string();
    }
    let Some(spec) = resolve_language(trimmed) else {
        return trimmed.to_string();
    };
    let lower = trimmed.to_ascii_lowercase();
    let is_simple_alias = lower == spec.id
        || lower == spec.iso639_2
        || lower == spec.english_name.to_ascii_lowercase()
        || trimmed == spec.arabic_name
        || trimmed == spec.native_name
        || matches!(
            lower.as_str(),
            "jp" | "kr" | "cn" | "chi" | "fre" | "ger" | "arb"
        );
    if is_simple_alias {
        spec.english_name.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn is_arabic_language(raw: &str) -> bool {
    canonical_lang_id_opt(raw) == Some("ar")
}

pub fn is_rtl_language(raw: &str) -> bool {
    if let Some(spec) = resolve_language(raw) {
        return spec.direction == TextDirection::Rtl;
    }
    let lower = raw.trim().to_ascii_lowercase();
    let primary = lower.split(['-', '_', ' ']).next().unwrap_or("");
    matches!(
        primary,
        "he" | "heb" | "hebrew" | "iw" | "fa" | "fas" | "per" | "persian" | "farsi" | "ur" | "urd" | "urdu"
    ) || lower.contains("hebrew")
        || lower.contains("persian")
        || lower.contains("farsi")
        || lower.contains("urdu")
}

pub fn is_cjk_or_japanese_language(raw: &str) -> bool {
    matches!(canonical_lang_id_opt(raw), Some("ja" | "zh" | "ko"))
}

pub fn has_rtl_script_char(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{0590}'..='\u{05FF}'
                | '\u{0600}'..='\u{06FF}'
                | '\u{0750}'..='\u{077F}'
                | '\u{08A0}'..='\u{08FF}'
                | '\u{FB1D}'..='\u{FDFF}'
                | '\u{FE70}'..='\u{FEFF}'
        )
    })
}

pub fn has_arabic_char(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{0600}'..='\u{06FF}'
                | '\u{0750}'..='\u{077F}'
                | '\u{08A0}'..='\u{08FF}'
                | '\u{FB50}'..='\u{FDFF}'
                | '\u{FE70}'..='\u{FEFF}'
        )
    })
}

pub fn text_matches_target_script(text: &str, target_lang: &str) -> bool {
    let Some(spec) = resolve_language(target_lang) else {
        if is_rtl_language(target_lang) {
            return has_rtl_script_char(text);
        }
        return text.chars().any(|c| c.is_alphabetic());
    };
    match spec.script_family {
        ScriptFamily::Arabic => has_arabic_char(text),
        ScriptFamily::Japanese => text.chars().any(|c| {
            matches!(
                c,
                '\u{3040}'..='\u{30FF}'
                    | '\u{31F0}'..='\u{31FF}'
                    | '\u{FF66}'..='\u{FF9F}'
                    | '\u{4E00}'..='\u{9FFF}'
                    | '\u{3400}'..='\u{4DBF}'
            )
        }),
        ScriptFamily::Korean => text.chars().any(|c| {
            matches!(
                c,
                '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}'
            )
        }),
        ScriptFamily::Chinese => text
            .chars()
            .any(|c| matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')),
        ScriptFamily::Cyrillic => text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)),
        ScriptFamily::Latin => text.chars().any(|c| {
            c.is_ascii_alphabetic()
                || matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}')
        }),
    }
}

/// Prevents self-translation (source == target). Returns the suggested new target display name
/// ("English" when source is Arabic, otherwise "Arabic") if source and target match.
pub fn resolve_non_self_target_lang(source_lang: &str, target_lang: &str) -> Option<&'static str> {
    let src = canonical_lang_id_opt(source_lang)?;
    let tgt = canonical_lang_id_opt(target_lang)?;
    if src == tgt {
        if src == "ar" {
            Some("English")
        } else {
            Some("Arabic")
        }
    } else {
        None
    }
}

fn strip_subtitle_markup_for_detect(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut brace_depth = 0usize;
    let mut angle_depth = 0usize;

    while let Some(c) = chars.next() {
        if c == '{' {
            brace_depth += 1;
            continue;
        }
        if c == '}' && brace_depth > 0 {
            brace_depth -= 1;
            continue;
        }
        if brace_depth > 0 {
            continue;
        }
        if c == '<' {
            angle_depth += 1;
            continue;
        }
        if c == '>' && angle_depth > 0 {
            angle_depth -= 1;
            continue;
        }
        if angle_depth > 0 {
            continue;
        }
        if c == '\\' {
            if let Some(&next) = chars.peek() {
                if matches!(next, 'N' | 'n' | 'h') {
                    let _ = chars.next();
                    out.push(' ');
                    continue;
                }
            }
        }
        if matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{FEFF}') {
            continue;
        }
        out.push(c);
    }
    out
}

/// Fast deterministic source-language detector inspecting up to 40 non-empty dialogue lines
/// via script ratios, Latin diacritics, and high-frequency function-word scoring.
pub fn detect_language_from_samples<I, S>(lines: I) -> Option<&'static str>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut sampled = 0usize;
    let mut total_letters = 0usize;
    let mut hangul = 0usize;
    let mut kana = 0usize;
    let mut cjk_han = 0usize;
    let mut arabic = 0usize;
    let mut cyrillic = 0usize;
    let mut latin = 0usize;

    let mut es_score = 0i32;
    let mut fr_score = 0i32;
    let mut de_score = 0i32;
    let mut it_score = 0i32;
    let mut pt_score = 0i32;
    let mut tr_score = 0i32;
    let mut en_score = 0i32;

    for raw in lines {
        if sampled >= 40 {
            break;
        }
        let cleaned = strip_subtitle_markup_for_detect(raw.as_ref());
        let trimmed = cleaned.trim();
        if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_alphabetic()) {
            continue;
        }
        sampled += 1;

        for ch in trimmed.chars() {
            match ch {
                '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' => {
                    hangul += 1;
                    total_letters += 1;
                }
                '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9F}' => {
                    kana += 1;
                    total_letters += 1;
                }
                '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' => {
                    cjk_han += 1;
                    total_letters += 1;
                }
                '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}' => {
                    arabic += 1;
                    total_letters += 1;
                }
                '\u{0400}'..='\u{04FF}' => {
                    cyrillic += 1;
                    total_letters += 1;
                }
                '¿' | '¡' => {
                    es_score += 8;
                }
                'ñ' | 'Ñ' => {
                    es_score += 6;
                    latin += 1;
                    total_letters += 1;
                }
                'ğ' | 'Ğ' | 'ş' | 'Ş' | 'ı' | 'İ' => {
                    tr_score += 7;
                    latin += 1;
                    total_letters += 1;
                }
                'ß' => {
                    de_score += 8;
                    latin += 1;
                    total_letters += 1;
                }
                'ã' | 'Ã' | 'õ' | 'Õ' => {
                    pt_score += 7;
                    latin += 1;
                    total_letters += 1;
                }
                'œ' | 'Œ' | 'ê' | 'Ê' | 'è' | 'È' | 'ù' | 'Ù' => {
                    fr_score += 4;
                    latin += 1;
                    total_letters += 1;
                }
                'ç' | 'Ç' => {
                    fr_score += 2;
                    pt_score += 2;
                    tr_score += 2;
                    latin += 1;
                    total_letters += 1;
                }
                'ä' | 'Ä' | 'ö' | 'Ö' | 'ü' | 'Ü' => {
                    de_score += 2;
                    tr_score += 1;
                    latin += 1;
                    total_letters += 1;
                }
                _ if ch.is_ascii_alphabetic()
                    || matches!(ch, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}') =>
                {
                    latin += 1;
                    total_letters += 1;
                }
                _ => {}
            }
        }

        let lower = trimmed.to_lowercase();
        for tok in lower.split(|c: char| !c.is_alphabetic() && c != '\'') {
            if tok.is_empty() {
                continue;
            }
            match tok {
                "was" => {
                    en_score += 2;
                    de_score += 2;
                }
                "mais" => {
                    fr_score += 2;
                    pt_score += 2;
                }
                "está" | "que" | "para" => {
                    es_score += 2;
                    pt_score += 2;
                }
                "una" => {
                    es_score += 2;
                    it_score += 2;
                }
                "the" | "you" | "that" | "this" | "with" | "have" | "what" | "don't" | "it's"
                | "they" | "from" | "are" | "were" | "not" | "just" | "here" | "there" => {
                    en_score += 3;
                }
                "por" | "pero" | "están" | "qué" | "los" | "las" | "como" | "todo" | "eso"
                | "muy" | "aquí" | "estoy" | "eres" | "tengo" => {
                    es_score += 3;
                }
                "les" | "des" | "est" | "pas" | "une" | "dans" | "pour" | "avec" | "vous"
                | "nous" | "c'est" | "je" | "suis" | "tout" | "quoi" | "être" | "très" => {
                    fr_score += 3;
                }
                "ich" | "nicht" | "und" | "sie" | "das" | "ist" | "mit" | "wir" | "auf" | "ein"
                | "eine" | "der" | "die" | "den" | "auch" | "aber" | "hier" | "bin" => {
                    de_score += 3;
                }
                "non" | "che" | "sono" | "per" | "questo" | "della" | "anche" | "cosa" | "sei"
                | "abbiamo" | "tutto" | "qui" | "perché" | "molto" | "gli" | "delle" | "essere" => {
                    it_score += 3;
                }
                "não" | "você" | "isso" | "então" | "aqui" | "estou" | "muito" | "tudo"
                | "também" | "eles" | "elas" | "meu" | "minha" | "nós" | "fazer" => {
                    pt_score += 3;
                }
                "bir" | "için" | "değil" | "ama" | "ben" | "sen" | "var" | "yok" | "gibi"
                | "evet" | "hayır" | "burada" | "neden" | "nasıl" | "çok" | "daha" | "şey" => {
                    tr_score += 3;
                }
                _ => {}
            }
        }
    }

    if total_letters == 0 {
        return None;
    }

    let cjk_total = hangul + kana + cjk_han;
    if total_letters < 12 && cjk_total < 4 && arabic < 4 && cyrillic < 4 {
        return None;
    }

    if hangul * 5 >= total_letters && hangul >= 2 {
        return Some("ko");
    }
    if kana >= 2 && (kana * 20 >= total_letters || (kana + cjk_han) * 4 >= total_letters) {
        return Some("ja");
    }
    if cjk_han * 4 >= total_letters && kana == 0 && hangul == 0 && cjk_han >= 3 {
        return Some("zh");
    }
    if arabic * 4 >= total_letters && arabic >= 4 {
        return Some("ar");
    }
    if cyrillic * 4 >= total_letters && cyrillic >= 4 {
        return Some("ru");
    }

    if latin * 2 >= total_letters {
        let candidates = [
            ("en", en_score),
            ("es", es_score),
            ("fr", fr_score),
            ("de", de_score),
            ("it", it_score),
            ("pt", pt_score),
            ("tr", tr_score),
        ];
        let mut best_id = "en";
        let mut best_score = en_score;
        for (id, score) in candidates.iter().skip(1) {
            if *score > best_score {
                best_id = id;
                best_score = *score;
            }
        }
        if best_score > 0 {
            return Some(best_id);
        }
        if latin >= 12 {
            return Some("en");
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_canonical_ids_names_iso_and_dialects() {
        assert_eq!(canonical_lang_id_opt("en"), Some("en"));
        assert_eq!(canonical_lang_id_opt("English"), Some("en"));
        assert_eq!(canonical_lang_id_opt("eng"), Some("en"));
        assert_eq!(canonical_lang_id_opt("en-US"), Some("en"));
        assert_eq!(canonical_lang_id_opt("Arabic Egyptian"), Some("ar"));
        assert_eq!(canonical_lang_id_opt("Egyptian Arabic"), Some("ar"));
        assert_eq!(canonical_lang_id_opt("العربية"), Some("ar"));
        assert_eq!(canonical_lang_id_opt("jpn"), Some("ja"));
        assert_eq!(canonical_lang_id_opt("chi"), Some("zh"));
        assert_eq!(canonical_lang_id_opt("fre"), Some("fr"));
        assert_eq!(canonical_lang_id_opt("ger"), Some("de"));

        assert_eq!(normalize_lang_for_prompt("ar"), "Arabic");
        assert_eq!(normalize_lang_for_prompt("Arabic Egyptian"), "Arabic Egyptian");
        assert!(is_rtl_language("Arabic Egyptian"));
        assert!(is_rtl_language("he"));
        assert!(!is_rtl_language("es"));
    }

    #[test]
    fn prevents_self_translation() {
        assert_eq!(resolve_non_self_target_lang("ar", "Arabic"), Some("English"));
        assert_eq!(resolve_non_self_target_lang("ja", "Japanese"), Some("Arabic"));
        assert_eq!(resolve_non_self_target_lang("en", "Arabic"), None);
    }

    #[test]
    fn detects_multiple_languages_accurately() {
        assert_eq!(
            detect_language_from_samples(["こんにちは、元気ですか？", "今日はいい天気ですね。"]),
            Some("ja")
        );
        assert_eq!(
            detect_language_from_samples(["안녕하세요, 오늘 기분이 어때요?", "정말 감사합니다."]),
            Some("ko")
        );
        assert_eq!(
            detect_language_from_samples(["你好，今天天气很好。", "我们一起去学校吧。"]),
            Some("zh")
        );
        assert_eq!(
            detect_language_from_samples(["مرحباً بك في المنزل", "هل أنت مستعد للرحلة اليوم؟"]),
            Some("ar")
        );
        assert_eq!(
            detect_language_from_samples(["Привет, как твои дела?", "Мы должны идти прямо сейчас."]),
            Some("ru")
        );
        assert_eq!(
            detect_language_from_samples(["¿Qué pasa aquí?", "¡Espera un momento, por favor!"]),
            Some("es")
        );
        assert_eq!(
            detect_language_from_samples(["C'est une très bonne idée.", "Nous devons partir maintenant."]),
            Some("fr")
        );
        assert_eq!(
            detect_language_from_samples(["Ich weiß nicht, was hier passiert.", "Wir müssen jetzt gehen."]),
            Some("de")
        );
        assert_eq!(
            detect_language_from_samples(["What are you doing here?", "We have to leave right now."]),
            Some("en")
        );
    }
}
