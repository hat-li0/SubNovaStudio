use std::time::{Duration, Instant};
use subnova_ai::local::LocalAIAdapter;
use subnova_core::{
    compile_work_context, CharacterGender, CharacterRole, EntryOrigin, GlossaryEntry,
    MediaWorkType, ProviderId, SecretVault, SpeechFormality, TermCategory, TranslationConfig,
    WorkArchiveItem, WorkCharacter, WorkTerm,
};
use subnova_db::Database;
use subnova_research::recognizer::{
    clean_media_title, generate_forbidden_transliterations, transliterate_to_arabic,
};
use subnova_research::research_service::{
    research_work, research_work_with_llm_timeout, RESEARCH_LLM_TIMEOUT,
};
use subnova_research::sources::{gather_sources, ResearchEndpoints};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn test_oracle_46_clean_title_transliteration_and_offline_fallback() {
    assert_eq!(
        clean_media_title("[SubsPlease] Attack on Titan - S04E07 (1080p HEVC 10bit).ara.mkv"),
        "Attack on Titan"
    );
    assert_eq!(
        clean_media_title("Frieren.Beyond.Journeys.End.EP12.gemma4.WEB-DL.srt"),
        "Frieren Beyond Journeys End"
    );

    let ar = transliterate_to_arabic("Sherlock");
    assert!(ar.starts_with('ش'));
    assert!(ar.contains('ك'));

    // Offline fallback (closed port) must never panic
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = listener.local_addr().unwrap().port();
    drop(listener);

    let dir = TempDir::new().unwrap();
    let vault = SecretVault::new(dir.path().join("vault"));
    let offline_ep = ResearchEndpoints {
        anilist_url: format!("http://127.0.0.1:{closed_port}/graphql"),
        jikan_base: format!("http://127.0.0.1:{closed_port}/v4"),
        wiki_en_base: format!("http://127.0.0.1:{closed_port}/wiki"),
        wiki_ar_base: format!("http://127.0.0.1:{closed_port}/wiki"),
        tvmaze_base: format!("http://127.0.0.1:{closed_port}/tvmaze"),
    };
    let work = research_work(
        "[Group] Solo Leveling - 01 [1080p].mkv",
        MediaWorkType::Anime,
        &[],
        &[],
        false,
        None,
        &vault,
        &offline_ep,
    )
    .await;
    assert_eq!(work.canonical_title, "Solo Leveling");
}

#[tokio::test]
async fn test_oracle_47_alias_matching_locked_merge_forbidden_and_llm_synthesis() {
    let dir = TempDir::new().unwrap();
    let db = Database::open(&dir.path().join("subnova.sqlite3")).unwrap();

    // Arabic Alef / Ta-Marbuta / Ya normalization + alias match
    let mut work = WorkArchiveItem {
        id: "w-aot".to_string(),
        canonical_title: "Attack on Titan".to_string(),
        arabic_title: "هجوم العمالقة".to_string(),
        media_type: MediaWorkType::Anime,
        aliases: vec!["Shingeki no Kyojin".to_string()],
        synopsis: String::new(),
        world_rules: "Serious dark tone".to_string(),
        default_style_preset: None,
        cover_url: String::new(),
        sources: vec![],
        origin: EntryOrigin::Manual,
        characters: vec![WorkCharacter {
            id: "c-locked".to_string(),
            work_id: "w-aot".to_string(),
            source_name: "Eren Yeager".to_string(),
            arabic_name: "إيرين ييغر".to_string(),
            aliases: vec![],
            gender: CharacterGender::Male,
            role: CharacterRole::Main,
            is_pinned: true,
            personality: String::new(),
            speech_style: "حازم".to_string(),
            formality: SpeechFormality::Casual,
            address_rules: String::new(),
            relationships: vec![],
            catchphrases: vec![],
            notes: String::new(),
            origin: EntryOrigin::Manual,
            is_locked: true,
            created_at: 1.0,
            updated_at: 1.0,
        }],
        terms: vec![WorkTerm {
            id: "t-locked".to_string(),
            work_id: "w-aot".to_string(),
            term: "Titan".to_string(),
            target: "العملاق".to_string(),
            plural_term: "Titans".to_string(),
            plural_target: "العمالقة".to_string(),
            category: TermCategory::Term,
            gender: Some("male".to_string()),
            notes: String::new(),
            forbidden_alternatives: vec!["تايتن".to_string()],
            origin: EntryOrigin::Manual,
            is_locked: true,
            created_at: 1.0,
            updated_at: 1.0,
        }],
        created_at: 1.0,
        updated_at: 1.0,
        last_researched_at: None,
    };
    db.save_work(&work).unwrap();

    // Match with Alef/Ta-Marbuta/Ya variants ("هجوم العمالقه" with ه instead of ة)
    assert_eq!(
        db.match_work_by_title("هجوم العمالقه").unwrap().as_deref(),
        Some("w-aot")
    );
    assert_eq!(
        db.match_work_by_title("Shingeki no Kyojin").unwrap().as_deref(),
        Some("w-aot")
    );

    // generate_forbidden_transliterations
    let forb = generate_forbidden_transliterations("Titan", "العملاق", "Titans");
    assert!(!forb.is_empty());
    assert!(!forb.contains(&"العملاق".to_string()));

    // Mock AniList + Wikipedia AR + LLM Stage A & Stage B
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "title": { "english": "Attack on Titan", "romaji": "Shingeki no Kyojin" },
                    "synonyms": ["AoT"],
                    "description": "Humanity fights Titans.",
                    "siteUrl": "https://anilist.co/anime/16498",
                    "coverImage": { "large": "" },
                    "characters": {
                        "edges": [{
                            "role": "MAIN",
                            "node": {
                                "name": { "full": "Mikasa Ackerman", "alternative": [] },
                                "gender": "Female",
                                "description": "Protects Eren."
                            }
                        }]
                    }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": {
                    "content": "{\"arabic_title\": \"هجوم العمالقة\", \"synopsis\": \"تقاتل البشرية العمالقة.\", \"world_rules\": \"أسلوب جاد\", \"characters\": [{\"source_name\": \"Mikasa Ackerman\", \"arabic_name\": \"ميكاسا أكرمان\", \"aliases\": [], \"gender\": \"female\", \"role\": \"main\", \"personality\": \"هادئة\", \"speech_style\": \"صارمة\", \"formality\": \"stoic\", \"address_rules\": \"تأنيث\", \"relationships\": [], \"catchphrases\": []}], \"terms\": [{\"term\": \"Survey Corps\", \"target\": \"فيلق الاستطلاع\", \"plural_term\": \"\", \"plural_target\": \"\", \"category\": \"organization\", \"gender\": \"male\", \"notes\": \"\", \"forbidden_alternatives\": []}]}"
                },
                "finish_reason": "stop"
            }]
        })))
        .mount(&mock_server)
        .await;

    let vault = SecretVault::new(dir.path().join("vault"));
    let cfg = TranslationConfig {
        provider: ProviderId::Lmstudio,
        endpoint_url: Some(format!("{}/v1", mock_server.uri())),
        api_key: None,
        model: "qwen2.5-7b".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        custom_system_prompt: None,
        translation_preset: None,
        qa_mode: Default::default(),
        glossary_injection: true,
        force_prev_ctx: false,
        batch_size_explicit: false,
        batch_size: 5,
        concurrency: 1,
        temperature: 0.2,
        repeat_penalty: 1.05,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 0,
        context_next_count: 0,
        smooth_pc_mode: None,
        gpu_yield_ms: None,
        local_num_batch: None,
        local_num_ctx: None,
        selected_cue_ids: None,
        custom_instruction: None,
        skip_signs: false,
        skip_songs: false,
        bidi_rlm_anchor: false,
        use_translation_cache: false,
        small_model_mode: None,
        small_model_batch_size: None,
        translategemma_fast_profile: Default::default(),
        gemma4_fast_profile: Default::default(),
        isolated_retry: false,
        arabic_font_name: String::new(),
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };
    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };

    let mut researched = research_work(
        "Attack on Titan",
        MediaWorkType::Anime,
        &[],
        &[],
        true,
        Some(&cfg),
        &vault,
        &eps,
    )
    .await;
    // Also add an attempted overwrite of the locked character Eren Yeager
    researched.characters.push(WorkCharacter {
        id: "c-new".to_string(),
        work_id: "x".to_string(),
        source_name: "Eren Yeager".to_string(),
        arabic_name: "إرين المغير".to_string(),
        aliases: vec![],
        gender: CharacterGender::Female,
        role: CharacterRole::Minor,
        is_pinned: false,
        personality: String::new(),
        speech_style: String::new(),
        formality: SpeechFormality::Casual,
        address_rules: String::new(),
        relationships: vec![],
        catchphrases: vec![],
        notes: String::new(),
        origin: EntryOrigin::Internet,
        is_locked: false,
        created_at: 1.0,
        updated_at: 1.0,
    });

    let (merged, summary) = db
        .merge_research_into_work("w-aot", &researched)
        .unwrap()
        .unwrap();
    assert_eq!(summary.skipped_locked_characters, 1);
    assert_eq!(summary.added_characters, 1); // Mikasa Ackerman
    assert_eq!(summary.added_terms, 1); // Survey Corps
    let eren = merged
        .characters
        .iter()
        .find(|c| c.source_name == "Eren Yeager")
        .unwrap();
    assert_eq!(eren.arabic_name, "إيرين ييغر");
    assert_eq!(eren.gender, CharacterGender::Male);

    // compile_work_context: project glossary overrides target while preserving Work persona
    work.characters = merged.characters.clone();
    work.terms = merged.terms.clone();
    let compiled = compile_work_context(
        &work,
        &[GlossaryEntry {
            term: "Eren Yeager".to_string(),
            target: "إيرين".to_string(),
            ..Default::default()
        }],
    );
    let compiled_eren = compiled
        .glossary
        .iter()
        .find(|g| g.term == "Eren Yeager")
        .unwrap();
    assert_eq!(compiled_eren.target, "إيرين");
    assert_eq!(compiled_eren.gender.as_deref(), Some("male"));
    assert_eq!(compiled.signature_hash.len(), 12);
}

#[tokio::test]
async fn test_gather_sources_blocks_loopback_custom_urls() {
    let mock_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/secret-internal"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<p>secret</p>"))
        .expect(0)
        .mount(&mock_server)
        .await;

    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };

    let custom_urls = vec![
        format!("{}/secret-internal", mock_server.uri()),
        "http://localhost:9999/secret-internal".to_string(),
        "http://192.168.1.50/internal".to_string(),
    ];

    let bundle =
        subnova_research::sources::gather_sources("Test Work", "anime", &custom_urls, &eps).await;
    assert!(bundle.custom_excerpts.is_empty());
    assert!(!bundle
        .sources
        .iter()
        .any(|s| s.provider == "custom_url"));
}

fn test_llm_config(endpoint_url: String, model: &str) -> TranslationConfig {
    serde_json::from_value(serde_json::json!({
        "provider": "lmstudio",
        "endpoint_url": endpoint_url,
        "model": model,
    }))
    .expect("valid TranslationConfig")
}

#[tokio::test]
async fn test_stalled_external_source_skips_cleanly() {
    let mock_server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "title": { "english": "Fast Work", "romaji": "Fast Work" },
                    "synonyms": [],
                    "description": "Fast synopsis.",
                    "siteUrl": "https://anilist.co/anime/1",
                    "coverImage": { "large": "" },
                    "characters": { "edges": [] }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    // Slow / stalled endpoints (>7s)
    Mock::given(method("GET"))
        .and(path("/jikan/anime"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(9)))
        .mount(&mock_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/wiki_en/page/summary/Fast_Work"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(9)))
        .mount(&mock_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/wiki_ar/page/summary/Fast_Work"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(9)))
        .mount(&mock_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/tvmaze/singlesearch/shows"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(9)))
        .mount(&mock_server)
        .await;

    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };

    let t0 = Instant::now();
    let bundle = gather_sources("Fast Work", "anime", &[], &eps).await;
    let elapsed = t0.elapsed();

    assert!(
        elapsed < Duration::from_millis(9500),
        "gather_sources took too long: {elapsed:?}"
    );
    assert_eq!(bundle.canonical_title, "Fast Work");
    assert_eq!(bundle.synopsis, "Fast synopsis.");
    assert!(bundle.sources.iter().any(|s| s.provider == "anilist"));
}

#[tokio::test]
async fn test_single_pass_synthesis_parses_terms_and_glossary_variants() {
    let dir = TempDir::new().unwrap();
    let vault = SecretVault::new(dir.path().join("vault"));

    // Variant 1: "terms" wrapped in Gemma 4 thinking + markdown fences
    let mock1 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "Media": { "title": { "english": "Variant One", "romaji": "" }, "synonyms": [], "description": "Story.", "siteUrl": "", "coverImage": { "large": "" }, "characters": { "edges": [] } } }
        })))
        .mount(&mock1)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": {
                    "content": "<|channel>thought\nplanning...\n<channel|>```json\n{\"arabic_title\":\"العمل الأول\",\"characters\":[{\"source_name\":\"Eren\",\"arabic_name\":\"إيرين\",\"gender\":\"male\",\"role\":\"main\"}],\"terms\":[{\"term\":\"Titan\",\"target\":\"العملاق\",\"category\":\"term\"}]}\n```"
                },
                "finish_reason": "stop"
            }]
        })))
        .mount(&mock1)
        .await;

    let eps1 = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock1.uri()),
        jikan_base: format!("{}/jikan", mock1.uri()),
        wiki_en_base: format!("{}/wiki_en", mock1.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock1.uri()),
        tvmaze_base: format!("{}/tvmaze", mock1.uri()),
    };
    let cfg1 = test_llm_config(format!("{}/v1", mock1.uri()), "google/gemma-4-e4b");
    let w1 = research_work(
        "Variant One",
        MediaWorkType::Anime,
        &[],
        &[],
        true,
        Some(&cfg1),
        &vault,
        &eps1,
    )
    .await;
    assert_eq!(w1.characters.len(), 1);
    assert_eq!(w1.terms.len(), 1);
    assert_eq!(w1.terms[0].term, "Titan");
    assert_eq!(w1.terms[0].target, "العملاق");

    // Variant 2: "glossary" key + source_term/target_term aliases
    let mock2 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": { "Media": { "title": { "english": "Variant Two", "romaji": "" }, "synonyms": [], "description": "Story.", "siteUrl": "", "coverImage": { "large": "" }, "characters": { "edges": [] } } }
        })))
        .mount(&mock2)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": {
                    "content": "{\"arabic_title\":\"العمل الثاني\",\"characters\":[{\"name\":\"Levi\",\"arabic_name\":\"ليفاي\",\"gender\":\"male\",\"role\":\"supporting\"}],\"glossary\":[{\"source_term\":\"Survey Corps\",\"target_term\":\"فيلق الاستطلاع\",\"category\":\"organization\"}]}"
                },
                "finish_reason": "stop"
            }]
        })))
        .mount(&mock2)
        .await;

    let eps2 = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock2.uri()),
        jikan_base: format!("{}/jikan", mock2.uri()),
        wiki_en_base: format!("{}/wiki_en", mock2.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock2.uri()),
        tvmaze_base: format!("{}/tvmaze", mock2.uri()),
    };
    let cfg2 = test_llm_config(format!("{}/v1", mock2.uri()), "qwen2.5-7b");
    let w2 = research_work(
        "Variant Two",
        MediaWorkType::Anime,
        &[],
        &[],
        true,
        Some(&cfg2),
        &vault,
        &eps2,
    )
    .await;
    assert_eq!(w2.characters.len(), 1);
    assert_eq!(w2.characters[0].source_name, "Levi");
    assert_eq!(w2.terms.len(), 1);
    assert_eq!(w2.terms[0].term, "Survey Corps");
    assert_eq!(w2.terms[0].target, "فيلق الاستطلاع");
}

#[tokio::test]
async fn test_slow_llm_falls_back_to_api_characters_and_extracted_terms() {
    assert_eq!(RESEARCH_LLM_TIMEOUT, Duration::from_secs(25));

    let dir = TempDir::new().unwrap();
    let vault = SecretVault::new(dir.path().join("vault"));
    let mock_server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "title": { "english": "Attack on Titan", "romaji": "Shingeki no Kyojin" },
                    "synonyms": ["AoT"],
                    "description": "Inside Wall Maria, humanity survives behind huge walls while the Survey Corps and Military Police defend against Titans using Omni-Directional Mobility Gear.",
                    "siteUrl": "https://anilist.co/anime/16498",
                    "coverImage": { "large": "" },
                    "characters": {
                        "edges": [{
                            "role": "MAIN",
                            "node": {
                                "name": { "full": "Eren Yeager", "alternative": [] },
                                "gender": "Male",
                                "description": "Member of the Survey Corps."
                            }
                        }]
                    }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    // Slow LLM (> timeout)
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(2)))
        .mount(&mock_server)
        .await;

    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };
    let cfg = test_llm_config(format!("{}/v1", mock_server.uri()), "google/gemma-4-e4b");

    let work = research_work_with_llm_timeout(
        "Attack on Titan",
        MediaWorkType::Anime,
        &[],
        &[],
        true,
        Some(&cfg),
        &vault,
        &eps,
        Duration::from_millis(300),
    )
    .await;

    assert!(!work.characters.is_empty(), "expected API fallback characters");
    assert_eq!(work.characters[0].source_name, "Eren Yeager");
    assert!(!work.terms.is_empty(), "expected deterministic fallback terms");
    assert!(
        work.terms.iter().any(|t| t.term == "Survey Corps" || t.term == "Wall Maria"),
        "expected lore term in {:?}",
        work.terms.iter().map(|t| &t.term).collect::<Vec<_>>()
    );
}

#[tokio::test]
#[ignore]
async fn test_live_attack_on_titan_under_15s() {
    let dir = TempDir::new().unwrap();
    let vault = SecretVault::new(dir.path().join("vault"));

    // Auto-detect running LM Studio or Ollama
    let mut active_cfg: Option<TranslationConfig> = None;
    if let Ok(adapter) = LocalAIAdapter::new(ProviderId::Lmstudio, Some("http://127.0.0.1:1234/v1"), None) {
        if let Ok(Ok(res)) = tokio::time::timeout(Duration::from_millis(1200), adapter.list_models_detailed()).await {
            if let Some(m) = res.model_details.iter().find(|m| m.loaded == Some(true)).map(|m| m.id.clone()).or_else(|| res.models.into_iter().next()) {
                active_cfg = Some(test_llm_config("http://127.0.0.1:1234/v1".to_string(), &m));
            }
        }
    }
    if active_cfg.is_none() {
        if let Ok(adapter) = LocalAIAdapter::new(ProviderId::Ollama, Some("http://127.0.0.1:11434"), None) {
            if let Ok(Ok(res)) = tokio::time::timeout(Duration::from_millis(1200), adapter.list_models_detailed()).await {
                if let Some(m) = res.models.into_iter().next() {
                    active_cfg = serde_json::from_value(serde_json::json!({
                        "provider": "ollama",
                        "endpoint_url": "http://127.0.0.1:11434",
                        "model": m,
                    })).ok();
                }
            }
        }
    }

    let t0 = Instant::now();
    let work = research_work(
        "Attack on Titan",
        MediaWorkType::Anime,
        &[],
        &[],
        active_cfg.is_some(),
        active_cfg.as_ref(),
        &vault,
        &ResearchEndpoints::default(),
    )
    .await;
    let elapsed = t0.elapsed();

    println!(
        "LIVE AoT: elapsed={:.2}s | llm={} | chars={} | terms={}",
        elapsed.as_secs_f64(),
        active_cfg.as_ref().map(|c| c.model.as_str()).unwrap_or("none"),
        work.characters.len(),
        work.terms.len()
    );
    for t in work.terms.iter().take(8) {
        println!("  TERM: {} -> {} ({:?})", t.term, t.target, t.category);
    }

    assert!(elapsed < Duration::from_secs(15), "Live run exceeded 15s: {elapsed:?}");
    assert!(!work.characters.is_empty(), "Expected characters");
    assert!(!work.terms.is_empty(), "Expected non-empty terms");
}

struct GraphqlPageMatcher(u64);

impl wiremock::Match for GraphqlPageMatcher {
    fn matches(&self, request: &wiremock::Request) -> bool {
        serde_json::from_slice::<serde_json::Value>(&request.body)
            .ok()
            .and_then(|v| v["variables"]["page"].as_u64())
            == Some(self.0)
    }
}

fn make_anilist_edges(start: usize, count: usize) -> Vec<serde_json::Value> {
    (start..start + count)
        .map(|i| {
            serde_json::json!({
                "role": if i <= 3 { "MAIN" } else { "SUPPORTING" },
                "node": {
                    "name": {
                        "full": format!("Char {i:02}"),
                        "alternative": []
                    },
                    "gender": if i % 2 == 0 { "Female" } else { "Male" },
                    "description": ""
                }
            })
        })
        .collect()
}

#[tokio::test]
async fn test_anilist_pagination_returns_all_characters_beyond_20() {
    let dir = TempDir::new().unwrap();
    let vault = SecretVault::new(dir.path().join("vault"));
    let mock_server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(GraphqlPageMatcher(1))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "id": 999,
                    "title": { "english": "Many Chars Anime", "romaji": "Many Chars" },
                    "synonyms": [],
                    "description": "A big cast story.",
                    "siteUrl": "https://anilist.co/anime/999",
                    "coverImage": { "large": "" },
                    "characters": {
                        "pageInfo": { "hasNextPage": true, "lastPage": 3 },
                        "edges": make_anilist_edges(1, 25)
                    }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(GraphqlPageMatcher(2))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "characters": {
                        "pageInfo": { "hasNextPage": true },
                        "edges": make_anilist_edges(26, 25)
                    }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(GraphqlPageMatcher(3))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "characters": {
                        "pageInfo": { "hasNextPage": false },
                        "edges": make_anilist_edges(51, 10)
                    }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };

    // Offline / non-LLM mode: must keep all 60 characters
    let work_no_llm = research_work(
        "Many Chars Anime",
        MediaWorkType::Anime,
        &[],
        &[],
        false,
        None,
        &vault,
        &eps,
    )
    .await;
    assert_eq!(work_no_llm.characters.len(), 60);
    assert!(work_no_llm.characters.iter().any(|c| c.source_name == "Char 60"));

    // LLM mode: 1 overlapping + 1 extra character -> 61 unique characters total
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": {
                    "content": "{\"arabic_title\":\"أنمي بشخصيات كثيرة\",\"characters\":[{\"source_name\":\"Char 01\",\"arabic_name\":\"الشخصية 01\",\"gender\":\"male\",\"role\":\"main\"},{\"source_name\":\"Extra Char\",\"arabic_name\":\"شخصية إضافية\",\"gender\":\"female\",\"role\":\"supporting\"}],\"terms\":[]}"
                },
                "finish_reason": "stop"
            }]
        })))
        .mount(&mock_server)
        .await;

    let cfg = test_llm_config(format!("{}/v1", mock_server.uri()), "qwen2.5-7b");
    let work_llm = research_work(
        "Many Chars Anime LLM",
        MediaWorkType::Anime,
        &[],
        &[],
        true,
        Some(&cfg),
        &vault,
        &eps,
    )
    .await;
    assert_eq!(work_llm.characters.len(), 61);
    assert_eq!(
        work_llm
            .characters
            .iter()
            .filter(|c| c.source_name == "Char 01")
            .count(),
        1
    );
    assert!(work_llm.characters.iter().any(|c| c.source_name == "Extra Char"));
}

#[tokio::test]
async fn test_anilist_pagination_preserves_pages_on_later_429() {
    let mock_server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(GraphqlPageMatcher(1))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {
                "Media": {
                    "id": 888,
                    "title": { "english": "Rate Limited Show", "romaji": "" },
                    "synonyms": [],
                    "description": "Story.",
                    "siteUrl": "https://anilist.co/anime/888",
                    "coverImage": { "large": "" },
                    "characters": {
                        "pageInfo": { "hasNextPage": true, "lastPage": 2 },
                        "edges": make_anilist_edges(1, 25)
                    }
                }
            }
        })))
        .mount(&mock_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(GraphqlPageMatcher(2))
        .respond_with(ResponseTemplate::new(429))
        .mount(&mock_server)
        .await;

    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };

    let bundle = gather_sources("Rate Limited Show", "anime", &[], &eps).await;
    assert_eq!(bundle.characters.len(), 25);
    assert_eq!(bundle.canonical_title, "Rate Limited Show");
}

#[tokio::test]
async fn test_jikan_and_tvmaze_uncapped_character_fallbacks() {
    let mock_server = MockServer::start().await;

    // AniList unavailable -> Jikan fallback for anime
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/jikan/anime"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "mal_id": 123,
                "title": "Jikan Fallback Anime",
                "synopsis": "Synopsis.",
                "url": "https://myanimelist.net/anime/123",
                "images": { "jpg": { "large_image_url": "" } }
            }]
        })))
        .mount(&mock_server)
        .await;

    let jikan_chars: Vec<serde_json::Value> = (1..=25)
        .map(|i| {
            serde_json::json!({
                "role": if i == 1 { "Main" } else { "Supporting" },
                "character": { "name": format!("Last{i}, First{i}") }
            })
        })
        .collect();

    Mock::given(method("GET"))
        .and(path("/jikan/anime/123/characters"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": jikan_chars
        })))
        .mount(&mock_server)
        .await;

    // TVMaze cast fallback for series
    let cast: Vec<serde_json::Value> = (1..=25)
        .map(|i| {
            serde_json::json!({
                "character": { "name": format!("TV Char {i:02}") },
                "person": { "gender": if i % 2 == 0 { "Female" } else { "Male" } }
            })
        })
        .collect();

    Mock::given(method("GET"))
        .and(path("/tvmaze/singlesearch/shows"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "Big Cast Series",
            "summary": "<p>Summary.</p>",
            "url": "https://www.tvmaze.com/shows/1",
            "image": { "original": "" },
            "_embedded": { "cast": cast }
        })))
        .mount(&mock_server)
        .await;

    let eps = ResearchEndpoints {
        anilist_url: format!("{}/graphql", mock_server.uri()),
        jikan_base: format!("{}/jikan", mock_server.uri()),
        wiki_en_base: format!("{}/wiki_en", mock_server.uri()),
        wiki_ar_base: format!("{}/wiki_ar", mock_server.uri()),
        tvmaze_base: format!("{}/tvmaze", mock_server.uri()),
    };

    let anime_bundle = gather_sources("Jikan Fallback Anime", "anime", &[], &eps).await;
    assert_eq!(anime_bundle.characters.len(), 25);
    assert_eq!(anime_bundle.characters[0].source_name, "First1 Last1");

    let series_bundle = gather_sources("Big Cast Series", "series", &[], &eps).await;
    assert_eq!(series_bundle.characters.len(), 25);
    assert_eq!(series_bundle.characters[24].source_name, "TV Char 25");
}
