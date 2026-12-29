use std::collections::HashMap;
use subnova_ai::continuity::{
    build_compact_series_bible_context_with_speakers, resolve_speaker_character,
};
use subnova_ai::prompt_builder::{
    build_user_prompt, enrich_cues_with_speaker_metadata,
};
use subnova_core::{CharacterCard, SeriesBible, SubtitleCue, TranslationConfig};

fn sample_bible() -> SeriesBible {
    SeriesBible {
        id: "bible-aot".to_string(),
        title: "Attack on Titan".to_string(),
        arabic_title: "هجوم العمالقة".to_string(),
        description: String::new(),
        world_notes: "Military setting.".to_string(),
        default_formality: "formal".to_string(),
        characters: vec![
            CharacterCard {
                id: "ch-armin".to_string(),
                bible_id: "bible-aot".to_string(),
                name: "Armin".to_string(),
                arabic_name: "أرمين".to_string(),
                aliases: vec!["Armin Arlert".to_string()],
                gender: "male".to_string(),
                pronoun_lock: "أنتَ".to_string(),
                speech_register: "analytical".to_string(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: true,
                created_at: 0.0,
                updated_at: 0.0,
            },
            CharacterCard {
                id: "ch-eren".to_string(),
                bible_id: "bible-aot".to_string(),
                name: "Eren".to_string(),
                arabic_name: "إيرين".to_string(),
                aliases: vec!["Eren Yeager".to_string()],
                gender: "male".to_string(),
                pronoun_lock: "أنتَ".to_string(),
                speech_register: "blunt".to_string(),
                addressing_notes: String::new(),
                relationship_notes: String::new(),
                is_locked: true,
                created_at: 0.0,
                updated_at: 0.0,
            },
            CharacterCard {
                id: "ch-mikasa".to_string(),
                bible_id: "bible-aot".to_string(),
                name: "Mikasa".to_string(),
                arabic_name: "ميكاسا".to_string(),
                aliases: vec!["Mikasa Ackerman".to_string()],
                gender: "female".to_string(),
                pronoun_lock: "أنتِ".to_string(),
                speech_register: "stoic".to_string(),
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

fn default_config() -> TranslationConfig {
    TranslationConfig {
        provider: subnova_core::ProviderId::Ollama,
        endpoint_url: None,
        api_key: None,
        model: "qwen2.5:7b".to_string(),
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: subnova_core::StylePreset::ModernStandardArabic,
        custom_system_prompt: None,
        translation_preset: None,
        qa_mode: subnova_core::QAMode::Standard,
        glossary_injection: true,
        arabic_font_name: "Cairo".to_string(),
        force_prev_ctx: false,
        batch_size_explicit: false,
        batch_size: 6,
        concurrency: 1,
        temperature: 0.3,
        repeat_penalty: 1.18,
        top_p: 0.85,
        min_p: 0.05,
        context_prev_count: 2,
        context_next_count: 1,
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
        translategemma_fast_profile: subnova_core::ProfileToggle::Auto,
        gemma4_fast_profile: subnova_core::ProfileToggle::Auto,
        isolated_retry: false,
        enable_vlm_context: false,
        vlm_max_cue_chars: None,
        second_pass_review: subnova_core::SecondPassReviewConfig::default(),
        speaker_prepass: subnova_core::SpeakerPrepassConfig::default(),
    }
}

#[test]
fn mapped_speakers_inject_metadata_into_prompts() {
    let bible = sample_bible();
    let mut speaker_map = HashMap::new();
    speaker_map.insert("SPEAKER_01".to_string(), "ch-mikasa".to_string());
    speaker_map.insert("SPEAKER_02".to_string(), "Eren".to_string());

    let cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1500,
            text: "Stay behind me.".to_string(),
            speaker: Some("SPEAKER_01".to_string()),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 1600,
            end_ms: 3000,
            text: "I will fight them.".to_string(),
            speaker: Some("SPEAKER_02".to_string()),
            ..Default::default()
        },
    ];

    let enriched = enrich_cues_with_speaker_metadata(&cues, &speaker_map, Some(&bible));
    assert_eq!(
        enriched[0].speaker.as_deref(),
        Some("Mikasa [female|أنتِ|stoic]")
    );
    assert_eq!(
        enriched[1].speaker.as_deref(),
        Some("Eren [male|أنتَ|blunt]")
    );

    let cfg = default_config();
    let prompt = build_user_prompt(&cfg, &enriched, &[], &[], &[], false);
    assert!(prompt.contains("[Speaker & Gender Metadata - Read Only, DO NOT translate or copy into output]"));
    assert!(prompt.contains("[1] speaker=Mikasa (female|أنتِ|stoic)"));
    assert!(prompt.contains("[2] speaker=Eren (male|أنتَ|blunt)"));
    assert!(prompt.contains("[1] Stay behind me."));
    assert!(prompt.contains("[2] I will fight them."));
    assert!(!prompt.contains("Mikasa [female|أنتِ|stoic]: Stay behind me."));
    assert!(!prompt.contains("Eren [male|أنتَ|blunt]: I will fight them."));

    let bible_ctx = build_compact_series_bible_context_with_speakers(
        &bible,
        &cues,
        &speaker_map,
        400,
    );
    assert!(bible_ctx.contains("ميكاسا"));
    assert!(bible_ctx.contains("female|أنتِ|stoic"));
    assert!(bible_ctx.contains("إيرين"));
    assert!(bible_ctx.contains("male|أنتَ|blunt"));
}

#[test]
fn unmapped_speakers_and_empty_map_are_strict_noops() {
    let bible = sample_bible();
    let cues = vec![
        SubtitleCue {
            id: 1,
            text: "Who is there?".to_string(),
            speaker: Some("SPEAKER_09".to_string()),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            text: "Nobody.".to_string(),
            speaker: None,
            ..Default::default()
        },
    ];

    let empty_map = HashMap::new();
    assert_eq!(
        enrich_cues_with_speaker_metadata(&cues, &empty_map, Some(&bible)),
        cues
    );

    let mut non_matching_map = HashMap::new();
    non_matching_map.insert("SPEAKER_01".to_string(), "Mikasa".to_string());
    assert_eq!(
        enrich_cues_with_speaker_metadata(&cues, &non_matching_map, None),
        cues
    );
    assert_eq!(
        enrich_cues_with_speaker_metadata(&cues, &non_matching_map, Some(&bible)),
        cues
    );
    assert!(resolve_speaker_character("SPEAKER_09", &non_matching_map, &bible).is_none());
}

#[test]
fn bible_context_prioritizes_active_mapped_speakers_under_tight_budget() {
    let bible = sample_bible();
    let mut speaker_map = HashMap::new();
    speaker_map.insert("SPEAKER_01".to_string(), "ch-mikasa".to_string());

    let active_cues = vec![SubtitleCue {
        id: 1,
        text: "Watch out.".to_string(),
        speaker: Some("SPEAKER_01".to_string()),
        ..Default::default()
    }];

    // Budget big enough for header + notes + exactly one character line.
    let ctx = build_compact_series_bible_context_with_speakers(
        &bible,
        &active_cues,
        &speaker_map,
        125,
    );
    assert!(
        ctx.contains("Mikasa -> ميكاسا [female|أنتِ|stoic]"),
        "expected active mapped speaker Mikasa first in tight budget, got:\n{ctx}"
    );
    assert!(
        !ctx.contains("Armin ->"),
        "expected non-active Armin to be truncated out under tight budget, got:\n{ctx}"
    );
}
