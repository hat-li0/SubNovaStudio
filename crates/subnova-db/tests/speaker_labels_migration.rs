use rusqlite::Connection;
use std::collections::HashSet;
use std::fs;
use subnova_core::{
    CueLabelPatchItem, CueReviewStatus, GenderLabel, LabelSource, Project, SubtitleCue,
    WordTiming,
};
use subnova_db::projects_db::{CueUpdate, SnapshotCueEntry};
use subnova_db::{Database, CURRENT_SCHEMA_VERSION};

fn column_names(conn: &Connection, table: &str) -> HashSet<String> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})")).unwrap();
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap();
    let mut out = HashSet::new();
    for col in rows {
        out.insert(col.unwrap());
    }
    out
}

fn create_v3_database(db_path: &std::path::Path) {
    // Open once via Database::open, then reconstruct a genuine v3 schema without v4 columns.
    // Even simpler: execute the exact v3 schema directly so no v4 migration runs beforehand.
    let conn = Connection::open(db_path).unwrap();
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        );

        CREATE TABLE projects (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            work_id TEXT,
            series_bible_id TEXT,
            media_path TEXT,
            media_duration_sec REAL,
            source_dir TEXT,
            original_filename TEXT,
            raw_ass_header TEXT,
            source_lang TEXT,
            target_lang TEXT,
            style_preset TEXT,
            created_at REAL,
            updated_at REAL,
            speaker_map_json TEXT
        );

        CREATE TABLE cues (
            id INTEGER NOT NULL,
            project_id TEXT NOT NULL,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            text TEXT NOT NULL,
            translated_text TEXT,
            speaker TEXT,
            style TEXT,
            layer INTEGER,
            margin_l INTEGER,
            margin_r INTEGER,
            margin_v INTEGER,
            effect TEXT,
            raw_tags TEXT,
            review_status TEXT,
            word_timings_json TEXT,
            PRIMARY KEY (project_id, id),
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        );

        CREATE TABLE glossary (
            project_id TEXT NOT NULL,
            term TEXT NOT NULL,
            target TEXT NOT NULL,
            notes TEXT,
            gender TEXT,
            category TEXT,
            keep_original INTEGER DEFAULT 0,
            PRIMARY KEY (project_id, term),
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        );

        INSERT INTO schema_migrations (version, name, applied_at) VALUES (1, 'baseline_v1', 100);
        INSERT INTO schema_migrations (version, name, applied_at) VALUES (2, 'series_bible_v2', 101);
        INSERT INTO schema_migrations (version, name, applied_at) VALUES (3, 'studio_v21_to_v23_v3', 102);

        INSERT INTO projects (
            id, name, source_lang, target_lang, style_preset, created_at, updated_at
        ) VALUES ('p-v3', 'Legacy Episode', 'English', 'Arabic', 'modern_standard_arabic', 100.0, 100.0);

        INSERT INTO cues (
            id, project_id, start_ms, end_ms, text, translated_text, review_status
        ) VALUES (1, 'p-v3', 0, 2000, 'Hello there.', 'أهلاً بك.', 'draft');

        PRAGMA user_version = 3;
        ",
    )
    .unwrap();
}

fn make_sample_project(id: &str) -> Project {
    Project {
        id: id.to_string(),
        name: "Test Episode".to_string(),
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
        created_at: 100.0,
        updated_at: 100.0,
        cues: vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                text: "Watch out, Sakura!".to_string(),
                translated_text: "احذري يا ساكورا!".to_string(),
                speaker: Some("Naruto".to_string()),
                review_status: CueReviewStatus::Draft,
                word_timings: Some(vec![WordTiming {
                    word: "Watch".to_string(),
                    start_ms: 0,
                    end_ms: 300,
                    probability: Some(0.95),
                }]),
                classified_speaker: Some("Naruto".to_string()),
                speaker_gender: Some(GenderLabel::Male),
                addressee: Some("Sakura".to_string()),
                addressee_gender: Some(GenderLabel::Female),
                label_confidence: Some(0.92),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2000,
                end_ms: 3500,
                text: "I am ready.".to_string(),
                translated_text: "أنا مستعدة.".to_string(),
                speaker: Some("Sakura".to_string()),
                review_status: CueReviewStatus::Draft,
                classified_speaker: Some("Sakura".to_string()),
                speaker_gender: Some(GenderLabel::Female),
                addressee: Some("Naruto".to_string()),
                addressee_gender: Some(GenderLabel::Male),
                label_confidence: Some(0.88),
                label_source: Some(LabelSource::Manual),
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                start_ms: 4000,
                end_ms: 5500,
                text: "Stay focused.".to_string(),
                translated_text: "ابْقَيَا مركزَيْن.".to_string(),
                speaker: Some("Kakashi".to_string()),
                review_status: CueReviewStatus::Locked,
                classified_speaker: Some("Kakashi".to_string()),
                speaker_gender: Some(GenderLabel::Male),
                addressee: Some("Team 7".to_string()),
                addressee_gender: Some(GenderLabel::Plural),
                label_confidence: Some(0.99),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            },
        ],
        glossary: Vec::new(),
        speaker_map: Default::default(),
    }
}

#[test]
fn v3_to_v4_migration_backs_up_and_adds_nullable_columns() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("legacy_v3.sqlite3");
    create_v3_database(&db_path);

    let db = Database::open(&db_path).unwrap();
    let conn = db.conn().unwrap();

    let version: i64 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
    assert_eq!(version, 4);

    let cols = column_names(&conn, "cues");
    for col in [
        "classified_speaker",
        "speaker_gender",
        "addressee",
        "addressee_gender",
        "label_confidence",
        "label_source",
    ] {
        assert!(cols.contains(col), "missing column {col}");
    }

    let mig_name: String = conn
        .query_row(
            "SELECT name FROM schema_migrations WHERE version = 4",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(mig_name, "speaker_classification_v4");

    let backups_dir = dir.path().join("backups");
    let backup_names: Vec<String> = fs::read_dir(&backups_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        backup_names
            .iter()
            .any(|n| n.contains("speaker_classification_v4_migration") && n.ends_with(".sqlite3.bak")),
        "expected v4 backup tag, got {backup_names:?}"
    );

    let project = db.get_project("p-v3").unwrap().unwrap();
    assert_eq!(project.cues.len(), 1);
    let cue = &project.cues[0];
    assert_eq!(cue.classified_speaker, None);
    assert_eq!(cue.speaker_gender, None);
    assert_eq!(cue.addressee, None);
    assert_eq!(cue.addressee_gender, None);
    assert_eq!(cue.label_confidence, None);
    assert_eq!(cue.label_source, None);
}

#[test]
fn save_project_update_cue_and_timing_preserve_classification_labels() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("preserve.sqlite3")).unwrap();
    let project = make_sample_project("p-save");
    db.save_project(&project).unwrap();

    // Reload and verify all 6 classification fields round-trip.
    let loaded = db.get_project("p-save").unwrap().unwrap();
    let c1 = &loaded.cues[0];
    assert_eq!(c1.classified_speaker.as_deref(), Some("Naruto"));
    assert_eq!(c1.speaker_gender, Some(GenderLabel::Male));
    assert_eq!(c1.addressee.as_deref(), Some("Sakura"));
    assert_eq!(c1.addressee_gender, Some(GenderLabel::Female));
    assert!((c1.label_confidence.unwrap() - 0.92).abs() < 1e-5);
    assert_eq!(c1.label_source, Some(LabelSource::AiPrepass));
    assert_eq!(c1.word_timings.as_ref().map(|w| w.len()), Some(1));

    // Re-saving loaded project must not wipe labels.
    db.save_project(&loaded).unwrap();

    // update_cue must preserve labels & word_timings in both return value and DB.
    let updated = db
        .update_cue(
            "p-save",
            1,
            CueUpdate {
                translated_text: Some("انتبهي يا ساكورا!".to_string()),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(updated.translated_text, "انتبهي يا ساكورا!");
    assert_eq!(updated.classified_speaker.as_deref(), Some("Naruto"));
    assert_eq!(updated.speaker_gender, Some(GenderLabel::Male));
    assert_eq!(updated.addressee.as_deref(), Some("Sakura"));
    assert_eq!(updated.addressee_gender, Some(GenderLabel::Female));
    assert!((updated.label_confidence.unwrap() - 0.92).abs() < 1e-5);
    assert_eq!(updated.label_source, Some(LabelSource::AiPrepass));
    assert_eq!(updated.word_timings.as_ref().map(|w| w.len()), Some(1));

    // update_cue_timing must also preserve labels & word_timings.
    let retimed = db
        .update_cue_timing("p-save", 1, 100, 1600, true)
        .unwrap()
        .unwrap();
    assert_eq!(retimed.start_ms, 100);
    assert_eq!(retimed.classified_speaker.as_deref(), Some("Naruto"));
    assert_eq!(retimed.label_source, Some(LabelSource::AiPrepass));
    assert_eq!(retimed.word_timings.as_ref().map(|w| w.len()), Some(1));

    let fetched = db.get_cues_by_ids("p-save", &[3, 1]).unwrap();
    assert_eq!(fetched.len(), 2);
    assert_eq!(fetched[0].id, 1);
    assert_eq!(fetched[1].id, 3);
    assert!(db.get_cues_by_ids("p-save", &[]).unwrap().is_empty());
}

#[test]
fn update_and_clear_cue_labels_respect_three_state_and_locks() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("labels.sqlite3")).unwrap();
    db.save_project(&make_sample_project("p-labels")).unwrap();

    // Patch cue 1 (draft): trim speaker, clear addressee, clamp confidence, mark manual.
    // Patch cue 3 (locked): must be skipped.
    // Patch cue 999 (missing): ignored silently.
    let patches = vec![
        CueLabelPatchItem {
            cue_id: 1,
            classified_speaker: Some(Some("  Uzumaki Naruto  ".to_string())),
            speaker_gender: None, // keep existing Male
            addressee: Some(None), // clear
            addressee_gender: Some(Some(GenderLabel::Unknown)),
            label_confidence: Some(Some(1.5)), // clamped to 1.0
            label_source: None,
        },
        CueLabelPatchItem {
            cue_id: 3,
            classified_speaker: Some(Some("Someone Else".to_string())),
            ..Default::default()
        },
        CueLabelPatchItem {
            cue_id: 999,
            classified_speaker: Some(Some("Ghost".to_string())),
            ..Default::default()
        },
    ];
    let (updated_count, skipped) = db
        .update_cue_labels_immediate("p-labels", &patches, true)
        .unwrap();
    assert_eq!(updated_count, 1);
    assert_eq!(skipped, vec![3]);

    let loaded = db.get_project("p-labels").unwrap().unwrap();
    let c1 = &loaded.cues[0];
    assert_eq!(c1.classified_speaker.as_deref(), Some("Uzumaki Naruto"));
    assert_eq!(c1.speaker_gender, Some(GenderLabel::Male));
    assert_eq!(c1.addressee, None);
    assert_eq!(c1.addressee_gender, Some(GenderLabel::Unknown));
    assert!((c1.label_confidence.unwrap() - 1.0).abs() < 1e-5);
    assert_eq!(c1.label_source, Some(LabelSource::Manual));

    // Locked cue 3 unchanged.
    let c3 = &loaded.cues[2];
    assert_eq!(c3.classified_speaker.as_deref(), Some("Kakashi"));
    assert_eq!(c3.label_source, Some(LabelSource::AiPrepass));

    // Clear all 5 semantic fields + explicit clear source with mark_manual=true keeps label_source=None.
    let clear_patch = vec![CueLabelPatchItem {
        cue_id: 1,
        classified_speaker: Some(None),
        speaker_gender: Some(None),
        addressee: Some(None),
        addressee_gender: Some(None),
        label_confidence: Some(None),
        label_source: Some(None),
    }];
    let (cleared_via_patch, _) = db
        .update_cue_labels_immediate("p-labels", &clear_patch, true)
        .unwrap();
    assert_eq!(cleared_via_patch, 1);
    let c1_after = db.get_cues_by_ids("p-labels", &[1]).unwrap();
    assert_eq!(c1_after[0].label_source, None);

    // Re-seed cue 1 as ai_prepass so we can test clear_cue_labels_immediate(ai_only=true).
    db.update_cue_labels_immediate(
        "p-labels",
        &[CueLabelPatchItem {
            cue_id: 1,
            classified_speaker: Some(Some("Naruto".to_string())),
            label_source: Some(Some(LabelSource::AiPrepass)),
            ..Default::default()
        }],
        false,
    )
    .unwrap();

    let (cleared_ai, skipped_ai) = db
        .clear_cue_labels_immediate("p-labels", true, None)
        .unwrap();
    assert_eq!(cleared_ai, vec![1]);
    assert_eq!(skipped_ai, vec![3]);

    // Cue 2 is manual, so ai_only=true left it intact.
    let c2 = &db.get_cues_by_ids("p-labels", &[2]).unwrap()[0];
    assert_eq!(c2.classified_speaker.as_deref(), Some("Sakura"));
    assert_eq!(c2.label_source, Some(LabelSource::Manual));

    // Subset clear with ai_only=false clears cue 2 and skips locked cue 3.
    let (cleared_all, skipped_all) = db
        .clear_cue_labels_immediate("p-labels", false, Some(&[2, 3]))
        .unwrap();
    assert_eq!(cleared_all, vec![2]);
    assert_eq!(skipped_all, vec![3]);
    let c2_after = &db.get_cues_by_ids("p-labels", &[2]).unwrap()[0];
    assert_eq!(c2_after.classified_speaker, None);
    assert_eq!(c2_after.label_source, None);
}

#[test]
fn snapshot_backward_compat_and_v4_label_restore_respect_locks() {
    // Legacy v3 SnapshotCueEntry JSON without any classification fields must deserialize cleanly.
    let legacy_json = r#"{"cue_id":7,"translated_text":"مرحبا","review_status":"reviewed"}"#;
    let entry: SnapshotCueEntry = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(entry.cue_id, 7);
    assert_eq!(entry.translated_text, "مرحبا");
    assert_eq!(entry.review_status, CueReviewStatus::Reviewed);
    assert_eq!(entry.classified_speaker, None);
    assert_eq!(entry.speaker_gender, None);
    assert_eq!(entry.addressee, None);
    assert_eq!(entry.addressee_gender, None);
    assert_eq!(entry.label_confidence, None);
    assert_eq!(entry.label_source, None);

    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("snap.sqlite3")).unwrap();
    db.save_project(&make_sample_project("p-snap")).unwrap();

    let snap = db
        .create_project_snapshot("p-snap", "Before classify", "pre_classify", "test-model")
        .unwrap()
        .unwrap();
    assert_eq!(snap.cue_count, 3);

    // Mutate only labels on cue 1 (translated_text unchanged) and mutate cue 3 directly via SQL to verify lock skip.
    db.update_cue_labels_immediate(
        "p-snap",
        &[CueLabelPatchItem {
            cue_id: 1,
            classified_speaker: Some(Some("WrongSpeaker".to_string())),
            speaker_gender: Some(Some(GenderLabel::Female)),
            label_confidence: Some(Some(0.25)),
            label_source: Some(Some(LabelSource::Manual)),
            ..Default::default()
        }],
        false,
    )
    .unwrap();
    {
        let conn = db.conn().unwrap();
        conn.execute(
            "UPDATE cues SET classified_speaker = 'LockedChanged' WHERE project_id = 'p-snap' AND id = 3",
            [],
        )
        .unwrap();
    }

    let restore = db
        .restore_project_snapshot("p-snap", &snap.id, None)
        .unwrap()
        .unwrap();
    // Only cue 1 differed (cue 2 unchanged, cue 3 locked & skipped).
    assert_eq!(restore.restored_count, 1);
    assert_eq!(restore.skipped_locked_ids, vec![3]);

    let after = db.get_project("p-snap").unwrap().unwrap();
    let c1 = &after.cues[0];
    assert_eq!(c1.classified_speaker.as_deref(), Some("Naruto"));
    assert_eq!(c1.speaker_gender, Some(GenderLabel::Male));
    assert!((c1.label_confidence.unwrap() - 0.92).abs() < 1e-5);
    assert_eq!(c1.label_source, Some(LabelSource::AiPrepass));

    // Locked cue 3 remained untouched.
    assert_eq!(
        after.cues[2].classified_speaker.as_deref(),
        Some("LockedChanged")
    );
}
