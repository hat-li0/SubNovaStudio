use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use subnova_core::{static_regex, GlossaryEntry};

const MAX_LOCKED_TERMS: usize = 24;

fn multi_word_entity_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"\b([A-Z][a-z]{1,20}(?:\s+[A-Z][a-z]{1,20}){1,3})\b")
}

fn single_proper_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"\b([A-Z][a-z]{2,20})\b")
}

fn arabic_word_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    static_regex(&RE, r"[\u{0621}-\u{064A}]{2,}")
}

fn is_english_stopword(w: &str) -> bool {
    matches!(
        w.to_ascii_lowercase().as_str(),
        "the" | "this" | "that" | "these" | "those" | "what" | "where" | "when" | "why" | "how"
            | "who" | "whom" | "which" | "you" | "your" | "they" | "their" | "them" | "we" | "our"
            | "us" | "he" | "his" | "him" | "she" | "her" | "it" | "its" | "hey" | "wait" | "stop"
            | "look" | "come" | "all" | "no" | "yes" | "well" | "now" | "just" | "here" | "there"
            | "but" | "and" | "for" | "not" | "are" | "was" | "were" | "have" | "has" | "had"
            | "did" | "does" | "don" | "can" | "won" | "oh" | "ah" | "my" | "if" | "so" | "or"
            | "as" | "at" | "by" | "in" | "on" | "to" | "of" | "from" | "with" | "get" | "let"
            | "go" | "run" | "stay" | "hold" | "take" | "give" | "make" | "tell" | "say" | "said"
            | "sir" | "ma" | "mr" | "ms" | "mrs" | "dr" | "one" | "two" | "three" | "please"
            | "thank" | "thanks" | "sorry" | "good" | "bad" | "right" | "left" | "back" | "out"
            | "up" | "down" | "off" | "over" | "away" | "never" | "always" | "still" | "even"
            | "protect" | "defend" | "attack" | "guard" | "watch" | "save" | "help" | "kill"
            | "fight" | "follow" | "remember" | "forget" | "check" | "find" | "keep" | "move"
            | "open" | "close"
    )
}

fn is_arabic_stopword(w: &str) -> bool {
    matches!(
        w,
        "في" | "من" | "على" | "إلى" | "الى" | "عن" | "مع" | "هذا" | "هذه" | "ذلك" | "تلك"
            | "أن" | "إن" | "ان" | "لا" | "ما" | "لم" | "لن" | "قد" | "هو" | "هي" | "هم" | "هن"
            | "أنا" | "نحن" | "أنت" | "انت" | "كان" | "كانت" | "يكون" | "تكون" | "ليس" | "ليست"
            | "كل" | "بعض" | "غير" | "بين" | "بعد" | "قبل" | "حتى" | "إذا" | "اذا" | "لو" | "أو"
            | "ثم" | "لكن" | "ولكن" | "يا" | "أيها" | "أيتها" | "التي" | "الذي" | "الذين" | "لقد"
            | "هل" | "ماذا" | "لماذا" | "كيف" | "متى" | "أين" | "اين" | "كم" | "أي" | "اي"
            | "أليس" | "اليس" | "ألا" | "الا" | "بل" | "إذن" | "اذن" | "إنما" | "انما"
            | "بأن" | "بان" | "لأن" | "لان" | "لعل" | "ليت" | "عسى"
    )
}

fn is_sentence_initial(src: &str, match_start: usize) -> bool {
    let prefix = src[..match_start].trim_end();
    if prefix.is_empty() {
        return true;
    }
    matches!(
        prefix.chars().last(),
        Some('.' | '!' | '?' | '…' | ':' | '—' | '-' | '(' | '[' | '"' | '\'' | '“' | '‘' | '\n' | '\r')
    )
}

fn select_unique_top_candidate(
    counts: &HashMap<String, usize>,
    min_count: usize,
) -> Option<String> {
    let mut ranked: Vec<(&String, usize)> = counts.iter().map(|(k, &v)| (k, v)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let (top_term, top_cnt) = ranked.first()?;
    if *top_cnt < min_count {
        return None;
    }
    if let Some(&(_, second_cnt)) = ranked.get(1) {
        if second_cnt >= *top_cnt {
            return None;
        }
    }
    Some((*top_term).clone())
}

fn has_arabic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

fn infer_gender_from_arabic(clean_tr: &str) -> Option<&'static str> {
    let re = arabic_word_re()?;
    let words: Vec<&str> = re.find_iter(clean_tr).map(|m| m.as_str()).collect();
    let has_fem = words.iter().any(|&w| {
        matches!(
            w,
            "هي" | "أنتِ"
                | "انتِ"
                | "قالت"
                | "كانت"
                | "ذهبت"
                | "جاءت"
                | "فعلت"
                | "رأت"
                | "سمعت"
                | "علمت"
                | "أرادت"
                | "أختي"
                | "ابنتي"
                | "والدتي"
                | "أمي"
                | "سيدتي"
                | "فتاة"
                | "امرأة"
                | "إنها"
                | "أنها"
        )
    });
    let has_masc = words.iter().any(|&w| {
        matches!(
            w,
            "هو" | "أنتَ"
                | "انتَ"
                | "قال"
                | "كان"
                | "يقول"
                | "يفعل"
                | "ذهب"
                | "جاء"
                | "فعل"
                | "رأى"
                | "سمع"
                | "أخي"
                | "ابني"
                | "والدي"
                | "أبي"
                | "سيدي"
                | "رجل"
                | "فتى"
                | "إنه"
                | "أنه"
        )
    });
    match (has_fem, has_masc) {
        (true, false) => Some("female"),
        (false, true) => Some("male"),
        _ => None,
    }
}

fn extract_candidate_arabic_targets(clean_tr: &str, multi_word: bool) -> Vec<String> {
    let Some(re) = arabic_word_re() else {
        return Vec::new();
    };
    let words: Vec<&str> = re
        .find_iter(clean_tr)
        .map(|m| m.as_str())
        .filter(|w| !is_arabic_stopword(w) && w.chars().count() >= 2)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut cands = Vec::new();
    if multi_word && words.len() >= 2 {
        for pair in words.windows(2) {
            cands.push(format!("{} {}", pair[0], pair[1]));
        }
    } else {
        for w in words {
            cands.push(w.to_string());
        }
    }
    cands
}

#[derive(Debug, Clone, Default)]
pub struct EpisodeContinuityTracker {
    user_terms: HashSet<String>,
    locked_terms: Vec<GlossaryEntry>,
    locked_index: HashMap<String, usize>,
    observations: HashMap<String, HashMap<String, usize>>,
    gender_observations: HashMap<String, (usize, usize)>,
    mid_sentence_proper: HashSet<String>,
}

impl EpisodeContinuityTracker {
    pub fn new(user_glossary: &[GlossaryEntry]) -> Self {
        let mut user_terms = HashSet::new();
        for g in user_glossary {
            let t = g.term.trim().to_ascii_lowercase();
            if !t.is_empty() {
                user_terms.insert(t);
            }
            if let Some(ref pt) = g.plural_term {
                let p = pt.trim().to_ascii_lowercase();
                if !p.is_empty() {
                    user_terms.insert(p);
                }
            }
            for a in &g.aliases {
                let al = a.trim().to_ascii_lowercase();
                if !al.is_empty() {
                    user_terms.insert(al);
                }
            }
        }
        Self {
            user_terms,
            locked_terms: Vec::new(),
            locked_index: HashMap::new(),
            observations: HashMap::new(),
            gender_observations: HashMap::new(),
            mid_sentence_proper: HashSet::new(),
        }
    }

    pub fn observe_locked_term(&mut self, term: &str, target: &str, gender: Option<&str>) {
        let t_trim = term.trim();
        let tgt_trim = target.trim();
        if t_trim.is_empty() || tgt_trim.is_empty() {
            return;
        }
        let key = t_trim.to_ascii_lowercase();
        if self.user_terms.contains(&key) {
            return;
        }
        if let Some(&idx) = self.locked_index.get(&key) {
            if self.locked_terms[idx].gender.is_none() {
                self.locked_terms[idx].gender = gender.map(str::to_string);
            }
            return;
        }
        if self.locked_terms.len() >= MAX_LOCKED_TERMS {
            return;
        }
        let idx = self.locked_terms.len();
        self.locked_index.insert(key, idx);
        self.locked_terms.push(GlossaryEntry {
            term: t_trim.to_string(),
            target: tgt_trim.to_string(),
            gender: gender.map(str::to_string),
            category: Some(if gender.is_some() {
                "character".to_string()
            } else {
                "term".to_string()
            }),
            ..Default::default()
        });
    }

    pub fn observe_batch(&mut self, pairs: &[(String, String)]) {
        // Pre-scan mid-sentence capitalized proper nouns across the batch so
        // sentence-initial occurrences are only counted once confirmed mid-sentence.
        if let Some(re) = single_proper_re() {
            for (clean_src, clean_tr) in pairs {
                if clean_src.trim().is_empty() || !has_arabic(clean_tr) {
                    continue;
                }
                for caps in re.captures_iter(clean_src) {
                    if let Some(m) = caps.get(1) {
                        let word = m.as_str().trim();
                        if !is_english_stopword(word) && !is_sentence_initial(clean_src, m.start()) {
                            self.mid_sentence_proper.insert(word.to_ascii_lowercase());
                        }
                    }
                }
            }
        }

        for (clean_src, clean_tr) in pairs {
            if clean_src.trim().is_empty() || !has_arabic(clean_tr) {
                continue;
            }
            let inferred_gender = infer_gender_from_arabic(clean_tr);

            // 1. Multi-word Title Case entities (e.g., "Survey Corps", "Wall Maria")
            let mut covered_words: HashSet<String> = HashSet::new();
            let mut multi_entities: Vec<String> = Vec::new();
            if let Some(re) = multi_word_entity_re() {
                for caps in re.captures_iter(clean_src) {
                    let mut parts: Vec<&str> = caps[1].split_whitespace().collect();
                    while parts.first().map(|p| is_english_stopword(p)).unwrap_or(false) {
                        parts.remove(0);
                    }
                    if parts.len() < 2 || parts.iter().any(|p| is_english_stopword(p)) {
                        continue;
                    }
                    let phrase = parts.join(" ");
                    for p in &parts {
                        covered_words.insert(p.to_ascii_lowercase());
                    }
                    multi_entities.push(phrase);
                }
            }

            // Collect non-stopword single-word proper nouns in this cue.
            let mut single_entities: Vec<(String, usize)> = Vec::new();
            if let Some(re) = single_proper_re() {
                for caps in re.captures_iter(clean_src) {
                    let Some(m) = caps.get(1) else {
                        continue;
                    };
                    let word = m.as_str().trim();
                    let w_lower = word.to_ascii_lowercase();
                    if is_english_stopword(word) || covered_words.contains(&w_lower) {
                        continue;
                    }
                    single_entities.push((word.to_string(), m.start()));
                }
            }

            let cue_entity_count = multi_entities.len() + single_entities.len();
            let allow_gender = cue_entity_count <= 1;

            for phrase in multi_entities {
                let key = phrase.to_ascii_lowercase();
                if self.user_terms.contains(&key) {
                    continue;
                }
                let cands = extract_candidate_arabic_targets(clean_tr, true);
                if cands.is_empty() {
                    continue;
                }
                let counts = self.observations.entry(key.clone()).or_default();
                let mut seen_in_cue = HashSet::new();
                for cand in cands {
                    if seen_in_cue.insert(cand.clone()) {
                        *counts.entry(cand).or_insert(0) += 1;
                    }
                }
                if !self.locked_index.contains_key(&key) {
                    if let Some(best_tgt) = select_unique_top_candidate(counts, 2) {
                        self.observe_locked_term(&phrase, &best_tgt, None);
                    }
                }
            }

            // 2. Recurring single-word proper nouns
            for (word, match_start) in single_entities {
                let w_lower = word.to_ascii_lowercase();
                if self.user_terms.contains(&w_lower) {
                    continue;
                }
                if is_sentence_initial(clean_src, match_start)
                    && !self.mid_sentence_proper.contains(&w_lower)
                {
                    continue;
                }
                if allow_gender {
                    if let Some(g) = inferred_gender {
                        let entry = self.gender_observations.entry(w_lower.clone()).or_default();
                        if g == "female" {
                            entry.0 += 1;
                        } else {
                            entry.1 += 1;
                        }
                    }
                }
                let resolved_gender = self.gender_observations.get(&w_lower).and_then(|&(f, m)| {
                    if f > 0 && m == 0 {
                        Some("female")
                    } else if m > 0 && f == 0 {
                        Some("male")
                    } else {
                        None
                    }
                });
                if let Some(&idx) = self.locked_index.get(&w_lower) {
                    if allow_gender
                        && self.locked_terms[idx].gender.is_none()
                        && resolved_gender.is_some()
                    {
                        self.locked_terms[idx].gender = resolved_gender.map(str::to_string);
                    }
                    continue;
                }
                let cands = extract_candidate_arabic_targets(clean_tr, false);
                if cands.is_empty() {
                    continue;
                }
                let counts = self.observations.entry(w_lower.clone()).or_default();
                let mut seen_in_cue = HashSet::new();
                for cand in cands {
                    if seen_in_cue.insert(cand.clone()) {
                        let cnt = counts.entry(cand).or_insert(0);
                        *cnt += 1;
                    }
                }
                if let Some(best_tgt) = select_unique_top_candidate(counts, 2) {
                    self.observe_locked_term(&word, &best_tgt, resolved_gender);
                }
            }
        }
    }

    pub fn locked_terms(&self) -> &[GlossaryEntry] {
        &self.locked_terms
    }

    pub fn harvest_candidates(&self, min_occurrences: usize) -> Vec<HarvestedTermCandidate> {
        let min_occ = min_occurrences.max(2);
        let mut out = Vec::new();
        for entry in &self.locked_terms {
            let key = entry.term.trim().to_ascii_lowercase();
            if self.user_terms.contains(&key) {
                continue;
            }
            let occurrences: usize = self
                .observations
                .get(&key)
                .map(|counts| counts.values().sum())
                .unwrap_or(0);
            if occurrences < min_occ {
                continue;
            }
            out.push(HarvestedTermCandidate {
                term: entry.term.clone(),
                target: entry.target.clone(),
                occurrences,
                gender: entry.gender.clone(),
                category: entry
                    .category
                    .clone()
                    .unwrap_or_else(|| "term".to_string()),
            });
        }
        out.sort_by(|a, b| b.occurrences.cmp(&a.occurrences).then_with(|| a.term.cmp(&b.term)));
        out.truncate(30);
        out
    }

    pub fn merge_with_user_glossary(&self, user_glossary: &[GlossaryEntry]) -> Vec<GlossaryEntry> {
        let mut merged = Vec::with_capacity(user_glossary.len() + self.locked_terms.len());
        merged.extend_from_slice(user_glossary);
        for locked in &self.locked_terms {
            let key = locked.term.trim().to_ascii_lowercase();
            if !self.user_terms.contains(&key) {
                merged.push(locked.clone());
            }
        }
        merged
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct HarvestedTermCandidate {
    pub term: String,
    pub target: String,
    pub occurrences: usize,
    pub gender: Option<String>,
    pub category: String,
}

/// Resolves a cue speaker tag (such as `SPEAKER_01` or a character name) to a
/// `CharacterCard` in the given `SeriesBible` using `speaker_map` first, then
/// direct matching against character name, Arabic name, or aliases.
pub fn resolve_speaker_character<'a>(
    speaker: &str,
    speaker_map: &HashMap<String, String>,
    bible: &'a subnova_core::SeriesBible,
) -> Option<&'a subnova_core::CharacterCard> {
    let raw = speaker.trim();
    if raw.is_empty() || bible.characters.is_empty() {
        return None;
    }

    let match_card = |needle: &str| -> Option<&'a subnova_core::CharacterCard> {
        let n = needle.trim();
        if n.is_empty() {
            return None;
        }
        let n_lower = n.to_ascii_lowercase();
        bible.characters.iter().find(|ch| {
            ch.id.trim().eq_ignore_ascii_case(n)
                || ch.name.trim().to_ascii_lowercase() == n_lower
                || (!ch.arabic_name.trim().is_empty()
                    && ch.arabic_name.trim().to_ascii_lowercase() == n_lower)
                || ch
                    .aliases
                    .iter()
                    .any(|a| !a.trim().is_empty() && a.trim().to_ascii_lowercase() == n_lower)
        })
    };

    if let Some(mapped) = speaker_map.get(raw).or_else(|| {
        speaker_map
            .iter()
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(raw))
            .map(|(_, v)| v)
    }) {
        if let Some(card) = match_card(mapped) {
            return Some(card);
        }
    }

    match_card(raw)
}

/// Builds a compact, strictly token-bounded Series Bible & Arabic Gender/Pronoun Lock block
/// for local and cloud LLM system prompts, prioritizing active mapped speakers first.
///
/// Prioritizes:
/// 1. Active mapped speakers from `speaker_map` (locked first, then unlocked)
/// 2. Characters matched by name, Arabic name, or alias in `active_cues` (locked first)
/// 3. Remaining locked characters up to `max_chars`
pub fn build_compact_series_bible_context_with_speakers(
    bible: &subnova_core::SeriesBible,
    active_cues: &[subnova_core::SubtitleCue],
    speaker_map: &HashMap<String, String>,
    max_chars: usize,
) -> String {
    if max_chars == 0 || (bible.characters.is_empty() && bible.world_notes.trim().is_empty()) {
        return String::new();
    }

    let mut mapped_active_ids: HashSet<&str> = HashSet::new();
    if !speaker_map.is_empty() {
        for cue in active_cues {
            if let Some(sp) = cue.speaker.as_deref() {
                if let Some(ch) = resolve_speaker_character(sp, speaker_map, bible) {
                    mapped_active_ids.insert(ch.id.as_str());
                }
            }
        }
    }

    let mut haystack = String::new();
    for cue in active_cues {
        if let Some(sp) = cue.speaker.as_deref() {
            haystack.push_str(&sp.to_ascii_lowercase());
            haystack.push(' ');
        }
        haystack.push_str(&cue.text.to_ascii_lowercase());
        haystack.push(' ');
    }

    let matches_cue = |ch: &subnova_core::CharacterCard| -> bool {
        if haystack.is_empty() {
            return false;
        }
        let name_l = ch.name.trim().to_ascii_lowercase();
        if !name_l.is_empty() && haystack.contains(&name_l) {
            return true;
        }
        let ar_l = ch.arabic_name.trim().to_ascii_lowercase();
        if !ar_l.is_empty() && haystack.contains(&ar_l) {
            return true;
        }
        ch.aliases.iter().any(|a| {
            let al = a.trim().to_ascii_lowercase();
            !al.is_empty() && haystack.contains(&al)
        })
    };

    let mut scored: Vec<(u8, &subnova_core::CharacterCard)> = bible
        .characters
        .iter()
        .map(|ch| {
            let mapped_active = mapped_active_ids.contains(ch.id.as_str());
            let matched = matches_cue(ch);
            let tier = match (mapped_active, matched, ch.is_locked) {
                (true, _, true) => 0,
                (true, _, false) => 1,
                (false, true, true) => 2,
                (false, true, false) => 3,
                (false, false, true) => 4,
                (false, false, false) => 5,
            };
            (tier, ch)
        })
        .collect();
    scored.sort_by_key(|(tier, ch)| (*tier, ch.name.as_str()));

    let mut out = format!("SERIES BIBLE ({}, formality={}):\n", bible.title, bible.default_formality);
    if out.len() >= max_chars {
        out.truncate(max_chars);
        return out;
    }

    let world = bible.world_notes.trim();
    if !world.is_empty() {
        let note_line = format!("NOTES: {}\n", world.lines().next().unwrap_or(world));
        if out.len() + note_line.len() <= max_chars {
            out.push_str(&note_line);
        }
    }

    for (_, ch) in scored {
        let ar = if ch.arabic_name.trim().is_empty() {
            ch.name.as_str()
        } else {
            ch.arabic_name.as_str()
        };
        let mut line = format!("- {} -> {} [{}|{}|{}]", ch.name, ar, ch.gender, ch.pronoun_lock, ch.speech_register);
        if !ch.addressing_notes.trim().is_empty() {
            line.push_str(&format!(" ({})", ch.addressing_notes.trim()));
        } else if !ch.relationship_notes.trim().is_empty() {
            line.push_str(&format!(" ({})", ch.relationship_notes.trim()));
        }
        line.push('\n');

        if out.len() + line.len() > max_chars {
            break;
        }
        out.push_str(&line);
    }

    out.trim_end().to_string()
}

/// Builds a compact, strictly token-bounded Series Bible & Arabic Gender/Pronoun Lock block
/// for local and cloud LLM system prompts.
///
/// Prioritizes:
/// 1. Locked characters matched by name, Arabic name, or alias in `active_cues`
/// 2. Unlocked characters matched in `active_cues`
/// 3. Remaining locked characters up to `max_chars`
pub fn build_compact_series_bible_context(
    bible: &subnova_core::SeriesBible,
    active_cues: &[subnova_core::SubtitleCue],
    max_chars: usize,
) -> String {
    build_compact_series_bible_context_with_speakers(bible, active_cues, &HashMap::new(), max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(multi_word_entity_re().is_some());
        assert!(single_proper_re().is_some());
        assert!(arabic_word_re().is_some());
    }

    #[test]
    fn harvest_candidates_filters_existing_and_single_occurrences() {
        let user_glossary = vec![GlossaryEntry {
            term: "Titan".to_string(),
            target: "عملاق".to_string(),
            ..Default::default()
        }];
        let mut tracker = EpisodeContinuityTracker::new(&user_glossary);
        tracker.observe_batch(&[
            (
                "Join the Survey Corps and fight the Titan".to_string(),
                "انضم إلى فيلق الاستطلاع وحارب العملاق".to_string(),
            ),
            (
                "The Survey Corps marched outside".to_string(),
                "سار فيلق الاستطلاع إلى الخارج".to_string(),
            ),
            (
                "A RareTerm appeared once".to_string(),
                "ظهر أمر نادر مرة واحدة".to_string(),
            ),
        ]);

        let cands = tracker.harvest_candidates(2);
        assert!(cands.iter().any(|c| c.term == "Survey Corps" && c.occurrences >= 2));
        assert!(cands.iter().all(|c| !c.term.eq_ignore_ascii_case("Titan")));
        assert!(cands.iter().all(|c| c.term != "RareTerm"));
    }

    #[test]
    fn arabic_interrogative_stopword_hal_is_filtered() {
        assert!(is_arabic_stopword("هل"));
        assert!(is_arabic_stopword("ماذا"));
        assert!(is_arabic_stopword("لماذا"));
        assert!(is_arabic_stopword("كيف"));
    }

    #[test]
    fn multi_word_entity_does_not_lock_on_first_occurrence() {
        let mut tracker = EpisodeContinuityTracker::new(&[]);
        tracker.observe_batch(&[(
            "we visit Wall Maria today".to_string(),
            "زر سور ماريا اليوم".to_string(),
        )]);
        assert!(tracker.locked_terms().is_empty());

        tracker.observe_batch(&[(
            "they defend Wall Maria now".to_string(),
            "دافع عن سور ماريا الآن".to_string(),
        )]);
        let locked = tracker.locked_terms();
        assert_eq!(locked.len(), 1, "{locked:?}");
        assert_eq!(locked[0].term, "Wall Maria");
        assert_eq!(locked[0].target, "سور ماريا");
    }

    #[test]
    fn single_word_sentence_initial_and_multi_entity_gender_rules() {
        let mut tracker = EpisodeContinuityTracker::new(&[]);
        // Sentence-initial only should NOT lock
        tracker.observe_batch(&[
            ("Maybe tomorrow".to_string(), "ربما غدا".to_string()),
            ("Maybe later".to_string(), "ربما لاحقا".to_string()),
        ]);
        assert!(tracker.locked_terms().is_empty());

        // Mid-sentence proper noun locks, and gender is only attached when <= 1 entity per cue
        tracker.observe_batch(&[
            (
                "we ask Mikasa about Eren".to_string(),
                "هي سألت ميكاسا عن إيرين".to_string(),
            ),
            (
                "then tell Mikasa now".to_string(),
                "أخبر ميكاسا الآن".to_string(),
            ),
        ]);
        let mikasa = tracker.locked_terms().iter().find(|e| e.term == "Mikasa");
        assert!(mikasa.is_some(), "{:?}", tracker.locked_terms());
        assert_eq!(mikasa.and_then(|m| m.gender.as_deref()), None);
    }

    #[test]
    fn ambiguous_imperfect_verbs_taqul_and_tafal_do_not_infer_female() {
        assert_eq!(infer_gender_from_arabic("ماذا تفعل؟"), None);
        assert_eq!(infer_gender_from_arabic("ماذا تقول؟"), None);
        assert_eq!(infer_gender_from_arabic("هي قالت إنها ذهبت"), Some("female"));
        assert_eq!(infer_gender_from_arabic("هو قال إنه ذهب"), Some("male"));
    }
}
