use sha2::{Digest, Sha256};
use subnova_ai::cloud::{ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use subnova_ai::gemma4_profile::{
    build_gemma4_system_prompt, detect_gemma4_tier, get_gemma4_optimal_chunk_size,
    is_gemma4_model, parse_gemma4_numbered_response, strip_gemma4_thinking, Gemma4Tier,
};
use subnova_ai::json_repairer::repair_and_parse_translations;
use subnova_ai::local::LocalAIAdapter;
use subnova_ai::prompt_builder::apply_preset_and_model_defaults;
use subnova_ai::session_cache::{InflightClaim, SessionTranslationCache};
use subnova_ai::translategemma_profile::{
    build_translategemma_user_prompt, parse_translategemma_response,
    should_use_translategemma_fast_profile,
};
use subnova_ai::verifier::{detect_untranslated_reason, UntranslatedReason};
use subnova_ai::AiError;
use subnova_core::{
    GlossaryEntry, ProfileToggle, ProviderId, StylePreset, SubtitleCue, TranslationConfig,
    TranslationPresetSetting,
};
use subnova_db::projects_db::is_valid_cache_translation;
use subnova_db::Database;
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn test_oracle_27_failfast_and_lmstudio_auth() {
    // Bind and drop an ephemeral port so connect refuses immediately
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = listener.local_addr().unwrap().port();
    drop(listener);

    let adapter = LocalAIAdapter::new(
        ProviderId::Lmstudio,
        Some(&format!("http://127.0.0.1:{closed_port}/v1")),
        None,
    )
    .unwrap();
    let err = adapter.list_models_detailed().await.unwrap_err();
    match err {
        AiError::ConnectionFailed(msg) => {
            assert!(msg.contains("تعذر الاتصال"));
            assert!(msg.contains("LM Studio"));
        }
        other => panic!("expected ConnectionFailed, got {other:?}"),
    }

    // LM Studio 401 -> AuthRequired
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v0/models"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    let auth_adapter =
        LocalAIAdapter::new(ProviderId::Lmstudio, Some(&format!("{}/v1", server.uri())), None)
            .unwrap();
    let auth_err = auth_adapter.list_models_detailed().await.unwrap_err();
    assert!(matches!(auth_err, AiError::AuthRequired(_)));
}

#[tokio::test]
async fn test_oracle_28_lmstudio_v0_and_v1_fallback() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v0/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "id": "gemma-4-12b",
                "state": "loaded",
                "type": "llm",
                "quantization": "Q4_K_M",
                "max_context_length": 32768
            }]
        })))
        .mount(&server)
        .await;

    let adapter =
        LocalAIAdapter::new(ProviderId::Lmstudio, Some(&format!("{}/v1", server.uri())), None)
            .unwrap();
    let res = adapter.list_models_detailed().await.unwrap();
    assert_eq!(res.models, vec!["gemma-4-12b"]);
    assert_eq!(res.model_details[0].loaded, Some(true));
    assert_eq!(res.model_details[0].max_context_length, Some(32768));

    // Fallback to /v1/models when /api/v0/models returns 404
    let server2 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v0/models"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server2)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{ "id": "qwen2.5-7b" }]
        })))
        .mount(&server2)
        .await;

    let adapter2 = LocalAIAdapter::new(
        ProviderId::Lmstudio,
        Some(&format!("{}/v1", server2.uri())),
        None,
    )
    .unwrap();
    let res2 = adapter2.list_models_detailed().await.unwrap();
    assert_eq!(res2.models, vec!["qwen2.5-7b"]);
}

#[tokio::test]
async fn test_oracle_29_30_length_truncation_repetition_and_smooth_pc_mode() {
    let server = MockServer::start().await;
    // First call returns truncated JSON with finish_reason="length", second returns valid JSON
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[{\"id\": 1, \"translation\": \"مرحباً" },
                "finish_reason": "length"
            }]
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[{\"id\": 1, \"translation\": \"مرحباً\"}]" },
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    let adapter =
        LocalAIAdapter::new(ProviderId::Lmstudio, Some(&format!("{}/v1", server.uri())), None)
            .unwrap();
    let t0 = std::time::Instant::now();
    let res = adapter
        .chat(
            "qwen2.5-7b",
            Some("sys"),
            "usr",
            0.2,
            1.05,
            0.85,
            0.05,
            256,
            Some(256),
            None,
            60,
            1,
            true,
        )
        .await
        .unwrap();
    assert!(res.content.contains("مرحباً"));
    assert!(t0.elapsed().as_millis() >= 100);

    // Smooth PC Mode defaults
    let cfg = TranslationConfig {
        provider: ProviderId::Ollama,
        endpoint_url: None,
        api_key: None,
        model: "qwen2.5".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: StylePreset::ModernStandardArabic,
        custom_system_prompt: None,
        translation_preset: Some(TranslationPresetSetting::Balanced),
        qa_mode: Default::default(),
        glossary_injection: true,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: false,
        batch_size: 5,
        concurrency: 4,
        temperature: 0.3,
        repeat_penalty: 1.1,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 2,
        context_next_count: 0,
        smooth_pc_mode: Some(true),
        gpu_yield_ms: None,
        local_num_batch: None,
        local_num_ctx: None,
        selected_cue_ids: None,
        custom_instruction: None,
        skip_signs: false,
        skip_songs: true,
        bidi_rlm_anchor: false,
        use_translation_cache: true,
        small_model_mode: None,
        small_model_batch_size: None,
        translategemma_fast_profile: ProfileToggle::Auto,
        gemma4_fast_profile: ProfileToggle::Auto,
        isolated_retry: false,
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };
    let applied = apply_preset_and_model_defaults(&cfg);
    assert_eq!(applied.concurrency, 1);
    assert_eq!(applied.gpu_yield_ms, Some(150));
    assert_eq!(applied.local_num_batch, Some(256));
}

#[tokio::test]
async fn test_oracle_31_gemini_openai_claude_errors_and_success() {
    let server = MockServer::start().await;

    // Gemini 429 rate limit
    Mock::given(method("POST"))
        .and(path("/models/gemini-2.5-flash:generateContent"))
        .respond_with(ResponseTemplate::new(429))
        .up_to_n_times(3)
        .mount(&server)
        .await;

    let gem = GeminiAdapter::new(Some(&server.uri()), Some("gem-key".to_string())).unwrap();
    let err429 = gem
        .chat("gemini-2.5-flash", "sys", "usr", 0.2)
        .await
        .unwrap_err();
    assert!(matches!(err429, AiError::RateLimited(_)));

    // Gemini SAFETY block
    Mock::given(method("POST"))
        .and(path("/models/gemini-2.5-flash:generateContent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "candidates": [{ "finishReason": "SAFETY" }]
        })))
        .mount(&server)
        .await;

    let err_safety = gem
        .chat("gemini-2.5-flash", "sys", "usr", 0.2)
        .await
        .unwrap_err();
    assert!(matches!(err_safety, AiError::SafetyBlocked(_)));

    // OpenAI / Claude missing API key
    assert!(matches!(
        CloudOpenAIAdapter::new(ProviderId::Openai, None, None),
        Err(AiError::AuthRequired(_))
    ));
    assert!(matches!(
        ClaudeAdapter::new(None, None),
        Err(AiError::AuthRequired(_))
    ));
}

#[test]
fn test_oracle_32_33_34_gemma4_profile_kv_cache_and_thinking() {
    assert!(is_gemma4_model("gemma-4-12b-it"));
    assert!(is_gemma4_model("gemma4:e4b"));
    assert!(!is_gemma4_model("translategemma-4b"));

    assert_eq!(detect_gemma4_tier("gemma-4-e2b"), Gemma4Tier::Edge);
    assert_eq!(detect_gemma4_tier("gemma-4-27b"), Gemma4Tier::Large12B);
    assert_eq!(get_gemma4_optimal_chunk_size("gemma-4-e4b", 20), 10);
    assert_eq!(get_gemma4_optimal_chunk_size("gemma-4-12b", 20), 14);

    // Static system prompt hash identical regardless of glossary input order
    let g1 = vec![
        GlossaryEntry {
            term: "Titan".to_string(),
            target: "العملاق".to_string(),
            is_pinned: true,
            ..Default::default()
        },
        GlossaryEntry {
            term: "Eren".to_string(),
            target: "إيرين".to_string(),
            is_pinned: false,
            ..Default::default()
        },
    ];
    let g2 = vec![g1[1].clone(), g1[0].clone()];
    let p1 = build_gemma4_system_prompt("gemma-4-12b", "English", "Arabic", &g1, None);
    let p2 = build_gemma4_system_prompt("gemma-4-12b", "English", "Arabic", &g2, None);
    let h1 = format!("{:x}", Sha256::digest(p1.as_bytes()));
    let h2 = format!("{:x}", Sha256::digest(p2.as_bytes()));
    assert_eq!(h1, h2);

    // Thinking stripping & 1-based renumbering
    let raw = "<|channel>thought\nplanning...\n<channel|><think>more</think>[1] مرحباً\n[2] وداعاً";
    let (stripped, unclosed) = strip_gemma4_thinking(raw);
    assert!(!unclosed);
    assert!(!stripped.contains("thought"));
    let parsed = parse_gemma4_numbered_response(raw, &[101, 102]);
    assert_eq!(parsed[&101], "مرحباً");
    assert_eq!(parsed[&102], "وداعاً");
}

#[test]
fn test_oracle_35_36_translategemma_and_json_repairer() {
    assert!(should_use_translategemma_fast_profile(
        "translategemma-4b",
        &ProfileToggle::Auto
    ));
    assert!(!should_use_translategemma_fast_profile(
        "qwen2.5-7b",
        &ProfileToggle::Enabled
    ));

    let cues = vec![SubtitleCue {
        id: 10,
        start_ms: 0,
        end_ms: 1000,
        text: "Hello world".to_string(),
        ..Default::default()
    }];
    let prompt = build_translategemma_user_prompt("English", "Arabic", &cues, &[]);
    assert!(prompt.starts_with("You are a professional English (en) to Arabic (ar) translator."));

    let echo_err =
        parse_translategemma_response("You are a professional English (en) to Arabic", &[10])
            .unwrap_err();
    assert!(echo_err.contains("echo"));

    // 6-stage JSON repairer: ASS tags inside JSON + #id lines + single-cue fallback
    let messy = "```json\n[{\"id\": 1, \"translation\": \"{\\an8}مرحباً\"},]\n```";
    let r1 = repair_and_parse_translations(messy, &[50]);
    assert_eq!(r1[&50], "{\\an8}مرحباً");

    let hash_lines = "#1 السطر الأول\n#2 السطر الثاني";
    let r2 = repair_and_parse_translations(hash_lines, &[10, 20]);
    assert_eq!(r2[&10], "السطر الأول");
    assert_eq!(r2[&20], "السطر الثاني");

    let single = repair_and_parse_translations("نص عربي مباشر", &[99]);
    assert_eq!(single[&99], "نص عربي مباشر");
}

#[tokio::test]
async fn test_oracle_41_42_verifier_proclitics_and_session_cache_guard() {
    let glossary = vec![
        GlossaryEntry {
            term: "Titan".to_string(),
            target: "العملاق".to_string(),
            forbidden_alternatives: vec!["تايتن".to_string()],
            ..Default::default()
        },
        GlossaryEntry {
            term: "OK".to_string(),
            target: "OK".to_string(),
            keep_original: true,
            ..Default::default()
        },
    ];

    assert_eq!(
        detect_untranslated_reason("Hello", "", "Arabic", &glossary),
        Some(UntranslatedReason::EmptyOrMeta)
    );
    assert_eq!(
        detect_untranslated_reason("Hello", "Hello", "Arabic", &glossary),
        Some(UntranslatedReason::IdenticalToSource)
    );
    assert_eq!(
        detect_untranslated_reason("Watch out!", "احذر monster!", "Arabic", &glossary),
        Some(UntranslatedReason::UntranslatedRemnant)
    );
    // Arabic proclitic + Tatweel on forbidden term "تايتن"
    assert_eq!(
        detect_untranslated_reason("Titan!", "والتايتـــن هنا", "Arabic", &glossary),
        Some(UntranslatedReason::ForbiddenGlossaryTerm)
    );
    // keep_original whitelist passes
    assert_eq!(
        detect_untranslated_reason("OK", "OK", "Arabic", &glossary),
        None
    );

    // Cache pollution guard
    assert!(!is_valid_cache_translation("Hello", "Hello"));
    assert!(!is_valid_cache_translation("Hello world", "Hello world"));
    assert!(is_valid_cache_translation("Hello world", "مرحباً بالعالم"));

    // Session cache SQLite + inflight claim
    let dir = TempDir::new().unwrap();
    let db = Database::open(&dir.path().join("subnova.sqlite3")).unwrap();
    let cache = SessionTranslationCache::new(db);
    assert!(matches!(
        cache
            .wait_or_claim_inflight("s1", "Arabic", "qwen", "Hello")
            .await,
        InflightClaim::Leader
    ));
    assert!(!cache.put("s1", "Arabic", "qwen", "Hello", "Hello", "Hello").await);
    assert!(cache.put("s1", "Arabic", "qwen", "Hello", "Hello", "مرحباً").await);
    cache
        .release_inflight("s1", "Arabic", "qwen", "Hello")
        .await;

    assert_eq!(
        cache.get("s1", "Arabic", "qwen", "Hello").await.as_deref(),
        Some("مرحباً")
    );
}

#[tokio::test]
async fn test_prev_ctx_hydrates_arabic_translations_across_batches() {
    use std::sync::{Arc, Mutex};
    use subnova_ai::translation_queue::{collect_prev_context, TranslationQueueManager};
    use subnova_core::{AppConfig, Project};

    let mock_server = MockServer::start().await;
    let captured_bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = captured_bodies.clone();

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(move |req: &wiremock::Request| {
            let body_str = String::from_utf8_lossy(&req.body).to_string();
            let call_num = {
                let mut guard = captured_clone.lock().unwrap();
                guard.push(body_str);
                guard.len()
            };
            let content = if call_num == 1 {
                r#"[{"id": 1, "translation": "أين هو؟"}, {"id": 2, "translation": "لقد ذهب."}]"#
            } else {
                r#"[{"id": 3, "translation": "هل لحقت به؟"}, {"id": 4, "translation": "نعم فعلت."}]"#
            };
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": content },
                    "finish_reason": "stop"
                }]
            }))
        })
        .mount(&mock_server)
        .await;

    let dir = TempDir::new().unwrap();
    let db = Database::open(&dir.path().join("subnova.sqlite3")).unwrap();
    let app_cfg = AppConfig::for_test(dir.path(), None);
    let vault = subnova_core::SecretVault::new(dir.path().join("keys.vault"));
    let cache = SessionTranslationCache::new(db.clone());
    let mgr = TranslationQueueManager::new(db.clone(), app_cfg, vault, cache);

    let cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "Where is he?".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 1000,
            end_ms: 2000,
            text: "He left.".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 2000,
            end_ms: 3000,
            text: "Did you follow him?".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 4,
            start_ms: 3000,
            end_ms: 4000,
            text: "Yes, I did.".to_string(),
            ..Default::default()
        },
    ];
    let project = Project {
        id: "p-ctx".to_string(),
        name: "Context Hydration".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: None,
        raw_ass_header: None,
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        created_at: 1.0,
        updated_at: 1.0,
        cues: cues.clone(),
        glossary: Vec::new(),
        speaker_map: Default::default(),
    };
    db.save_project(&project).unwrap();

    // Direct check of collect_prev_context with updated all_cues_map
    let mut map: std::collections::HashMap<i64, SubtitleCue> =
        cues.iter().cloned().map(|c| (c.id, c)).collect();
    map.get_mut(&1).unwrap().translated_text = "أين هو؟".to_string();
    map.get_mut(&2).unwrap().translated_text = "لقد ذهب.".to_string();
    let hydrated_prev = collect_prev_context(&cues, &map, 3, 2);
    assert_eq!(hydrated_prev.len(), 2);
    assert_eq!(hydrated_prev[0].translated_text, "أين هو؟");
    assert_eq!(hydrated_prev[1].translated_text, "لقد ذهب.");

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
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: true,
        batch_size_explicit: true,
        batch_size: 2,
        concurrency: 1,
        temperature: 0.2,
        repeat_penalty: 1.05,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 2,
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
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };

    let broadcast = std::sync::Arc::new(|_ev: &str, _val: serde_json::Value| {});
    let job = mgr.start_job(project, cfg, broadcast).await;

    for _ in 0..50 {
        if !mgr.is_session_running("p-ctx").await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let bodies = captured_bodies.lock().unwrap();
    assert!(
        bodies.len() >= 2,
        "Expected at least 2 batch requests for job {}, got {}",
        job.id,
        bodies.len()
    );
    let batch2_body = &bodies[1];
    assert!(
        batch2_body.contains("Where is he?") && batch2_body.contains("أين هو؟"),
        "Expected batch 2 prompt to contain hydrated Arabic prev_ctx, got: {batch2_body}"
    );
    assert!(
        batch2_body.contains("He left.") && batch2_body.contains("لقد ذهب."),
        "Expected batch 2 prompt to contain second prev_ctx cue, got: {batch2_body}"
    );
}

#[tokio::test]
async fn test_duplicate_clean_text_in_same_batch_does_not_deadlock() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use subnova_ai::translation_queue::TranslationQueueManager;
    use subnova_core::{AppConfig, Project};

    let mock_server = MockServer::start().await;
    let request_count = Arc::new(AtomicUsize::new(0));
    let count_clone = request_count.clone();

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(move |_req: &wiremock::Request| {
            count_clone.fetch_add(1, Ordering::SeqCst);
            let content = r#"[{"id": 1, "translation": "هجوم العمالقة"}, {"id": 3, "translation": "أهلاً بكم."}]"#;
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": content },
                    "finish_reason": "stop"
                }]
            }))
        })
        .mount(&mock_server)
        .await;

    let dir = TempDir::new().unwrap();
    let db = Database::open(&dir.path().join("subnova.sqlite3")).unwrap();
    let app_cfg = AppConfig::for_test(dir.path(), None);
    let vault = subnova_core::SecretVault::new(dir.path().join("keys.vault"));
    let cache = SessionTranslationCache::new(db.clone());
    let mgr = TranslationQueueManager::new(db.clone(), app_cfg, vault, cache);

    let cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: r"{\pos(34,20)}Attack on Titan".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 1000,
            end_ms: 2000,
            text: r"{\pos(43,20)}Attack on Titan".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 2000,
            end_ms: 3000,
            text: "Welcome.".to_string(),
            ..Default::default()
        },
    ];
    let project = Project {
        id: "p-dup".to_string(),
        name: "Duplicate Clean In Batch".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: None,
        raw_ass_header: None,
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        created_at: 1.0,
        updated_at: 1.0,
        cues,
        glossary: Vec::new(),
        speaker_map: Default::default(),
    };
    db.save_project(&project).unwrap();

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
        glossary_injection: false,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: true,
        batch_size: 10,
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
        use_translation_cache: true,
        small_model_mode: None,
        small_model_batch_size: None,
        translategemma_fast_profile: Default::default(),
        gemma4_fast_profile: Default::default(),
        isolated_retry: false,
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };

    let broadcast = Arc::new(|_ev: &str, _val: serde_json::Value| {});
    let _job = mgr.start_job(project, cfg, broadcast).await;

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while mgr.is_session_running("p-dup").await {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("translation job deadlocked on duplicate clean text in same batch");

    assert_eq!(request_count.load(Ordering::SeqCst), 1);
    let saved = db.get_project("p-dup").unwrap().unwrap();
    assert_eq!(saved.cues[0].translated_text, r"{\pos(34,20)}هجوم العمالقة");
    assert_eq!(saved.cues[1].translated_text, r"{\pos(43,20)}هجوم العمالقة");
    assert_eq!(saved.cues[2].translated_text, "أهلاً بكم.");
}

#[tokio::test]
async fn test_session_cache_inflight_waiter_receives_cached_value_without_missed_wakeup() {
    let dir = TempDir::new().unwrap();
    let db = Database::open(&dir.path().join("subnova.sqlite3")).unwrap();
    let cache = SessionTranslationCache::new(db);

    assert!(matches!(
        cache
            .wait_or_claim_inflight("s-race", "Arabic", "qwen", "Hello")
            .await,
        InflightClaim::Leader
    ));

    let waiter_cache = cache.clone();
    let waiter = tokio::spawn(async move {
        waiter_cache
            .wait_or_claim_inflight("s-race", "Arabic", "qwen", "Hello")
            .await
    });

    tokio::task::yield_now().await;
    assert!(
        cache
            .put("s-race", "Arabic", "qwen", "Hello", "Hello", "مرحباً")
            .await
    );
    cache
        .release_inflight("s-race", "Arabic", "qwen", "Hello")
        .await;

    let claim = tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
        .await
        .expect("inflight waiter timed out")
        .expect("waiter task panicked");

    match claim {
        InflightClaim::Cached(val) => assert_eq!(val, "مرحباً"),
        InflightClaim::Leader => panic!("expected Cached, got Leader"),
    }
}

#[test]
fn test_glossary_matching_hashing_and_prompt_rules() {
    use subnova_ai::gemma4_profile::{build_gemma4_system_prompt, build_gemma4_user_prompt};
    use subnova_ai::prompt_builder::{
        build_system_prompt, build_user_prompt, compute_glossary_hash, make_session_dedup_key,
        match_batch_glossary,
    };
    use subnova_ai::translation_queue::default_auto_save_format;
    use subnova_core::{GlossaryEntry, ProviderId, SubtitleCue, TranslationConfig};
    use subnova_subtitles::SubtitleFormat;

    let glossary = vec![
        GlossaryEntry {
            term: "Art".to_string(),
            target: "فن".to_string(),
            is_pinned: false,
            ..Default::default()
        },
        GlossaryEntry {
            term: "Survey Corps".to_string(),
            target: "فيلق الاستطلاع".to_string(),
            plural_term: Some("Scouts".to_string()),
            plural_target: Some("الكشافة".to_string()),
            aliases: vec!["Recon Corps".to_string()],
            forbidden_alternatives: vec!["فرقة الاستكشاف".to_string()],
            ..Default::default()
        },
        GlossaryEntry {
            term: "Mikasa".to_string(),
            target: "ميكاسا".to_string(),
            gender: Some("female".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "PinnedTerm".to_string(),
            target: "مصطلح مثبت".to_string(),
            is_pinned: true,
            ..Default::default()
        },
    ];

    let cues = vec![SubtitleCue {
        id: 1,
        start_ms: 0,
        end_ms: 1500,
        text: "Start running with the Recon Corps!".to_string(),
        speaker: Some("Mikasa".to_string()),
        ..Default::default()
    }];

    let matched = match_batch_glossary(&glossary, &cues, &[], &[]);
    let terms: Vec<&str> = matched.iter().map(|g| g.term.as_str()).collect();
    // "Art" must NOT match "Start"; "Survey Corps" matches via alias, "Mikasa" via speaker, "PinnedTerm" via is_pinned
    assert!(!terms.contains(&"Art"));
    assert!(terms.contains(&"Survey Corps"));
    assert!(terms.contains(&"Mikasa"));
    assert!(terms.contains(&"PinnedTerm"));
    // In-batch matches must precede pinned-only terms so Gemma 4 truncation never drops active terms
    let sc_idx = terms.iter().position(|&t| t == "Survey Corps").unwrap();
    let pin_idx = terms.iter().position(|&t| t == "PinnedTerm").unwrap();
    assert!(sc_idx < pin_idx);

    let cfg = TranslationConfig {
        provider: ProviderId::Openai,
        endpoint_url: None,
        api_key: None,
        model: "gpt-4o-mini".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: StylePreset::ModernStandardArabic,
        custom_system_prompt: None,
        translation_preset: None,
        qa_mode: Default::default(),
        glossary_injection: true,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: true,
        batch_size: 5,
        concurrency: 1,
        temperature: 0.2,
        repeat_penalty: 1.05,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 2,
        context_next_count: 0,
        smooth_pc_mode: None,
        gpu_yield_ms: None,
        local_num_batch: None,
        local_num_ctx: None,
        selected_cue_ids: None,
        custom_instruction: None,
        skip_signs: false,
        skip_songs: true,
        bidi_rlm_anchor: false,
        use_translation_cache: true,
        small_model_mode: None,
        small_model_batch_size: None,
        translategemma_fast_profile: ProfileToggle::Auto,
        gemma4_fast_profile: ProfileToggle::Auto,
        isolated_retry: false,
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };
    let sys = build_system_prompt(&cfg, &glossary, false);
    assert!(sys.contains("ANTI-LITERAL"));
    assert!(sys.contains("Hey"));
    assert!(sys.contains("singular/dual/plural"));
    assert!(sys.contains("zero synonym switching"));

    let up = build_user_prompt(&cfg, &cues, &[], &[], &matched, false);
    assert!(up.contains("فيلق الاستطلاع"));
    assert!(up.contains("FEMALE / مؤنث"));
    assert!(up.contains("فرقة الاستكشاف"));

    let g4_sys = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &glossary, None);
    assert!(g4_sys.contains("العربية الفصحى المعاصرة"));
    assert!(g4_sys.contains("singular/dual/plural"));
    assert!(g4_sys.contains("Hey"));

    let g4_up = build_gemma4_user_prompt("gemma4:e4b", &cues, &[], &matched);
    assert!(g4_up.contains("فيلق الاستطلاع"));
    assert!(g4_up.contains("FEMALE / مؤنث"));

    // Cache key invalidation on glossary change & speaker gender isolation
    let h1 = compute_glossary_hash(&glossary, true);
    let mut glossary_v2 = glossary.clone();
    glossary_v2[1].target = "فيلق الاستكشاف".to_string();
    let h2 = compute_glossary_hash(&glossary_v2, true);
    assert_ne!(h1, h2);

    let k_mikasa = make_session_dedup_key("I will do it.", Some("Mikasa"), &h1);
    let k_eren = make_session_dedup_key("I will do it.", Some("Eren"), &h1);
    let k_v2 = make_session_dedup_key("I will do it.", Some("Mikasa"), &h2);
    assert_ne!(k_mikasa, k_eren);
    assert_ne!(k_mikasa, k_v2);

    assert_eq!(default_auto_save_format(), SubtitleFormat::Ass);
}

#[tokio::test]
async fn test_auto_save_defaults_to_ass_file() {
    use subnova_ai::session_cache::SessionTranslationCache;
    use subnova_ai::translation_queue::TranslationQueueManager;
    use subnova_core::{AppConfig, Project, ProviderId, SecretVault, SubtitleCue, TranslationConfig};
    use subnova_db::Database;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[{\"id\": 1, \"translation\": \"مرحباً\"}]" }
            }]
        })))
        .mount(&mock_server)
        .await;

    let app_dir = tempfile::tempdir().unwrap();
    let src_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&app_dir.path().join("test.sqlite3")).unwrap();
    let app_cfg = AppConfig::for_test(app_dir.path(), None);
    let vault = SecretVault::new(app_dir.path().join("vault.json"));
    let cache = SessionTranslationCache::new(db.clone());
    let mgr = TranslationQueueManager::new(db.clone(), app_cfg, vault, cache);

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
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: true,
        batch_size: 2,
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
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };

    // Case 1: .srt source project still auto-saves as .ara.ass
    let proj_srt = Project {
        id: "p-autosave-srt".to_string(),
        name: "AutoSave SRT".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: Some(src_dir.path().to_string_lossy().to_string()),
        original_filename: Some("ep01.srt".to_string()),
        raw_ass_header: None,
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1500,
            text: "Hello".to_string(),
            ..Default::default()
        }],
        glossary: Vec::new(),
        speaker_map: Default::default(),
    };
    db.save_project(&proj_srt).unwrap();
    let broadcast = std::sync::Arc::new(|_ev: &str, _val: serde_json::Value| {});
    let _ = mgr.start_job(proj_srt, cfg.clone(), broadcast.clone()).await;
    for _ in 0..50 {
        if !mgr.is_session_running("p-autosave-srt").await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let out1 = src_dir.path().join("ep01.ara.ass");
    assert!(out1.exists(), "expected ep01.ara.ass to be auto-saved");
    let content1 = std::fs::read_to_string(&out1).unwrap();
    assert!(content1.contains("[Script Info]") && content1.contains("[V4+ Styles]") && content1.contains("[Events]"));

    // Case 2: .ass source project auto-saves as .ara.ass with Latin font remapped to Cairo
    let ass_header = "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize\nStyle: Default,Volkhov,48".to_string();
    let proj_ass = Project {
        id: "p-autosave-ass".to_string(),
        name: "AutoSave ASS".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: Some(src_dir.path().to_string_lossy().to_string()),
        original_filename: Some("ep02.ass".to_string()),
        raw_ass_header: Some(ass_header),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1500,
            text: "Hello".to_string(),
            ..Default::default()
        }],
        glossary: Vec::new(),
        speaker_map: Default::default(),
    };
    db.save_project(&proj_ass).unwrap();
    let _ = mgr.start_job(proj_ass, cfg, broadcast).await;
    for _ in 0..50 {
        if !mgr.is_session_running("p-autosave-ass").await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let out2 = src_dir.path().join("ep02.ara.ass");
    assert!(out2.exists(), "expected ep02.ara.ass to be auto-saved");
    let content2 = std::fs::read_to_string(&out2).unwrap();
    assert!(content2.contains("Style: Default,Cairo,48"));
}

#[test]
fn test_rolling_continuity_and_tightened_prompt_rules() {
    use subnova_ai::continuity::EpisodeContinuityTracker;
    use subnova_ai::gemma4_profile::{build_gemma4_system_prompt, build_gemma4_user_prompt};
    use subnova_ai::prompt_builder::{build_system_prompt, build_user_prompt, match_batch_glossary};
    use subnova_ai::translategemma_profile::build_static_translategemma_prefix;
    use subnova_core::{GlossaryEntry, ProviderId, SubtitleCue, TranslationConfig};

    // User glossary must always override auto-locked terms and keep pinned entries active
    let user_glossary = vec![
        GlossaryEntry {
            term: "Survey Corps".to_string(),
            target: "فيلق الاستطلاع".to_string(),
            is_pinned: true,
            ..Default::default()
        },
    ];
    let mut tracker = EpisodeContinuityTracker::new(&user_glossary);

    // Observe batch with empty ASS speaker Name
    tracker.observe_batch(&[
        (
            "We protect Wall Maria from the breach!".to_string(),
            "احموا سور ماريا من الثغرة!".to_string(),
        ),
        (
            "They hold Wall Maria today.".to_string(),
            "يصمدون عند سور ماريا اليوم.".to_string(),
        ),
        (
            "we found Mikasa running. She saved him.".to_string(),
            "قابلنا ميكاسا تركض. هي أنقذته.".to_string(),
        ),
        (
            "we saw Mikasa stand ready.".to_string(),
            "وقفت ميكاسا مستعدة.".to_string(),
        ),
    ]);
    // Attempt conflicting lock on user-defined term -> must be ignored
    tracker.observe_locked_term("Survey Corps", "فيلق الكشافة", None);

    let merged = tracker.merge_with_user_glossary(&user_glossary);
    assert_eq!(merged[0].target, "فيلق الاستطلاع");
    assert!(merged.iter().any(|g| g.term == "Wall Maria"));
    let mikasa = merged.iter().find(|g| g.term == "Mikasa").expect("Mikasa locked");
    assert_eq!(mikasa.gender.as_deref(), Some("female"));

    let next_batch = vec![SubtitleCue {
        id: 10,
        start_ms: 5000,
        end_ms: 7000,
        text: "Wall Maria is holding, Mikasa.".to_string(),
        speaker: None,
        ..Default::default()
    }];
    let prev_ctx = vec![
        SubtitleCue { id: 7, text: "Line 7".into(), translated_text: "سطر ٧".into(), ..Default::default() },
        SubtitleCue { id: 8, text: "Line 8".into(), translated_text: "سطر ٨".into(), ..Default::default() },
        SubtitleCue { id: 9, text: "Line 9".into(), translated_text: "سطر ٩".into(), ..Default::default() },
    ];
    let matched = match_batch_glossary(&merged, &next_batch, &prev_ctx, &[]);
    assert!(matched.iter().any(|g| g.term == "Survey Corps"));
    assert!(matched.iter().any(|g| g.term == "Wall Maria"));
    assert!(matched.iter().any(|g| g.term == "Mikasa"));

    // Verify 3-cue continuity window in Gemma 4 and standard small-local user prompts
    let g4_up = build_gemma4_user_prompt("gemma4:e4b", &next_batch, &prev_ctx, &matched);
    assert!(g4_up.contains("Line 7") && g4_up.contains("Line 9"));

    let cfg = TranslationConfig {
        provider: ProviderId::Ollama,
        endpoint_url: None,
        api_key: None,
        model: "qwen2.5:7b".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        custom_system_prompt: None,
        translation_preset: None,
        qa_mode: Default::default(),
        glossary_injection: true,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: true,
        batch_size: 5,
        concurrency: 1,
        temperature: 0.2,
        repeat_penalty: 1.05,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 3,
        context_next_count: 0,
        smooth_pc_mode: None,
        gpu_yield_ms: None,
        local_num_batch: None,
        local_num_ctx: None,
        selected_cue_ids: None,
        custom_instruction: None,
        skip_signs: false,
        skip_songs: true,
        bidi_rlm_anchor: false,
        use_translation_cache: true,
        small_model_mode: None,
        small_model_batch_size: None,
        translategemma_fast_profile: Default::default(),
        gemma4_fast_profile: Default::default(),
        isolated_retry: false,
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    };
    let std_up = build_user_prompt(&cfg, &next_batch, &prev_ctx, &[], &matched, true);
    assert!(std_up.contains("#7 Line 7") && std_up.contains("#9 Line 9"));

    // Tightened rules across all 3 profiles
    let sys_local = build_system_prompt(&cfg, &merged, true);
    let sys_cloud = build_system_prompt(&cfg, &merged, false);
    let g4_edge = build_gemma4_system_prompt("gemma4:e4b", "English", "Arabic", &merged, None);
    let g4_12b = build_gemma4_system_prompt("gemma4:12b", "English", "Arabic", &merged, None);
    let tg_prefix = build_static_translategemma_prefix("English", "Arabic");

    for p in [&sys_local, &sys_cloud, &g4_edge, &g4_12b, &tg_prefix] {
        assert!(!p.contains("موزيس"));
        assert!(!p.contains("هانيس"));
        assert!(!p.contains("All hands"));
        assert!(!p.contains("We're screwed"));
        assert!(p.contains("Hey"));
        assert!(p.contains("We're in trouble"));
    }
    for p in [&g4_edge, &g4_12b, &tg_prefix] {
        assert!(p.contains("العربية الفصحى المعاصرة"));
    }
}

#[test]
fn test_batch2c_overlap_shift_multiline_speaker_and_verifier_cache() {
    use subnova_ai::gemma4_profile::build_gemma4_user_prompt;

    let expected = [2i64, 3, 4];

    // 1. expected_ids = [2, 3, 4] with 1-based [1, 2, 3] output -> zero shift, zero overwrite
    let json_one_based = r#"[
        {"id": 1, "translation": "السطر الأول"},
        {"id": 2, "translation": "السطر الثاني"},
        {"id": 3, "translation": "السطر الثالث"}
    ]"#;
    let map_jr = repair_and_parse_translations(json_one_based, &expected);
    assert_eq!(map_jr.len(), 3);
    assert_eq!(map_jr.get(&2).map(String::as_str), Some("السطر الأول"));
    assert_eq!(map_jr.get(&3).map(String::as_str), Some("السطر الثاني"));
    assert_eq!(map_jr.get(&4).map(String::as_str), Some("السطر الثالث"));

    let numbered_one_based = "[1] السطر الأول\n[2] السطر الثاني\n[3] السطر الثالث";
    let map_tg = parse_translategemma_response(numbered_one_based, &expected).unwrap();
    assert_eq!(map_tg.len(), 3);
    assert_eq!(map_tg.get(&2).map(String::as_str), Some("السطر الأول"));
    assert_eq!(map_tg.get(&3).map(String::as_str), Some("السطر الثاني"));
    assert_eq!(map_tg.get(&4).map(String::as_str), Some("السطر الثالث"));

    let map_g4 = parse_gemma4_numbered_response(numbered_one_based, &expected);
    assert_eq!(map_g4.len(), 3);
    assert_eq!(map_g4.get(&2).map(String::as_str), Some("السطر الأول"));
    assert_eq!(map_g4.get(&3).map(String::as_str), Some("السطر الثاني"));
    assert_eq!(map_g4.get(&4).map(String::as_str), Some("السطر الثالث"));

    // 2. expected_ids = [2, 3, 4] with partial exact [2, 3] output -> [2]->2, [3]->3 (NOT shifted to 3, 4)
    let json_partial_exact = r#"[
        {"id": 2, "translation": "ترجمة الثاني"},
        {"id": 3, "translation": "ترجمة الثالث"}
    ]"#;
    let map_jr_p = repair_and_parse_translations(json_partial_exact, &expected);
    assert_eq!(map_jr_p.len(), 2);
    assert_eq!(map_jr_p.get(&2).map(String::as_str), Some("ترجمة الثاني"));
    assert_eq!(map_jr_p.get(&3).map(String::as_str), Some("ترجمة الثالث"));
    assert!(!map_jr_p.contains_key(&4));

    let numbered_partial_exact = "[2] ترجمة الثاني\n[3] ترجمة الثالث";
    let map_tg_p = parse_translategemma_response(numbered_partial_exact, &expected).unwrap();
    assert_eq!(map_tg_p.len(), 2);
    assert_eq!(map_tg_p.get(&2).map(String::as_str), Some("ترجمة الثاني"));
    assert_eq!(map_tg_p.get(&3).map(String::as_str), Some("ترجمة الثالث"));
    assert!(!map_tg_p.contains_key(&4));

    let map_g4_p = parse_gemma4_numbered_response(numbered_partial_exact, &expected);
    assert_eq!(map_g4_p.len(), 2);
    assert_eq!(map_g4_p.get(&2).map(String::as_str), Some("ترجمة الثاني"));
    assert_eq!(map_g4_p.get(&3).map(String::as_str), Some("ترجمة الثالث"));
    assert!(!map_g4_p.contains_key(&4));

    // Partial 1-based [1, 3] for [2, 3, 4] -> maps 1->2, 3->4 without mixing exact-ID
    let json_partial_one_based = r#"[
        {"id": 1, "translation": "أول"},
        {"id": 3, "translation": "ثالث"}
    ]"#;
    let map_jr_p1 = repair_and_parse_translations(json_partial_one_based, &expected);
    assert_eq!(map_jr_p1.len(), 2);
    assert_eq!(map_jr_p1.get(&2).map(String::as_str), Some("أول"));
    assert_eq!(map_jr_p1.get(&4).map(String::as_str), Some("ثالث"));

    // 3. Multiline cues & speaker handling in profiles + Stage 5 continuation lines
    let cues = vec![
        SubtitleCue {
            id: 2,
            text: "First line\nSecond line".to_string(),
            speaker: Some("Eren".to_string()),
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            text: "Ready now".to_string(),
            speaker: None,
            ..Default::default()
        },
    ];
    let tg_prompt = build_translategemma_user_prompt("English", "Arabic", &cues, &[]);
    assert!(tg_prompt.contains("[2] speaker=Eren"));
    assert!(tg_prompt.contains("[2] First line \\N Second line"));
    assert!(!tg_prompt.contains("[2] Eren:"));
    assert!(tg_prompt.contains("[3] Ready now"));

    for g4_model in ["gemma4:e4b", "gemma4:26b"] {
        let g4_prompt = build_gemma4_user_prompt(g4_model, &cues, &[], &[]);
        assert!(g4_prompt.contains("[1] speaker=Eren"));
        assert!(g4_prompt.contains("[1] First line \\N Second line"));
        assert!(!g4_prompt.contains("[1] Eren:"));
        assert!(g4_prompt.contains("[2] Ready now"));
    }

    let multiline_resp = "[2] سطر أول\nسطر ثانٍ\n[3] جاهز الآن";
    let tg_ml = parse_translategemma_response(multiline_resp, &[2, 3]).unwrap();
    assert_eq!(tg_ml.get(&2).map(String::as_str), Some("سطر أول\nسطر ثانٍ"));
    assert_eq!(tg_ml.get(&3).map(String::as_str), Some("جاهز الآن"));

    let jr_ml = repair_and_parse_translations(multiline_resp, &[2, 3]);
    assert_eq!(jr_ml.get(&2).map(String::as_str), Some("سطر أول\nسطر ثانٍ"));
    assert_eq!(jr_ml.get(&3).map(String::as_str), Some("جاهز الآن"));

    // 4. Precompiled verifier forbidden-term proclitic matching (repeated calls exercise cache)
    let glossary = vec![GlossaryEntry {
        term: "Titan".to_string(),
        target: "عملاق".to_string(),
        gender: None,
        forbidden_alternatives: vec!["جبار".to_string()],
        ..Default::default()
    }];
    for sample in [
        "رأيت الجبار",
        "والجبار يقترب",
        "بالجبار القوي",
        "للجبار هيبة",
        "وجبار كبير",
    ] {
        assert_eq!(
            detect_untranslated_reason("I saw the Titan", sample, "Arabic", &glossary),
            Some(UntranslatedReason::ForbiddenGlossaryTerm),
            "expected forbidden match for: {sample}"
        );
    }
    assert_eq!(
        detect_untranslated_reason("I saw the Titan", "رأيت العملاق", "Arabic", &glossary),
        None
    );
}

#[test]
fn test_compact_series_bible_prompt_budget_and_tag_verification() {
    use subnova_ai::continuity::build_compact_series_bible_context;
    use subnova_ai::verifier::verify_series_bible_and_tags;
    use subnova_core::{CharacterCard, SeriesBible, SubtitleCue};
    use subnova_subtitles::tag_guardian::protect_ass_tags;

    let mut chars = Vec::new();
    for i in 0..40 {
        chars.push(CharacterCard {
            id: format!("c-{i}"),
            bible_id: "sb-1".to_string(),
            name: format!("Hero{i}"),
            arabic_name: format!("بطل{i}"),
            aliases: vec![],
            gender: if i % 2 == 0 { "female" } else { "male" }.to_string(),
            pronoun_lock: "هي/هو".to_string(),
            speech_register: "formal".to_string(),
            addressing_notes: "رسمي".to_string(),
            relationship_notes: String::new(),
            is_locked: i < 10,
            created_at: 1.0,
            updated_at: 1.0,
        });
    }
    chars.push(CharacterCard {
        id: "c-elena".to_string(),
        bible_id: "sb-1".to_string(),
        name: "Elena".to_string(),
        arabic_name: "إيلينا".to_string(),
        aliases: vec!["Captain Elena".to_string()],
        gender: "female".to_string(),
        pronoun_lock: "هي/تاء التأنيث".to_string(),
        speech_register: "military".to_string(),
        addressing_notes: "القائدة".to_string(),
        relationship_notes: String::new(),
        is_locked: true,
        created_at: 1.0,
        updated_at: 1.0,
    });

    let bible = SeriesBible {
        id: "sb-1".to_string(),
        title: "Test Show".to_string(),
        arabic_title: "عرض".to_string(),
        description: String::new(),
        world_notes: "Keep military terms formal.".to_string(),
        default_formality: "formal".to_string(),
        characters: chars,
        created_at: 1.0,
        updated_at: 1.0,
    };

    let cues = vec![SubtitleCue {
        id: 1,
        text: "Captain Elena, I am ready.".to_string(),
        speaker: Some("Elena".to_string()),
        ..Default::default()
    }];

    // Strictly bounded under 450 chars yet prioritizes matched locked character Elena first.
    let ctx = build_compact_series_bible_context(&bible, &cues, 450);
    assert!(ctx.len() <= 450, "prompt context exceeded budget: {}", ctx.len());
    assert!(ctx.contains("Elena -> إيلينا"));

    // Verify gender mismatch detection + TagGuardian restoration together.
    let src = r"{\an8}Elena: I am sure about this.";
    let protected = protect_ass_tags(src);
    let (_repaired, report, warnings) =
        verify_series_bible_and_tags(src, "أنا متأكد من ذلك.", Some(&bible), &protected);
    assert!(report.is_lossless);
    assert!(warnings.iter().any(|w| w.contains("gender_lock_mismatch:Elena")));
}
