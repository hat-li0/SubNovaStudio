#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod batch_db;
pub mod projects_db;
pub mod series_bible_db;
pub mod works_db;

use r2d2::{CustomizeConnection, Pool};
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const SQLITE_IN_CHUNK_SIZE: usize = 400;
pub const CURRENT_SCHEMA_VERSION: i64 = 6;
const V1_BASELINE_NAME: &str = "baseline_v1";
const V2_SERIES_BIBLE_NAME: &str = "series_bible_v2";
const V3_STUDIO_MULTIMODAL_NAME: &str = "studio_v21_to_v23_v3";
const V4_SPEAKER_CLASSIFICATION_NAME: &str = "speaker_classification_v4";
const V5_MANUAL_EDIT_TRACKING_NAME: &str = "manual_edit_tracking_v5";
const V6_MULTILINGUAL_AND_BATCH_CUES_NAME: &str = "multilingual_and_batch_cues_v6";

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Pool error: {0}")]
    Pool(#[from] r2d2::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Blocking task join error: {0}")]
    Join(String),
}

pub type DbResult<T> = Result<T, DbError>;

#[derive(Debug, Clone, Copy)]
struct PragmaCustomizer;

impl CustomizeConnection<Connection, rusqlite::Error> for PragmaCustomizer {
    fn on_acquire(&self, conn: &mut Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "
            PRAGMA busy_timeout = 5000;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -16000;
            PRAGMA wal_autocheckpoint = 1000;
            PRAGMA mmap_size = 67108864;
            PRAGMA foreign_keys = ON;
            ",
        )?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Database {
    pool: Pool<SqliteConnectionManager>,
    db_path: PathBuf,
}

impl Database {
    pub fn open(db_path: &Path) -> DbResult<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let manager = SqliteConnectionManager::file(db_path);
        let pool = Pool::builder()
            .max_size(8)
            .connection_customizer(Box::new(PragmaCustomizer))
            .build(manager)?;

        let db = Self {
            pool,
            db_path: db_path.to_path_buf(),
        };
        {
            let conn = db.conn()?;
            let mode: String = conn.query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))?;
            if !mode.eq_ignore_ascii_case("wal") {
                tracing::warn!("SQLite journal_mode is '{mode}', expected 'wal'");
            }
        }
        db.init_schema()?;
        Ok(db)
    }

    pub fn checkpoint_truncate(&self) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    pub fn conn(&self) -> DbResult<r2d2::PooledConnection<SqliteConnectionManager>> {
        Ok(self.pool.get()?)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub async fn run_blocking<F, T>(&self, f: F) -> DbResult<T>
    where
        F: FnOnce(&Database) -> DbResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || f(&db))
            .await
            .map_err(|e| DbError::Join(e.to_string()))?
    }

    pub fn init_schema(&self) -> DbResult<()> {
        let conn = self.conn()?;

        if get_user_version(&conn)? == CURRENT_SCHEMA_VERSION && table_exists(&conn, "projects")? {
            return Ok(());
        }

        let needs_projects_migration = table_exists(&conn, "projects")? && {
            let cols = table_columns(&conn, "projects")?;
            !cols.contains("source_dir")
                || !cols.contains("original_filename")
                || !cols.contains("raw_ass_header")
                || !cols.contains("work_id")
        };

        let needs_v2_migration =
            table_exists(&conn, "projects")? && get_user_version(&conn)? < CURRENT_SCHEMA_VERSION;

        if needs_projects_migration || needs_v2_migration {
            let tag = if needs_projects_migration {
                "projects_migration"
            } else if get_user_version(&conn)? >= 5 {
                "multilingual_and_batch_cues_v6_migration"
            } else if get_user_version(&conn)? >= 4 {
                "manual_edit_tracking_v5_migration"
            } else if get_user_version(&conn)? >= 3 {
                "speaker_classification_v4_migration"
            } else {
                "series_bible_v2_migration"
            };
            drop(conn);
            if let Err(err) = self.checkpoint_truncate() {
                tracing::warn!("Pre-migration WAL checkpoint failed: {err}");
            }
            let _ = backup_database_if_exists(&self.db_path, tag)?;
            let conn = self.conn()?;
            self.create_tables_and_migrate(&conn)?;
            return Ok(());
        }

        self.create_tables_and_migrate(&conn)
    }

    fn create_tables_and_migrate(&self, conn: &Connection) -> DbResult<()> {
        ensure_schema_migrations_table(conn)?;
        apply_v1_baseline(conn)?;
        apply_v2_series_bible(conn)?;
        apply_v3_multimodal(conn)?;
        apply_v4_speaker_classification(conn)?;
        apply_v5_manual_edit_tracking(conn)?;
        apply_v6_multilingual_and_batch_cues(conn)?;
        Ok(())
    }
}

fn ensure_schema_migrations_table(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        );
        ",
    )?;
    Ok(())
}

fn get_user_version(conn: &Connection) -> DbResult<i64> {
    Ok(conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?)
}

fn unix_timestamp_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn apply_v1_baseline(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS projects (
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

            CREATE TABLE IF NOT EXISTS cues (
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
                review_status TEXT DEFAULT 'draft',
                PRIMARY KEY (project_id, id),
                FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS glossary (
                project_id TEXT NOT NULL,
                term TEXT NOT NULL,
                target TEXT NOT NULL,
                notes TEXT,
                gender TEXT,
                category TEXT DEFAULT 'term',
                keep_original INTEGER DEFAULT 0,
                PRIMARY KEY (project_id, term),
                FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS translation_checkpoints (
                project_id TEXT PRIMARY KEY,
                job_id TEXT,
                status TEXT,
                last_completed_cue_id INTEGER,
                updated_at REAL,
                FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS translation_cache (
                cache_key TEXT PRIMARY KEY,
                source_text TEXT NOT NULL,
                translated_text TEXT NOT NULL,
                model TEXT,
                style_preset TEXT,
                updated_at REAL
            );

            CREATE TABLE IF NOT EXISTS session_translation_cache (
                session_id TEXT NOT NULL,
                target_lang TEXT NOT NULL,
                model TEXT NOT NULL,
                dedup_key TEXT NOT NULL,
                source_text TEXT NOT NULL DEFAULT '',
                translated_text TEXT NOT NULL,
                updated_at REAL,
                PRIMARY KEY (session_id, target_lang, model, dedup_key)
            );

            CREATE TABLE IF NOT EXISTS batch_jobs (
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
                bidi_rlm_anchor INTEGER DEFAULT 1,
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

            CREATE TABLE IF NOT EXISTS batch_episodes (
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
                qa_summary_json TEXT,
                PRIMARY KEY (batch_id, id),
                FOREIGN KEY (batch_id) REFERENCES batch_jobs(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS batch_episode_cues (
                batch_id TEXT NOT NULL,
                episode_id TEXT NOT NULL,
                cue_id INTEGER NOT NULL,
                translated_text TEXT NOT NULL,
                PRIMARY KEY (batch_id, episode_id, cue_id),
                FOREIGN KEY (batch_id) REFERENCES batch_jobs(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS works (
                id TEXT PRIMARY KEY,
                canonical_title TEXT NOT NULL,
                arabic_title TEXT DEFAULT '',
                media_type TEXT DEFAULT 'anime',
                aliases_json TEXT DEFAULT '[]',
                synopsis TEXT DEFAULT '',
                world_rules TEXT DEFAULT '',
                default_style_preset TEXT,
                cover_url TEXT DEFAULT '',
                sources_json TEXT DEFAULT '[]',
                origin TEXT DEFAULT 'manual',
                created_at REAL,
                updated_at REAL,
                last_researched_at REAL
            );

            CREATE TABLE IF NOT EXISTS work_characters (
                id TEXT PRIMARY KEY,
                work_id TEXT NOT NULL,
                source_name TEXT NOT NULL,
                arabic_name TEXT NOT NULL,
                aliases_json TEXT DEFAULT '[]',
                gender TEXT DEFAULT 'unknown',
                role TEXT DEFAULT 'supporting',
                is_pinned INTEGER DEFAULT 0,
                personality TEXT DEFAULT '',
                speech_style TEXT DEFAULT '',
                formality TEXT DEFAULT 'casual',
                address_rules TEXT DEFAULT '',
                relationships_json TEXT DEFAULT '[]',
                catchphrases_json TEXT DEFAULT '[]',
                notes TEXT DEFAULT '',
                origin TEXT DEFAULT 'manual',
                is_locked INTEGER DEFAULT 0,
                created_at REAL,
                updated_at REAL,
                FOREIGN KEY (work_id) REFERENCES works(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS work_terms (
                id TEXT PRIMARY KEY,
                work_id TEXT NOT NULL,
                term TEXT NOT NULL,
                target TEXT NOT NULL,
                plural_term TEXT DEFAULT '',
                plural_target TEXT DEFAULT '',
                category TEXT DEFAULT 'term',
                gender TEXT,
                notes TEXT DEFAULT '',
                forbidden_alternatives_json TEXT DEFAULT '[]',
                origin TEXT DEFAULT 'manual',
                is_locked INTEGER DEFAULT 0,
                created_at REAL,
                updated_at REAL,
                FOREIGN KEY (work_id) REFERENCES works(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_works_canonical_title ON works(canonical_title);
            CREATE INDEX IF NOT EXISTS idx_work_chars_work_id ON work_characters(work_id);
            CREATE INDEX IF NOT EXISTS idx_work_terms_work_id ON work_terms(work_id);

            CREATE TABLE IF NOT EXISTS project_snapshots (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                label TEXT NOT NULL,
                trigger_type TEXT NOT NULL DEFAULT 'manual',
                model_info TEXT NOT NULL DEFAULT '',
                cues_json TEXT NOT NULL,
                cue_count INTEGER NOT NULL DEFAULT 0,
                created_at REAL NOT NULL,
                FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_project_snapshots_proj_created
                ON project_snapshots(project_id, created_at DESC);
            ",
        )?;

        let proj_cols = table_columns(conn, "projects")?;
        if !proj_cols.contains("source_dir") {
            conn.execute("ALTER TABLE projects ADD COLUMN source_dir TEXT", [])?;
        }
        if !proj_cols.contains("original_filename") {
            conn.execute("ALTER TABLE projects ADD COLUMN original_filename TEXT", [])?;
        }
        if !proj_cols.contains("raw_ass_header") {
            conn.execute("ALTER TABLE projects ADD COLUMN raw_ass_header TEXT", [])?;
        }
        if !proj_cols.contains("work_id") {
            conn.execute("ALTER TABLE projects ADD COLUMN work_id TEXT", [])?;
        }

        let glos_cols = table_columns(conn, "glossary")?;
        if !glos_cols.contains("gender") {
            conn.execute("ALTER TABLE glossary ADD COLUMN gender TEXT", [])?;
        }
        if !glos_cols.contains("category") {
            conn.execute(
                "ALTER TABLE glossary ADD COLUMN category TEXT DEFAULT 'term'",
                [],
            )?;
        }
        if !glos_cols.contains("keep_original") {
            conn.execute(
                "ALTER TABLE glossary ADD COLUMN keep_original INTEGER DEFAULT 0",
                [],
            )?;
        }

        let cue_cols = table_columns(conn, "cues")?;
        if !cue_cols.contains("review_status") {
            conn.execute(
                "ALTER TABLE cues ADD COLUMN review_status TEXT DEFAULT 'draft'",
                [],
            )?;
        }

        let batch_job_cols = table_columns(conn, "batch_jobs")?;
        if !batch_job_cols.contains("run_qa_gate") {
            conn.execute(
                "ALTER TABLE batch_jobs ADD COLUMN run_qa_gate INTEGER DEFAULT 1",
                [],
            )?;
        }
        if !batch_job_cols.contains("auto_fix_before_export") {
            conn.execute(
                "ALTER TABLE batch_jobs ADD COLUMN auto_fix_before_export INTEGER DEFAULT 0",
                [],
            )?;
        }
        if !batch_job_cols.contains("pause_export_on_errors") {
            conn.execute(
                "ALTER TABLE batch_jobs ADD COLUMN pause_export_on_errors INTEGER DEFAULT 0",
                [],
            )?;
        }

        let batch_ep_cols = table_columns(conn, "batch_episodes")?;
        if !batch_ep_cols.contains("qa_summary_json") {
            conn.execute(
                "ALTER TABLE batch_episodes ADD COLUMN qa_summary_json TEXT",
                [],
            )?;
        }

        // Create indexes on migrated columns after ALTER TABLE statements succeed
        conn.execute_batch(
            "
            CREATE INDEX IF NOT EXISTS idx_projects_work_id ON projects(work_id);
            CREATE INDEX IF NOT EXISTS idx_cues_project_status ON cues(project_id, review_status);
            ",
        )?;

        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![1i64, V1_BASELINE_NAME, unix_timestamp_secs()],
        )?;

        Ok(())
}

fn apply_v2_series_bible(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS series_bibles (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            arabic_title TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            world_notes TEXT NOT NULL DEFAULT '',
            default_formality TEXT NOT NULL DEFAULT 'casual',
            created_at REAL NOT NULL,
            updated_at REAL NOT NULL
        );

        CREATE TABLE IF NOT EXISTS character_cards (
            id TEXT PRIMARY KEY,
            bible_id TEXT NOT NULL,
            name TEXT NOT NULL,
            arabic_name TEXT NOT NULL DEFAULT '',
            aliases_json TEXT NOT NULL DEFAULT '[]',
            gender TEXT NOT NULL DEFAULT 'unknown',
            pronoun_lock TEXT NOT NULL DEFAULT '',
            speech_register TEXT NOT NULL DEFAULT 'casual',
            addressing_notes TEXT NOT NULL DEFAULT '',
            relationship_notes TEXT NOT NULL DEFAULT '',
            is_locked INTEGER NOT NULL DEFAULT 1,
            created_at REAL NOT NULL,
            updated_at REAL NOT NULL,
            FOREIGN KEY (bible_id) REFERENCES series_bibles(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS series_tm_entries (
            bible_id TEXT NOT NULL,
            source_hash TEXT NOT NULL,
            source_text TEXT NOT NULL,
            translated_text TEXT NOT NULL,
            episode_id TEXT NOT NULL DEFAULT '',
            updated_at REAL NOT NULL,
            PRIMARY KEY (bible_id, source_hash),
            FOREIGN KEY (bible_id) REFERENCES series_bibles(id) ON DELETE CASCADE
        );
        ",
    )?;

    let proj_cols = table_columns(conn, "projects")?;
    if !proj_cols.contains("series_bible_id") {
        conn.execute("ALTER TABLE projects ADD COLUMN series_bible_id TEXT", [])?;
    }
    let batch_cols = table_columns(conn, "batch_jobs")?;
    if !batch_cols.contains("series_bible_id") {
        conn.execute("ALTER TABLE batch_jobs ADD COLUMN series_bible_id TEXT", [])?;
    }

    conn.execute_batch(
        "
        CREATE INDEX IF NOT EXISTS idx_character_cards_bible_id ON character_cards(bible_id);
        CREATE INDEX IF NOT EXISTS idx_series_tm_bible_id ON series_tm_entries(bible_id);
        CREATE INDEX IF NOT EXISTS idx_projects_series_bible_id ON projects(series_bible_id);
        CREATE INDEX IF NOT EXISTS idx_batch_jobs_series_bible_id ON batch_jobs(series_bible_id);
        ",
    )?;

    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![2i64, V2_SERIES_BIBLE_NAME, unix_timestamp_secs()],
    )?;

    if get_user_version(conn)? < 2 {
        conn.pragma_update(None, "user_version", 2i64)?;
    }

    Ok(())
}

fn apply_v3_multimodal(conn: &Connection) -> DbResult<()> {
    let cue_cols = table_columns(conn, "cues")?;
    if !cue_cols.contains("word_timings_json") {
        conn.execute("ALTER TABLE cues ADD COLUMN word_timings_json TEXT", [])?;
    }

    let proj_cols = table_columns(conn, "projects")?;
    if !proj_cols.contains("speaker_map_json") {
        conn.execute("ALTER TABLE projects ADD COLUMN speaker_map_json TEXT", [])?;
    }

    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![3i64, V3_STUDIO_MULTIMODAL_NAME, unix_timestamp_secs()],
    )?;

    if get_user_version(conn)? < 3 {
        conn.pragma_update(None, "user_version", 3i64)?;
    }

    Ok(())
}

fn apply_v4_speaker_classification(conn: &Connection) -> DbResult<()> {
    let cue_cols = table_columns(conn, "cues")?;
    for (col_name, col_type) in [
        ("classified_speaker", "TEXT"),
        ("speaker_gender", "TEXT"),
        ("addressee", "TEXT"),
        ("addressee_gender", "TEXT"),
        ("label_confidence", "REAL"),
        ("label_source", "TEXT"),
    ] {
        if !cue_cols.contains(col_name) {
            conn.execute(
                &format!("ALTER TABLE cues ADD COLUMN {col_name} {col_type}"),
                [],
            )?;
        }
    }

    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![4i64, V4_SPEAKER_CLASSIFICATION_NAME, unix_timestamp_secs()],
    )?;

    if get_user_version(conn)? < 4 {
        conn.pragma_update(None, "user_version", 4i64)?;
    }

    Ok(())
}

fn apply_v5_manual_edit_tracking(conn: &Connection) -> DbResult<()> {
    let cue_cols = table_columns(conn, "cues")?;
    if !cue_cols.contains("manually_edited") {
        conn.execute(
            "ALTER TABLE cues ADD COLUMN manually_edited INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }

    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![5i64, V5_MANUAL_EDIT_TRACKING_NAME, unix_timestamp_secs()],
    )?;

    if get_user_version(conn)? < 5 {
        conn.pragma_update(None, "user_version", 5i64)?;
    }

    Ok(())
}

fn apply_v6_multilingual_and_batch_cues(conn: &Connection) -> DbResult<()> {
    let cache_cols = table_columns(conn, "translation_cache")?;
    if !cache_cols.contains("source_lang") {
        conn.execute(
            "ALTER TABLE translation_cache ADD COLUMN source_lang TEXT NOT NULL DEFAULT 'en'",
            [],
        )?;
    }
    if !cache_cols.contains("target_lang") {
        conn.execute(
            "ALTER TABLE translation_cache ADD COLUMN target_lang TEXT NOT NULL DEFAULT 'ar'",
            [],
        )?;
    }

    let batch_cue_cols = table_columns(conn, "batch_episode_cues")?;
    for (col_name, col_type) in [
        ("review_status", "TEXT DEFAULT 'draft'"),
        ("classified_speaker", "TEXT"),
        ("speaker_gender", "TEXT"),
        ("addressee", "TEXT"),
        ("addressee_gender", "TEXT"),
        ("label_confidence", "REAL"),
        ("label_source", "TEXT"),
    ] {
        if !batch_cue_cols.contains(col_name) {
            conn.execute(
                &format!("ALTER TABLE batch_episode_cues ADD COLUMN {col_name} {col_type}"),
                [],
            )?;
        }
    }

    conn.execute(
        "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        rusqlite::params![6i64, V6_MULTILINGUAL_AND_BATCH_CUES_NAME, unix_timestamp_secs()],
    )?;

    if get_user_version(conn)? < CURRENT_SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)?;
    }

    Ok(())
}

fn table_exists(conn: &Connection, name: &str) -> DbResult<bool> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        [name],
        |row| row.get(0),
    )?;
    Ok(exists > 0)
}

fn table_columns(conn: &Connection, table: &str) -> DbResult<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    let mut set = HashSet::new();
    for col in rows {
        set.insert(col?);
    }
    Ok(set)
}

pub fn backup_database_if_exists(db_path: &Path, tag: &str) -> DbResult<Option<PathBuf>> {
    if !db_path.exists() {
        return Ok(None);
    }
    let meta = fs::metadata(db_path)?;
    if meta.len() == 0 {
        return Ok(None);
    }
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    let backups_dir = parent.join("backups");
    fs::create_dir_all(&backups_dir)?;

    let stem = db_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subnova");
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let backup_path = backups_dir.join(format!("{stem}.{tag}.{ts}.sqlite3.bak"));
    fs::copy(db_path, &backup_path)?;

    let mut baks: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in fs::read_dir(&backups_dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.ends_with(".sqlite3.bak"))
            .unwrap_or(false)
        {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            baks.push((mtime, p));
        }
    }
    baks.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, old_path) in baks.into_iter().skip(5) {
        let _ = fs::remove_file(old_path);
    }

    Ok(Some(backup_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_open_sets_wal_and_tuning_pragmas() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test_pragmas.sqlite3");
        let db = Database::open(&db_path).unwrap();
        let conn = db.conn().unwrap();

        let journal_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(journal_mode.to_lowercase(), "wal");

        let autocheckpoint: i64 = conn
            .query_row("PRAGMA wal_autocheckpoint;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(autocheckpoint, 1000);

        let mmap_size: i64 = conn
            .query_row("PRAGMA mmap_size;", [], |row| row.get(0))
            .unwrap();
        assert!(mmap_size >= 0);
    }

    #[test]
    fn v2_database_upgrades_cleanly_to_v3() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test_v2_upgrade.sqlite3");

        // Create a v2 database without v3 columns (word_timings_json, speaker_map_json).
        {
            let conn = Connection::open(&db_path).unwrap();
            ensure_schema_migrations_table(&conn).unwrap();
            apply_v1_baseline(&conn).unwrap();
            apply_v2_series_bible(&conn).unwrap();
            assert_eq!(get_user_version(&conn).unwrap(), 2);

            let cue_cols = table_columns(&conn, "cues").unwrap();
            assert!(!cue_cols.contains("word_timings_json"));
            let proj_cols = table_columns(&conn, "projects").unwrap();
            assert!(!proj_cols.contains("speaker_map_json"));
        }

        // Opening via Database::open must upgrade v2 -> v3 -> v4.
        {
            let db = Database::open(&db_path).unwrap();
            let conn = db.conn().unwrap();
            assert_eq!(get_user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);

            let cue_cols = table_columns(&conn, "cues").unwrap();
            assert!(cue_cols.contains("word_timings_json"));
            assert!(cue_cols.contains("classified_speaker"));
            assert!(cue_cols.contains("speaker_gender"));
            assert!(cue_cols.contains("addressee"));
            assert!(cue_cols.contains("addressee_gender"));
            assert!(cue_cols.contains("label_confidence"));
            assert!(cue_cols.contains("label_source"));
            assert!(cue_cols.contains("manually_edited"));
            let proj_cols = table_columns(&conn, "projects").unwrap();
            assert!(proj_cols.contains("speaker_map_json"));
        }

        // Reopening must hit the fast path cleanly.
        {
            let db = Database::open(&db_path).unwrap();
            let conn = db.conn().unwrap();
            assert_eq!(get_user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
        }
    }

    #[test]
    fn v4_database_upgrades_cleanly_to_v5_with_manually_edited() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test_v4_upgrade.sqlite3");

        {
            let conn = Connection::open(&db_path).unwrap();
            ensure_schema_migrations_table(&conn).unwrap();
            apply_v1_baseline(&conn).unwrap();
            apply_v2_series_bible(&conn).unwrap();
            apply_v3_multimodal(&conn).unwrap();
            apply_v4_speaker_classification(&conn).unwrap();
            assert_eq!(get_user_version(&conn).unwrap(), 4);
            conn.execute(
                "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'Proj', 0, 0)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO cues (id, project_id, start_ms, end_ms, text, translated_text) VALUES (1, 'p1', 0, 1000, 'Hi', 'مرحبا')",
                [],
            )
            .unwrap();
            let cue_cols = table_columns(&conn, "cues").unwrap();
            assert!(!cue_cols.contains("manually_edited"));
        }

        let db = Database::open(&db_path).unwrap();
        let conn = db.conn().unwrap();
        assert_eq!(get_user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
        let cue_cols = table_columns(&conn, "cues").unwrap();
        assert!(cue_cols.contains("manually_edited"));
        let manually_edited: i64 = conn
            .query_row(
                "SELECT manually_edited FROM cues WHERE project_id = 'p1' AND id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(manually_edited, 0);
    }

    #[test]
    fn v5_database_upgrades_cleanly_to_v6_with_lang_cache_and_batch_cue_columns() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test_v5_upgrade.sqlite3");

        {
            let conn = Connection::open(&db_path).unwrap();
            ensure_schema_migrations_table(&conn).unwrap();
            apply_v1_baseline(&conn).unwrap();
            apply_v2_series_bible(&conn).unwrap();
            apply_v3_multimodal(&conn).unwrap();
            apply_v4_speaker_classification(&conn).unwrap();
            apply_v5_manual_edit_tracking(&conn).unwrap();
            assert_eq!(get_user_version(&conn).unwrap(), 5);
            let cache_cols = table_columns(&conn, "translation_cache").unwrap();
            assert!(!cache_cols.contains("source_lang"));
            assert!(!cache_cols.contains("target_lang"));
        }

        let db = Database::open(&db_path).unwrap();
        let conn = db.conn().unwrap();
        assert_eq!(get_user_version(&conn).unwrap(), CURRENT_SCHEMA_VERSION);
        let cache_cols = table_columns(&conn, "translation_cache").unwrap();
        assert!(cache_cols.contains("source_lang"));
        assert!(cache_cols.contains("target_lang"));
        let batch_cue_cols = table_columns(&conn, "batch_episode_cues").unwrap();
        for col in [
            "review_status",
            "classified_speaker",
            "speaker_gender",
            "addressee",
            "addressee_gender",
            "label_confidence",
            "label_source",
        ] {
            assert!(batch_cue_cols.contains(col), "missing column {col}");
        }
    }
}
