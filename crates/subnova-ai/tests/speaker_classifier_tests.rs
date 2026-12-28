use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::future::Future;
use std::pin::Pin;
use subnova_ai::speaker_classifier::{
    build_classifier_system_prompt, build_classifier_user_prompt, build_context_slices,
    clamp_chunk_size, is_diarization_speaker_tag, select_eligible_cue_indices,
    validate_and_parse_chunk_response, ChunkClassificationUpdate, SpeakerClassifierEngine,
};
use subnova_ai::AiError;
use subnova_core::{
    CharacterCard, CueReviewStatus, EmbeddedAiRuntime, EmbeddedEndpoint, EmbeddedEngineStatus,
    GenderLabel, GlossaryEntry, LabelSource, Project, ProviderId, SecretVault, SeriesBible,
    SpeakerClassifyModelOverride, SpeakerClassifyStartRequest, SubtitleCue, TranslationConfig,
    WhisperGpuLease,
};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

fn make_cue(id: i64, text: &str, speaker: Option<&str>) -> SubtitleCue {
    SubtitleCue {
        id,
        start_ms: id * 1000,
        end_ms: id * 1000 + 800,
        text: text.to_string(),
        translated_text: format!("tr-{id}"),
        speaker: speaker.map(str::to_string),
        raw_tags: "{\\an2}".to_string(),
        ..Default::default()
    }
}

fn make_project(cues: Vec<SubtitleCue>) -> Project {
    Project {
        id: "proj-1".to_string(),
        name: "Test Project".to_string(),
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
        style_preset: "modern_standard_arabic".to_string(),
        created_at: 0.0,
        updated_at: 0.0,
        cues,
        glossary: Vec::new(),
        speaker_map: HashMap::new(),
    }
}

fn make_config(provider: ProviderId, endpoint: String) -> TranslationConfig {
    TranslationConfig {
        provider,
        endpoint_url: Some(endpoint),
        api_key: None,
        model: "test-model".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: Default::default(),
        custom_system_prompt: None,
        translation_preset: None,
        qa_mode: Default::default(),
        glossary_injection: true,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: false,
        batch_size: 6,
        concurrency: 1,
        temperature: 0.1,
        repeat_penalty: 1.05,
        top_p: 0.9,
        min_p: 0.05,
        context_prev_count: 4,
        context_next_count: 1,
        smooth_pc_mode: None,
        gpu_yield_ms: Some(0),
        local_num_batch: None,
        local_num_ctx: None,
        selected_cue_ids: None,
        custom_instruction: None,
        skip_signs: true,
        skip_songs: true,
        bidi_rlm_anchor: true,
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
    }
}

fn make_bible_with_narrator() -> SeriesBible {
    SeriesBible {
        id: "bible-1".to_string(),
        title: "Test Show".to_string(),
        arabic_title: "عرض تجريبي".to_string(),
        description: String::new(),
        world_notes: String::new(),
        default_formality: "casual".to_string(),
        characters: vec![
            CharacterCard {
                id: "c1".to_string(),
                bible_id: "bible-1".to_string(),
                name: "Narrator".to_string(),
                arabic_name: "الراوي".to_string(),
                aliases: vec!["Storyteller".to_string()],
                gender: "male".to_string(),
                pronoun_lock: "هو".to_string(),
                speech_register: "formal".to_string(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: true,
                created_at: 0.0,
                updated_at: 0.0,
            },
            CharacterCard {
                id: "c2".to_string(),
                bible_id: "bible-1".to_string(),
                name: "Hana".to_string(),
                arabic_name: "هانا".to_string(),
                aliases: vec!["Captain Hana".to_string()],
                gender: "female".to_string(),
                pronoun_lock: "هي".to_string(),
                speech_register: "casual".to_string(),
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

fn make_test_vault() -> (tempfile::TempDir, SecretVault) {
    let dir = tempfile::tempdir().expect("tempdir");
    let vault = SecretVault::new(dir.path().join("vault.json"));
    (dir, vault)
}

struct MockEmbeddedRuntime {
    base_url: String,
    start_count: AtomicUsize,
    stop_count: AtomicUsize,
    is_generating: AtomicBool,
}

impl MockEmbeddedRuntime {
    fn new(base_url: String) -> Self {
        Self {
            base_url,
            start_count: AtomicUsize::new(0),
            stop_count: AtomicUsize::new(0),
            is_generating: AtomicBool::new(false),
        }
    }
}

impl EmbeddedAiRuntime for MockEmbeddedRuntime {
    fn ensure_running<'a>(
        &'a self,
        model_id: Option<String>,
    ) -> Pin<Box<dyn Future<Output = Result<EmbeddedEndpoint, String>> + Send + 'a>> {
        let endpoint = EmbeddedEndpoint {
            base_url: self.base_url.clone(),
            api_key: String::new(),
            model_id: model_id.unwrap_or_default(),
        };
        Box::pin(async move { Ok(endpoint) })
    }

    fn acquire_whisper_gpu_lease<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<WhisperGpuLease, String>> + Send + 'a>> {
        Box::pin(async { Ok(WhisperGpuLease::noop()) })
    }

    fn status_snapshot<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = EmbeddedEngineStatus> + Send + 'a>> {
        Box::pin(async { EmbeddedEngineStatus::default() })
    }

    fn shutdown<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }

    fn set_generating(&self, _model: Option<&str>, is_generating: bool) {
        self.is_generating.store(is_generating, Ordering::SeqCst);
        if is_generating {
            self.start_count.fetch_add(1, Ordering::SeqCst);
        } else {
            self.stop_count.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[test]
fn diarization_tag_and_chunk_size_helpers() {
    assert!(is_diarization_speaker_tag("SPEAKER_00"));
    assert!(is_diarization_speaker_tag("speaker_12"));
    assert!(is_diarization_speaker_tag("  Speaker_3 "));
    assert!(!is_diarization_speaker_tag("SPEAKER_"));
    assert!(!is_diarization_speaker_tag("SPEAKER_AB"));
    assert!(!is_diarization_speaker_tag("Alice"));
    assert!(!is_diarization_speaker_tag("سارة"));
    assert!(!is_diarization_speaker_tag("المتحدث_01"));

    assert_eq!(clamp_chunk_size(None), 30);
    assert_eq!(clamp_chunk_size(Some(5)), 15);
    assert_eq!(clamp_chunk_size(Some(22)), 22);
    assert_eq!(clamp_chunk_size(Some(999)), 40);
}

#[test]
fn validate_and_parse_enforces_confidence_placeholders_and_bible_allowance() {
    let bible = make_bible_with_narrator();
    let req = SpeakerClassifyStartRequest::default();
    let mut speaker_map = HashMap::new();
    speaker_map.insert("SPEAKER_01".to_string(), "Ren".to_string());

    let cues = vec![
        make_cue(1, "Low confidence line", None),
        make_cue(2, "Placeholder speaker and invalid gender", None),
        make_cue(3, "Bible allows Narrator", None),
        make_cue(4, "ASS speaker preserved", Some("Mina")),
        make_cue(5, "Mapped diarization speaker", Some("SPEAKER_01")),
    ];

    let raw = r#"<|channel>thought
Let me carefully analyze each speaker.
<channel|>
```json
{
  "labels": [
    {"id": 1, "s": "Alice", "sg": "female", "a": "Bob", "ag": "male", "c": 0.64},
    {"id": 2, "s": "Man", "sg": "nonbinary_invalid", "a": "SPEAKER_99", "ag": "bogus", "c": 0.90},
    {"id": 3, "s": "Narrator", "sg": "male", "a": "Hana", "ag": "female", "c": 0.95},
    {"id": 4, "s": "OtherName", "sg": "female", "a": "Woman", "ag": "female", "c": 0.88},
    {"id": 5, "s": "Guessed", "sg": "male", "a": "Hana", "ag": "female", "c": 0.91},
    {"id": 5, "s": "Duplicate", "sg": "female", "a": "", "ag": "unknown", "c": 0.99},
    {"id": 999, "s": "OutOfChunk", "sg": "male", "a": "", "ag": "unknown", "c": 0.99},
  ],
}
```"#;

    let patches = validate_and_parse_chunk_response(raw, &cues, &speaker_map, Some(&bible), &req)
        .expect("valid parse");

    assert_eq!(patches.len(), 5, "duplicates and out-of-chunk IDs rejected");

    // Cue 1: below 0.65 => Unknown, speaker cleared, addressee cleared
    let p1 = &patches[0];
    assert_eq!(p1.cue_id, 1);
    assert_eq!(p1.classified_speaker, Some(None));
    assert_eq!(p1.speaker_gender, Some(Some(GenderLabel::Unknown)));
    assert_eq!(p1.addressee, Some(None));
    assert_eq!(p1.addressee_gender, Some(Some(GenderLabel::Unknown)));
    assert_eq!(p1.label_source, Some(Some(LabelSource::AiPrepass)));

    // Cue 2: generic placeholder "Man" and raw tag "SPEAKER_99" stripped, invalid genders => Unknown
    let p2 = &patches[1];
    assert_eq!(p2.cue_id, 2);
    assert_eq!(p2.classified_speaker, Some(None));
    assert_eq!(p2.speaker_gender, Some(Some(GenderLabel::Unknown)));
    assert_eq!(p2.addressee, Some(None));
    assert_eq!(p2.addressee_gender, Some(Some(GenderLabel::Unknown)));

    // Cue 3: "Narrator" IS in SeriesBible so it is kept
    let p3 = &patches[2];
    assert_eq!(p3.cue_id, 3);
    assert_eq!(p3.classified_speaker, Some(Some("Narrator".to_string())));
    assert_eq!(p3.speaker_gender, Some(Some(GenderLabel::Male)));
    assert_eq!(p3.addressee, Some(Some("Hana".to_string())));
    assert_eq!(p3.addressee_gender, Some(Some(GenderLabel::Female)));

    // Cue 4: non-diarization ASS Name "Mina" preserved (overwrite_existing = false), generic addressee "Woman" stripped
    let p4 = &patches[3];
    assert_eq!(p4.cue_id, 4);
    assert_eq!(p4.classified_speaker, Some(Some("Mina".to_string())));
    assert_eq!(p4.speaker_gender, Some(Some(GenderLabel::Female)));
    assert_eq!(p4.addressee, Some(None));
    assert_eq!(p4.addressee_gender, Some(Some(GenderLabel::Female)));

    // Cue 5: mapped diarization speaker "Ren" seeded
    let p5 = &patches[4];
    assert_eq!(p5.cue_id, 5);
    assert_eq!(p5.classified_speaker, Some(Some("Ren".to_string())));
    assert_eq!(p5.speaker_gender, Some(Some(GenderLabel::Male)));
    assert_eq!(p5.addressee, Some(Some("Hana".to_string())));
}

#[test]
fn select_eligible_respects_locked_manual_songs_signs_and_vectors() {
    let mut locked = make_cue(1, "Locked dialogue", None);
    locked.review_status = CueReviewStatus::Locked;

    let mut manual = make_cue(2, "Manual dialogue", None);
    manual.label_source = Some(LabelSource::Manual);

    let mut song = make_cue(3, "La la la", None);
    song.style = Some("OP".to_string());

    let mut sign = make_cue(4, "Episode Title", None);
    sign.style = Some("Sign".to_string());

    let vector = make_cue(5, "{\\p1}m 0 0 l 100 0 100 100{\\p0}", None);
    let empty_tags = make_cue(6, "{\\an8}", None);
    let normal = make_cue(7, "Hello there!", None);

    let cues = vec![locked, manual, song, sign, vector, empty_tags, normal];

    let req_default = SpeakerClassifyStartRequest::default();
    let (elig, skipped_locked) = select_eligible_cue_indices(&cues, &req_default);
    assert_eq!(skipped_locked, 1);
    assert_eq!(elig, vec![6]);

    let req_overwrite_manual = SpeakerClassifyStartRequest {
        overwrite_manual: true,
        ..Default::default()
    };
    let (elig2, skipped_locked2) = select_eligible_cue_indices(&cues, &req_overwrite_manual);
    assert_eq!(skipped_locked2, 1);
    assert_eq!(elig2, vec![1, 6]);
}

#[test]
fn system_prompt_is_static_and_includes_bible_and_glossary() {
    let bible = make_bible_with_narrator();
    let glossary = vec![GlossaryEntry {
        term: "Kaito".to_string(),
        target: "كايتو".to_string(),
        gender: Some("male".to_string()),
        category: Some("character".to_string()),
        ..Default::default()
    }];
    let p1 = build_classifier_system_prompt(Some(&bible), &glossary);
    let p2 = build_classifier_system_prompt(Some(&bible), &glossary);
    assert_eq!(p1, p2);
    assert!(p1.contains("Hana"));
    assert!(p1.contains("Kaito"));
    assert!(p1.contains("{\"labels\":["));

    let empty_prev: Vec<SubtitleCue> = Vec::new();
    let user = build_classifier_user_prompt(&[make_cue(10, "Hi!", Some("Hana"))], &empty_prev, &[], &HashMap::new());
    assert!(user.contains("[10] (Hana) Hi!"));
}

#[tokio::test]
async fn sequential_chunks_propagate_context_and_keep_system_prompt_identical() {
    let server = MockServer::start().await;
    let call_idx = Arc::new(AtomicUsize::new(0));
    let call_idx_resp = Arc::clone(&call_idx);

    struct ChunkResponder {
        idx: Arc<AtomicUsize>,
    }
    impl Respond for ChunkResponder {
        fn respond(&self, _req: &Request) -> ResponseTemplate {
            let n = self.idx.fetch_add(1, Ordering::SeqCst);
            let start = if n == 0 { 1 } else { 16 };
            let end = if n == 0 { 15 } else { 20 };
            let labels: Vec<serde_json::Value> = (start..=end)
                .map(|id| {
                    serde_json::json!({
                        "id": id,
                        "s": if n == 0 { "Hana" } else { "Ren" },
                        "sg": if n == 0 { "female" } else { "male" },
                        "a": "Kaito",
                        "ag": "male",
                        "c": 0.92
                    })
                })
                .collect();
            let body = serde_json::json!({ "labels": labels }).to_string();
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": body },
                    "finish_reason": "stop"
                }]
            }))
        }
    }

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ChunkResponder { idx: call_idx_resp })
        .expect(2)
        .mount(&server)
        .await;

    let (_dir, vault) = make_test_vault();
    let embedded_rt = Arc::new(MockEmbeddedRuntime::new(format!("{}/v1", server.uri())));
    let engine = SpeakerClassifierEngine::new(vault).with_embedded_ai(embedded_rt.clone());

    let cues: Vec<SubtitleCue> = (1..=20)
        .map(|i| make_cue(i, &format!("Line {i}"), None))
        .collect();
    let original_cues = cues.clone();
    let project = make_project(cues);
    let bible = make_bible_with_narrator();
    let config = make_config(ProviderId::Embedded, format!("{}/v1", server.uri()));
    let req = SpeakerClassifyStartRequest {
        chunk_size: Some(15),
        ..Default::default()
    };

    let mut updates: Vec<ChunkClassificationUpdate> = Vec::new();
    let summary = engine
        .classify_project(
            &project,
            Some(&bible),
            &req,
            &config,
            CancellationToken::new(),
            |u| {
                updates.push(u);
                async { Ok(()) }
            },
        )
        .await
        .expect("classify ok");

    assert_eq!(summary.total_chunks, 2);
    assert_eq!(summary.eligible_cues, 20);
    assert_eq!(summary.classified_cues, 20);
    assert_eq!(updates.len(), 2);

    // Embedded GeneratingGuard fired once per chunk and reset to false after each.
    assert_eq!(embedded_rt.start_count.load(Ordering::SeqCst), 2);
    assert_eq!(embedded_rt.stop_count.load(Ordering::SeqCst), 2);
    assert!(!embedded_rt.is_generating.load(Ordering::SeqCst));

    let received = server.received_requests().await.expect("requests");
    assert_eq!(received.len(), 2);

    let b1: serde_json::Value = serde_json::from_slice(&received[0].body).expect("json 1");
    let b2: serde_json::Value = serde_json::from_slice(&received[1].body).expect("json 2");

    // Ensure response_format json_schema for subtitle_translations was NOT attached.
    assert!(b1.get("response_format").is_none());

    // System prompt must be byte-identical across chunks for KV cache reuse.
    assert_eq!(b1["messages"][0]["content"], b2["messages"][0]["content"]);

    // Chunk 2 user prompt must include resolved chunk 1 labels in previous context.
    let user2 = b2["messages"][1]["content"].as_str().expect("user2");
    assert!(user2.contains("[Previous Context - Read Only]"));
    assert!(user2.contains("[15] Hana (female) -> Kaito (male)"));

    // Read-only guarantee: project cues completely untouched.
    for (orig, cur) in original_cues.iter().zip(project.cues.iter()) {
        assert_eq!(orig.speaker, cur.speaker);
        assert_eq!(orig.text, cur.text);
        assert_eq!(orig.raw_tags, cur.raw_tags);
        assert_eq!(orig.translated_text, cur.translated_text);
    }
}

#[tokio::test]
async fn bisection_recovers_on_malformed_json_and_context_overflow() {
    // Case 1: malformed JSON on 16-cue chunk -> bisects into two 8-cue chunks and recovers
    let server = MockServer::start().await;
    let call_idx = Arc::new(AtomicUsize::new(0));

    struct BisectResponder {
        idx: Arc<AtomicUsize>,
    }
    impl Respond for BisectResponder {
        fn respond(&self, _req: &Request) -> ResponseTemplate {
            let n = self.idx.fetch_add(1, Ordering::SeqCst);
            let content = match n {
                0 => "not valid json at all".to_string(),
                1 => {
                    let labels: Vec<serde_json::Value> = (1..=8)
                        .map(|id| serde_json::json!({"id": id, "s": "Hana", "sg": "female", "c": 0.9}))
                        .collect();
                    serde_json::json!({ "labels": labels }).to_string()
                }
                _ => {
                    let labels: Vec<serde_json::Value> = (9..=16)
                        .map(|id| serde_json::json!({"id": id, "s": "Ren", "sg": "male", "c": 0.9}))
                        .collect();
                    serde_json::json!({ "labels": labels }).to_string()
                }
            };
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": content },
                    "finish_reason": "stop"
                }]
            }))
        }
    }

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(BisectResponder { idx: call_idx })
        .expect(3)
        .mount(&server)
        .await;

    let (_dir, vault) = make_test_vault();
    let engine = SpeakerClassifierEngine::new(vault);
    let cues: Vec<SubtitleCue> = (1..=16).map(|i| make_cue(i, &format!("Line {i}"), None)).collect();
    let project = make_project(cues);
    let config = make_config(ProviderId::Llamacpp, format!("{}/v1", server.uri()));
    let req = SpeakerClassifyStartRequest {
        chunk_size: Some(16),
        ..Default::default()
    };

    let mut updates = Vec::new();
    let summary = engine
        .classify_project(&project, None, &req, &config, CancellationToken::new(), |u| {
            updates.push(u);
            async { Ok(()) }
        })
        .await
        .expect("bisect recovery ok");

    assert_eq!(summary.classified_cues, 16);
    assert_eq!(updates[0].patches.len(), 16);
    assert_eq!(
        updates[0].patches[0].classified_speaker,
        Some(Some("Hana".to_string()))
    );
    assert_eq!(
        updates[0].patches[15].classified_speaker,
        Some(Some("Ren".to_string()))
    );

    // Case 2: context overflow on < 16-cue chunk -> marks Unknown fallback with ASS speaker preserved
    let server2 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(400).set_body_string("exceeds the available context size"),
        )
        .expect(1)
        .mount(&server2)
        .await;

    let cues2 = vec![
        make_cue(1, "Hello", Some("Mina")),
        make_cue(2, "World", None),
    ];
    let project2 = make_project(cues2);
    let config2 = make_config(ProviderId::Llamacpp, format!("{}/v1", server2.uri()));

    let mut updates2 = Vec::new();
    let summary2 = engine
        .classify_project(
            &project2,
            None,
            &SpeakerClassifyStartRequest::default(),
            &config2,
            CancellationToken::new(),
            |u| {
                updates2.push(u);
                async { Ok(()) }
            },
        )
        .await
        .expect("fallback ok");

    assert_eq!(summary2.classified_cues, 2);
    assert_eq!(
        updates2[0].patches[0].classified_speaker,
        Some(Some("Mina".to_string()))
    );
    assert_eq!(
        updates2[0].patches[0].speaker_gender,
        Some(Some(GenderLabel::Unknown))
    );
    assert_eq!(updates2[0].patches[0].label_confidence, Some(Some(0.0)));
    assert_eq!(updates2[0].patches[1].classified_speaker, Some(None));
}

#[tokio::test]
async fn cooperative_cancellation_stops_before_chunk_2() {
    let server = MockServer::start().await;
    let labels: Vec<serde_json::Value> = (1..=15)
        .map(|id| serde_json::json!({"id": id, "s": "Hana", "sg": "female", "c": 0.9}))
        .collect();
    let body = serde_json::json!({ "labels": labels }).to_string();

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": body },
                "finish_reason": "stop"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let (_dir, vault) = make_test_vault();
    let engine = SpeakerClassifierEngine::new(vault);
    let cues: Vec<SubtitleCue> = (1..=30).map(|i| make_cue(i, &format!("Line {i}"), None)).collect();
    let project = make_project(cues);
    let config = make_config(ProviderId::Llamacpp, format!("{}/v1", server.uri()));
    let req = SpeakerClassifyStartRequest {
        chunk_size: Some(15),
        model_override: Some(SpeakerClassifyModelOverride {
            provider: Some(ProviderId::Llamacpp),
            endpoint_url: Some(format!("{}/v1", server.uri())),
            model: Some("override-model".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    };

    let cancel = CancellationToken::new();
    let cancel_in_cb = cancel.clone();
    let mut chunks_seen = 0usize;

    let res = engine
        .classify_project(&project, None, &req, &config, cancel, |_u| {
            chunks_seen += 1;
            cancel_in_cb.cancel();
            async { Ok(()) }
        })
        .await;

    assert!(matches!(res, Err(AiError::Cancelled)));
    assert_eq!(chunks_seen, 1);
}

#[test]
fn select_eligible_respects_overwrite_existing_for_ai_prepass() {
    let mut ai_cue = make_cue(1, "Already classified by AI", None);
    ai_cue.label_source = Some(LabelSource::AiPrepass);

    let mut manual_cue = make_cue(2, "Manually classified", None);
    manual_cue.label_source = Some(LabelSource::Manual);

    let unclassified = make_cue(3, "Fresh cue", None);
    let cues = vec![ai_cue, manual_cue, unclassified];

    let req_skip_existing = SpeakerClassifyStartRequest {
        overwrite_existing: false,
        overwrite_manual: false,
        ..Default::default()
    };
    let (elig_skip, _) = select_eligible_cue_indices(&cues, &req_skip_existing);
    assert_eq!(elig_skip, vec![2]);

    let req_overwrite_existing = SpeakerClassifyStartRequest {
        overwrite_existing: true,
        overwrite_manual: false,
        ..Default::default()
    };
    let (elig_over, _) = select_eligible_cue_indices(&cues, &req_overwrite_existing);
    assert_eq!(elig_over, vec![0, 2]);
}

#[test]
fn system_prompt_filters_forbidden_and_invalid_gender_glossary_entries() {
    let glossary = vec![
        GlossaryEntry {
            term: "BadCatEn".to_string(),
            target: "سيء".to_string(),
            category: Some(" Forbidden ".to_string()),
            gender: Some("male".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "BadCatAr".to_string(),
            target: "سيء".to_string(),
            category: Some("ممنوع".to_string()),
            gender: Some("female".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "BadGenEn".to_string(),
            target: "سيء".to_string(),
            category: Some("character".to_string()),
            gender: Some("forbidden".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "BadGenAr".to_string(),
            target: "سيء".to_string(),
            category: Some("character".to_string()),
            gender: Some(" ممنوع ".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "InvalidGenderTerm".to_string(),
            target: "غير صالح".to_string(),
            gender: Some("place".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "ValidMale".to_string(),
            target: "ذكر".to_string(),
            gender: Some("male".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "ValidFemale".to_string(),
            target: "أنثى".to_string(),
            gender: Some("Female".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "ValidPlural".to_string(),
            target: "جمع".to_string(),
            gender: Some("plural".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "ValidNeutral".to_string(),
            target: "محايد".to_string(),
            gender: Some("neutral".to_string()),
            ..Default::default()
        },
        GlossaryEntry {
            term: "CharWithBadGender".to_string(),
            target: "شخصية".to_string(),
            category: Some("character".to_string()),
            gender: Some("bogus".to_string()),
            ..Default::default()
        },
    ];

    let prompt = build_classifier_system_prompt(None, &glossary);
    assert!(!prompt.contains("BadCatEn"));
    assert!(!prompt.contains("BadCatAr"));
    assert!(!prompt.contains("BadGenEn"));
    assert!(!prompt.contains("BadGenAr"));
    assert!(!prompt.contains("InvalidGenderTerm"));
    assert!(prompt.contains("ValidMale = ذكر | gender=male"));
    assert!(prompt.contains("ValidFemale = أنثى | gender=Female"));
    assert!(prompt.contains("ValidPlural = جمع | gender=plural"));
    assert!(prompt.contains("ValidNeutral = محايد | gender=neutral"));
    assert!(prompt.contains("CharWithBadGender = شخصية"));
    assert!(!prompt.contains("gender=bogus"));
}

#[test]
fn select_eligible_and_context_slices_exclude_op_ed_and_karaoke() {
    let make_styled = |id: i64, style: &str, text: &str| {
        let mut c = make_cue(id, text, None);
        c.style = Some(style.to_string());
        c
    };

    let cues = vec![
        make_styled(1, "Default", "Earlier real line"),
        make_styled(2, "OP_Rom", "Opening romaji lyric"),
        make_styled(3, "OP_Eng", "Opening eng lyric"),
        make_styled(4, "OP1", "Opening one lyric"),
        make_styled(5, "Opening", "Opening lyric"),
        make_styled(6, "Default", r"{\k40}Karaoke lower k"),
        make_styled(7, "Default", r"{\K40}Karaoke upper K"),
        make_styled(8, "Default", r"{\kf30}Karaoke kf"),
        make_styled(9, "Default", r"{\ko30}Karaoke ko"),
        make_styled(10, "Default", "Target dialogue line"),
        make_styled(11, "ED_Rom", "Ending romaji lyric"),
        make_styled(12, "ED_Eng", "Ending eng lyric"),
        make_styled(13, "ED_Eng2", "Ending eng2 lyric"),
        make_styled(14, "ED2_Eng", "Ending two eng lyric"),
        make_styled(15, "Ending", "Ending lyric"),
        make_styled(16, "Default", "Later real line"),
    ];

    let req = SpeakerClassifyStartRequest {
        skip_songs: true,
        skip_signs: true,
        ..Default::default()
    };

    let (eligible, _) = select_eligible_cue_indices(&cues, &req);
    assert_eq!(eligible, vec![0, 9, 15]);

    let (chunk, prev_ctx, next_ctx) = build_context_slices(&cues, &[9], &req);
    assert_eq!(chunk.iter().map(|c| c.id).collect::<Vec<_>>(), vec![10]);
    assert_eq!(prev_ctx.iter().map(|c| c.id).collect::<Vec<_>>(), vec![1]);
    assert_eq!(next_ctx.iter().map(|c| c.id).collect::<Vec<_>>(), vec![16]);
}

#[tokio::test]
async fn classify_project_excludes_op_ed_from_targets_and_context_prompt() {
    let mock_server = MockServer::start().await;
    let captured_bodies = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let captured_clone = Arc::clone(&captured_bodies);

    struct CaptureResponder(Arc<std::sync::Mutex<Vec<String>>>);
    impl Respond for CaptureResponder {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            let body = String::from_utf8_lossy(&req.body).to_string();
            self.0.lock().expect("lock").push(body);
            let content = serde_json::json!({
                "labels": [
                    {"id": 10, "s": "Hana", "sg": "female", "c": 0.9},
                    {"id": 20, "s": "Hana", "sg": "female", "c": 0.9},
                    {"id": 22, "s": "Hana", "sg": "female", "c": 0.9}
                ]
            })
            .to_string();
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": content }
                }]
            }))
        }
    }

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(CaptureResponder(captured_clone))
        .mount(&mock_server)
        .await;

    let make_styled = |id: i64, style: &str, text: &str| {
        let mut c = make_cue(id, text, None);
        c.style = Some(style.to_string());
        c
    };

    let cues = vec![
        make_styled(10, "Default", "Real context before"),
        make_styled(11, "OP_Rom", "OP_ROM_SENTINEL"),
        make_styled(12, "Default", r"{\kf50}KARAOKE_SENTINEL"),
        make_styled(20, "Default", "Target spoken line"),
        make_styled(21, "ED_Eng2", "ED_ENG2_SENTINEL"),
        make_styled(22, "Default", "Real context after"),
    ];
    let project = make_project(cues);
    let config = make_config(ProviderId::Embedded, format!("{}/v1", mock_server.uri()));
    let req = SpeakerClassifyStartRequest {
        skip_songs: true,
        skip_signs: true,
        overwrite_existing: true,
        overwrite_manual: true,
        ..Default::default()
    };
    let (_dir, vault) = make_test_vault();
    let embedded_rt = Arc::new(MockEmbeddedRuntime::new(format!("{}/v1", mock_server.uri())));
    let engine = SpeakerClassifierEngine::new(vault).with_embedded_ai(embedded_rt);
    let mut updates = Vec::new();
    let summary = engine
        .classify_project(
            &project,
            None,
            &req,
            &config,
            CancellationToken::new(),
            |upd: ChunkClassificationUpdate| {
                updates.push(upd);
                async { Ok(()) }
            },
        )
        .await
        .expect("classify_project should succeed");

    assert_eq!(summary.eligible_cues, 3);
    let bodies = captured_bodies.lock().expect("lock");
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    assert!(body.contains("Real context before"));
    assert!(body.contains("Target spoken line"));
    assert!(body.contains("Real context after"));
    assert!(!body.contains("OP_ROM_SENTINEL"));
    assert!(!body.contains("KARAOKE_SENTINEL"));
    assert!(!body.contains("ED_ENG2_SENTINEL"));
}
