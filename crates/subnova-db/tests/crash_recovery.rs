use rusqlite::Connection;
use subnova_core::{CueReviewStatus, Project, SubtitleCue};
use subnova_db::{Database, CURRENT_SCHEMA_VERSION};

fn make_cue(id: i64, text: &str, translated_text: &str) -> SubtitleCue {
    SubtitleCue {
        id,
        start_ms: (id - 1) * 2000,
        end_ms: id * 2000 - 100,
        text: text.to_string(),
        translated_text: translated_text.to_string(),
        speaker: None,
        style: Some("Default".to_string()),
        layer: 0,
        margin_l: 0,
        margin_r: 0,
        margin_v: 0,
        effect: String::new(),
        raw_tags: String::new(),
        review_status: CueReviewStatus::Draft,
        word_timings: None,
        ..SubtitleCue::default()
    }
}

#[test]
fn adopts_unversioned_legacy_database_idempotently() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("legacy.sqlite3");

    // Seed a pre-migration unversioned SQLite DB (user_version == 0, old columns).
    {
        let conn = Connection::open(&db_path).expect("open raw sqlite");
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
            VALUES ('legacy-1', 'Legacy Project', 'English', 'Arabic', 'modern_standard_arabic', 100.0, 200.0);
            INSERT INTO cues (id, project_id, start_ms, end_ms, text, translated_text)
            VALUES (1, 'legacy-1', 0, 1500, 'Hello', 'مرحبا');
            INSERT INTO cues (id, project_id, start_ms, end_ms, text, translated_text)
            VALUES (2, 'legacy-1', 2000, 3500, 'World', '');
            ",
        )
        .expect("seed legacy schema");

        let uv: i64 = conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("query user_version");
        assert_eq!(uv, 0);
    }

    // First open adopts the legacy DB to v1 baseline and takes a backup.
    let db = Database::open(&db_path).expect("first open");
    let first_applied_at: i64 = {
        let conn = db.conn().expect("conn");
        let uv: i64 = conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("query user_version");
        assert_eq!(uv, CURRENT_SCHEMA_VERSION);

        let (version, name, applied_at): (i64, String, i64) = conn
            .query_row(
                "SELECT version, name, applied_at FROM schema_migrations WHERE version = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("schema_migrations row");
        assert_eq!(version, 1);
        assert_eq!(name, "baseline_v1");
        assert!(applied_at >= 0);
        applied_at
    };

    let proj = db
        .get_project("legacy-1")
        .expect("get_project")
        .expect("project exists");
    assert_eq!(proj.cues.len(), 2);
    assert_eq!(proj.cues[0].translated_text, "مرحبا");
    assert_eq!(proj.cues[1].translated_text, "");
    assert_eq!(proj.cues[0].review_status, CueReviewStatus::Draft);

    // Confirm pre-migration backup was created.
    let backups_dir = dir.path().join("backups");
    let backup_count = std::fs::read_dir(&backups_dir)
        .expect("backups dir")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".sqlite3.bak"))
        .count();
    assert!(backup_count >= 1, "expected pre-migration backup file");

    drop(db);

    // Reopen twice to verify idempotency.
    for _ in 0..2 {
        let db_again = Database::open(&db_path).expect("reopen");
        let conn = db_again.conn().expect("conn");
        let uv: i64 = conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(uv, CURRENT_SCHEMA_VERSION);

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| row.get(0))
            .expect("count migrations");
        assert_eq!(count, CURRENT_SCHEMA_VERSION);

        let applied_at: i64 = conn
            .query_row(
                "SELECT applied_at FROM schema_migrations WHERE version = 1",
                [],
                |row| row.get(0),
            )
            .expect("applied_at");
        assert_eq!(applied_at, first_applied_at);
    }
}

#[test]
fn adopts_full_schema_with_zero_user_version_idempotently() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("unversioned_full.sqlite3");

    {
        let db = Database::open(&db_path).expect("initial open");
        let conn = db.conn().expect("conn");
        conn.execute_batch(
            "
            DROP TABLE schema_migrations;
            PRAGMA user_version = 0;
            ",
        )
        .expect("reset version tracking");
    }

    let db = Database::open(&db_path).expect("reopen to adopt");
    let conn = db.conn().expect("conn");
    let uv: i64 = conn
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .expect("user_version");
    assert_eq!(uv, CURRENT_SCHEMA_VERSION);

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM schema_migrations WHERE version = 1", [], |row| {
            row.get(0)
        })
        .expect("count migrations");
    assert_eq!(count, 1);
}

#[test]
fn abrupt_drop_without_checkpoint_preserves_wal_and_resumes_at_cue_6() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("crash_resume.sqlite3");

    // Simulate mid-job execution and abrupt drop without checkpoint_truncate.
    {
        let db = Database::open(&db_path).expect("open db");
        {
            let conn = db.conn().expect("conn");
            let mode: String = conn
                .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
                .expect("journal_mode");
            assert_eq!(mode.to_lowercase(), "wal");
            let busy: i64 = conn
                .query_row("PRAGMA busy_timeout;", [], |row| row.get(0))
                .expect("busy_timeout");
            assert_eq!(busy, 5000);
            let fk: i64 = conn
                .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))
                .expect("foreign_keys");
            assert_eq!(fk, 1);
        }

        let cues: Vec<SubtitleCue> = (1..=10)
            .map(|i| make_cue(i, &format!("Source line {i}"), ""))
            .collect();
        let project = Project {
            id: "proj-crash".to_string(),
            name: "Crash Recovery Test".to_string(),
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
            glossary: Vec::new(),
            speaker_map: Default::default(),
        };
        db.save_project(&project).expect("save_project");

        // Persist cues 1..=5 (using both per-cue and batch update paths).
        let first_four: Vec<(i64, String)> = (1..=4)
            .map(|i| (i, format!("ترجمة {i}")))
            .collect();
        let updated = db
            .update_cues_translations("proj-crash", &first_four)
            .expect("update_cues_translations");
        assert_eq!(updated, 4);

        let cue5 = db
            .update_cue(
                "proj-crash",
                5,
                subnova_db::projects_db::CueUpdate {
                    translated_text: Some("ترجمة 5".to_string()),
                    ..Default::default()
                },
            )
            .expect("update_cue 5");
        assert!(cue5.is_some());

        db.upsert_translation_checkpoint("proj-crash", "job-1", "running", 5)
            .expect("upsert checkpoint");

        // Abrupt drop WITHOUT checkpoint_truncate.
    }

    // Reopen and verify WAL durability + clean resume starting at cue 6.
    let db = Database::open(&db_path).expect("reopen after crash");
    {
        let conn = db.conn().expect("conn");
        let mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .expect("journal_mode");
        assert_eq!(mode.to_lowercase(), "wal");
    }

    let proj = db
        .get_project("proj-crash")
        .expect("get_project")
        .expect("project exists");
    assert_eq!(proj.cues.len(), 10);

    for cue in proj.cues.iter().filter(|c| c.id <= 5) {
        assert_eq!(cue.translated_text, format!("ترجمة {}", cue.id));
    }
    let remaining_ids: Vec<i64> = proj
        .cues
        .iter()
        .filter(|c| c.translated_text.trim().is_empty())
        .map(|c| c.id)
        .collect();
    assert_eq!(remaining_ids, vec![6, 7, 8, 9, 10]);

    let checkpoint = db
        .get_translation_checkpoint("proj-crash")
        .expect("get checkpoint")
        .expect("checkpoint exists");
    assert_eq!(checkpoint.last_completed_cue_id, Some(5));

    // Resume translating cues 6..=10 and confirm completion.
    let rest: Vec<(i64, String)> = remaining_ids
        .iter()
        .map(|id| (*id, format!("ترجمة {id}")))
        .collect();
    let updated_rest = db
        .update_cues_translations("proj-crash", &rest)
        .expect("resume update_cues_translations");
    assert_eq!(updated_rest, 5);

    let final_proj = db
        .get_project("proj-crash")
        .expect("get_project")
        .expect("project exists");
    assert!(final_proj
        .cues
        .iter()
        .all(|c| !c.translated_text.trim().is_empty()));
}
