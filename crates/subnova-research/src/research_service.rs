use crate::recognizer::{
    clean_media_title, generate_forbidden_transliterations, propose_arabic_name_variants,
    transliterate_to_arabic,
};
use crate::sources::{gather_sources, ResearchEndpoints, SourceBundle};
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};
use subnova_ai::cloud::{resolve_api_key, ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use subnova_ai::gemma4_profile::strip_gemma4_thinking;
use subnova_ai::local::LocalAIAdapter;
use subnova_ai::prompt_builder::is_local_provider;
use subnova_core::{
    now_unix_secs, CharacterCatchphrase, CharacterGender, CharacterRelationship, CharacterRole,
    EntryOrigin, MediaWorkType, ProviderId, SecretVault, SpeechFormality, TermCategory,
    TranslationConfig, WorkArchiveItem, WorkCharacter, WorkTerm,
};
use subnova_db::works_db::{str_to_media_type, str_to_term_category};

pub const RESEARCH_LLM_TIMEOUT: Duration = Duration::from_secs(25);
const RESEARCH_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_SYNTHESIS_CONTEXT_CHARS: usize = 2500;
const SYNTHESIS_MAX_TOKENS: u32 = 1400;

type ResearchCacheKey = (String, String, bool, String);
type ResearchCacheMap = HashMap<ResearchCacheKey, (Instant, WorkArchiveItem)>;

static RESEARCH_CACHE: OnceLock<RwLock<ResearchCacheMap>> = OnceLock::new();

fn phrase_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"\b([A-Z][A-Za-z0-9'-]+(?:\s+(?:of|the|on|in)?\s*[A-Z][A-Za-z0-9'-]+){1,3})\b",
    )
}

fn single_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\b([A-Z][a-z]{3,})\b")
}

fn research_cache() -> &'static RwLock<ResearchCacheMap> {
    RESEARCH_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

#[derive(Debug, Default, Deserialize)]
struct UnifiedResearchOutput {
    #[serde(default)]
    arabic_title: String,
    #[serde(default)]
    synopsis: String,
    #[serde(default)]
    world_rules: String,
    #[serde(default)]
    characters: Vec<UnifiedCharacter>,
    #[serde(default, alias = "glossary")]
    terms: Vec<UnifiedTerm>,
}

#[derive(Debug, Deserialize)]
struct UnifiedTerm {
    #[serde(alias = "source_term", alias = "source", alias = "name")]
    term: String,
    #[serde(alias = "target_term", alias = "arabic", alias = "translation")]
    target: String,
    #[serde(default)]
    plural_term: String,
    #[serde(default)]
    plural_target: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    gender: Option<String>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    forbidden_alternatives: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct UnifiedCharacter {
    #[serde(alias = "name")]
    source_name: String,
    #[serde(default)]
    arabic_name: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default, alias = "arabic_variants")]
    spelling_variants: Vec<String>,
    #[serde(default)]
    gender: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    personality: String,
    #[serde(default)]
    speech_style: String,
    #[serde(default)]
    formality: String,
    #[serde(default)]
    address_rules: String,
    #[serde(default)]
    relationships: Vec<CharacterRelationship>,
    #[serde(default)]
    catchphrases: Vec<CharacterCatchphrase>,
}

fn strip_json_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    let s = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```JSON"))
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed);
    s.strip_suffix("```").unwrap_or(s).trim().to_string()
}

fn extract_outer_json_object(raw: &str) -> &str {
    if let (Some(start), Some(end)) = (raw.find('{'), raw.rfind('}')) {
        if end > start {
            return &raw[start..=end];
        }
    }
    raw
}

fn extract_json_string_field(raw: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = raw.find(&needle)?;
    let rest = &raw[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let mut end = 1;
    let bytes = after_colon.as_bytes();
    let mut escaped = false;
    while end < bytes.len() {
        let b = bytes[end];
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            let slice = &after_colon[..=end];
            return serde_json::from_str::<String>(slice).ok();
        }
        end += 1;
    }
    None
}

fn extract_complete_objects_from_array<T: for<'de> Deserialize<'de>>(
    raw: &str,
    keys: &[&str],
) -> Vec<T> {
    let mut array_start = None;
    for key in keys {
        let needle = format!("\"{key}\"");
        if let Some(pos) = raw.find(&needle) {
            let rest = &raw[pos + needle.len()..];
            if let Some(colon) = rest.find(':') {
                let after_colon = rest[colon + 1..].trim_start();
                if let Some(bracket) = after_colon.find('[') {
                    let abs_bracket = pos + needle.len() + colon + 1 + (rest[colon + 1..].len() - after_colon.len()) + bracket;
                    array_start = Some(abs_bracket + 1);
                    break;
                }
            }
        }
    }
    let Some(start_idx) = array_start else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = start_idx;
    let mut in_string = false;
    let mut escaped = false;
    let mut depth: usize = 0;
    let mut obj_start: Option<usize> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => in_string = true,
                b'{' => {
                    if depth == 0 {
                        obj_start = Some(i);
                    }
                    depth += 1;
                }
                b'}' => {
                    if depth > 0 {
                        depth -= 1;
                        if depth == 0 {
                            if let Some(os) = obj_start.take() {
                                if let Ok(item) = serde_json::from_str::<T>(&raw[os..=i]) {
                                    out.push(item);
                                }
                            }
                        }
                    }
                }
                b']' if depth == 0 => break,
                _ => {}
            }
        }
        i += 1;
    }

    out
}

fn parse_unified_research_json(raw: &str) -> Option<UnifiedResearchOutput> {
    let (without_thinking, _) = strip_gemma4_thinking(raw);
    let cleaned = strip_json_fences(&without_thinking);
    let candidate = extract_outer_json_object(&cleaned);

    if let Ok(parsed) = serde_json::from_str::<UnifiedResearchOutput>(candidate) {
        return Some(parsed);
    }

    let source_for_salvage = if candidate.contains('{') {
        candidate
    } else {
        cleaned.as_str()
    };

    let arabic_title = extract_json_string_field(source_for_salvage, "arabic_title").unwrap_or_default();
    let synopsis = extract_json_string_field(source_for_salvage, "synopsis").unwrap_or_default();
    let world_rules = extract_json_string_field(source_for_salvage, "world_rules").unwrap_or_default();
    let characters: Vec<UnifiedCharacter> =
        extract_complete_objects_from_array(source_for_salvage, &["characters"]);
    let terms: Vec<UnifiedTerm> =
        extract_complete_objects_from_array(source_for_salvage, &["terms", "glossary"]);

    if arabic_title.is_empty() && characters.is_empty() && terms.is_empty() {
        return None;
    }

    Some(UnifiedResearchOutput {
        arabic_title,
        synopsis,
        world_rules,
        characters,
        terms,
    })
}

async fn call_llm_json(
    cfg: &TranslationConfig,
    vault: &SecretVault,
    system_prompt: &str,
    user_prompt: &str,
    llm_timeout: Duration,
) -> Option<String> {
    let fut = async {
        if is_local_provider(&cfg.provider) {
            let adapter = LocalAIAdapter::new(
                cfg.provider.clone(),
                cfg.endpoint_url.as_deref(),
                cfg.api_key.clone(),
            )
            .ok()?;
            let res = adapter
                .chat_fast_json(
                    &cfg.model,
                    Some(system_prompt),
                    user_prompt,
                    0.2,
                    1.05,
                    0.9,
                    0.05,
                    SYNTHESIS_MAX_TOKENS,
                    cfg.local_num_batch,
                    cfg.local_num_ctx,
                )
                .await
                .ok()?;
            return Some(res.content);
        }

        let key = resolve_api_key(&cfg.provider, cfg.api_key.as_deref(), vault);
        let content = match cfg.provider {
            ProviderId::Claude => ClaudeAdapter::new(cfg.endpoint_url.as_deref(), key)
                .ok()?
                .chat(&cfg.model, system_prompt, user_prompt, 0.2)
                .await
                .ok()?
                .content,
            ProviderId::Gemini => GeminiAdapter::new(cfg.endpoint_url.as_deref(), key)
                .ok()?
                .chat(&cfg.model, system_prompt, user_prompt, 0.2)
                .await
                .ok()?
                .content,
            _ => CloudOpenAIAdapter::new(cfg.provider.clone(), cfg.endpoint_url.as_deref(), key)
                .ok()?
                .chat(&cfg.model, system_prompt, user_prompt, 0.2)
                .await
                .ok()?
                .content,
        };
        Some(content)
    };

    tokio::time::timeout(llm_timeout, fut).await.ok().flatten()
}

fn build_unified_prompts(bundle: &SourceBundle, dialogue_lines: &[String]) -> (String, String) {
    let sys_prompt = "You are an expert Arabic audiovisual localization director. Return STRICT JSON ONLY (no markdown, no thinking, no extra text).\n\
Keep output compact (~350-500 tokens) using this exact key order:\n\
{\"arabic_title\":\"...\",\"synopsis\":\"1 concise Arabic sentence\",\"world_rules\":\"1 short Arabic sentence\",\"terms\":[{\"term\":\"English source term\",\"target\":\"Arabic translation\",\"category\":\"organization|rank|weapon|location|term|title\"}],\"characters\":[{\"source_name\":\"...\",\"arabic_name\":\"...\",\"spelling_variants\":[\"...\"],\"gender\":\"male|female\",\"role\":\"main|supporting\",\"speech_style\":\"concise Arabic\",\"formality\":\"formal|casual|military|stoic\"}]}\n\
RULES:\n\
1. Extract 8 to 12 core in-universe terms (organizations, ranks, weapons/gear, locations, factions, creatures, titles) into \"terms\" FIRST. \"term\" MUST be the English source term (e.g. \"Titan\", \"Survey Corps\", \"Wall Maria\"), NEVER Arabic and NEVER a character name. \"target\" MUST be the Arabic translation by meaning (e.g. \"العملاق\", \"فيلق الاستطلاع\", \"سور ماريا\"). Omit forbidden_alternatives when empty.\n\
2. Profile only the top 5 main characters concisely in Arabic; omit empty fields.\n\
3. For each character, propose realistic Arabic spelling_variants that models might output instead of arabic_name (hamza or vowel length variants), excluding arabic_name itself. Never invent unrelated words.".to_string();

    let syn_trunc: String = bundle.synopsis.chars().take(750).collect();
    let ar_trunc: String = bundle.ar_wiki_extract.chars().take(400).collect();
    let chars_block: String = bundle
        .characters
        .iter()
        .take(20)
        .map(|c| format!("- {} ({:?},{:?})", c.source_name, c.gender, c.role))
        .collect::<Vec<_>>()
        .join("\n");
    let dialogue_excerpt: String = dialogue_lines
        .iter()
        .take(8)
        .cloned()
        .collect::<Vec<_>>()
        .join(" | ")
        .chars()
        .take(200)
        .collect();

    let raw_context = format!(
        "TITLE: {} | AR: {}\nSYNOPSIS: {}\nLORE: {}\nCHARS:\n{}\nDIALOGUE: {}",
        bundle.canonical_title,
        bundle.arabic_title,
        syn_trunc,
        ar_trunc,
        chars_block,
        dialogue_excerpt
    );
    let capped_context: String = raw_context.chars().take(MAX_SYNTHESIS_CONTEXT_CHARS).collect();

    let user_prompt = format!(
        "{capped_context}\n\nReturn compact single-pass JSON with 8-12 English->Arabic terms first and top 5 characters."
    );

    (sys_prompt, user_prompt)
}

fn translate_lore_word(word: &str) -> (&'static str, Option<TermCategory>) {
    match word.to_ascii_lowercase().as_str() {
        "titan" => ("العملاق", Some(TermCategory::Term)),
        "titans" => ("العمالقة", Some(TermCategory::Term)),
        "survey" => ("الاستطلاع", Some(TermCategory::Organization)),
        "scout" => ("الاستطلاع", Some(TermCategory::Organization)),
        "corps" => ("فيلق", Some(TermCategory::Organization)),
        "regiment" => ("فيلق", Some(TermCategory::Organization)),
        "division" => ("فرقة", Some(TermCategory::Organization)),
        "squad" => ("فرقة", Some(TermCategory::Organization)),
        "military" => ("العسكرية", Some(TermCategory::Organization)),
        "police" => ("الشرطة", Some(TermCategory::Organization)),
        "garrison" => ("الحامية", Some(TermCategory::Organization)),
        "guild" => ("نقابة", Some(TermCategory::Organization)),
        "order" => ("تنظيم", Some(TermCategory::Organization)),
        "empire" => ("إمبراطورية", Some(TermCategory::Location)),
        "kingdom" => ("مملكة", Some(TermCategory::Location)),
        "republic" => ("جمهورية", Some(TermCategory::Location)),
        "wall" => ("السور", Some(TermCategory::Location)),
        "island" => ("جزيرة", Some(TermCategory::Location)),
        "city" => ("مدينة", Some(TermCategory::Location)),
        "district" => ("مقاطعة", Some(TermCategory::Location)),
        "gear" => ("عدة", Some(TermCategory::Term)),
        "blade" | "blades" => ("نصل", Some(TermCategory::Term)),
        "sword" => ("سيف", Some(TermCategory::Term)),
        "captain" => ("قائد", Some(TermCategory::Title)),
        "commander" => ("القائد", Some(TermCategory::Title)),
        "general" => ("جنرال", Some(TermCategory::Title)),
        "king" => ("الملك", Some(TermCategory::Title)),
        "queen" => ("الملكة", Some(TermCategory::Title)),
        "demon" | "demons" => ("شيطان", Some(TermCategory::Term)),
        "dragon" | "dragons" => ("تنين", Some(TermCategory::Term)),
        "hunter" | "hunters" => ("صياد", Some(TermCategory::Term)),
        "academy" => ("أكاديمية", Some(TermCategory::Location)),
        "mobility" => ("المناورة", Some(TermCategory::Ability)),
        "omni-directional" => ("متعددة الاتجاهات", Some(TermCategory::Ability)),
        _ => ("", None),
    }
}

fn translate_lore_phrase(phrase: &str) -> (String, TermCategory) {
    let lower = phrase.to_ascii_lowercase();
    let exact = match lower.as_str() {
        "titan" => Some(("العملاق".to_string(), TermCategory::Term)),
        "titans" => Some(("العمالقة".to_string(), TermCategory::Term)),
        "survey corps" | "scout regiment" => {
            Some(("فيلق الاستطلاع".to_string(), TermCategory::Organization))
        }
        "military police" | "military police brigade" => {
            Some(("الشرطة العسكرية".to_string(), TermCategory::Organization))
        }
        "garrison" | "garrison regiment" => {
            Some(("فيلق الحامية".to_string(), TermCategory::Organization))
        }
        "omni-directional mobility gear" | "vertical maneuvering equipment" => {
            Some(("عدة المناورة المجسمة".to_string(), TermCategory::Term))
        }
        "paradis island" => Some(("جزيرة باراديس".to_string(), TermCategory::Location)),
        _ => None,
    };
    if let Some(hit) = exact {
        return hit;
    }

    let words: Vec<&str> = phrase.split_whitespace().collect();
    if words.len() == 2 && words[0].eq_ignore_ascii_case("wall") {
        let name = transliterate_to_arabic(words[1]);
        return (format!("سور {name}"), TermCategory::Location);
    }

    let mut translated_parts = Vec::new();
    let mut inferred_cat = TermCategory::Term;
    for w in &words {
        let (ar, cat_opt) = translate_lore_word(w);
        if let Some(c) = cat_opt {
            inferred_cat = c;
        }
        if !ar.is_empty() {
            translated_parts.push(ar.to_string());
        } else {
            let tr = transliterate_to_arabic(w);
            if !tr.is_empty() {
                translated_parts.push(tr);
            }
        }
    }

    (translated_parts.join(" "), inferred_cat)
}

pub fn extract_fallback_terms(
    bundle: &SourceBundle,
    dialogue_lines: &[String],
    work_id: &str,
    now: f64,
) -> Vec<WorkTerm> {
    let mut corpus_parts = Vec::new();
    if !bundle.synopsis.is_empty() {
        corpus_parts.push(bundle.synopsis.clone());
    }
    for ex in &bundle.custom_excerpts {
        corpus_parts.push(ex.clone());
    }
    for line in dialogue_lines.iter().take(25) {
        corpus_parts.push(line.clone());
    }
    let corpus = corpus_parts.join("\n");
    if corpus.trim().is_empty() {
        return Vec::new();
    }

    let char_names: HashSet<String> = bundle
        .characters
        .iter()
        .flat_map(|c| {
            let mut names = vec![c.source_name.to_ascii_lowercase()];
            for part in c.source_name.split_whitespace() {
                names.push(part.to_ascii_lowercase());
            }
            for a in &c.aliases {
                names.push(a.to_ascii_lowercase());
            }
            names
        })
        .collect();

    let stop_words: HashSet<&'static str> = [
        "the", "after", "when", "while", "however", "before", "during", "since", "although",
        "meanwhile", "years", "centuries", "humanity", "following", "inside", "outside",
        "within", "beyond", "season", "episode", "series", "anime", "manga", "story",
        "original", "world", "earth", "life", "death", "time", "people", "human", "humans",
        "because", "there", "these", "those", "their", "where", "which", "later", "soon",
        "despite", "though", "until", "every", "many", "some", "several", "three", "two",
        "one", "first", "second", "third", "final", "birth", "foster", "adoptive", "mother",
        "father", "brother", "sister", "family", "friends", "member", "height", "weight",
        "status", "alive", "deceased",
    ]
    .into_iter()
    .collect();

    let family_meta_words: HashSet<&'static str> = [
        "birth", "foster", "adoptive", "mother", "father", "brother", "sister", "family",
        "friends", "member", "height", "weight", "status", "alive", "deceased",
    ]
    .into_iter()
    .collect();

    let title_lower = bundle.canonical_title.to_ascii_lowercase();

    let mut candidates: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Some(re) = phrase_re() {
        for cap in re.captures_iter(&corpus) {
            let mut words: Vec<&str> = cap[1].split_whitespace().collect();
            while words.len() >= 2
                && stop_words.contains(words[0].to_ascii_lowercase().as_str())
            {
                words.remove(0);
            }
            if words.len() < 2 {
                continue;
            }
            let phrase = words.join(" ");
            let lower = phrase.to_ascii_lowercase();
            let words_lower: Vec<&str> = lower.split_whitespace().collect();
            if words_lower
                .iter()
                .any(|w| family_meta_words.contains(w) || char_names.contains(*w))
            {
                continue;
            }
            if lower == title_lower || char_names.contains(&lower) {
                continue;
            }
            if seen.insert(lower) {
                candidates.push(phrase);
            }
        }
    }

    let mut single_counts: HashMap<String, (String, usize)> = HashMap::new();
    if let Some(re) = single_re() {
        for cap in re.captures_iter(&corpus) {
            let word = cap[1].trim();
            let lower = word.to_ascii_lowercase();
            if stop_words.contains(lower.as_str()) || char_names.contains(&lower) || lower == title_lower {
                continue;
            }
            let (_, has_lore) = translate_lore_word(word);
            let entry = single_counts
                .entry(lower)
                .or_insert_with(|| (word.to_string(), 0));
            entry.1 += if has_lore.is_some() { 2 } else { 1 };
        }
    }

    let mut ranked_singles: Vec<(String, String, usize)> = single_counts
        .into_iter()
        .filter(|(k, (_, count))| *count >= 2 && !seen.contains(k))
        .map(|(k, (orig, c))| (k, orig, c))
        .collect();
    ranked_singles.sort_by_key(|a| std::cmp::Reverse(a.2));

    for (lower, orig, _) in ranked_singles {
        if seen.insert(lower) {
            candidates.push(orig);
        }
    }

    let mut terms = Vec::new();
    for cand in candidates.into_iter().take(14) {
        let (target, category) = translate_lore_phrase(&cand);
        if target.trim().is_empty() {
            continue;
        }
        let forb = generate_forbidden_transliterations(&cand, &target, "");
        terms.push(WorkTerm {
            id: uuid::Uuid::new_v4().to_string(),
            work_id: work_id.to_string(),
            term: cand,
            target,
            plural_term: String::new(),
            plural_target: String::new(),
            category,
            gender: None,
            notes: "استخراج تلقائي من المصادر".to_string(),
            forbidden_alternatives: forb,
            origin: EntryOrigin::Internet,
            is_locked: false,
            created_at: now,
            updated_at: now,
        });
    }

    terms
}

fn merge_proposed_character_aliases(
    source_name: &str,
    arabic_name: &str,
    llm_aliases: Vec<String>,
    llm_variants: Vec<String>,
    api_aliases: &[String],
) -> Vec<String> {
    let src_lower = source_name.trim().to_ascii_lowercase();
    let ar_trim = arabic_name.trim();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut push = |raw: &str| {
        let t = raw.trim();
        if t.chars().count() < 2 {
            return;
        }
        let key = t.to_ascii_lowercase();
        if key == src_lower || t == ar_trim {
            return;
        }
        if seen.insert(key) {
            out.push(t.to_string());
        }
    };

    for a in &llm_variants {
        push(a);
    }
    for v in propose_arabic_name_variants(ar_trim, source_name) {
        push(&v);
    }
    for a in &llm_aliases {
        push(a);
    }
    for a in api_aliases {
        push(a);
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub async fn research_work(
    query: &str,
    media_type: MediaWorkType,
    custom_urls: &[String],
    dialogue_lines: &[String],
    use_llm: bool,
    config: Option<&TranslationConfig>,
    vault: &SecretVault,
    endpoints: &ResearchEndpoints,
) -> WorkArchiveItem {
    research_work_with_llm_timeout(
        query,
        media_type,
        custom_urls,
        dialogue_lines,
        use_llm,
        config,
        vault,
        endpoints,
        RESEARCH_LLM_TIMEOUT,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn research_work_with_llm_timeout(
    query: &str,
    media_type: MediaWorkType,
    custom_urls: &[String],
    dialogue_lines: &[String],
    use_llm: bool,
    config: Option<&TranslationConfig>,
    vault: &SecretVault,
    endpoints: &ResearchEndpoints,
    llm_timeout: Duration,
) -> WorkArchiveItem {
    let cleaned = clean_media_title(query);
    let search_query = if cleaned.is_empty() {
        query.trim().to_string()
    } else {
        cleaned
    };

    let mt_str = match media_type {
        MediaWorkType::Anime => "anime",
        MediaWorkType::Series => "series",
        MediaWorkType::Movie => "movie",
        MediaWorkType::Game => "game",
        MediaWorkType::Manga => "manga",
        MediaWorkType::Documentary => "documentary",
        MediaWorkType::Other => "other",
    };

    let cache_key = (
        search_query.to_ascii_lowercase(),
        mt_str.to_string(),
        use_llm,
        endpoints.anilist_url.clone(),
    );

    if custom_urls.is_empty() {
        if let Ok(guard) = research_cache().read() {
            if let Some((cached_at, cached_work)) = guard.get(&cache_key) {
                if cached_at.elapsed() < RESEARCH_CACHE_TTL {
                    let mut cloned = cached_work.clone();
                    let fresh_id = uuid::Uuid::new_v4().to_string();
                    let now = now_unix_secs();
                    cloned.id = fresh_id.clone();
                    cloned.updated_at = now;
                    cloned.last_researched_at = Some(now);
                    for c in &mut cloned.characters {
                        c.work_id = fresh_id.clone();
                    }
                    for t in &mut cloned.terms {
                        t.work_id = fresh_id.clone();
                    }
                    return cloned;
                }
            }
        }
    }

    let bundle = gather_sources(&search_query, mt_str, custom_urls, endpoints).await;
    let work_id = uuid::Uuid::new_v4().to_string();
    let now = now_unix_secs();

    let mut work = WorkArchiveItem {
        id: work_id.clone(),
        canonical_title: if bundle.canonical_title.is_empty() {
            search_query
        } else {
            bundle.canonical_title.clone()
        },
        arabic_title: bundle.arabic_title.clone(),
        media_type: str_to_media_type(mt_str),
        aliases: bundle.aliases.clone(),
        synopsis: bundle.synopsis.clone(),
        world_rules: String::new(),
        default_style_preset: None,
        cover_url: bundle.cover_url.clone(),
        sources: bundle.sources.clone(),
        origin: EntryOrigin::Internet,
        characters: Vec::new(),
        terms: Vec::new(),
        created_at: now,
        updated_at: now,
        last_researched_at: Some(now),
    };

    if use_llm {
        if let Some(cfg) = config {
            let (sys_prompt, user_prompt) = build_unified_prompts(&bundle, dialogue_lines);
            if let Some(raw) =
                call_llm_json(cfg, vault, &sys_prompt, &user_prompt, llm_timeout).await
            {
                if let Some(parsed) = parse_unified_research_json(&raw) {
                    if !parsed.arabic_title.trim().is_empty() {
                        work.arabic_title = parsed.arabic_title.trim().to_string();
                    }
                    if !parsed.synopsis.trim().is_empty() {
                        work.synopsis = parsed.synopsis.trim().to_string();
                    }
                    if !parsed.world_rules.trim().is_empty() {
                        work.world_rules = parsed.world_rules.trim().to_string();
                    }
                    for t in parsed.terms {
                        let term_s = t.term.trim().to_string();
                        let target_s = t.target.trim().to_string();
                        if term_s.is_empty() || target_s.is_empty() || term_s == target_s {
                            continue;
                        }
                        let mut forb = t.forbidden_alternatives;
                        for auto_f in generate_forbidden_transliterations(
                            &term_s,
                            &target_s,
                            &t.plural_term,
                        ) {
                            if !forb.contains(&auto_f) {
                                forb.push(auto_f);
                            }
                        }
                        work.terms.push(WorkTerm {
                            id: uuid::Uuid::new_v4().to_string(),
                            work_id: work_id.clone(),
                            term: term_s,
                            target: target_s,
                            plural_term: t.plural_term,
                            plural_target: t.plural_target,
                            category: str_to_term_category(&t.category),
                            gender: t.gender,
                            notes: t.notes,
                            forbidden_alternatives: forb,
                            origin: EntryOrigin::Internet,
                            is_locked: false,
                            created_at: now,
                            updated_at: now,
                        });
                    }
                    for ch in parsed.characters {
                        let src_name = ch.source_name.trim().to_string();
                        if src_name.is_empty() {
                            continue;
                        }
                        let ar_name = if ch.arabic_name.trim().is_empty() {
                            transliterate_to_arabic(&src_name)
                        } else {
                            ch.arabic_name.trim().to_string()
                        };
                        let api_aliases: &[String] = bundle
                            .characters
                            .iter()
                            .find(|h| h.source_name.eq_ignore_ascii_case(&src_name))
                            .map(|h| h.aliases.as_slice())
                            .unwrap_or(&[]);
                        let merged_aliases = merge_proposed_character_aliases(
                            &src_name,
                            &ar_name,
                            ch.aliases,
                            ch.spelling_variants,
                            api_aliases,
                        );
                        work.characters.push(WorkCharacter {
                            id: uuid::Uuid::new_v4().to_string(),
                            work_id: work_id.clone(),
                            source_name: src_name,
                            arabic_name: ar_name,
                            aliases: merged_aliases,
                            gender: CharacterGender::normalize(&ch.gender),
                            role: CharacterRole::normalize(&ch.role),
                            is_pinned: false,
                            personality: ch.personality,
                            speech_style: ch.speech_style,
                            formality: SpeechFormality::normalize(&ch.formality),
                            address_rules: ch.address_rules,
                            relationships: ch.relationships,
                            catchphrases: ch.catchphrases,
                            notes: String::new(),
                            origin: EntryOrigin::Internet,
                            is_locked: false,
                            created_at: now,
                            updated_at: now,
                        });
                    }
                }
            }
        }
    }

    // Deterministic fallback for terms when LLM is disabled, timed out, or returned none
    if work.terms.is_empty() {
        work.terms = extract_fallback_terms(&bundle, dialogue_lines, &work_id, now);
    }

    // Offline / non-LLM fallback and completion for all API characters
    let mut existing_char_names: HashSet<String> = work
        .characters
        .iter()
        .map(|c| c.source_name.to_ascii_lowercase())
        .collect();
    for hint in &bundle.characters {
        if !existing_char_names.insert(hint.source_name.to_ascii_lowercase()) {
            continue;
        }
        let ar_name = transliterate_to_arabic(&hint.source_name);
        let merged_aliases = merge_proposed_character_aliases(
            &hint.source_name,
            &ar_name,
            Vec::new(),
            Vec::new(),
            &hint.aliases,
        );
        work.characters.push(WorkCharacter {
            id: uuid::Uuid::new_v4().to_string(),
            work_id: work_id.clone(),
            source_name: hint.source_name.clone(),
            arabic_name: ar_name,
            aliases: merged_aliases,
            gender: hint.gender.clone(),
            role: hint.role.clone(),
            is_pinned: false,
            personality: String::new(),
            speech_style: String::new(),
            formality: SpeechFormality::Casual,
            address_rules: String::new(),
            relationships: Vec::new(),
            catchphrases: Vec::new(),
            notes: String::new(),
            origin: EntryOrigin::Internet,
            is_locked: false,
            created_at: now,
            updated_at: now,
        });
    }

    if custom_urls.is_empty()
        && (!work.characters.is_empty() || !work.terms.is_empty() || !work.sources.is_empty())
    {
        if let Ok(mut guard) = research_cache().write() {
            guard.retain(|_, (ts, _)| ts.elapsed() < RESEARCH_CACHE_TTL);
            guard.insert(cache_key, (Instant::now(), work.clone()));
        }
    }

    work
}

pub fn default_term_category() -> TermCategory {
    TermCategory::Term
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(phrase_re().is_some());
        assert!(single_re().is_some());
    }

    #[test]
    fn parse_unified_research_json_reads_spelling_variants_and_merges_proposals() {
        let raw = r#"{"arabic_title":"تجربة","synopsis":"ملخص","world_rules":"","terms":[],"characters":[{"source_name":"Kael","arabic_name":"كايل","spelling_variants":["كيل","كايل"],"gender":"male","role":"main","speech_style":"رسمي","formality":"formal"}]}"#;
        let parsed = parse_unified_research_json(raw).expect("valid json");
        assert_eq!(parsed.characters.len(), 1);
        assert_eq!(parsed.characters[0].spelling_variants, vec!["كيل", "كايل"]);

        let merged = merge_proposed_character_aliases(
            "Kael",
            "كايل",
            vec!["Kael Mercer".to_string()],
            vec!["كيل".to_string(), "كايل".to_string()],
            &["كاييل".to_string()],
        );
        assert!(merged.contains(&"كيل".to_string()));
        assert!(merged.contains(&"كاييل".to_string()));
        assert!(merged.contains(&"Kael Mercer".to_string()));
        assert!(!merged.contains(&"كايل".to_string()));
        assert_eq!(merged.iter().filter(|a| a.as_str() == "كيل").count(), 1);
    }
}
