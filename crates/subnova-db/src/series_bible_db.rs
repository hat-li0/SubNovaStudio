use crate::{Database, DbResult, SQLITE_IN_CHUNK_SIZE};
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use subnova_core::{
    now_unix_secs, CharacterCard, CharacterGender, CharacterRelationship, CharacterRole,
    EntryOrigin, GlossaryEntry, ImportFromWorkRequest, ImportFromWorkSummary, MediaWorkType,
    SeriesBible, SeriesTmEntry, SpeechFormality, SubnovaPackBundle, SubnovaPackImportSummary,
    SubtitleCue, TermCategory,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportFromWorkError {
    WorkNotFound(String),
    TargetBibleNotFound(String),
}

impl Database {
    pub fn list_series_bibles(&self) -> DbResult<Vec<SeriesBible>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "
            SELECT id, title, arabic_title, description, world_notes,
                   default_formality, created_at, updated_at
            FROM series_bibles
            ORDER BY updated_at DESC, title ASC
            ",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(SeriesBible {
                id: row.get(0)?,
                title: row.get(1)?,
                arabic_title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                description: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                world_notes: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                default_formality: row
                    .get::<_, Option<String>>(5)?
                    .unwrap_or_else(|| "casual".to_string()),
                characters: Vec::new(),
                created_at: row.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
                updated_at: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
            })
        })?;

        let mut bibles = Vec::new();
        for item in rows {
            bibles.push(item?);
        }
        for bible in &mut bibles {
            bible.characters = load_characters_for_bible(&conn, &bible.id)?;
        }
        Ok(bibles)
    }

    pub fn get_series_bible(&self, bible_id: &str) -> DbResult<Option<SeriesBible>> {
        let conn = self.conn()?;
        let row = conn
            .query_row(
                "
                SELECT id, title, arabic_title, description, world_notes,
                       default_formality, created_at, updated_at
                FROM series_bibles
                WHERE id = ?1
                ",
                [bible_id],
                |row| {
                    Ok(SeriesBible {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        arabic_title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        description: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        world_notes: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        default_formality: row
                            .get::<_, Option<String>>(5)?
                            .unwrap_or_else(|| "casual".to_string()),
                        characters: Vec::new(),
                        created_at: row.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
                        updated_at: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
                    })
                },
            )
            .optional()?;

        let Some(mut bible) = row else {
            return Ok(None);
        };
        bible.characters = load_characters_for_bible(&conn, &bible.id)?;
        Ok(Some(bible))
    }

    pub fn create_series_bible(&self, bible: &SeriesBible) -> DbResult<SeriesBible> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_unix_secs();
        let created_at = if bible.created_at > 0.0 {
            bible.created_at
        } else {
            now
        };
        let updated_at = if bible.updated_at > 0.0 {
            bible.updated_at
        } else {
            now
        };

        tx.execute(
            "
            INSERT INTO series_bibles (
                id, title, arabic_title, description, world_notes,
                default_formality, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ",
            params![
                bible.id,
                bible.title,
                bible.arabic_title,
                bible.description,
                bible.world_notes,
                bible.default_formality,
                created_at,
                updated_at,
            ],
        )?;

        for ch in &bible.characters {
            let aliases_json = serde_json::to_string(&ch.aliases)?;
            tx.execute(
                "
                INSERT INTO character_cards (
                    id, bible_id, name, arabic_name, aliases_json, gender,
                    pronoun_lock, speech_register, addressing_notes, relationship_notes,
                    is_locked, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    arabic_name = excluded.arabic_name,
                    aliases_json = excluded.aliases_json,
                    gender = excluded.gender,
                    pronoun_lock = excluded.pronoun_lock,
                    speech_register = excluded.speech_register,
                    addressing_notes = excluded.addressing_notes,
                    relationship_notes = excluded.relationship_notes,
                    is_locked = excluded.is_locked,
                    updated_at = excluded.updated_at
                ",
                params![
                    ch.id,
                    bible.id,
                    ch.name,
                    ch.arabic_name,
                    aliases_json,
                    ch.gender,
                    ch.pronoun_lock,
                    ch.speech_register,
                    ch.addressing_notes,
                    ch.relationship_notes,
                    if ch.is_locked { 1 } else { 0 },
                    if ch.created_at > 0.0 { ch.created_at } else { now },
                    now,
                ],
            )?;
        }

        tx.commit()?;
        self.get_series_bible(&bible.id)?
            .ok_or_else(|| crate::DbError::Join("Created series bible missing".to_string()))
    }

    pub fn update_series_bible(&self, bible: &SeriesBible) -> DbResult<Option<SeriesBible>> {
        let conn = self.conn()?;
        let now = now_unix_secs();
        let rows = conn.execute(
            "
            UPDATE series_bibles SET
                title = ?2,
                arabic_title = ?3,
                description = ?4,
                world_notes = ?5,
                default_formality = ?6,
                updated_at = ?7
            WHERE id = ?1
            ",
            params![
                bible.id,
                bible.title,
                bible.arabic_title,
                bible.description,
                bible.world_notes,
                bible.default_formality,
                now,
            ],
        )?;
        if rows == 0 {
            return Ok(None);
        }
        self.get_series_bible(&bible.id)
    }

    /// Deletes a series bible and clears any `projects.series_bible_id` and
    /// `batch_jobs.series_bible_id` references in the same transaction.
    pub fn delete_series_bible(&self, bible_id: &str) -> DbResult<bool> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE projects SET series_bible_id = NULL WHERE series_bible_id = ?1",
            [bible_id],
        )?;
        tx.execute(
            "UPDATE batch_jobs SET series_bible_id = NULL WHERE series_bible_id = ?1",
            [bible_id],
        )?;
        let deleted = tx.execute("DELETE FROM series_bibles WHERE id = ?1", [bible_id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    pub fn upsert_character_card(&self, card: &CharacterCard) -> DbResult<CharacterCard> {
        let conn = self.conn()?;
        let now = now_unix_secs();
        let created_at = if card.created_at > 0.0 {
            card.created_at
        } else {
            now
        };
        let aliases_json = serde_json::to_string(&card.aliases)?;
        conn.execute(
            "
            INSERT INTO character_cards (
                id, bible_id, name, arabic_name, aliases_json, gender,
                pronoun_lock, speech_register, addressing_notes, relationship_notes,
                is_locked, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            ON CONFLICT(id) DO UPDATE SET
                bible_id = excluded.bible_id,
                name = excluded.name,
                arabic_name = excluded.arabic_name,
                aliases_json = excluded.aliases_json,
                gender = excluded.gender,
                pronoun_lock = excluded.pronoun_lock,
                speech_register = excluded.speech_register,
                addressing_notes = excluded.addressing_notes,
                relationship_notes = excluded.relationship_notes,
                is_locked = excluded.is_locked,
                updated_at = excluded.updated_at
            ",
            params![
                card.id,
                card.bible_id,
                card.name,
                card.arabic_name,
                aliases_json,
                card.gender,
                card.pronoun_lock,
                card.speech_register,
                card.addressing_notes,
                card.relationship_notes,
                if card.is_locked { 1 } else { 0 },
                created_at,
                now,
            ],
        )?;
        conn.execute(
            "UPDATE series_bibles SET updated_at = ?2 WHERE id = ?1",
            params![card.bible_id, now],
        )?;
        let mut out = card.clone();
        out.created_at = created_at;
        out.updated_at = now;
        Ok(out)
    }

    pub fn delete_character_card(&self, bible_id: &str, char_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let deleted = conn.execute(
            "DELETE FROM character_cards WHERE bible_id = ?1 AND id = ?2",
            params![bible_id, char_id],
        )?;
        if deleted > 0 {
            conn.execute(
                "UPDATE series_bibles SET updated_at = ?2 WHERE id = ?1",
                params![bible_id, now_unix_secs()],
            )?;
        }
        Ok(deleted > 0)
    }

    pub fn bind_project_series_bible(
        &self,
        project_id: &str,
        bible_id: Option<&str>,
    ) -> DbResult<bool> {
        let conn = self.conn()?;
        let updated = conn.execute(
            "UPDATE projects SET series_bible_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, bible_id, now_unix_secs()],
        )?;
        Ok(updated > 0)
    }

    pub fn upsert_series_tm_entries(
        &self,
        bible_id: &str,
        episode_id: &str,
        entries: &[SeriesTmEntry],
    ) -> DbResult<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_unix_secs();
        let mut count = 0usize;
        {
            let mut stmt = tx.prepare_cached(
                "
                INSERT INTO series_tm_entries (
                    bible_id, source_hash, source_text, translated_text, episode_id, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(bible_id, source_hash) DO UPDATE SET
                    translated_text = excluded.translated_text,
                    episode_id = excluded.episode_id,
                    updated_at = excluded.updated_at
                ",
            )?;
            for entry in entries {
                if entry.source_hash.trim().is_empty() || entry.translated_text.trim().is_empty() {
                    continue;
                }
                let ep = if entry.episode_id.is_empty() {
                    episode_id
                } else {
                    entry.episode_id.as_str()
                };
                stmt.execute(params![
                    bible_id,
                    entry.source_hash,
                    entry.source_text,
                    entry.translated_text,
                    ep,
                    now,
                ])?;
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn lookup_series_tm(
        &self,
        bible_id: &str,
        source_hashes: &[String],
    ) -> DbResult<HashMap<String, String>> {
        let mut out = HashMap::new();
        if source_hashes.is_empty() {
            return Ok(out);
        }
        let conn = self.conn()?;
        for chunk in source_hashes.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT source_hash, translated_text FROM series_tm_entries \
                 WHERE bible_id = ? AND source_hash IN ({placeholders})"
            );
            let mut params_vec: Vec<rusqlite::types::Value> = Vec::with_capacity(chunk.len() + 1);
            params_vec.push(rusqlite::types::Value::Text(bible_id.to_string()));
            for h in chunk {
                params_vec.push(rusqlite::types::Value::Text(h.clone()));
            }
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(params_vec), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for item in rows {
                let (k, v) = item?;
                out.insert(k, v);
            }
        }
        Ok(out)
    }

    pub fn count_series_tm_entries(&self, bible_id: &str) -> DbResult<usize> {
        let conn = self.conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM series_tm_entries WHERE bible_id = ?1",
            [bible_id],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn list_series_tm_entries(&self, bible_id: &str) -> DbResult<Vec<SeriesTmEntry>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "
            SELECT bible_id, source_hash, source_text, translated_text, episode_id, updated_at
            FROM series_tm_entries
            WHERE bible_id = ?1
            ORDER BY updated_at DESC, source_hash ASC
            ",
        )?;
        let rows = stmt.query_map([bible_id], |row| {
            Ok(SeriesTmEntry {
                bible_id: row.get(0)?,
                source_hash: row.get(1)?,
                source_text: row.get(2)?,
                translated_text: row.get(3)?,
                episode_id: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                updated_at: row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn export_subnova_pack_bundle(
        &self,
        bible_id: &str,
        project_id: Option<&str>,
        work_id: Option<&str>,
    ) -> DbResult<Option<SubnovaPackBundle>> {
        let Some(bible) = self.get_series_bible(bible_id)? else {
            return Ok(None);
        };
        let series_tm = self.list_series_tm_entries(bible_id)?;

        let glossary = if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
            let conn = self.conn()?;
            let mut stmt = conn.prepare(
                "
                SELECT term, target, notes, gender, category, keep_original
                FROM glossary
                WHERE project_id = ?1
                ORDER BY term ASC
                ",
            )?;
            let rows = stmt.query_map([pid], |row| {
                Ok(GlossaryEntry {
                    term: row.get(0)?,
                    target: row.get(1)?,
                    notes: row.get(2)?,
                    gender: row.get(3)?,
                    category: row.get(4)?,
                    keep_original: row.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                    ..Default::default()
                })
            })?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item?);
            }
            out
        } else {
            Vec::new()
        };

        let work_metadata = if let Some(wid) = work_id.map(str::trim).filter(|s| !s.is_empty()) {
            self.get_work(wid)?
        } else {
            None
        };

        Ok(Some(SubnovaPackBundle {
            series_bible: Some(bible),
            glossary,
            series_tm,
            work_metadata,
        }))
    }

    pub fn import_subnova_pack_bundle(
        &self,
        bundle: &SubnovaPackBundle,
        bind_project_id: Option<&str>,
    ) -> DbResult<SubnovaPackImportSummary> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_unix_secs();

        let mut summary = SubnovaPackImportSummary::default();

        if let Some(ref bible) = bundle.series_bible {
            let created_at = if bible.created_at > 0.0 {
                bible.created_at
            } else {
                now
            };
            let updated_at = if bible.updated_at > 0.0 {
                bible.updated_at
            } else {
                now
            };

            tx.execute(
                "
                INSERT INTO series_bibles (
                    id, title, arabic_title, description, world_notes,
                    default_formality, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title,
                    arabic_title = excluded.arabic_title,
                    description = excluded.description,
                    world_notes = excluded.world_notes,
                    default_formality = excluded.default_formality,
                    updated_at = excluded.updated_at
                ",
                params![
                    bible.id,
                    bible.title,
                    bible.arabic_title,
                    bible.description,
                    bible.world_notes,
                    bible.default_formality,
                    created_at,
                    updated_at,
                ],
            )?;

            for ch in &bible.characters {
                let aliases_json = serde_json::to_string(&ch.aliases)?;
                tx.execute(
                    "
                    INSERT INTO character_cards (
                        id, bible_id, name, arabic_name, aliases_json, gender,
                        pronoun_lock, speech_register, addressing_notes, relationship_notes,
                        is_locked, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                    ON CONFLICT(id) DO UPDATE SET
                        bible_id = excluded.bible_id,
                        name = excluded.name,
                        arabic_name = excluded.arabic_name,
                        aliases_json = excluded.aliases_json,
                        gender = excluded.gender,
                        pronoun_lock = excluded.pronoun_lock,
                        speech_register = excluded.speech_register,
                        addressing_notes = excluded.addressing_notes,
                        relationship_notes = excluded.relationship_notes,
                        is_locked = excluded.is_locked,
                        updated_at = excluded.updated_at
                    ",
                    params![
                        ch.id,
                        bible.id,
                        ch.name,
                        ch.arabic_name,
                        aliases_json,
                        ch.gender,
                        ch.pronoun_lock,
                        ch.speech_register,
                        ch.addressing_notes,
                        ch.relationship_notes,
                        if ch.is_locked { 1 } else { 0 },
                        if ch.created_at > 0.0 { ch.created_at } else { now },
                        if ch.updated_at > 0.0 { ch.updated_at } else { now },
                    ],
                )?;
                summary.characters_imported += 1;
            }

            summary.bible_id = Some(bible.id.clone());
            summary.bible_title = Some(bible.title.clone());
        }

        if let Some(ref target_bible_id) = summary.bible_id {
            if !bundle.series_tm.is_empty() {
                let mut stmt = tx.prepare_cached(
                    "
                    INSERT INTO series_tm_entries (
                        bible_id, source_hash, source_text, translated_text, episode_id, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    ON CONFLICT(bible_id, source_hash) DO UPDATE SET
                        source_text = excluded.source_text,
                        translated_text = excluded.translated_text,
                        episode_id = excluded.episode_id,
                        updated_at = excluded.updated_at
                    ",
                )?;
                for entry in &bundle.series_tm {
                    if entry.source_hash.trim().is_empty() || entry.translated_text.trim().is_empty()
                    {
                        continue;
                    }
                    let ts = if entry.updated_at > 0.0 {
                        entry.updated_at
                    } else {
                        now
                    };
                    stmt.execute(params![
                        target_bible_id,
                        entry.source_hash,
                        entry.source_text,
                        entry.translated_text,
                        entry.episode_id,
                        ts,
                    ])?;
                    summary.series_tm_imported += 1;
                }
            }
        }

        if let Some(ref work) = bundle.work_metadata {
            tx.execute(
                "
                INSERT INTO works (
                    id, canonical_title, arabic_title, media_type, aliases_json,
                    synopsis, world_rules, default_style_preset, cover_url,
                    sources_json, origin, created_at, updated_at, last_researched_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                ON CONFLICT(id) DO UPDATE SET
                    canonical_title = excluded.canonical_title,
                    arabic_title = excluded.arabic_title,
                    media_type = excluded.media_type,
                    aliases_json = excluded.aliases_json,
                    synopsis = excluded.synopsis,
                    world_rules = excluded.world_rules,
                    default_style_preset = excluded.default_style_preset,
                    cover_url = excluded.cover_url,
                    sources_json = excluded.sources_json,
                    origin = excluded.origin,
                    updated_at = excluded.updated_at,
                    last_researched_at = excluded.last_researched_at
                ",
                params![
                    work.id,
                    work.canonical_title,
                    work.arabic_title,
                    pack_media_type_str(&work.media_type),
                    serde_json::to_string(&work.aliases)?,
                    work.synopsis,
                    work.world_rules,
                    work.default_style_preset,
                    work.cover_url,
                    serde_json::to_string(&work.sources)?,
                    pack_origin_str(&work.origin),
                    work.created_at,
                    work.updated_at,
                    work.last_researched_at,
                ],
            )?;

            tx.execute("DELETE FROM work_characters WHERE work_id = ?1", [&work.id])?;
            {
                let mut stmt = tx.prepare_cached(
                    "
                    INSERT INTO work_characters (
                        id, work_id, source_name, arabic_name, aliases_json, gender, role,
                        is_pinned, personality, speech_style, formality, address_rules,
                        relationships_json, catchphrases_json, notes, origin, is_locked,
                        created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
                    ",
                )?;
                for ch in &work.characters {
                    stmt.execute(params![
                        ch.id,
                        work.id,
                        ch.source_name,
                        ch.arabic_name,
                        serde_json::to_string(&ch.aliases)?,
                        pack_gender_str(&ch.gender),
                        pack_role_str(&ch.role),
                        if ch.is_pinned { 1 } else { 0 },
                        ch.personality,
                        ch.speech_style,
                        pack_formality_str(&ch.formality),
                        ch.address_rules,
                        serde_json::to_string(&ch.relationships)?,
                        serde_json::to_string(&ch.catchphrases)?,
                        ch.notes,
                        pack_origin_str(&ch.origin),
                        if ch.is_locked { 1 } else { 0 },
                        ch.created_at,
                        ch.updated_at,
                    ])?;
                }
            }

            tx.execute("DELETE FROM work_terms WHERE work_id = ?1", [&work.id])?;
            {
                let mut stmt = tx.prepare_cached(
                    "
                    INSERT INTO work_terms (
                        id, work_id, term, target, plural_term, plural_target, category,
                        gender, notes, forbidden_alternatives_json, origin, is_locked,
                        created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                    ",
                )?;
                for t in &work.terms {
                    stmt.execute(params![
                        t.id,
                        work.id,
                        t.term,
                        t.target,
                        t.plural_term,
                        t.plural_target,
                        pack_category_str(&t.category),
                        t.gender,
                        t.notes,
                        serde_json::to_string(&t.forbidden_alternatives)?,
                        pack_origin_str(&t.origin),
                        if t.is_locked { 1 } else { 0 },
                        t.created_at,
                        t.updated_at,
                    ])?;
                }
            }

            summary.work_imported = true;
        }

        if let Some(pid) = bind_project_id.map(str::trim).filter(|s| !s.is_empty()) {
            let project_exists: bool = tx
                .query_row("SELECT 1 FROM projects WHERE id = ?1", [pid], |_| Ok(()))
                .optional()?
                .is_some();

            if project_exists {
                if !bundle.glossary.is_empty() {
                    let mut stmt = tx.prepare_cached(
                        "
                        INSERT INTO glossary (
                            project_id, term, target, notes, gender, category, keep_original
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                        ON CONFLICT(project_id, term) DO UPDATE SET
                            target = excluded.target,
                            notes = excluded.notes,
                            gender = excluded.gender,
                            category = excluded.category,
                            keep_original = excluded.keep_original
                        ",
                    )?;
                    for g in &bundle.glossary {
                        if g.term.trim().is_empty() {
                            continue;
                        }
                        stmt.execute(params![
                            pid,
                            g.term,
                            g.target,
                            g.notes,
                            g.gender,
                            g.category.as_deref().unwrap_or("term"),
                            if g.keep_original { 1 } else { 0 },
                        ])?;
                        summary.glossary_imported += 1;
                    }
                }

                if let Some(ref bid) = summary.bible_id {
                    tx.execute(
                        "UPDATE projects SET series_bible_id = ?2, updated_at = ?3 WHERE id = ?1",
                        params![pid, bid, now],
                    )?;
                }
                summary.bound_project_id = Some(pid.to_string());
            }
        }

        tx.commit()?;
        Ok(summary)
    }

    /// Commits a batch of updated cues inside a single `BEGIN IMMEDIATE` SQLite transaction.
    pub fn update_cues_immediate(
        &self,
        project_id: &str,
        updated_cues: &[SubtitleCue],
    ) -> DbResult<usize> {
        if updated_cues.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut affected = 0usize;
        {
            let mut stmt = tx.prepare_cached(
                "
                UPDATE cues SET
                    start_ms = ?3,
                    end_ms = ?4,
                    translated_text = ?5,
                    speaker = ?6
                WHERE project_id = ?1 AND id = ?2
                ",
            )?;
            for cue in updated_cues {
                affected += stmt.execute(params![
                    project_id,
                    cue.id,
                    cue.start_ms,
                    cue.end_ms,
                    cue.translated_text,
                    cue.speaker,
                ])?;
            }
        }
        tx.execute(
            "UPDATE projects SET updated_at = ?2 WHERE id = ?1",
            params![project_id, now_unix_secs()],
        )?;
        tx.commit()?;
        Ok(affected)
    }

    /// Non-destructively imports or syncs a `SeriesBible` and its `CharacterCard` entries
    /// from an existing Works Archive entry inside a single `BEGIN IMMEDIATE` transaction.
    pub fn import_series_bible_from_work(
        &self,
        req: &ImportFromWorkRequest,
    ) -> DbResult<Result<ImportFromWorkSummary, ImportFromWorkError>> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_unix_secs();

        let work_row: Option<(String, String, String, String, Option<String>)> = tx
            .query_row(
                "SELECT canonical_title, arabic_title, synopsis, world_rules, default_style_preset \
                 FROM works WHERE id = ?1",
                [&req.work_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;

        let Some((work_title, work_arabic_title, work_synopsis, work_world_rules, work_preset)) =
            work_row
        else {
            return Ok(Err(ImportFromWorkError::WorkNotFound(req.work_id.clone())));
        };

        let work_chars = load_raw_work_characters(&tx, &req.work_id)?;

        let existing_bible_row: Option<(String, String, String, String)> = if let Some(tid) = req
            .target_bible_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let found = tx
                .query_row(
                    "SELECT id, arabic_title, description, world_notes \
                     FROM series_bibles WHERE id = ?1",
                    [tid],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                            row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                            row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        ))
                    },
                )
                .optional()?;
            if found.is_none() {
                return Ok(Err(ImportFromWorkError::TargetBibleNotFound(
                    tid.to_string(),
                )));
            }
            found
        } else {
            tx.query_row(
                "SELECT id, arabic_title, description, world_notes \
                 FROM series_bibles WHERE LOWER(TRIM(title)) = LOWER(TRIM(?1)) LIMIT 1",
                [&work_title],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    ))
                },
            )
            .optional()?
        };

        let (bible_id, created_bible) =
            if let Some((id, cur_ar, cur_desc, cur_world)) = existing_bible_row {
                let next_ar = if cur_ar.trim().is_empty() && !work_arabic_title.trim().is_empty() {
                    work_arabic_title.trim().to_string()
                } else {
                    cur_ar.clone()
                };
                let next_desc = if cur_desc.trim().is_empty() && !work_synopsis.trim().is_empty() {
                    work_synopsis.trim().to_string()
                } else {
                    cur_desc.clone()
                };
                let next_world =
                    if cur_world.trim().is_empty() && !work_world_rules.trim().is_empty() {
                        work_world_rules.trim().to_string()
                    } else {
                        cur_world.clone()
                    };

                if next_ar != cur_ar || next_desc != cur_desc || next_world != cur_world {
                    tx.execute(
                        "UPDATE series_bibles SET arabic_title = ?2, description = ?3, world_notes = ?4, updated_at = ?5 WHERE id = ?1",
                        params![id, next_ar, next_desc, next_world, now],
                    )?;
                }
                (id, false)
            } else {
                let new_id =
                    make_deterministic_id("sb", &[&req.work_id, &work_title, &now.to_string()]);
                let formality = normalize_series_formality(work_preset.as_deref().unwrap_or(""));
                tx.execute(
                    "INSERT INTO series_bibles (id, title, arabic_title, description, world_notes, default_formality, created_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        new_id,
                        work_title.trim(),
                        work_arabic_title.trim(),
                        work_synopsis.trim(),
                        work_world_rules.trim(),
                        formality,
                        now,
                        now,
                    ],
                )?;
                (new_id, true)
            };

        let mut existing_cards = load_characters_for_bible(&tx, &bible_id)?;
        let mut characters_imported = 0usize;
        let mut characters_updated = 0usize;
        let mut characters_preserved = 0usize;

        for (idx, wc) in work_chars.iter().enumerate() {
            let src_name = wc.source_name.trim();
            if src_name.is_empty() {
                continue;
            }
            let src_ar = wc.arabic_name.trim();
            let src_gender = normalize_gender_str(&wc.gender);
            let src_pronoun = default_pronoun_lock_for_gender(&src_gender);
            let src_register = normalize_series_formality(&wc.formality);
            let src_addr = wc.address_rules.trim();
            let src_rel = format_relationships_and_notes(&wc.relationships, &wc.notes);

            if let Some(m_idx) = find_matching_character_index(&existing_cards, src_name, &wc.aliases)
            {
                let card = &mut existing_cards[m_idx];
                let mut changed = false;

                if card.arabic_name.trim().is_empty() && !src_ar.is_empty() {
                    card.arabic_name = src_ar.to_string();
                    changed = true;
                }
                if (card.gender.trim().is_empty() || card.gender.eq_ignore_ascii_case("unknown"))
                    && src_gender != "unknown"
                {
                    card.gender = src_gender.clone();
                    changed = true;
                }
                if card.pronoun_lock.trim().is_empty() && !src_pronoun.is_empty() {
                    card.pronoun_lock = src_pronoun.to_string();
                    changed = true;
                }
                if card.addressing_notes.trim().is_empty() && !src_addr.is_empty() {
                    card.addressing_notes = src_addr.to_string();
                    changed = true;
                }
                if card.relationship_notes.trim().is_empty() && !src_rel.is_empty() {
                    card.relationship_notes = src_rel.clone();
                    changed = true;
                }

                let mut seen_aliases: HashSet<String> = card
                    .aliases
                    .iter()
                    .map(|a| a.trim().to_ascii_lowercase())
                    .filter(|a| !a.is_empty())
                    .collect();
                seen_aliases.insert(card.name.trim().to_ascii_lowercase());
                for alias in &wc.aliases {
                    let trimmed = alias.trim();
                    let lower = trimmed.to_ascii_lowercase();
                    if !trimmed.is_empty() && !seen_aliases.contains(&lower) {
                        card.aliases.push(trimmed.to_string());
                        seen_aliases.insert(lower);
                        changed = true;
                    }
                }

                if changed {
                    let aliases_json = serde_json::to_string(&card.aliases)?;
                    tx.execute(
                        "UPDATE character_cards SET arabic_name = ?2, aliases_json = ?3, gender = ?4, \
                         pronoun_lock = ?5, addressing_notes = ?6, relationship_notes = ?7, updated_at = ?8 \
                         WHERE id = ?1",
                        params![
                            card.id,
                            card.arabic_name,
                            aliases_json,
                            card.gender,
                            card.pronoun_lock,
                            card.addressing_notes,
                            card.relationship_notes,
                            now,
                        ],
                    )?;
                    characters_updated += 1;
                } else {
                    characters_preserved += 1;
                }
            } else {
                let mut dedup_aliases = Vec::new();
                let mut seen: HashSet<String> = HashSet::new();
                seen.insert(src_name.to_ascii_lowercase());
                for alias in &wc.aliases {
                    let trimmed = alias.trim();
                    let lower = trimmed.to_ascii_lowercase();
                    if !trimmed.is_empty() && seen.insert(lower) {
                        dedup_aliases.push(trimmed.to_string());
                    }
                }
                let card_id = make_deterministic_id(
                    "cc",
                    &[&bible_id, src_name, &idx.to_string(), &now.to_string()],
                );
                let aliases_json = serde_json::to_string(&dedup_aliases)?;
                tx.execute(
                    "INSERT INTO character_cards ( \
                        id, bible_id, name, arabic_name, aliases_json, gender, \
                        pronoun_lock, speech_register, addressing_notes, relationship_notes, \
                        is_locked, created_at, updated_at \
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        card_id,
                        bible_id,
                        src_name,
                        src_ar,
                        aliases_json,
                        src_gender,
                        src_pronoun,
                        src_register,
                        src_addr,
                        src_rel,
                        i64::from(wc.is_locked),
                        now,
                        now,
                    ],
                )?;
                existing_cards.push(CharacterCard {
                    id: card_id,
                    bible_id: bible_id.clone(),
                    name: src_name.to_string(),
                    arabic_name: src_ar.to_string(),
                    aliases: dedup_aliases,
                    gender: src_gender,
                    pronoun_lock: src_pronoun.to_string(),
                    speech_register: src_register,
                    addressing_notes: src_addr.to_string(),
                    relationship_notes: src_rel,
                    is_locked: wc.is_locked,
                    created_at: now,
                    updated_at: now,
                });
                characters_imported += 1;
            }
        }

        if characters_imported > 0 || characters_updated > 0 {
            tx.execute(
                "UPDATE series_bibles SET updated_at = ?2 WHERE id = ?1",
                params![bible_id, now],
            )?;
        }

        let mut bound_project_id = None;
        if let Some(pid) = req
            .bind_project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let updated_proj = tx.execute(
                "UPDATE projects SET series_bible_id = ?2, updated_at = ?3 WHERE id = ?1",
                params![pid, bible_id, now],
            )?;
            if updated_proj > 0 {
                bound_project_id = Some(pid.to_string());
            }
        }

        tx.commit()?;

        let bible = self
            .get_series_bible(&bible_id)?
            .ok_or_else(|| crate::DbError::Join("Imported series bible missing".to_string()))?;

        Ok(Ok(ImportFromWorkSummary {
            bible,
            created_bible,
            characters_imported,
            characters_updated,
            characters_preserved,
            bound_project_id,
        }))
    }
}

struct RawWorkChar {
    source_name: String,
    arabic_name: String,
    aliases: Vec<String>,
    gender: String,
    formality: String,
    address_rules: String,
    relationships: Vec<CharacterRelationship>,
    notes: String,
    is_locked: bool,
}

fn load_raw_work_characters(
    conn: &rusqlite::Connection,
    work_id: &str,
) -> DbResult<Vec<RawWorkChar>> {
    let mut stmt = conn.prepare(
        "SELECT source_name, arabic_name, aliases_json, gender, formality, \
                address_rules, relationships_json, notes, is_locked \
         FROM work_characters WHERE work_id = ?1 ORDER BY is_pinned DESC, source_name ASC",
    )?;
    let rows = stmt.query_map([work_id], |row| {
        let aliases_raw = row
            .get::<_, Option<String>>(2)?
            .unwrap_or_else(|| "[]".to_string());
        let rel_raw = row
            .get::<_, Option<String>>(6)?
            .unwrap_or_else(|| "[]".to_string());
        Ok(RawWorkChar {
            source_name: row.get(0)?,
            arabic_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            aliases: serde_json::from_str(&aliases_raw).unwrap_or_default(),
            gender: row
                .get::<_, Option<String>>(3)?
                .unwrap_or_else(|| "unknown".to_string()),
            formality: row
                .get::<_, Option<String>>(4)?
                .unwrap_or_else(|| "casual".to_string()),
            address_rules: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
            relationships: serde_json::from_str(&rel_raw).unwrap_or_default(),
            notes: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
            is_locked: row.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

fn make_deterministic_id(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for p in parts {
        hasher.update(p.as_bytes());
        hasher.update(b"\x1f");
    }
    let hex = format!("{:x}", hasher.finalize());
    format!("{prefix}-{}", &hex[..16])
}

fn normalize_series_formality(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "formal" | "documentary" | "modern_standard_arabic" => "formal".to_string(),
        "royal" => "royal".to_string(),
        "military" => "military".to_string(),
        "archaic" => "archaic".to_string(),
        "polite" => "polite".to_string(),
        _ => "casual".to_string(),
    }
}

fn normalize_gender_str(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "male" | "m" | "man" | "boy" | "ذكر" | "مذكر" => "male".to_string(),
        "female" | "f" | "woman" | "girl" | "أنثى" | "مؤنث" => "female".to_string(),
        "neutral" | "non-binary" | "nonbinary" | "محايد" => "neutral".to_string(),
        _ => "unknown".to_string(),
    }
}

fn default_pronoun_lock_for_gender(gender: &str) -> &'static str {
    match gender {
        "male" => "هو/ضمائر المذكر",
        "female" => "هي/تاء التأنيث",
        "neutral" => "محايد",
        _ => "",
    }
}

fn format_relationships_and_notes(rels: &[CharacterRelationship], notes: &str) -> String {
    let rel_parts: Vec<String> = rels
        .iter()
        .filter_map(|r| {
            let target = r.target_name.trim();
            let rel = r.relation.trim();
            if target.is_empty() && rel.is_empty() {
                return None;
            }
            let addr = r.address_style.trim();
            let base = if !target.is_empty() && !rel.is_empty() {
                format!("{target}: {rel}")
            } else if !target.is_empty() {
                target.to_string()
            } else {
                rel.to_string()
            };
            if addr.is_empty() {
                Some(base)
            } else {
                Some(format!("{base} ({addr})"))
            }
        })
        .collect();
    let rel_str = rel_parts.join("؛ ");
    let notes_trimmed = notes.trim();
    match (rel_str.is_empty(), notes_trimmed.is_empty()) {
        (true, true) => String::new(),
        (false, true) => rel_str,
        (true, false) => notes_trimmed.to_string(),
        (false, false) => format!("{rel_str} | {notes_trimmed}"),
    }
}

fn find_matching_character_index(
    existing: &[CharacterCard],
    src_name: &str,
    src_aliases: &[String],
) -> Option<usize> {
    let mut keys: HashSet<String> = HashSet::new();
    keys.insert(src_name.trim().to_ascii_lowercase());
    for a in src_aliases {
        let al = a.trim().to_ascii_lowercase();
        if !al.is_empty() {
            keys.insert(al);
        }
    }
    existing.iter().position(|card| {
        let name_l = card.name.trim().to_ascii_lowercase();
        if keys.contains(&name_l) {
            return true;
        }
        card.aliases
            .iter()
            .any(|a| keys.contains(&a.trim().to_ascii_lowercase()))
    })
}

fn pack_media_type_str(m: &MediaWorkType) -> &'static str {
    match m {
        MediaWorkType::Anime => "anime",
        MediaWorkType::Series => "series",
        MediaWorkType::Movie => "movie",
        MediaWorkType::Game => "game",
        MediaWorkType::Manga => "manga",
        MediaWorkType::Documentary => "documentary",
        MediaWorkType::Other => "other",
    }
}

fn pack_origin_str(o: &EntryOrigin) -> &'static str {
    match o {
        EntryOrigin::Internet => "internet",
        EntryOrigin::Manual => "manual",
        EntryOrigin::Hybrid => "hybrid",
    }
}

fn pack_gender_str(g: &CharacterGender) -> &'static str {
    match g {
        CharacterGender::Male => "male",
        CharacterGender::Female => "female",
        CharacterGender::Neutral => "neutral",
        CharacterGender::Unknown => "unknown",
    }
}

fn pack_role_str(r: &CharacterRole) -> &'static str {
    match r {
        CharacterRole::Main => "main",
        CharacterRole::Supporting => "supporting",
        CharacterRole::Antagonist => "antagonist",
        CharacterRole::Minor => "minor",
    }
}

fn pack_formality_str(f: &SpeechFormality) -> &'static str {
    match f {
        SpeechFormality::Formal => "formal",
        SpeechFormality::Royal => "royal",
        SpeechFormality::Casual => "casual",
        SpeechFormality::Slang => "slang",
        SpeechFormality::Archaic => "archaic",
        SpeechFormality::Childlike => "childlike",
        SpeechFormality::Military => "military",
        SpeechFormality::Stoic => "stoic",
        SpeechFormality::Polite => "polite",
    }
}

fn pack_category_str(c: &TermCategory) -> &'static str {
    match c {
        TermCategory::Term => "term",
        TermCategory::Location => "location",
        TermCategory::Organization => "organization",
        TermCategory::Ability => "ability",
        TermCategory::Title => "title",
        TermCategory::Honorific => "honorific",
        TermCategory::Catchphrase => "catchphrase",
        TermCategory::Forbidden => "forbidden",
    }
}

fn load_characters_for_bible(
    conn: &rusqlite::Connection,
    bible_id: &str,
) -> DbResult<Vec<CharacterCard>> {
    let mut stmt = conn.prepare(
        "
        SELECT id, bible_id, name, arabic_name, aliases_json, gender,
               pronoun_lock, speech_register, addressing_notes, relationship_notes,
               is_locked, created_at, updated_at
        FROM character_cards
        WHERE bible_id = ?1
        ORDER BY is_locked DESC, name ASC
        ",
    )?;
    let rows = stmt.query_map([bible_id], |row| {
        let aliases_raw: String = row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "[]".to_string());
        let aliases: Vec<String> = serde_json::from_str(&aliases_raw).unwrap_or_default();
        Ok(CharacterCard {
            id: row.get(0)?,
            bible_id: row.get(1)?,
            name: row.get(2)?,
            arabic_name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            aliases,
            gender: row
                .get::<_, Option<String>>(5)?
                .unwrap_or_else(|| "unknown".to_string()),
            pronoun_lock: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
            speech_register: row
                .get::<_, Option<String>>(7)?
                .unwrap_or_else(|| "casual".to_string()),
            addressing_notes: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
            relationship_notes: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
            is_locked: row.get::<_, Option<i64>>(10)?.unwrap_or(1) != 0,
            created_at: row.get::<_, Option<f64>>(11)?.unwrap_or(0.0),
            updated_at: row.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
        })
    })?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::Project;

    #[test]
    fn update_cues_immediate_persists_speaker() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("speaker_persist.sqlite3")).unwrap();
        let now = now_unix_secs();
        let project = Project {
            id: "proj-speaker".to_string(),
            name: "Speaker Test".to_string(),
            work_id: None,
            series_bible_id: None,
            media_path: None,
            media_filename: None,
            media_duration_sec: None,
            source_dir: None,
            original_filename: None,
            raw_ass_header: None,
            source_lang: "en".to_string(),
            target_lang: "ar".to_string(),
            style_preset: "modern_standard_arabic".to_string(),
            created_at: now,
            updated_at: now,
            cues: vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "Hello".to_string(),
                    translated_text: "مرحبا".to_string(),
                    speaker: Some("Old".to_string()),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 2500,
                    end_ms: 3500,
                    text: "Bye".to_string(),
                    translated_text: "وداعا".to_string(),
                    speaker: Some("RemoveMe".to_string()),
                    ..Default::default()
                },
            ],
            glossary: Vec::new(),
            speaker_map: Default::default(),
        };
        db.save_project(&project).unwrap();

        let updated_cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 1100,
                end_ms: 2100,
                text: "Hello".to_string(),
                translated_text: "أهلا".to_string(),
                speaker: Some("Alice".to_string()),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2500,
                end_ms: 3500,
                text: "Bye".to_string(),
                translated_text: "وداعا".to_string(),
                speaker: None,
                ..Default::default()
            },
        ];

        let affected = db
            .update_cues_immediate("proj-speaker", &updated_cues)
            .unwrap();
        assert_eq!(affected, 2);

        let reloaded = db.get_project("proj-speaker").unwrap().unwrap();
        assert_eq!(reloaded.cues[0].speaker.as_deref(), Some("Alice"));
        assert_eq!(reloaded.cues[0].start_ms, 1100);
        assert_eq!(reloaded.cues[0].end_ms, 2100);
        assert_eq!(reloaded.cues[0].translated_text, "أهلا");
        assert_eq!(reloaded.cues[1].speaker, None);
    }
}
