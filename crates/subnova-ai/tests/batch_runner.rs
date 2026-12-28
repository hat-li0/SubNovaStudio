use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use subnova_ai::batch_runner::{detect_alignment_drift, BatchRunnerManager};
use subnova_core::{
    AppConfig, BatchEpisode, BatchEpisodeStatus, BatchFileType, BatchJob, BatchJobStatus,
    BatchOutputMode, BatchSubFormat, MediaTrack, ProviderId, SecretVault, SubtitleCue, TrackType,
    TranslationConfig,
};
use subnova_db::Database;
use subnova_media::ffprobe::FfprobeInspector;
use subnova_media::folder_scanner::{natural_sort_key, scan_folder, select_best_subtitle_track};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn make_test_config(endpoint: &str) -> TranslationConfig {
    TranslationConfig {
        provider: ProviderId::Lmstudio,
        endpoint_url: Some(endpoint.to_string()),
        api_key: Some("secret-should-be-redacted".to_string()),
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
        smooth_pc_mode: Some(false),
        gpu_yield_ms: Some(0),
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
    }
}

#[tokio::test]
async fn test_oracle_37_natural_sort_pairing_and_best_track_selection() {
    assert!(natural_sort_key("Show E02.mkv") < natural_sort_key("Show E10.mkv"));

    let tracks = vec![
        MediaTrack {
            index: 0,
            track_type: TrackType::Subtitle,
            codec_name: "hdmv_pgs_subtitle".to_string(),
            codec_long_name: None,
            language: Some("eng".to_string()),
            title: Some("English PGS".to_string()),
            is_default: true,
            is_forced: false,
            channels: None,
            sample_rate: None,
            is_bitmap: true,
        },
        MediaTrack {
            index: 1,
            track_type: TrackType::Subtitle,
            codec_name: "ass".to_string(),
            codec_long_name: None,
            language: Some("eng".to_string()),
            title: Some("Signs & Songs".to_string()),
            is_default: false,
            is_forced: true,
            channels: None,
            sample_rate: None,
            is_bitmap: false,
        },
        MediaTrack {
            index: 2,
            track_type: TrackType::Subtitle,
            codec_name: "ass".to_string(),
            codec_long_name: None,
            language: Some("eng".to_string()),
            title: Some("English Dialogue".to_string()),
            is_default: false,
            is_forced: false,
            channels: None,
            sample_rate: None,
            is_bitmap: false,
        },
    ];
    assert_eq!(select_best_subtitle_track(&tracks), Some(2));

    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("Ep 02.srt"), "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
    fs::write(dir.path().join("Ep 10.srt"), "1\n00:00:01,000 --> 00:00:02,000\nBye\n").unwrap();
    let res = scan_folder(&FfprobeInspector::new(), dir.path(), None)
        .await
        .unwrap();
    assert_eq!(res.items.len(), 2);
    assert_eq!(res.items[0].filename, "Ep 02.srt");
    assert_eq!(res.items[1].filename, "Ep 10.srt");
}

#[tokio::test]
async fn test_oracle_38_39_batch_redaction_3_strike_skip_checkpoint_and_alignment_drift() {
    // Alignment drift check
    let cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "How are you doing today?".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 1000,
            end_ms: 2000,
            text: "Fine thanks.".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 2000,
            end_ms: 3000,
            text: "See you tomorrow.".to_string(),
            ..Default::default()
        },
    ];
    let mut drifted = HashMap::new();
    drifted.insert(1, "بخير شكراً.".to_string());
    drifted.insert(2, "كيف حالك اليوم؟".to_string()); // question mark shifted!
    drifted.insert(3, "أراك غداً.".to_string());
    assert!(detect_alignment_drift(&cues, &drifted));

    // Batch runner: API key redaction + 3-strike skip + continue_on_error + checkpointing
    let dir = TempDir::new().unwrap();
    let config = AppConfig::for_test(dir.path(), None);
    config.ensure_dirs().unwrap();
    let db = Database::open(&config.db_path()).unwrap();
    let vault = SecretVault::new(config.vault_path());

    let sub_dir = dir.path().join("subs");
    fs::create_dir_all(&sub_dir).unwrap();
    let ep1_path = sub_dir.join("Ep 01.srt");
    let ep2_path = sub_dir.join("Ep 02.srt");
    fs::write(&ep1_path, "1\n00:00:01,000 --> 00:00:02,000\nFail me\n").unwrap();
    fs::write(&ep2_path, "1\n00:00:01,000 --> 00:00:02,000\nGood line\n").unwrap();

    let server = MockServer::start().await;
    // First 3 requests (for Ep 01 3-strike retry) return 500
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(3)
        .mount(&server)
        .await;
    // Subsequent requests (for Ep 02) succeed
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[{\"id\": 1, \"translation\": \"سطر جيد\"}]" },
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    let batch_id = "batch-test-1".to_string();
    let job = BatchJob {
        id: batch_id.clone(),
        folder_path: sub_dir.to_string_lossy().to_string(),
        name: "Test Batch".to_string(),
        status: BatchJobStatus::Idle,
        config: make_test_config(&format!("{}/v1", server.uri())),
        output_mode: BatchOutputMode::SubtitleOnly,
        sub_format: BatchSubFormat::Srt,
        continue_on_error: true,
        output_dir: Some(sub_dir.to_string_lossy().to_string()),
        output_suffix: ".ara".to_string(),
        glossary_project_id: None,
        work_id: None,
        series_bible_id: None,
        preserve_source_style: true,
        bidi_rlm_anchor: false,
        run_qa_gate: true,
        auto_fix_before_export: false,
        pause_export_on_errors: false,
        created_at: 1.0,
        updated_at: 1.0,
        current_episode_index: 0,
        total_episodes: 2,
        completed_episodes: 0,
        failed_episodes: 0,
        episodes: vec![
            BatchEpisode {
                id: "ep1".to_string(),
                batch_id: batch_id.clone(),
                file_path: ep1_path.to_string_lossy().to_string(),
                filename: "Ep 01.srt".to_string(),
                file_type: BatchFileType::Subtitle,
                order_index: 0,
                selected: true,
                stream_index: 0,
                codec_name: "subrip".to_string(),
                matched_sub_path: None,
                status: BatchEpisodeStatus::Pending,
                project_id: None,
                total_cues: 0,
                completed_cues: 0,
                failed_cues: 0,
                error_message: None,
                output_path: None,
                output_sub_path: None,
                output_video_path: None,
                custom_output_name: None,
                qa_summary: None,
            },
            BatchEpisode {
                id: "ep2".to_string(),
                batch_id: batch_id.clone(),
                file_path: ep2_path.to_string_lossy().to_string(),
                filename: "Ep 02.srt".to_string(),
                file_type: BatchFileType::Subtitle,
                order_index: 1,
                selected: true,
                stream_index: 0,
                codec_name: "subrip".to_string(),
                matched_sub_path: None,
                status: BatchEpisodeStatus::Pending,
                project_id: None,
                total_cues: 0,
                completed_cues: 0,
                failed_cues: 0,
                error_message: None,
                output_path: None,
                output_sub_path: None,
                output_video_path: None,
                custom_output_name: None,
                qa_summary: None,
            },
        ],
    };

    db.save_batch_job(&job).unwrap();
    // Verify API key was redacted in SQLite
    let loaded_raw = db.get_batch_job(&batch_id).unwrap().unwrap();
    assert!(loaded_raw.config.api_key.is_none());

    let runner = BatchRunnerManager::new(db.clone(), config, vault);
    let ws_fn = Arc::new(|_ev: &str, _data: serde_json::Value| {});
    runner.start_batch(&batch_id, ws_fn).await.unwrap();

    // Allow ample headroom (6s) above the 1.2s transient retry backoff under CPU load.
    for _ in 0..240 {
        let j = runner.get_job(&batch_id).await.unwrap().unwrap();
        if j.status == BatchJobStatus::Completed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }

    let final_job = runner.get_job(&batch_id).await.unwrap().unwrap();
    assert_eq!(final_job.status, BatchJobStatus::Completed);
    assert_eq!(final_job.episodes[0].status, BatchEpisodeStatus::Skipped);
    assert_eq!(final_job.episodes[1].status, BatchEpisodeStatus::Completed);
    assert!(sub_dir.join("Ep 02.ara.srt").is_file());

    // Check batch_episode_cues checkpoint persisted for ep2
    let saved_cues = db.load_batch_episode_cues(&batch_id, "ep2").unwrap();
    assert_eq!(saved_cues.get(&1).map(String::as_str), Some("سطر جيد"));
}

#[tokio::test]
async fn test_season_queue_tm_propagation_and_status() {
    use subnova_core::{SeriesBible, SubtitleCue};

    let dir = TempDir::new().unwrap();
    let mut config = AppConfig::load(None);
    config.data_dir = dir.path().join("data");
    config.ensure_dirs().unwrap();
    let db = Database::open(&config.db_path()).unwrap();
    let vault = SecretVault::new(config.vault_path());
    let runner = BatchRunnerManager::new(db.clone(), config, vault);

    let bible = SeriesBible {
        id: "sb-season".to_string(),
        title: "Season Show".to_string(),
        arabic_title: "عرض الموسم".to_string(),
        description: String::new(),
        world_notes: String::new(),
        default_formality: "formal".to_string(),
        characters: vec![],
        created_at: 1.0,
        updated_at: 1.0,
    };
    db.create_series_bible(&bible).unwrap();

    // Harvest episode 1 cues into the shared series TM.
    let ep1_cues = vec![
        SubtitleCue {
            id: 1,
            text: "Stand by for launch.".to_string(),
            translated_text: "استعدوا للإطلاق.".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            text: r"{\p1}m 0 0 l 10 10{\p0}".to_string(),
            translated_text: "should-be-skipped".to_string(),
            ..Default::default()
        },
    ];
    let harvested = runner
        .harvest_episode_tm_to_series("sb-season", "ep-1", &ep1_cues)
        .await
        .unwrap();
    assert_eq!(harvested, 1);

    // Propagate TM into episode 2.
    let mut ep2_cues = vec![
        SubtitleCue {
            id: 1,
            text: "Stand by for launch.".to_string(),
            translated_text: String::new(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            text: "A brand new line.".to_string(),
            translated_text: String::new(),
            ..Default::default()
        },
    ];
    let propagated = runner
        .propagate_series_tm_to_cues("sb-season", &mut ep2_cues)
        .await
        .unwrap();
    assert_eq!(propagated, 1);
    assert_eq!(ep2_cues[0].translated_text, "استعدوا للإطلاق.");
    assert!(ep2_cues[1].translated_text.is_empty());

    let batch_id = "season-batch-1".to_string();
    let job = BatchJob {
        id: batch_id.clone(),
        folder_path: dir.path().to_string_lossy().to_string(),
        name: "Season 1".to_string(),
        status: BatchJobStatus::Paused,
        config: make_test_config("http://127.0.0.1:9/v1"),
        output_mode: BatchOutputMode::SubtitleOnly,
        sub_format: BatchSubFormat::Ass,
        continue_on_error: true,
        output_dir: None,
        output_suffix: ".ara".to_string(),
        glossary_project_id: None,
        work_id: None,
        series_bible_id: Some("sb-season".to_string()),
        preserve_source_style: true,
        bidi_rlm_anchor: false,
        run_qa_gate: true,
        auto_fix_before_export: false,
        pause_export_on_errors: false,
        created_at: 1.0,
        updated_at: 1.0,
        current_episode_index: 0,
        total_episodes: 2,
        completed_episodes: 1,
        failed_episodes: 0,
        episodes: vec![],
    };
    db.save_batch_job(&job).unwrap();

    let status = runner.get_season_status(&batch_id).await.unwrap().unwrap();
    assert_eq!(status.series_bible_id.as_deref(), Some("sb-season"));
    assert_eq!(status.tm_entries_propagated, 1);
    assert!((status.progress_percent - 50.0).abs() < 0.01);
}
