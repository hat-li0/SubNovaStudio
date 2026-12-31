use std::collections::{HashMap, HashSet};
use subnova_core::{
    CompiledWorkContext, GenderLabel, GlossaryEntry, LabelSource, SeriesBible, SubtitleCue,
};
use subnova_subtitles::formatting::extract_clean_dialogue;

const CLOSED_DIALOGUE_MAX_GAP_MS: i64 = 2500;
const CLOSED_DIALOGUE_WINDOW: usize = 4;

#[derive(Debug, Clone)]
struct CharacterRecord {
    canonical_name: String,
    gender: GenderLabel,
}

#[derive(Debug, Default)]
struct CharacterDirectory {
    by_alias_lower: HashMap<String, CharacterRecord>,
    /// Sorted longest-first for deterministic vocative/mention scanning
    alias_keys_sorted: Vec<(String, CharacterRecord)>,
}

impl CharacterDirectory {
    fn build(
        bible: Option<&SeriesBible>,
        work_ctx: Option<&CompiledWorkContext>,
        glossary: &[GlossaryEntry],
    ) -> Self {
        let mut dir = Self::default();

        // Priority order: SeriesBible > CompiledWorkContext > GlossaryEntry
        if let Some(b) = bible {
            for ch in &b.characters {
                let gender = parse_character_gender(&ch.gender);
                if !gender.is_known() {
                    continue;
                }
                let canonical = ch.name.trim();
                if canonical.is_empty() {
                    continue;
                }
                let rec = CharacterRecord {
                    canonical_name: canonical.to_string(),
                    gender,
                };
                dir.insert_alias(canonical, &rec);
                if !ch.arabic_name.trim().is_empty() {
                    dir.insert_alias(ch.arabic_name.trim(), &rec);
                }
                for alias in &ch.aliases {
                    if !alias.trim().is_empty() {
                        dir.insert_alias(alias.trim(), &rec);
                    }
                }
            }
        }

        if let Some(wc) = work_ctx {
            dir.ingest_glossary(&wc.glossary);
        }

        dir.ingest_glossary(glossary);

        let mut pairs: Vec<(String, CharacterRecord)> = dir
            .by_alias_lower
            .iter()
            .filter(|(k, _)| k.chars().count() >= 2)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        dir.alias_keys_sorted = pairs;
        dir
    }

    fn ingest_glossary(&mut self, entries: &[GlossaryEntry]) {
        for g in entries {
            let Some(raw_g) = g.gender.as_deref() else {
                continue;
            };
            let gender = parse_character_gender(raw_g);
            if !gender.is_known() {
                continue;
            }
            let canonical = g.term.trim();
            if canonical.is_empty() {
                continue;
            }
            let rec = CharacterRecord {
                canonical_name: canonical.to_string(),
                gender,
            };
            self.insert_alias(canonical, &rec);
            if !g.target.trim().is_empty() {
                self.insert_alias(g.target.trim(), &rec);
            }
            for alias in &g.aliases {
                if !alias.trim().is_empty() {
                    self.insert_alias(alias.trim(), &rec);
                }
            }
        }
    }

    fn insert_alias(&mut self, alias: &str, rec: &CharacterRecord) {
        let key = normalize_name_key(alias);
        if key.is_empty() {
            return;
        }
        self.by_alias_lower.entry(key).or_insert_with(|| rec.clone());
    }

    fn lookup(&self, raw: &str, speaker_map: &HashMap<String, String>) -> Option<&CharacterRecord> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(mapped) = speaker_map.get(trimmed).or_else(|| {
            speaker_map
                .iter()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(trimmed))
                .map(|(_, v)| v)
        }) {
            let mapped_key = normalize_name_key(mapped);
            if let Some(rec) = self.by_alias_lower.get(&mapped_key) {
                return Some(rec);
            }
        }
        let key = normalize_name_key(trimmed);
        if let Some(rec) = self.by_alias_lower.get(&key) {
            return Some(rec);
        }
        // Strip bracket metadata like "Mikasa [female|أنتِ]"
        if let Some(base) = trimmed.split('[').next().map(str::trim) {
            let base_key = normalize_name_key(base);
            if let Some(rec) = self.by_alias_lower.get(&base_key) {
                return Some(rec);
            }
        }
        None
    }

    fn mentioned_characters(&self, clean_text: &str) -> Vec<&CharacterRecord> {
        let lower = clean_text.to_lowercase();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut out = Vec::new();
        for (alias_lower, rec) in &self.alias_keys_sorted {
            if seen.contains(rec.canonical_name.as_str()) {
                continue;
            }
            if contains_term_with_boundary(&lower, alias_lower) {
                seen.insert(rec.canonical_name.as_str());
                out.push(rec);
            }
        }
        out
    }
}

fn parse_character_gender(raw: &str) -> GenderLabel {
    match raw.trim().to_ascii_lowercase().as_str() {
        "male" | "m" | "مذكر" => GenderLabel::Male,
        "female" | "f" | "مؤنث" => GenderLabel::Female,
        "plural" | "جمع" => GenderLabel::Plural,
        _ => GenderLabel::Unknown,
    }
}

fn normalize_name_key(raw: &str) -> String {
    let trimmed = raw.trim().to_lowercase();
    for suffix in [
        "-san", "-kun", "-chan", "-sama", "-sensei", "-senpai", "さん", "くん", "ちゃん", "様",
        "先生", "先輩",
    ] {
        if let Some(base) = trimmed.strip_suffix(suffix) {
            let b = base.trim();
            if b.chars().count() >= 2 {
                return b.to_string();
            }
        }
    }
    trimmed
}

fn is_raw_diarization_speaker(s: &str) -> bool {
    let b = s.trim().as_bytes();
    b.len() > 8
        && b[..8].eq_ignore_ascii_case(b"speaker_")
        && b[8..].iter().all(|c| c.is_ascii_digit())
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_cjk_needle(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c,
            '\u{3040}'..='\u{30FF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{3400}'..='\u{4DBF}'
                | '\u{AC00}'..='\u{D7AF}'
        )
    })
}

fn contains_term_with_boundary(haystack_lower: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() || haystack_lower.is_empty() {
        return false;
    }
    if is_cjk_needle(needle_lower) {
        return haystack_lower.contains(needle_lower);
    }
    let mut start = 0usize;
    while let Some(pos) = haystack_lower[start..].find(needle_lower) {
        let abs = start + pos;
        let end = abs + needle_lower.len();
        let left_ok = haystack_lower[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
        let right_ok = haystack_lower[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_word_char(c));
        if left_ok && right_ok {
            return true;
        }
        let step = haystack_lower[abs..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        start = abs + step;
    }
    false
}

fn has_second_person_or_imperative(lower: &str) -> bool {
    const SECOND_PERSON_TOKENS: &[&str] = &[
        "you", "your", "yours", "yourself", "you're", "you've", "you'll", "you'd", "ya",
        "tu", "toi", "ton", "ta", "tes", "t'as", "t'es", "vous", "votre", "vos",
        "tú", "te", "ti", "tu", "tus", "contigo", "usted", "ustedes",
    ];
    if SECOND_PERSON_TOKENS
        .iter()
        .any(|tok| contains_term_with_boundary(lower, tok))
    {
        return true;
    }
    const JA_SECOND_PERSON: &[&str] = &[
        "お前", "おまえ", "君", "きみ", "あなた", "あんた", "貴様", "てめえ", "omae", "kimi",
        "anata", "anta",
    ];
    if JA_SECOND_PERSON.iter().any(|tok| lower.contains(tok)) {
        return true;
    }
    const IMPERATIVE_STARTS: &[&str] = &[
        "wait", "stop", "listen", "look", "come", "go", "run", "stay", "hold", "don't", "do not",
        "be careful", "watch out", "tell me", "help me", "give me", "follow me", "trust me",
        "let's", "please", "hurry", "wake up", "calm down", "shut up", "move", "open", "close",
        "take", "leave", "forgive", "remember", "promise", "answer", "speak", "sit", "stand",
        "attends", "écoute", "viens", "arrête", "regarde", "dis-moi", "aide-moi",
        "espera", "escucha", "mira", "ven", "para", "dime", "ayúdame", "cuidado",
        "待って", "聞いて", "見て", "来て", "逃げて", "止まって", "助けて",
    ];
    IMPERATIVE_STARTS
        .iter()
        .any(|imp| contains_term_with_boundary(lower, imp))
}

fn has_singular_second_person_address(lower: &str) -> bool {
    if detect_plural_direct_address(lower) {
        return false;
    }
    has_second_person_or_imperative(lower)
}

fn detect_plural_direct_address(lower: &str) -> bool {
    const PLURAL_DIRECT_PHRASES: &[&str] = &[
        "all of you",
        "both of you",
        "you guys",
        "you all",
        "you two",
        "y'all",
        "tout le monde",
        "vous tous",
        "vous deux",
        "les gars",
        "ustedes dos",
        "todos ustedes",
        "chicos",
        "みんな",
        "みなさん",
        "皆さん",
        "お前ら",
        "おまえら",
        "君たち",
        "きみたち",
        "あなたたち",
        "ふたりとも",
        "二人とも",
        "minna",
        "omaera",
        "kimitachi",
        "anatatachi",
    ];
    if PLURAL_DIRECT_PHRASES
        .iter()
        .any(|p| contains_term_with_boundary(lower, p))
    {
        return true;
    }

    // Vocative "everyone" / "everybody" / "guys" / "folks"
    for voc in ["everyone", "everybody", "guys", "folks"] {
        if is_in_strict_vocative_position(lower, voc, true) {
            return true;
        }
    }
    false
}

fn infer_first_person_speaker_gender(clean_text: &str) -> Option<GenderLabel> {
    let lower = clean_text.to_lowercase();

    // Japanese unambiguous 1st-person pronouns
    if clean_text.contains('俺')
        || clean_text.contains("おれ")
        || clean_text.contains('僕')
        || clean_text.contains("ぼく")
        || contains_term_with_boundary(&lower, "ore")
        || contains_term_with_boundary(&lower, "boku")
    {
        return Some(GenderLabel::Male);
    }
    if clean_text.contains("あたし") || contains_term_with_boundary(&lower, "atashi") {
        return Some(GenderLabel::Female);
    }

    const MALE_SELF_PREDICATES: &[&str] = &[
        "i'm a man",
        "i am a man",
        "i'm a boy",
        "i am a boy",
        "i'm a guy",
        "i am a guy",
        "i'm your brother",
        "i am your brother",
        "i'm his brother",
        "i'm her brother",
        "i'm your father",
        "i am your father",
        "i'm your dad",
        "i'm your husband",
        "i am your husband",
        "i'm your son",
        "i am your son",
        "i'm a prince",
        "i am the king",
        "je suis un homme",
        "je suis sûr",
        "je suis prêt",
        "je suis désolé",
        "je suis fatigué",
        "je suis heureux",
        "soy un hombre",
        "estoy seguro",
        "estoy listo",
        "estoy cansado",
        "soy tu hermano",
        "soy tu padre",
    ];
    if MALE_SELF_PREDICATES
        .iter()
        .any(|p| contains_term_with_boundary(&lower, p))
    {
        return Some(GenderLabel::Male);
    }

    const FEMALE_SELF_PREDICATES: &[&str] = &[
        "i'm a woman",
        "i am a woman",
        "i'm a girl",
        "i am a girl",
        "i'm your sister",
        "i am your sister",
        "i'm his sister",
        "i'm her sister",
        "i'm your mother",
        "i am your mother",
        "i'm your mom",
        "i'm your wife",
        "i am your wife",
        "i'm your daughter",
        "i am your daughter",
        "i'm a princess",
        "i am the queen",
        "je suis une femme",
        "je suis sûre",
        "je suis prête",
        "je suis désolée",
        "je suis fatiguée",
        "je suis heureuse",
        "soy una mujer",
        "estoy segura",
        "estoy lista",
        "estoy cansada",
        "soy tu hermana",
        "soy tu madre",
    ];
    if FEMALE_SELF_PREDICATES
        .iter()
        .any(|p| contains_term_with_boundary(&lower, p))
    {
        return Some(GenderLabel::Female);
    }

    None
}

fn is_preceded_by_third_person_intro(before: &str) -> bool {
    let trimmed = before.trim_end();
    if trimmed.is_empty() {
        return false;
    }
    let last_word = trimmed
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .rfind(|w| !w.is_empty())
        .unwrap_or("");
    matches!(
        last_word,
        "about"
            | "for"
            | "to"
            | "with"
            | "from"
            | "tell"
            | "ask"
            | "saw"
            | "see"
            | "met"
            | "meet"
            | "find"
            | "found"
            | "call"
            | "called"
            | "is"
            | "was"
            | "where's"
            | "his"
            | "her"
            | "their"
            | "our"
            | "the"
            | "a"
            | "an"
            | "my"
    )
}

fn is_vocative_lead_in(before: &str) -> bool {
    let trimmed = before.trim().trim_end_matches([',', '!', '、', ' ']).trim();
    if trimmed.is_empty() {
        return true;
    }
    matches!(
        trimmed,
        "hey"
            | "oi"
            | "yo"
            | "say"
            | "listen"
            | "wait"
            | "look"
            | "please"
            | "come on"
            | "excuse me"
            | "sorry"
            | "thank you"
            | "thanks"
            | "goodbye"
            | "bye"
            | "hello"
            | "hi"
            | "good morning"
            | "good night"
            | "yes"
            | "no"
            | "well"
            | "now"
            | "eh"
            | "oye"
            | "dis"
            | "écoute"
            | "ねえ"
            | "おい"
            | "ちょっと"
            | "あの"
    )
}

/// Checks whether `term_lower` appears in a strict direct vocative syntactic slot:
/// - Leading vocative: `^(?:<lead-in>)? <term>, <clause>` or `^(?:<lead-in>)? <term>! <clause>`
/// - Trailing vocative: `<clause>, <term>[.!?…]*$` (not preceded by 3rd-person intro)
/// - Parenthetical vocative: `<clause>, <term>, <clause>`
/// - Standalone direct exclamation call (only if `allow_standalone_call` is true, e.g., `"Everyone!"`)
fn is_in_strict_vocative_position(
    lower: &str,
    term_lower: &str,
    allow_standalone_call: bool,
) -> bool {
    if term_lower.is_empty() || lower.is_empty() {
        return false;
    }
    let has_2p = has_second_person_or_imperative(lower);
    let mut start = 0usize;
    while let Some(rel) = lower[start..].find(term_lower) {
        let abs = start + rel;
        let end = abs + term_lower.len();
        let before = &lower[..abs];
        let after = &lower[end..];

        // Optional Japanese honorific suffix directly attached to name
        let after_honorific = [
            "-san", "-kun", "-chan", "-sama", "-sensei", "-senpai", "さん", "くん", "ちゃん",
            "様", "先生", "先輩",
        ]
        .iter()
        .find_map(|suf| after.strip_prefix(suf))
        .unwrap_or(after);

        let left_boundary_ok = !term_lower.is_ascii()
            || before.chars().next_back().is_none_or(|c| !is_word_char(c));
        let right_boundary_ok = !term_lower.is_ascii()
            || after_honorific
                .chars()
                .next()
                .is_none_or(|c| !is_word_char(c));

        if left_boundary_ok && right_boundary_ok {
            let before_trim = before.trim_end();
            let after_trim = after_honorific.trim_start();

            // 1. Leading vocative comma/exclamation: "Mikasa, are you okay?" or "Hey Mikasa, wait!"
            let followed_by_voc_punct =
                after_trim.starts_with(',') || after_trim.starts_with('、') || after_trim.starts_with('!');
            if is_vocative_lead_in(before_trim) && followed_by_voc_punct {
                let rest_after_punct = after_trim
                    .trim_start_matches([',', '、', '!', ' '])
                    .trim();
                if rest_after_punct.is_empty() {
                    if allow_standalone_call || after_trim.starts_with('!') {
                        return true;
                    }
                } else if has_2p {
                    return true;
                }
            }

            // 2. Trailing vocative after comma: "Are you okay, Mikasa?" / "Wait for me, sir."
            let preceded_by_comma =
                before_trim.ends_with(',') || before_trim.ends_with('、');
            let trailing_end = after_trim
                .trim_matches(|c: char| matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？' | ' '))
                .is_empty();
            if preceded_by_comma && trailing_end {
                let clause_before = before_trim.trim_end_matches([',', '、']).trim();
                if !clause_before.is_empty()
                    && !is_preceded_by_third_person_intro(clause_before)
                    && (has_2p || allow_standalone_call)
                {
                    return true;
                }
            }

            // 3. Mid-sentence parenthetical vocative: "Listen, Mikasa, you must go."
            if preceded_by_comma
                && (after_trim.starts_with(',') || after_trim.starts_with('、'))
                && has_2p
            {
                return true;
            }

            // 4. Explicit trailing honorific without comma after short imperative/greeting: "Yes, sir." covered above; "Thank you sir" / "Excuse me ma'am"
            if allow_standalone_call && trailing_end && is_vocative_lead_in(before_trim) {
                return true;
            }
        }

        let step = lower[abs..].chars().next().map(char::len_utf8).unwrap_or(1);
        start = abs + step;
    }
    false
}

fn extract_vocative_addressee(
    clean_text: &str,
    directory: &CharacterDirectory,
) -> Option<(Option<String>, GenderLabel)> {
    let lower = clean_text.to_lowercase();

    // 1. Plural/dual direct address
    if detect_plural_direct_address(&lower) {
        return Some((None, GenderLabel::Plural));
    }

    // 2. Known character names in strict direct vocative syntax
    for (alias_lower, rec) in &directory.alias_keys_sorted {
        if is_in_strict_vocative_position(&lower, alias_lower, false) {
            return Some((Some(rec.canonical_name.clone()), rec.gender));
        }
    }

    // 3. Explicit gendered honorifics & kinship in strict vocative position
    const MALE_VOCATIVES: &[&str] = &[
        "sir",
        "mister",
        "mr.",
        "bro",
        "brother",
        "dad",
        "father",
        "papa",
        "grandpa",
        "grandfather",
        "uncle",
        "son",
        "my boy",
        "young man",
        "old man",
        "my lord",
        "your lordship",
        "monsieur",
        "mon frère",
        "señor",
        "hermano",
        "papá",
        "お兄ちゃん",
        "お兄さん",
        "兄貴",
        "onii-chan",
        "onii-san",
        "aniki",
        "お父さん",
        "otou-san",
        "おじいちゃん",
        "ojii-chan",
        "おじさん",
        "oji-san",
        "旦那",
    ];
    for voc in MALE_VOCATIVES {
        if is_in_strict_vocative_position(&lower, voc, true) {
            return Some((None, GenderLabel::Male));
        }
    }

    const FEMALE_VOCATIVES: &[&str] = &[
        "ma'am",
        "madam",
        "miss",
        "mrs.",
        "ms.",
        "lady",
        "my lady",
        "milady",
        "sis",
        "sister",
        "mom",
        "mother",
        "mama",
        "grandma",
        "grandmother",
        "aunt",
        "auntie",
        "daughter",
        "my girl",
        "young lady",
        "madame",
        "mademoiselle",
        "ma sœur",
        "maman",
        "señora",
        "señorita",
        "hermana",
        "mamá",
        "お姉ちゃん",
        "お姉さん",
        "onee-chan",
        "onee-san",
        "お母さん",
        "okaa-san",
        "おばあちゃん",
        "obaa-chan",
        "おばさん",
        "oba-san",
        "お嬢様",
        "ojou-sama",
    ];
    for voc in FEMALE_VOCATIVES {
        if is_in_strict_vocative_position(&lower, voc, true) {
            return Some((None, GenderLabel::Female));
        }
    }

    None
}

fn resolved_named_gendered_speaker(cue: &SubtitleCue) -> Option<(String, GenderLabel)> {
    let gender = cue.speaker_gender.filter(|g| matches!(g, GenderLabel::Male | GenderLabel::Female))?;
    let name = cue
        .classified_speaker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_raw_diarization_speaker(s))
        .or_else(|| {
            cue.speaker
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !is_raw_diarization_speaker(s))
        })?;
    Some((name.to_string(), gender))
}

fn can_fill_heuristic(cue: &SubtitleCue) -> bool {
    !cue.review_status.is_locked()
}

fn can_overwrite_owned_field(cue: &SubtitleCue) -> bool {
    match cue.label_source {
        None => true,
        Some(src) => src.precedence_rank() <= LabelSource::Heuristic.precedence_rank(),
    }
}

/// Deterministic zero-latency gender & addressee resolver run before translation chunks.
///
/// Enforces strict precedence: `Manual (5) > AiPrepass (4) > AssName (3) > Diarization (2) > Heuristic (1)`.
/// Never overwrites existing non-empty fields owned by a higher-precedence source or locked cue,
/// only sets `label_source = Some(LabelSource::Heuristic)` when previously `None`,
/// and never triggers interactive human review pauses.
pub fn resolve_cues_gender_and_addressee(
    cues: &mut [SubtitleCue],
    bible: Option<&SeriesBible>,
    work_ctx: Option<&CompiledWorkContext>,
    speaker_map: &HashMap<String, String>,
    glossary: &[GlossaryEntry],
) -> usize {
    let directory = CharacterDirectory::build(bible, work_ctx, glossary);
    let mut updated_cues = 0usize;

    // Pass 1: Resolve speaker identity/gender (directory + 1st-person) and direct vocative addressee
    for cue in cues.iter_mut() {
        if !can_fill_heuristic(cue) {
            continue;
        }
        let mut modified = false;
        let overwrite_ok = can_overwrite_owned_field(cue);

        // 1a. Resolve speaker from classified_speaker or speaker against directory + speaker_map
        let spk_candidate = cue
            .classified_speaker
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| cue.speaker.as_deref().map(str::trim).filter(|s| !s.is_empty()));

        if let Some(raw_spk) = spk_candidate {
            if let Some(rec) = directory.lookup(raw_spk, speaker_map) {
                let speaker_missing = cue
                    .classified_speaker
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty);
                if (speaker_missing || overwrite_ok)
                    && cue.classified_speaker.as_deref() != Some(rec.canonical_name.as_str())
                    && (speaker_missing || is_raw_diarization_speaker(raw_spk))
                {
                    cue.classified_speaker = Some(rec.canonical_name.clone());
                    modified = true;
                }
                let gender_missing = cue.speaker_gender.is_none_or(|g| !g.is_known());
                if gender_missing {
                    cue.speaker_gender = Some(rec.gender);
                    modified = true;
                }
            }
        }

        let (clean_text, _) = extract_clean_dialogue(&cue.text);

        // 1b. 1st-person self-identification when speaker_gender is still unknown
        if cue.speaker_gender.is_none_or(|g| !g.is_known()) {
            if let Some(self_gender) = infer_first_person_speaker_gender(&clean_text) {
                cue.speaker_gender = Some(self_gender);
                modified = true;
            }
        }

        // 1c. Strict direct vocative addressee extraction when addressee_gender is missing/unknown
        let addr_gender_missing = cue.addressee_gender.is_none_or(|g| !g.is_known());
        let addr_name_missing = cue
            .addressee
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty);
        if addr_gender_missing {
            if let Some((voc_name, voc_gender)) = extract_vocative_addressee(&clean_text, &directory)
            {
                if addr_name_missing {
                    if let Some(name) = voc_name {
                        cue.addressee = Some(name);
                    }
                }
                cue.addressee_gender = Some(voc_gender);
                modified = true;
            }
        }

        if modified {
            if cue.label_source.is_none() {
                cue.label_source = Some(LabelSource::Heuristic);
            }
            updated_cues += 1;
        }
    }

    // Pass 2: Closed 2-speaker turn-taking addressee inference
    // Strictly requires:
    // - 2 distinct known named+gendered speakers alternating within a 4-cue window
    // - gap <= 2500ms between consecutive cues in the turn pair
    // - direct singular 2nd-person address in current cue
    // - zero 3rd character names mentioned in current cue
    type SpeakerSnapshot = (i64, i64, Option<(String, GenderLabel)>);
    let snapshots: Vec<SpeakerSnapshot> = cues
        .iter()
        .map(|c| (c.start_ms, c.end_ms, resolved_named_gendered_speaker(c)))
        .collect();

    for idx in 0..cues.len() {
        if !can_fill_heuristic(&cues[idx]) {
            continue;
        }
        if cues[idx].addressee_gender.is_some_and(|g| g.is_known()) {
            continue;
        }
        let Some((ref cur_name, _cur_gender)) = snapshots[idx].2 else {
            continue;
        };

        let (clean_text, _) = extract_clean_dialogue(&cues[idx].text);
        let lower = clean_text.to_lowercase();
        if !has_singular_second_person_address(&lower) {
            continue;
        }

        // Check a 4-cue window ending at idx (or covering idx and up to 3 neighbors)
        let win_start = idx.saturating_sub(CLOSED_DIALOGUE_WINDOW - 1);
        let win_end = (idx + 1).min(cues.len());
        if win_end - win_start < 2 {
            continue;
        }

        // Collect all known speakers in window and ensure strictly 2 distinct speakers with <=2500ms gaps
        let mut participants: Vec<(String, GenderLabel)> = Vec::new();
        let mut window_valid = true;
        let mut saw_alternation = false;

        for w in win_start..win_end {
            let Some((ref name, gender)) = snapshots[w].2 else {
                window_valid = false;
                break;
            };
            if w > win_start {
                let gap = snapshots[w].0 - snapshots[w - 1].1;
                if gap > CLOSED_DIALOGUE_MAX_GAP_MS {
                    window_valid = false;
                    break;
                }
                if let Some((ref prev_name, _)) = snapshots[w - 1].2 {
                    if !prev_name.eq_ignore_ascii_case(name) {
                        saw_alternation = true;
                    }
                }
            }
            if !participants
                .iter()
                .any(|(n, _)| n.eq_ignore_ascii_case(name))
            {
                participants.push((name.clone(), gender));
                if participants.len() > 2 {
                    window_valid = false;
                    break;
                }
            }
        }

        if !window_valid || !saw_alternation || participants.len() != 2 {
            continue;
        }

        let Some((other_name, other_gender)) = participants
            .iter()
            .find(|(n, _)| !n.eq_ignore_ascii_case(cur_name))
        else {
            continue;
        };

        // Ensure ZERO 3rd character names are mentioned in the current cue
        let mentioned = directory.mentioned_characters(&clean_text);
        let has_third_char = mentioned.iter().any(|rec| {
            !rec.canonical_name.eq_ignore_ascii_case(cur_name)
                && !rec.canonical_name.eq_ignore_ascii_case(other_name)
        });
        if has_third_char {
            continue;
        }

        let cue = &mut cues[idx];
        let addr_name_missing = cue
            .addressee
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty);
        if addr_name_missing {
            cue.addressee = Some(other_name.clone());
        }
        cue.addressee_gender = Some(*other_gender);
        if cue.label_source.is_none() {
            cue.label_source = Some(LabelSource::Heuristic);
        }
        updated_cues += 1;
    }

    updated_cues
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::{CharacterCard, CueReviewStatus};

    fn sample_bible() -> SeriesBible {
        SeriesBible {
            id: "b1".to_string(),
            title: "Show".to_string(),
            arabic_title: String::new(),
            description: String::new(),
            world_notes: String::new(),
            default_formality: "casual".to_string(),
            characters: vec![
                CharacterCard {
                    id: "c1".to_string(),
                    bible_id: "b1".to_string(),
                    name: "Eren".to_string(),
                    arabic_name: "إيرين".to_string(),
                    aliases: vec!["Eren Yeager".to_string()],
                    gender: "male".to_string(),
                    pronoun_lock: String::new(),
                    speech_register: String::new(),
                    addressing_notes: String::new(),
                    relationship_notes: String::new(),
                    is_locked: true,
                    created_at: 0.0,
                    updated_at: 0.0,
                },
                CharacterCard {
                    id: "c2".to_string(),
                    bible_id: "b1".to_string(),
                    name: "Mikasa".to_string(),
                    arabic_name: "ميكاسا".to_string(),
                    aliases: vec!["Mikasa Ackerman".to_string()],
                    gender: "female".to_string(),
                    pronoun_lock: String::new(),
                    speech_register: String::new(),
                    addressing_notes: String::new(),
                    relationship_notes: String::new(),
                    is_locked: true,
                    created_at: 0.0,
                    updated_at: 0.0,
                },
                CharacterCard {
                    id: "c3".to_string(),
                    bible_id: "b1".to_string(),
                    name: "Armin".to_string(),
                    arabic_name: "أرمين".to_string(),
                    aliases: vec![],
                    gender: "male".to_string(),
                    pronoun_lock: String::new(),
                    speech_register: String::new(),
                    addressing_notes: String::new(),
                    relationship_notes: String::new(),
                    is_locked: true,
                    created_at: 0.0,
                    updated_at: 0.0,
                },
            ],
            created_at: 0.0,
            updated_at: 0.0,
        }
    }

    #[test]
    fn enforces_precedence_and_never_overwrites_manual_ai_prepass_or_locked() {
        let bible = sample_bible();
        let mut cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                text: "Mikasa, wait for me!".to_string(),
                speaker: Some("Eren".to_string()),
                classified_speaker: Some("CustomSpeaker".to_string()),
                speaker_gender: Some(GenderLabel::Female),
                label_source: Some(LabelSource::Manual),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2000,
                end_ms: 3500,
                text: "Mikasa, wait for me!".to_string(),
                speaker: Some("Eren".to_string()),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            },
        ];

        resolve_cues_gender_and_addressee(&mut cues, Some(&bible), None, &HashMap::new(), &[]);

        // Cue 1: Manual speaker & gender preserved; missing addressee filled cleanly without downgrading label_source
        assert_eq!(cues[0].classified_speaker.as_deref(), Some("CustomSpeaker"));
        assert_eq!(cues[0].speaker_gender, Some(GenderLabel::Female));
        assert_eq!(cues[0].addressee.as_deref(), Some("Mikasa"));
        assert_eq!(cues[0].addressee_gender, Some(GenderLabel::Female));
        assert_eq!(cues[0].label_source, Some(LabelSource::Manual));

        // Cue 2: Locked cue completely untouched
        assert!(cues[1].speaker_gender.is_none());
        assert!(cues[1].addressee.is_none());
        assert!(cues[1].label_source.is_none());

        // Verify strict precedence rank ordering: Manual > AiPrepass > AssName > Diarization > Heuristic
        assert!(LabelSource::Manual.precedence_rank() > LabelSource::AiPrepass.precedence_rank());
        assert!(LabelSource::AiPrepass.precedence_rank() > LabelSource::AssName.precedence_rank());
        assert!(LabelSource::AssName.precedence_rank() > LabelSource::Diarization.precedence_rank());
        assert!(LabelSource::Diarization.precedence_rank() > LabelSource::Heuristic.precedence_rank());

        // Verify AiPrepass, AssName, and Diarization are never overwritten or downgraded to Heuristic
        let mut ranked_cues = vec![
            SubtitleCue {
                id: 10,
                text: "Mikasa, wait!".to_string(),
                speaker: Some("Eren".to_string()),
                classified_speaker: Some("PrepassName".to_string()),
                speaker_gender: Some(GenderLabel::Female),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
            SubtitleCue {
                id: 11,
                text: "Mikasa, wait!".to_string(),
                speaker: Some("Eren".to_string()),
                classified_speaker: Some("AssActor".to_string()),
                speaker_gender: Some(GenderLabel::Female),
                label_source: Some(LabelSource::AssName),
                ..Default::default()
            },
            SubtitleCue {
                id: 12,
                text: "Mikasa, wait!".to_string(),
                speaker: Some("SPEAKER_01".to_string()),
                classified_speaker: Some("Eren".to_string()),
                speaker_gender: Some(GenderLabel::Male),
                label_source: Some(LabelSource::Diarization),
                ..Default::default()
            },
        ];
        resolve_cues_gender_and_addressee(&mut ranked_cues, Some(&bible), None, &HashMap::new(), &[]);
        assert_eq!(ranked_cues[0].classified_speaker.as_deref(), Some("PrepassName"));
        assert_eq!(ranked_cues[0].speaker_gender, Some(GenderLabel::Female));
        assert_eq!(ranked_cues[0].label_source, Some(LabelSource::AiPrepass));
        assert_eq!(ranked_cues[1].classified_speaker.as_deref(), Some("AssActor"));
        assert_eq!(ranked_cues[1].speaker_gender, Some(GenderLabel::Female));
        assert_eq!(ranked_cues[1].label_source, Some(LabelSource::AssName));
        assert_eq!(ranked_cues[2].label_source, Some(LabelSource::Diarization));
    }

    #[test]
    fn resolves_vocative_addressees_and_rejects_third_person_mentions() {
        let bible = sample_bible();
        let mut cues = vec![
            // Direct leading vocative -> Mikasa (Female)
            SubtitleCue {
                id: 1,
                text: "Mikasa, are you ready?".to_string(),
                ..Default::default()
            },
            // Direct trailing vocative -> Eren (Male)
            SubtitleCue {
                id: 2,
                text: "Wait for me, Eren!".to_string(),
                ..Default::default()
            },
            // 3rd-person mention -> MUST NOT classify as addressee
            SubtitleCue {
                id: 3,
                text: "Mikasa went to the market earlier.".to_string(),
                ..Default::default()
            },
            // 3rd-person indirect object -> MUST NOT classify as addressee
            SubtitleCue {
                id: 4,
                text: "Tell Mikasa that we are leaving.".to_string(),
                ..Default::default()
            },
            // Plural direct address
            SubtitleCue {
                id: 5,
                text: "Listen up, everyone!".to_string(),
                ..Default::default()
            },
            // Japanese plural direct address
            SubtitleCue {
                id: 6,
                text: "みんな、逃げて！".to_string(),
                ..Default::default()
            },
            // Gendered honorific vocative
            SubtitleCue {
                id: 7,
                text: "Yes, ma'am.".to_string(),
                ..Default::default()
            },
            // 3rd-person kinship -> MUST NOT match
            SubtitleCue {
                id: 8,
                text: "My brother went outside.".to_string(),
                ..Default::default()
            },
        ];

        resolve_cues_gender_and_addressee(&mut cues, Some(&bible), None, &HashMap::new(), &[]);

        assert_eq!(cues[0].addressee.as_deref(), Some("Mikasa"));
        assert_eq!(cues[0].addressee_gender, Some(GenderLabel::Female));
        assert_eq!(cues[0].label_source, Some(LabelSource::Heuristic));

        assert_eq!(cues[1].addressee.as_deref(), Some("Eren"));
        assert_eq!(cues[1].addressee_gender, Some(GenderLabel::Male));

        assert!(cues[2].addressee.is_none());
        assert!(cues[2].addressee_gender.is_none());

        assert!(cues[3].addressee.is_none());
        assert!(cues[3].addressee_gender.is_none());

        assert_eq!(cues[4].addressee_gender, Some(GenderLabel::Plural));
        assert_eq!(cues[5].addressee_gender, Some(GenderLabel::Plural));
        assert_eq!(cues[6].addressee_gender, Some(GenderLabel::Female));

        assert!(cues[7].addressee_gender.is_none());
    }

    #[test]
    fn infers_closed_two_speaker_turn_taking_within_gap_and_blocks_third_party() {
        let bible = sample_bible();
        let mut cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 1000,
                end_ms: 2500,
                text: "We need to hurry.".to_string(),
                speaker: Some("Eren".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 3000,
                end_ms: 4500,
                text: "Are you sure about this?".to_string(),
                speaker: Some("Mikasa".to_string()),
                ..Default::default()
            },
            // Gap > 2500ms -> should NOT infer addressee
            SubtitleCue {
                id: 3,
                start_ms: 8500,
                end_ms: 10000,
                text: "Why did you leave?".to_string(),
                speaker: Some("Eren".to_string()),
                ..Default::default()
            },
        ];

        resolve_cues_gender_and_addressee(&mut cues, Some(&bible), None, &HashMap::new(), &[]);

        assert_eq!(cues[1].addressee.as_deref(), Some("Eren"));
        assert_eq!(cues[1].addressee_gender, Some(GenderLabel::Male));
        assert!(cues[2].addressee_gender.is_none());

        // 3rd character name mentioned in cue -> must NOT infer closed-dialogue addressee
        let mut third_mention = vec![
            SubtitleCue {
                id: 10,
                start_ms: 1000,
                end_ms: 2000,
                text: "Let's go.".to_string(),
                speaker: Some("Eren".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 11,
                start_ms: 2500,
                end_ms: 3500,
                text: "Did you see Armin today?".to_string(),
                speaker: Some("Mikasa".to_string()),
                ..Default::default()
            },
        ];
        resolve_cues_gender_and_addressee(&mut third_mention, Some(&bible), None, &HashMap::new(), &[]);
        assert!(third_mention[1].addressee_gender.is_none());
    }

    #[test]
    fn infers_first_person_speaker_gender_across_languages() {
        let mut cues = vec![
            SubtitleCue {
                id: 1,
                text: "俺は負けない！".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                text: "あたしは大丈夫だよ。".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                text: "Je suis sûre de ça.".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 4,
                text: "Estoy listo para salir.".to_string(),
                ..Default::default()
            },
        ];

        resolve_cues_gender_and_addressee(&mut cues, None, None, &HashMap::new(), &[]);
        assert_eq!(cues[0].speaker_gender, Some(GenderLabel::Male));
        assert_eq!(cues[1].speaker_gender, Some(GenderLabel::Female));
        assert_eq!(cues[2].speaker_gender, Some(GenderLabel::Female));
        assert_eq!(cues[3].speaker_gender, Some(GenderLabel::Male));
    }

    #[test]
    fn multibyte_japanese_and_arabic_non_vocative_names_do_not_panic_or_false_match() {
        let mut bible = sample_bible();
        bible.characters.push(CharacterCard {
            id: "c4".to_string(),
            bible_id: "b1".to_string(),
            name: "ليلى".to_string(),
            arabic_name: "ليلى".to_string(),
            aliases: vec!["さくら".to_string()],
            gender: "female".to_string(),
            pronoun_lock: String::new(),
            speech_register: String::new(),
            addressing_notes: String::new(),
            relationship_notes: String::new(),
            is_locked: true,
            created_at: 0.0,
            updated_at: 0.0,
        });

        let mut cues = vec![
            // Non-vocative Japanese kinship (multi-byte chars) -> must not panic or classify as vocative
            SubtitleCue {
                id: 1,
                text: "お兄ちゃんが来た".to_string(),
                ..Default::default()
            },
            // Non-vocative Japanese character alias -> must not panic or classify as vocative
            SubtitleCue {
                id: 2,
                text: "さくらは学校に行った".to_string(),
                ..Default::default()
            },
            // Non-vocative Arabic character name -> must not panic or classify as vocative
            SubtitleCue {
                id: 3,
                text: "ذهبت ليلى إلى السوق مبكراً".to_string(),
                ..Default::default()
            },
        ];

        resolve_cues_gender_and_addressee(&mut cues, Some(&bible), None, &HashMap::new(), &[]);
        assert!(cues[0].addressee_gender.is_none());
        assert!(cues[1].addressee_gender.is_none());
        assert!(cues[2].addressee_gender.is_none());
    }
}
