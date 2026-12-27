use rusqlite::Connection;
use std::fs;
use subnova_core::{CueReviewStatus, GlossaryEntry, Project, SubtitleCue};
use subnova_db::projects_db::CueUpdate;
use subnova_db::{backup_database_if_exists, Database};
use tempfile::TempDir;

#[test]
fn test_sqlite_pragmas_and_all_tables_initialized() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("subnova.sqlite3");
    let db = Database::open(&db_path).expect("open db");

    let conn = db.conn().expect("conn");
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .expect("journal_mode");
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .expect("synchronous");
    assert_eq!(synchronous, 1); // NORMAL = 1

    let fk: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .expect("foreign_keys");
    assert_eq!(fk, 1);

    let expected_tables = [
        "projects",
        "cues",
        "glossary",
        "translation_checkpoints",
        "translation_cache",
        "session_translation_cache",
        "batch_jobs",
        "batch_episodes",
        "batch_episode_cues",
        "works",
        "work_characters",
        "work_terms",
    ];
    for tbl in expected_tables {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [tbl],
                |r| r.get(0),
            )
            .expect("query table");
        assert_eq!(count, 1, "missing table {tbl}");
    }
}

#[test]
fn test_pre_migration_backup_retains_max_five_and_migrates_legacy_db() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("subnova.sqlite3");

    {
        let conn = Connection::open(&db_path).expect("open legacy");
        conn.execute_batch(
            "
            CREATE TABLE projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                media_path TEXT,
                media_duration_sec REAL,
                source_lang TEXT,
                target_lang TEXT,
                style_preset TEXT,
                created_at REAL,
                updated_at REAL
            );
            CREATE TABLE glossary (
                project_id TEXT NOT NULL,
                term TEXT NOT NULL,
                target TEXT NOT NULL,
                notes TEXT,
                PRIMARY KEY (project_id, term)
            );
            ",
        )
        .expect("create legacy");
    }

    for i in 0..7 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let _ = backup_database_if_exists(&db_path, &format!("test_{i}")).expect("backup");
    }
    let backups_dir = dir.path().join("backups");
    let bak_count = fs::read_dir(&backups_dir)
        .expect("read backups")
        .filter_map(Result::ok)
        .filter(|e| e.path().to_string_lossy().ends_with(".sqlite3.bak"))
        .count();
    assert_eq!(bak_count, 5);

    let db = Database::open(&db_path).expect("migrate");
    let conn = db.conn().expect("conn");
    let mut stmt = conn.prepare("PRAGMA table_info(projects)").expect("pragma");
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get(1))
        .expect("map")
        .map(|r| r.unwrap())
        .collect();
    assert!(cols.contains(&"source_dir".to_string()));
    assert!(cols.contains(&"original_filename".to_string()));
    assert!(cols.contains(&"raw_ass_header".to_string()));
    assert!(cols.contains(&"work_id".to_string()));
}

#[test]
fn test_glossary_upsert_and_chunked_queries() {
    let dir = TempDir::new().expect("tempdir");
    let db = Database::open(&dir.path().join("subnova.sqlite3")).expect("open");

    let mut cues = Vec::new();
    for i in 1..=950 {
        cues.push(SubtitleCue {
            id: i,
            start_ms: i * 1000,
            end_ms: i * 1000 + 500,
            text: format!("Line {i}"),
            translated_text: format!("سطر {i}"),
            ..Default::default()
        });
    }

    let proj = Project {
        id: "p1".to_string(),
        name: "Test".to_string(),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues,
        glossary: vec![],
        speaker_map: Default::default(),
    };
    db.create_project(&proj).expect("create");

    db.upsert_glossary_entries(
        "p1",
        &[
            GlossaryEntry {
                term: "Titan".to_string(),
                target: "عملاق".to_string(),
                ..Default::default()
            },
            GlossaryEntry {
                term: "Titan".to_string(),
                target: "العملاق".to_string(),
                ..Default::default()
            },
        ],
    )
    .expect("upsert");

    let loaded = db.get_project("p1").expect("get").expect("exists");
    assert_eq!(loaded.glossary.len(), 1);
    assert_eq!(loaded.glossary[0].target, "العملاق");

    let ids: Vec<i64> = (1..=950).collect();
    let cleared = db.clear_cues_translations("p1", &ids).expect("clear");
    assert_eq!(cleared, 950);
}

#[tokio::test]
async fn test_concurrent_run_blocking_begin_immediate_writes() {
    let dir = TempDir::new().expect("tempdir");
    let db = Database::open(&dir.path().join("concurrent.sqlite3")).expect("open");

    let cues: Vec<SubtitleCue> = (1..=32)
        .map(|i| SubtitleCue {
            id: i,
            start_ms: (i - 1) * 1000,
            end_ms: i * 1000,
            text: format!("Line {i}"),
            ..Default::default()
        })
        .collect();
    let proj = Project {
        id: "p-conc".to_string(),
        name: "Concurrent".to_string(),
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
        created_at: 100.0,
        updated_at: 100.0,
        cues,
        glossary: Vec::new(),
        speaker_map: Default::default(),
    };
    db.save_project(&proj).expect("seed project");

    let mut handles = Vec::new();
    for idx in 0..16i64 {
        let db_clone = db.clone();
        handles.push(tokio::spawn(async move {
            let cue_a = idx * 2 + 1;
            let cue_b = idx * 2 + 2;
            db_clone
                .run_blocking(move |d| {
                    d.update_cues_translations(
                        "p-conc",
                        &[
                            (cue_a, format!("ترجمة {cue_a}")),
                            (cue_b, format!("ترجمة {cue_b}")),
                        ],
                    )?;
                    d.upsert_glossary_entries(
                        "p-conc",
                        &[GlossaryEntry {
                            term: format!("Term{idx}"),
                            target: format!("مصطلح {idx}"),
                            ..Default::default()
                        }],
                    )?;
                    Ok(())
                })
                .await
        }));
    }

    for h in handles {
        h.await
            .expect("task join")
            .expect("concurrent BEGIN IMMEDIATE write");
    }

    let loaded = db.get_project("p-conc").expect("get").expect("exists");
    assert_eq!(loaded.cues.len(), 32);
    assert!(loaded
        .cues
        .iter()
        .all(|c| c.translated_text.starts_with("ترجمة ")));
    assert_eq!(loaded.glossary.len(), 16);
}

#[test]
fn test_legacy_cues_migration_adds_review_status_column() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("legacy_cues.sqlite3");
    {
        let conn = Connection::open(&db_path).expect("create legacy db");
        conn.execute_batch(
            "
            CREATE TABLE projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                work_id TEXT,
                media_path TEXT,
                media_duration_sec REAL,
                source_dir TEXT,
                original_filename TEXT,
                raw_ass_header TEXT,
                source_lang TEXT,
                target_lang TEXT,
                style_preset TEXT,
                created_at REAL,
                updated_at REAL
            );
            CREATE TABLE cues (
                id INTEGER NOT NULL,
                project_id TEXT NOT NULL,
                start_ms INTEGER NOT NULL,
                end_ms INTEGER NOT NULL,
                text TEXT NOT NULL,
                translated_text TEXT DEFAULT '',
                speaker TEXT,
                style TEXT DEFAULT 'Default',
                layer INTEGER DEFAULT 0,
                margin_l INTEGER DEFAULT 0,
                margin_r INTEGER DEFAULT 0,
                margin_v INTEGER DEFAULT 0,
                effect TEXT DEFAULT '',
                raw_tags TEXT DEFAULT '',
                PRIMARY KEY (project_id, id)
            );
            INSERT INTO projects (id, name, source_lang, target_lang, style_preset, created_at, updated_at)
            VALUES ('p-leg', 'Legacy', 'English', 'Arabic', 'modern_standard_arabic', 1.0, 1.0);
            INSERT INTO cues (id, project_id, start_ms, end_ms, text, translated_text)
            VALUES (1, 'p-leg', 0, 1000, 'Hello', 'مرحباً');
            ",
        )
        .expect("seed legacy schema");
    }

    let db = Database::open(&db_path).expect("migrate legacy db");
    let loaded = db.get_project("p-leg").expect("get").expect("exists");
    assert_eq!(loaded.cues.len(), 1);
    assert_eq!(loaded.cues[0].review_status, CueReviewStatus::Draft);
}

#[test]
fn test_review_status_persistence_and_locked_cue_guards() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("lock_guards.sqlite3");
    let db = Database::open(&db_path).expect("open db");

    let proj = Project {
        id: "p-lock".to_string(),
        name: "Lock Test".to_string(),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "Keep me".to_string(),
                translated_text: "مقفل أصلي".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 1000,
                end_ms: 2000,
                text: "Update me".to_string(),
                translated_text: "مسودة".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
        ],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    db.save_project(&proj).expect("save");

    let updated = db
        .update_cue(
            "p-lock",
            2,
            CueUpdate {
                review_status: Some(CueReviewStatus::Flagged),
                ..Default::default()
            },
        )
        .expect("update_cue")
        .expect("cue exists");
    assert_eq!(updated.review_status, CueReviewStatus::Flagged);

    // Defense-in-depth: bulk translation update must skip locked cue 1
    db.update_cues_translations(
        "p-lock",
        &[
            (1, "OVERWRITTEN".to_string()),
            (2, "محدث".to_string()),
        ],
    )
    .expect("bulk update");
    let after_update = db.get_project("p-lock").expect("get").expect("exists");
    assert_eq!(after_update.cues[0].translated_text, "مقفل أصلي");
    assert_eq!(after_update.cues[0].review_status, CueReviewStatus::Locked);
    assert_eq!(after_update.cues[1].translated_text, "محدث");
    assert_eq!(after_update.cues[1].review_status, CueReviewStatus::Flagged);

    // Defense-in-depth: clear_cues_translations must skip locked cue 1
    db.clear_cues_translations("p-lock", &[1, 2])
        .expect("clear translations");
    let after_clear = db.get_project("p-lock").expect("get").expect("exists");
    assert_eq!(after_clear.cues[0].translated_text, "مقفل أصلي");
    assert_eq!(after_clear.cues[1].translated_text, "");
}

#[test]
fn test_project_snapshots_cap_lock_safe_restore_and_cherry_pick() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("snapshots.sqlite3");
    let db = Database::open(&db_path).expect("open db");

    let proj = Project {
        id: "p-snap".to_string(),
        name: "Snap Test".to_string(),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "One".to_string(),
                translated_text: "أصل ١".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 1000,
                end_ms: 2000,
                text: "Two".to_string(),
                translated_text: "أصل ٢".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                start_ms: 2000,
                end_ms: 3000,
                text: "Three".to_string(),
                translated_text: "أصل ٣".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
        ],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    db.save_project(&proj).expect("save");

    // First snapshot captures original Arabic lines
    let first = db
        .create_project_snapshot("p-snap", "snap-1", "manual", "ollama/qwen")
        .expect("create first")
        .expect("project exists");

    // Update cue 1 & lock cue 2 after changing it
    db.update_cue(
        "p-snap",
        1,
        CueUpdate {
            translated_text: Some("معدل ١".to_string()),
            ..Default::default()
        },
    )
    .expect("update cue 1");
    db.update_cue(
        "p-snap",
        2,
        CueUpdate {
            translated_text: Some("مقفل ٢".to_string()),
            review_status: Some(CueReviewStatus::Locked),
            ..Default::default()
        },
    )
    .expect("lock cue 2");
    db.update_cue(
        "p-snap",
        3,
        CueUpdate {
            translated_text: Some("معدل ٣".to_string()),
            ..Default::default()
        },
    )
    .expect("update cue 3");

    // Cherry-pick only cue 1
    let pick = db
        .restore_project_snapshot("p-snap", &first.id, Some(&[1]))
        .expect("cherry-pick")
        .expect("snapshot exists");
    assert_eq!(pick.restored_count, 1);
    assert!(pick.skipped_locked_ids.is_empty());
    let after_pick = db.get_project("p-snap").expect("get").expect("exists");
    assert_eq!(after_pick.cues[0].translated_text, "أصل ١");
    assert_eq!(after_pick.cues[1].translated_text, "مقفل ٢");
    assert_eq!(after_pick.cues[2].translated_text, "معدل ٣");

    // Bulk restore skips locked cue 2 and restores cue 3 (cue 1 already matches snapshot)
    let bulk = db
        .restore_project_snapshot("p-snap", &first.id, None)
        .expect("bulk restore")
        .expect("snapshot exists");
    assert_eq!(bulk.restored_count, 1);
    assert_eq!(bulk.skipped_locked_ids, vec![2]);
    let after_bulk = db.get_project("p-snap").expect("get").expect("exists");
    assert_eq!(after_bulk.cues[1].translated_text, "مقفل ٢");
    assert_eq!(after_bulk.cues[2].translated_text, "أصل ٣");

    // Enforce 10-snapshot cap: create 11 more (total 12 -> 10 remain, oldest pruned)
    for i in 2..=12 {
        db.create_project_snapshot("p-snap", &format!("snap-{i}"), "manual", "")
            .expect("create extra")
            .expect("exists");
    }
    let list = db.list_project_snapshots("p-snap").expect("list");
    assert_eq!(list.len(), 10);
    assert_eq!(list[0].label, "snap-12");
    assert_eq!(list[9].label, "snap-3");
    assert!(db
        .get_project_snapshot("p-snap", &first.id)
        .expect("get old")
        .is_none());
}

#[test]
fn test_batch_qa_gate_and_episode_scorecard_migration_and_roundtrip() {
    use subnova_core::{
        BatchEpisode, BatchEpisodeQaSummary, BatchEpisodeStatus, BatchFileType, BatchJob,
        BatchJobStatus, BatchOutputMode, BatchSubFormat, TranslationConfig,
    };

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("legacy_batch_qa.sqlite3");
    {
        let conn = Connection::open(&db_path).expect("create legacy batch db");
        conn.execute_batch(
            "
            CREATE TABLE batch_jobs (
                id TEXT PRIMARY KEY,
                folder_path TEXT NOT NULL,
                name TEXT NOT NULL,
                status TEXT NOT NULL,
                config_json TEXT NOT NULL,
                output_mode TEXT DEFAULT 'both',
                sub_format TEXT DEFAULT 'ass',
                continue_on_error INTEGER DEFAULT 1,
                output_dir TEXT,
                output_suffix TEXT DEFAULT '.ara',
                glossary_project_id TEXT,
                work_id TEXT,
                preserve_source_style INTEGER DEFAULT 1,
                bidi_rlm_anchor INTEGER DEFAULT 0,
                current_episode_index INTEGER DEFAULT 0,
                total_episodes INTEGER DEFAULT 0,
                completed_episodes INTEGER DEFAULT 0,
                failed_episodes INTEGER DEFAULT 0,
                created_at REAL,
                updated_at REAL
            );
            CREATE TABLE batch_episodes (
                id TEXT NOT NULL,
                batch_id TEXT NOT NULL,
                file_path TEXT NOT NULL,
                filename TEXT NOT NULL,
                file_type TEXT DEFAULT 'video',
                order_index INTEGER DEFAULT 0,
                selected INTEGER DEFAULT 1,
                stream_index INTEGER DEFAULT 0,
                codec_name TEXT DEFAULT 'subrip',
                matched_sub_path TEXT,
                status TEXT DEFAULT 'pending',
                project_id TEXT,
                total_cues INTEGER DEFAULT 0,
                completed_cues INTEGER DEFAULT 0,
                failed_cues INTEGER DEFAULT 0,
                error_message TEXT,
                output_path TEXT,
                output_sub_path TEXT,
                output_video_path TEXT,
                custom_output_name TEXT,
                PRIMARY KEY (batch_id, id)
            );
            ",
        )
        .expect("seed legacy batch schema");
    }

    let db = Database::open(&db_path).expect("migrate legacy batch db");
    let cfg: TranslationConfig = serde_json::from_str("{}").expect("default cfg");
    let summary = BatchEpisodeQaSummary {
        total_warnings: 3,
        error_count: 1,
        warning_count: 2,
        info_count: 0,
        auto_fix_applied: true,
        auto_fixes_count: 4,
        top_issues: vec![("cps_too_high".to_string(), 2), ("broken_tag".to_string(), 1)],
    };
    let job = BatchJob {
        id: "b-qa-1".to_string(),
        folder_path: "C:/videos".to_string(),
        name: "QA Gate Test".to_string(),
        status: BatchJobStatus::Completed,
        config: cfg,
        output_mode: BatchOutputMode::SubtitleOnly,
        sub_format: BatchSubFormat::Ass,
        continue_on_error: true,
        output_dir: None,
        output_suffix: ".ara".to_string(),
        glossary_project_id: None,
        work_id: None,
        series_bible_id: None,
        preserve_source_style: true,
        bidi_rlm_anchor: false,
        run_qa_gate: true,
        auto_fix_before_export: true,
        pause_export_on_errors: true,
        created_at: 1.0,
        updated_at: 1.0,
        current_episode_index: 0,
        total_episodes: 1,
        completed_episodes: 1,
        failed_episodes: 0,
        episodes: vec![BatchEpisode {
            id: "ep-1".to_string(),
            batch_id: "b-qa-1".to_string(),
            file_path: "C:/videos/ep1.srt".to_string(),
            filename: "ep1.srt".to_string(),
            file_type: BatchFileType::Subtitle,
            order_index: 0,
            selected: true,
            stream_index: 0,
            codec_name: "subrip".to_string(),
            matched_sub_path: None,
            status: BatchEpisodeStatus::Completed,
            project_id: None,
            total_cues: 10,
            completed_cues: 10,
            failed_cues: 0,
            error_message: None,
            output_path: None,
            output_sub_path: None,
            output_video_path: None,
            custom_output_name: None,
            qa_summary: Some(summary.clone()),
        }],
    };
    db.save_batch_job(&job).expect("save batch");
    let loaded = db.get_batch_job("b-qa-1").expect("get").expect("exists");
    assert!(loaded.run_qa_gate);
    assert!(loaded.auto_fix_before_export);
    assert!(loaded.pause_export_on_errors);
    assert_eq!(loaded.episodes[0].qa_summary, Some(summary));
}

#[test]
fn test_work_tm_search_and_promote_work_terms_dedup() {
    use subnova_core::{EntryOrigin, MediaWorkType, TermCategory, WorkArchiveItem, WorkTerm};

    let dir = TempDir::new().expect("tempdir");
    let db = Database::open(&dir.path().join("tm_harvest.sqlite3")).expect("open db");

    let work = WorkArchiveItem {
        id: "w-1".to_string(),
        canonical_title: "Attack on Titan".to_string(),
        arabic_title: "هجوم العمالقة".to_string(),
        media_type: MediaWorkType::Anime,
        aliases: vec![],
        synopsis: String::new(),
        world_rules: String::new(),
        default_style_preset: None,
        cover_url: String::new(),
        sources: vec![],
        origin: EntryOrigin::Manual,
        created_at: 1.0,
        updated_at: 1.0,
        last_researched_at: None,
        characters: vec![],
        terms: vec![WorkTerm {
            id: "t-existing".to_string(),
            work_id: "w-1".to_string(),
            term: "Titan".to_string(),
            target: "عملاق".to_string(),
            plural_term: String::new(),
            plural_target: String::new(),
            category: TermCategory::Term,
            gender: None,
            notes: String::new(),
            forbidden_alternatives: vec![],
            origin: EntryOrigin::Manual,
            is_locked: true,
            created_at: 1.0,
            updated_at: 1.0,
        }],
    };
    db.save_work(&work).expect("save work");

    let make_proj = |id: &str, work_id: Option<&str>, cues: Vec<SubtitleCue>| Project {
        id: id.to_string(),
        name: id.to_string(),
        work_id: work_id.map(str::to_string),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues,
        glossary: vec![],
        speaker_map: Default::default(),
    };

    db.save_project(&make_proj(
        "ep1",
        Some("w-1"),
        vec![
            SubtitleCue {
                id: 1,
                text: "Join the Survey Corps".to_string(),
                translated_text: "انضم إلى فيلق الاستطلاع".to_string(),
                review_status: CueReviewStatus::Locked,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                text: "Draft Survey Corps line".to_string(),
                translated_text: "مسودة فيلق الاستطلاع".to_string(),
                review_status: CueReviewStatus::Draft,
                ..Default::default()
            },
        ],
    ))
    .expect("save ep1");

    db.save_project(&make_proj(
        "other-show",
        Some("w-2"),
        vec![SubtitleCue {
            id: 1,
            text: "Survey Corps in another show".to_string(),
            translated_text: "لا يجب أن يظهر".to_string(),
            review_status: CueReviewStatus::Locked,
            ..Default::default()
        }],
    ))
    .expect("save other");

    let approved_hits = db
        .search_work_translation_memory("w-1", "survey corps", true, 50)
        .expect("tm approved");
    assert_eq!(approved_hits.len(), 1);
    assert_eq!(approved_hits[0].project_id, "ep1");
    assert_eq!(approved_hits[0].review_status, CueReviewStatus::Locked);

    let all_hits = db
        .search_work_translation_memory("w-1", "survey corps", false, 50)
        .expect("tm all");
    assert_eq!(all_hits.len(), 2);

    let (ep_count, pairs) = db.load_work_cue_pairs("w-1", false).expect("pairs");
    assert_eq!(ep_count, 1);
    assert_eq!(pairs.len(), 2);

    let (added, skipped) = db
        .promote_work_terms(
            "w-1",
            &[
                WorkTerm {
                    id: "t-dup".to_string(),
                    work_id: "w-1".to_string(),
                    term: "titan".to_string(), // case-insensitive dup
                    target: "العملاق".to_string(),
                    plural_term: String::new(),
                    plural_target: String::new(),
                    category: TermCategory::Term,
                    gender: None,
                    notes: String::new(),
                    forbidden_alternatives: vec![],
                    origin: EntryOrigin::Manual,
                    is_locked: false,
                    created_at: 1.0,
                    updated_at: 1.0,
                },
                WorkTerm {
                    id: "t-new".to_string(),
                    work_id: "w-1".to_string(),
                    term: "Survey Corps".to_string(),
                    target: "فيلق الاستطلاع".to_string(),
                    plural_term: String::new(),
                    plural_target: String::new(),
                    category: TermCategory::Organization,
                    gender: None,
                    notes: String::new(),
                    forbidden_alternatives: vec![],
                    origin: EntryOrigin::Manual,
                    is_locked: true,
                    created_at: 1.0,
                    updated_at: 1.0,
                },
            ],
        )
        .expect("promote");
    assert_eq!(added, 1);
    assert_eq!(skipped, 1);
    let reloaded = db.get_work("w-1").expect("get work").expect("exists");
    assert_eq!(reloaded.terms.len(), 2);
}

#[test]
fn test_translation_checkpoints_and_batched_session_cache() {
    let dir = TempDir::new().expect("tempdir");
    let db = Database::open(&dir.path().join("subnova.sqlite3")).expect("open");

    let proj = Project {
        id: "proj-cp".to_string(),
        name: "Checkpoint Test".to_string(),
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
        style_preset: "natural_arabic".to_string(),
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    db.create_project(&proj).expect("create project");

    assert!(db
        .get_translation_checkpoint("proj-cp")
        .expect("get empty")
        .is_none());

    db.upsert_translation_checkpoint("proj-cp", "job-1", "running", 12)
        .expect("upsert running");
    let cp = db
        .get_translation_checkpoint("proj-cp")
        .expect("get cp")
        .expect("exists");
    assert_eq!(cp.project_id, "proj-cp");
    assert_eq!(cp.job_id.as_deref(), Some("job-1"));
    assert_eq!(cp.status.as_deref(), Some("running"));
    assert_eq!(cp.last_completed_cue_id, Some(12));

    db.upsert_translation_checkpoint("proj-cp", "job-1", "completed", 40)
        .expect("upsert completed");
    let cp2 = db
        .get_translation_checkpoint("proj-cp")
        .expect("get cp2")
        .expect("exists");
    assert_eq!(cp2.status.as_deref(), Some("completed"));
    assert_eq!(cp2.last_completed_cue_id, Some(40));

    db.delete_translation_checkpoint("proj-cp")
        .expect("delete cp");
    assert!(db
        .get_translation_checkpoint("proj-cp")
        .expect("get after delete")
        .is_none());

    let batch = vec![
        (
            "proj-cp".to_string(),
            "arabic".to_string(),
            "gemma4".to_string(),
            "k1".to_string(),
            "Hello".to_string(),
            "مرحباً".to_string(),
        ),
        (
            "proj-cp".to_string(),
            "arabic".to_string(),
            "gemma4".to_string(),
            "k2".to_string(),
            "Goodbye".to_string(),
            "وداعاً".to_string(),
        ),
        (
            "proj-cp".to_string(),
            "arabic".to_string(),
            "gemma4".to_string(),
            "k1".to_string(),
            "Hello".to_string(),
            "أهلاً".to_string(),
        ),
    ];
    let affected = db.upsert_session_cache_entries(&batch).expect("batch upsert");
    assert_eq!(affected, 3);
    assert_eq!(db.count_session_cache("proj-cp").expect("count"), 2);
    let rows = db.load_session_cache("proj-cp").expect("load");
    let k1_val = rows
        .iter()
        .find(|(_, _, dk, _)| dk == "k1")
        .map(|(_, _, _, tr)| tr.as_str());
    assert_eq!(k1_val, Some("أهلاً"));
}

#[test]
fn test_v1_to_v2_migration_preserves_data_and_creates_backup() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("legacy_v1.sqlite3");

    {
        let conn = rusqlite::Connection::open(&db_path).expect("open raw v1");
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                media_path TEXT,
                media_duration_sec REAL,
                source_dir TEXT,
                original_filename TEXT,
                raw_ass_header TEXT,
                work_id TEXT,
                source_lang TEXT DEFAULT 'English',
                target_lang TEXT DEFAULT 'Arabic',
                style_preset TEXT DEFAULT 'modern_standard_arabic',
                created_at REAL,
                updated_at REAL
            );
            CREATE TABLE batch_jobs (
                id TEXT PRIMARY KEY,
                folder_path TEXT NOT NULL,
                name TEXT NOT NULL,
                status TEXT NOT NULL,
                config_json TEXT NOT NULL,
                output_mode TEXT DEFAULT 'both',
                sub_format TEXT DEFAULT 'ass',
                continue_on_error INTEGER DEFAULT 1,
                output_dir TEXT,
                output_suffix TEXT DEFAULT '.ara',
                glossary_project_id TEXT,
                work_id TEXT,
                preserve_source_style INTEGER DEFAULT 1,
                bidi_rlm_anchor INTEGER DEFAULT 0,
                run_qa_gate INTEGER DEFAULT 1,
                auto_fix_before_export INTEGER DEFAULT 0,
                pause_export_on_errors INTEGER DEFAULT 0,
                current_episode_index INTEGER DEFAULT 0,
                total_episodes INTEGER DEFAULT 0,
                completed_episodes INTEGER DEFAULT 0,
                failed_episodes INTEGER DEFAULT 0,
                created_at REAL,
                updated_at REAL
            );
            INSERT INTO projects (id, name, source_lang, target_lang, style_preset, created_at, updated_at)
            VALUES ('p-legacy', 'Legacy Episode 1', 'English', 'Arabic', 'modern_standard_arabic', 10.0, 20.0);
            INSERT INTO batch_jobs (id, folder_path, name, status, config_json, created_at, updated_at)
            VALUES ('b-legacy', 'C:/shows', 'Season 1', 'idle', '{}', 10.0, 20.0);
            PRAGMA user_version = 1;
            ",
        )
        .expect("seed v1 schema");
    }

    let db = Database::open(&db_path).expect("upgrade v1 -> v2");
    let conn = db.conn().expect("conn");
    let user_version: i64 = conn
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .expect("user_version");
    assert_eq!(user_version, subnova_db::CURRENT_SCHEMA_VERSION);

    let migration_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version IN (1, 2, 3);",
            [],
            |row| row.get(0),
        )
        .expect("migration rows");
    assert_eq!(migration_count, 3);
    drop(conn);

    // Pre-migration backup must exist in backups/.
    let backups_dir = dir.path().join("backups");
    let has_v2_backup = std::fs::read_dir(&backups_dir)
        .expect("backups dir")
        .filter_map(Result::ok)
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .contains("series_bible_v2_migration")
        });
    assert!(has_v2_backup, "expected series_bible_v2_migration backup");

    // Existing rows intact with series_bible_id defaulted to None.
    let proj = db.get_project("p-legacy").expect("get").expect("exists");
    assert_eq!(proj.name, "Legacy Episode 1");
    assert!(proj.series_bible_id.is_none());

    let job = db.get_batch_job("b-legacy").expect("get").expect("exists");
    assert_eq!(job.name, "Season 1");
    assert!(job.series_bible_id.is_none());

    // Re-opening is idempotent.
    let db2 = Database::open(&db_path).expect("reopen v2");
    assert_eq!(db2.get_project("p-legacy").expect("get").expect("exists").name, "Legacy Episode 1");
}

#[test]
fn test_series_bible_crud_clean_delete_and_tm() {
    use subnova_core::{
        BatchJob, BatchJobStatus, BatchOutputMode, BatchSubFormat, CharacterCard, SeriesBible,
        SeriesTmEntry, TranslationConfig,
    };

    let dir = TempDir::new().expect("tempdir");
    let db = Database::open(&dir.path().join("subnova.sqlite3")).expect("open");

    let bible = SeriesBible {
        id: "sb-1".to_string(),
        title: "Violet Chronicle".to_string(),
        arabic_title: "سجل فايوليت".to_string(),
        description: "Test bible".to_string(),
        world_notes: "Use formal register for nobles.".to_string(),
        default_formality: "formal".to_string(),
        characters: vec![CharacterCard {
            id: "ch-1".to_string(),
            bible_id: "sb-1".to_string(),
            name: "Elena".to_string(),
            arabic_name: "إيلينا".to_string(),
            aliases: vec!["Captain Elena".to_string()],
            gender: "female".to_string(),
            pronoun_lock: "هي/تاء التأنيث".to_string(),
            speech_register: "formal".to_string(),
            addressing_notes: "يُخاطَب بلقب القائدة".to_string(),
            relationship_notes: "أخت مارك".to_string(),
            is_locked: true,
            created_at: 1.0,
            updated_at: 1.0,
        }],
        created_at: 1.0,
        updated_at: 1.0,
    };
    let created = db.create_series_bible(&bible).expect("create bible");
    assert_eq!(created.characters.len(), 1);
    assert_eq!(db.list_series_bibles().expect("list").len(), 1);

    let proj = Project {
        id: "proj-sb".to_string(),
        name: "Ep 1".to_string(),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    db.create_project(&proj).expect("create proj");
    assert!(db.bind_project_series_bible("proj-sb", Some("sb-1")).expect("bind"));
    assert_eq!(
        db.get_project("proj-sb")
            .expect("get")
            .expect("exists")
            .series_bible_id
            .as_deref(),
        Some("sb-1")
    );

    let cfg: TranslationConfig = serde_json::from_str("{}").expect("cfg");
    let job = BatchJob {
        id: "b-sb".to_string(),
        folder_path: "C:/s1".to_string(),
        name: "S1".to_string(),
        status: BatchJobStatus::Idle,
        config: cfg,
        output_mode: BatchOutputMode::SubtitleOnly,
        sub_format: BatchSubFormat::Ass,
        continue_on_error: true,
        output_dir: None,
        output_suffix: ".ara".to_string(),
        glossary_project_id: None,
        work_id: None,
        series_bible_id: Some("sb-1".to_string()),
        preserve_source_style: true,
        bidi_rlm_anchor: false,
        run_qa_gate: true,
        auto_fix_before_export: false,
        pause_export_on_errors: false,
        created_at: 1.0,
        updated_at: 1.0,
        current_episode_index: 0,
        total_episodes: 0,
        completed_episodes: 0,
        failed_episodes: 0,
        episodes: vec![],
    };
    db.save_batch_job(&job).expect("save batch");

    // TM upsert & lookup.
    let saved_tm = db
        .upsert_series_tm_entries(
            "sb-1",
            "ep-1",
            &[SeriesTmEntry {
                bible_id: "sb-1".to_string(),
                source_hash: "h1".to_string(),
                source_text: "Good morning, Captain.".to_string(),
                translated_text: "صباح الخير أيتها القائدة.".to_string(),
                episode_id: "ep-1".to_string(),
                updated_at: 1.0,
            }],
        )
        .expect("upsert tm");
    assert_eq!(saved_tm, 1);
    assert_eq!(db.count_series_tm_entries("sb-1").expect("count tm"), 1);
    let hits = db
        .lookup_series_tm("sb-1", &["h1".to_string(), "missing".to_string()])
        .expect("lookup tm");
    assert_eq!(hits.get("h1").map(String::as_str), Some("صباح الخير أيتها القائدة."));

    // Deleting bible clears project and batch dangling references in the same transaction.
    assert!(db.delete_series_bible("sb-1").expect("delete bible"));
    assert!(db.get_series_bible("sb-1").expect("get").is_none());
    assert!(db
        .get_project("proj-sb")
        .expect("get proj")
        .expect("exists")
        .series_bible_id
        .is_none());
    assert!(db
        .get_batch_job("b-sb")
        .expect("get batch")
        .expect("exists")
        .series_bible_id
        .is_none());
    assert_eq!(db.count_series_tm_entries("sb-1").expect("count tm after"), 0);
}

#[test]
fn test_import_series_bible_from_work_idempotent_and_non_destructive() {
    use subnova_core::{
        CharacterGender, CharacterRelationship, CharacterRole, EntryOrigin, ImportFromWorkRequest,
        MediaWorkType, SpeechFormality, WorkArchiveItem, WorkCharacter,
    };
    use subnova_db::series_bible_db::ImportFromWorkError;

    let dir = TempDir::new().expect("tempdir");
    let db = Database::open(&dir.path().join("subnova.sqlite3")).expect("open");

    let work = WorkArchiveItem {
        id: "w-imp-1".to_string(),
        canonical_title: "Violet Archive".to_string(),
        arabic_title: "أرشيف فايوليت".to_string(),
        media_type: MediaWorkType::Anime,
        aliases: vec![],
        synopsis: "A dramatic story.".to_string(),
        world_rules: "Use dignified MSA.".to_string(),
        default_style_preset: Some("documentary".to_string()),
        cover_url: String::new(),
        sources: vec![],
        origin: EntryOrigin::Manual,
        characters: vec![
            WorkCharacter {
                id: "wc-1".to_string(),
                work_id: "w-imp-1".to_string(),
                source_name: "Violet".to_string(),
                arabic_name: "فايوليت".to_string(),
                aliases: vec!["Auto Memory Doll".to_string()],
                gender: CharacterGender::Female,
                role: CharacterRole::Main,
                is_pinned: true,
                personality: String::new(),
                speech_style: String::new(),
                formality: SpeechFormality::Military,
                address_rules: "تخاطب الرائد باحترام".to_string(),
                relationships: vec![CharacterRelationship {
                    target_name: "Gilbert".to_string(),
                    relation: "قائد".to_string(),
                    address_style: "رسمي".to_string(),
                }],
                catchphrases: vec![],
                notes: "تحب الكتابة".to_string(),
                origin: EntryOrigin::Manual,
                is_locked: true,
                created_at: 1.0,
                updated_at: 1.0,
            },
            WorkCharacter {
                id: "wc-empty".to_string(),
                work_id: "w-imp-1".to_string(),
                source_name: "   ".to_string(),
                arabic_name: "مجهول".to_string(),
                aliases: vec![],
                gender: CharacterGender::Unknown,
                role: CharacterRole::Minor,
                is_pinned: false,
                personality: String::new(),
                speech_style: String::new(),
                formality: SpeechFormality::Casual,
                address_rules: String::new(),
                relationships: vec![],
                catchphrases: vec![],
                notes: String::new(),
                origin: EntryOrigin::Manual,
                is_locked: false,
                created_at: 1.0,
                updated_at: 1.0,
            },
        ],
        terms: vec![],
        created_at: 1.0,
        updated_at: 1.0,
        last_researched_at: None,
    };
    db.save_work(&work).expect("save work");

    let proj = Project {
        id: "proj-imp".to_string(),
        name: "Ep 1".to_string(),
        work_id: Some("w-imp-1".to_string()),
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
        created_at: 1.0,
        updated_at: 1.0,
        cues: vec![],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    db.create_project(&proj).expect("create project");

    // 1. Missing work returns typed error.
    let err_missing = db
        .import_series_bible_from_work(&ImportFromWorkRequest {
            work_id: "missing-work".to_string(),
            target_bible_id: None,
            bind_project_id: None,
        })
        .expect("db ok");
    assert_eq!(
        err_missing,
        Err(ImportFromWorkError::WorkNotFound("missing-work".to_string()))
    );

    // 2. Clean initial import skips empty source_name, normalizes formality, joins rel+notes, binds project.
    let first = db
        .import_series_bible_from_work(&ImportFromWorkRequest {
            work_id: "w-imp-1".to_string(),
            target_bible_id: None,
            bind_project_id: Some("proj-imp".to_string()),
        })
        .expect("db ok")
        .expect("import ok");
    assert!(first.created_bible);
    assert_eq!(first.characters_imported, 1);
    assert_eq!(first.characters_updated, 0);
    assert_eq!(first.characters_preserved, 0);
    assert_eq!(first.bound_project_id.as_deref(), Some("proj-imp"));
    assert_eq!(first.bible.default_formality, "formal");
    assert_eq!(first.bible.characters[0].speech_register, "military");
    assert_eq!(first.bible.characters[0].pronoun_lock, "هي/تاء التأنيث");
    assert_eq!(
        first.bible.characters[0].relationship_notes,
        "Gilbert: قائد (رسمي) | تحب الكتابة"
    );
    assert_eq!(
        db.get_project("proj-imp")
            .expect("get proj")
            .expect("exists")
            .series_bible_id
            .as_deref(),
        Some(first.bible.id.as_str())
    );

    // 3. Immediate second sync is strictly idempotent.
    let second = db
        .import_series_bible_from_work(&ImportFromWorkRequest {
            work_id: "w-imp-1".to_string(),
            target_bible_id: Some(first.bible.id.clone()),
            bind_project_id: None,
        })
        .expect("db ok")
        .expect("import ok");
    assert!(!second.created_bible);
    assert_eq!(second.characters_imported, 0);
    assert_eq!(second.characters_updated, 0);
    assert_eq!(second.characters_preserved, 1);

    // 4. Manual user edits are never overwritten during re-sync.
    let mut edited_bible = second.bible.clone();
    edited_bible.world_notes = "USER CUSTOM WORLD NOTE".to_string();
    db.update_series_bible(&edited_bible).expect("update bible");
    let mut edited_card = edited_bible.characters[0].clone();
    edited_card.speech_register = "royal".to_string();
    edited_card.addressing_notes = "USER ADDRESSING".to_string();
    edited_card.relationship_notes = "USER REL".to_string();
    edited_card.pronoun_lock = "USER PRONOUN".to_string();
    db.upsert_character_card(&edited_card).expect("update card");

    let third = db
        .import_series_bible_from_work(&ImportFromWorkRequest {
            work_id: "w-imp-1".to_string(),
            target_bible_id: Some(first.bible.id.clone()),
            bind_project_id: None,
        })
        .expect("db ok")
        .expect("import ok");
    assert_eq!(third.bible.world_notes, "USER CUSTOM WORLD NOTE");
    assert_eq!(third.characters_preserved, 1);
    let c0 = &third.bible.characters[0];
    assert_eq!(c0.speech_register, "royal");
    assert_eq!(c0.addressing_notes, "USER ADDRESSING");
    assert_eq!(c0.relationship_notes, "USER REL");
    assert_eq!(c0.pronoun_lock, "USER PRONOUN");

    // 5. Missing target_bible_id returns typed error.
    let err_bible = db
        .import_series_bible_from_work(&ImportFromWorkRequest {
            work_id: "w-imp-1".to_string(),
            target_bible_id: Some("no-such-bible".to_string()),
            bind_project_id: None,
        })
        .expect("db ok");
    assert_eq!(
        err_bible,
        Err(ImportFromWorkError::TargetBibleNotFound(
            "no-such-bible".to_string()
        ))
    );
}
