use crate::{Database, DbResult};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::collections::HashMap;
use subnova_core::{
    now_unix_secs, CharacterCatchphrase, CharacterGender, CharacterRelationship, CharacterRole,
    EntryOrigin, MediaWorkType, SpeechFormality, TermCategory, WorkArchiveItem, WorkCharacter,
    WorkSourceRef, WorkSummary, WorkTerm,
};

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct MergeSummary {
    pub added_characters: usize,
    pub updated_characters: usize,
    pub skipped_locked_characters: usize,
    pub added_terms: usize,
    pub updated_terms: usize,
    pub skipped_locked_terms: usize,
}

#[derive(Debug, Clone, Default)]
pub struct WorkUpdatePatch {
    pub canonical_title: Option<String>,
    pub arabic_title: Option<String>,
    pub media_type: Option<MediaWorkType>,
    pub aliases: Option<Vec<String>>,
    pub synopsis: Option<String>,
    pub world_rules: Option<String>,
    pub default_style_preset: Option<Option<String>>,
    pub cover_url: Option<String>,
}

fn media_type_to_str(m: &MediaWorkType) -> &'static str {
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

pub fn str_to_media_type(s: &str) -> MediaWorkType {
    match s.trim().to_ascii_lowercase().as_str() {
        "series" => MediaWorkType::Series,
        "movie" => MediaWorkType::Movie,
        "game" => MediaWorkType::Game,
        "manga" => MediaWorkType::Manga,
        "documentary" => MediaWorkType::Documentary,
        "other" => MediaWorkType::Other,
        _ => MediaWorkType::Anime,
    }
}

fn origin_to_str(o: &EntryOrigin) -> &'static str {
    match o {
        EntryOrigin::Internet => "internet",
        EntryOrigin::Manual => "manual",
        EntryOrigin::Hybrid => "hybrid",
    }
}

fn str_to_origin(s: &str) -> EntryOrigin {
    match s.trim().to_ascii_lowercase().as_str() {
        "internet" => EntryOrigin::Internet,
        "hybrid" => EntryOrigin::Hybrid,
        _ => EntryOrigin::Manual,
    }
}

fn gender_to_str(g: &CharacterGender) -> &'static str {
    match g {
        CharacterGender::Male => "male",
        CharacterGender::Female => "female",
        CharacterGender::Neutral => "neutral",
        CharacterGender::Unknown => "unknown",
    }
}

fn role_to_str(r: &CharacterRole) -> &'static str {
    match r {
        CharacterRole::Main => "main",
        CharacterRole::Supporting => "supporting",
        CharacterRole::Antagonist => "antagonist",
        CharacterRole::Minor => "minor",
    }
}

fn formality_to_str(f: &SpeechFormality) -> &'static str {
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

fn category_to_str(c: &TermCategory) -> &'static str {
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

pub fn str_to_term_category(s: &str) -> TermCategory {
    match s.trim().to_ascii_lowercase().as_str() {
        "location" => TermCategory::Location,
        "organization" => TermCategory::Organization,
        "ability" => TermCategory::Ability,
        "title" => TermCategory::Title,
        "honorific" => TermCategory::Honorific,
        "catchphrase" => TermCategory::Catchphrase,
        "forbidden" => TermCategory::Forbidden,
        _ => TermCategory::Term,
    }
}

impl Database {
    pub fn list_works(&self, q: Option<&str>, media_type: Option<&str>) -> DbResult<Vec<WorkSummary>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "
            SELECT
                w.id, w.canonical_title, w.arabic_title, w.media_type, w.aliases_json,
                w.synopsis, w.world_rules, w.default_style_preset, w.cover_url,
                w.sources_json, w.origin, w.created_at, w.updated_at, w.last_researched_at,
                (SELECT COUNT(*) FROM work_characters c WHERE c.work_id = w.id) AS char_count,
                (SELECT COUNT(*) FROM work_characters c WHERE c.work_id = w.id AND c.gender = 'unknown') AS unk_count,
                (SELECT COUNT(*) FROM work_terms t WHERE t.work_id = w.id) AS term_count
            FROM works w
            ORDER BY w.updated_at DESC
            ",
        )?;

        let q_norm = q.map(normalize_work_title).unwrap_or_default();
        let mt_filter = media_type
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all")
            .map(|s| s.to_ascii_lowercase());

        let rows = stmt.query_map([], |row| {
            let aliases_json: String = row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "[]".to_string());
            let sources_json: String = row.get::<_, Option<String>>(9)?.unwrap_or_else(|| "[]".to_string());
            let aliases: Vec<String> = serde_json::from_str(&aliases_json).unwrap_or_default();
            let sources: Vec<WorkSourceRef> = serde_json::from_str(&sources_json).unwrap_or_default();

            Ok(WorkSummary {
                id: row.get(0)?,
                canonical_title: row.get(1)?,
                arabic_title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                media_type: str_to_media_type(&row.get::<_, Option<String>>(3)?.unwrap_or_default()),
                aliases,
                synopsis: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                world_rules: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                default_style_preset: row.get(7)?,
                cover_url: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                sources,
                origin: str_to_origin(&row.get::<_, Option<String>>(10)?.unwrap_or_default()),
                created_at: row.get::<_, Option<f64>>(11)?.unwrap_or(0.0),
                updated_at: row.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
                last_researched_at: row.get(13)?,
                character_count: row.get::<_, i64>(14)?.max(0) as usize,
                unknown_gender_count: row.get::<_, i64>(15)?.max(0) as usize,
                term_count: row.get::<_, i64>(16)?.max(0) as usize,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            let w = item?;
            if let Some(ref mt) = mt_filter {
                if media_type_to_str(&w.media_type) != mt {
                    continue;
                }
            }
            if !q_norm.is_empty() {
                let matched = normalize_work_title(&w.canonical_title).contains(&q_norm)
                    || normalize_work_title(&w.arabic_title).contains(&q_norm)
                    || w.aliases
                        .iter()
                        .any(|a| normalize_work_title(a).contains(&q_norm));
                if !matched {
                    continue;
                }
            }
            out.push(w);
        }
        Ok(out)
    }

    pub fn get_work(&self, work_id: &str) -> DbResult<Option<WorkArchiveItem>> {
        let conn = self.conn()?;
        let row = conn
            .query_row(
                "
                SELECT id, canonical_title, arabic_title, media_type, aliases_json,
                       synopsis, world_rules, default_style_preset, cover_url,
                       sources_json, origin, created_at, updated_at, last_researched_at
                FROM works
                WHERE id = ?1
                ",
                [work_id],
                |row| {
                    let aliases_json: String =
                        row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "[]".to_string());
                    let sources_json: String =
                        row.get::<_, Option<String>>(9)?.unwrap_or_else(|| "[]".to_string());
                    Ok(WorkArchiveItem {
                        id: row.get(0)?,
                        canonical_title: row.get(1)?,
                        arabic_title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        media_type: str_to_media_type(
                            &row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        ),
                        aliases: serde_json::from_str(&aliases_json).unwrap_or_default(),
                        synopsis: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        world_rules: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                        default_style_preset: row.get(7)?,
                        cover_url: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                        sources: serde_json::from_str(&sources_json).unwrap_or_default(),
                        origin: str_to_origin(&row.get::<_, Option<String>>(10)?.unwrap_or_default()),
                        characters: Vec::new(),
                        terms: Vec::new(),
                        created_at: row.get::<_, Option<f64>>(11)?.unwrap_or(0.0),
                        updated_at: row.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
                        last_researched_at: row.get(13)?,
                    })
                },
            )
            .optional()?;

        let Some(mut work) = row else {
            return Ok(None);
        };

        let mut char_stmt = conn.prepare(
            "
            SELECT id, work_id, source_name, arabic_name, aliases_json, gender, role,
                   is_pinned, personality, speech_style, formality, address_rules,
                   relationships_json, catchphrases_json, notes, origin, is_locked,
                   created_at, updated_at
            FROM work_characters
            WHERE work_id = ?1
            ORDER BY is_pinned DESC, created_at ASC
            ",
        )?;
        let char_rows = char_stmt.query_map([work_id], |row| {
            let aliases_json: String = row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "[]".to_string());
            let rel_json: String = row.get::<_, Option<String>>(12)?.unwrap_or_else(|| "[]".to_string());
            let cp_json: String = row.get::<_, Option<String>>(13)?.unwrap_or_else(|| "[]".to_string());
            Ok(WorkCharacter {
                id: row.get(0)?,
                work_id: row.get(1)?,
                source_name: row.get(2)?,
                arabic_name: row.get(3)?,
                aliases: serde_json::from_str(&aliases_json).unwrap_or_default(),
                gender: CharacterGender::normalize(&row.get::<_, Option<String>>(5)?.unwrap_or_default()),
                role: CharacterRole::normalize(&row.get::<_, Option<String>>(6)?.unwrap_or_default()),
                is_pinned: row.get::<_, i64>(7)? != 0,
                personality: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                speech_style: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                formality: SpeechFormality::normalize(&row.get::<_, Option<String>>(10)?.unwrap_or_default()),
                address_rules: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                relationships: serde_json::from_str::<Vec<CharacterRelationship>>(&rel_json).unwrap_or_default(),
                catchphrases: serde_json::from_str::<Vec<CharacterCatchphrase>>(&cp_json).unwrap_or_default(),
                notes: row.get::<_, Option<String>>(14)?.unwrap_or_default(),
                origin: str_to_origin(&row.get::<_, Option<String>>(15)?.unwrap_or_default()),
                is_locked: row.get::<_, i64>(16)? != 0,
                created_at: row.get::<_, Option<f64>>(17)?.unwrap_or(0.0),
                updated_at: row.get::<_, Option<f64>>(18)?.unwrap_or(0.0),
            })
        })?;
        for ch in char_rows {
            work.characters.push(ch?);
        }

        let mut term_stmt = conn.prepare(
            "
            SELECT id, work_id, term, target, plural_term, plural_target, category,
                   gender, notes, forbidden_alternatives_json, origin, is_locked,
                   created_at, updated_at
            FROM work_terms
            WHERE work_id = ?1
            ORDER BY created_at ASC
            ",
        )?;
        let term_rows = term_stmt.query_map([work_id], |row| {
            let forb_json: String = row.get::<_, Option<String>>(9)?.unwrap_or_else(|| "[]".to_string());
            Ok(WorkTerm {
                id: row.get(0)?,
                work_id: row.get(1)?,
                term: row.get(2)?,
                target: row.get(3)?,
                plural_term: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                plural_target: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                category: str_to_term_category(&row.get::<_, Option<String>>(6)?.unwrap_or_default()),
                gender: row.get(7)?,
                notes: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                forbidden_alternatives: serde_json::from_str(&forb_json).unwrap_or_default(),
                origin: str_to_origin(&row.get::<_, Option<String>>(10)?.unwrap_or_default()),
                is_locked: row.get::<_, i64>(11)? != 0,
                created_at: row.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
                updated_at: row.get::<_, Option<f64>>(13)?.unwrap_or(0.0),
            })
        })?;
        for t in term_rows {
            work.terms.push(t?);
        }

        Ok(Some(work))
    }

    pub fn save_work(&self, work: &WorkArchiveItem) -> DbResult<()> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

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
                media_type_to_str(&work.media_type),
                serde_json::to_string(&work.aliases)?,
                work.synopsis,
                work.world_rules,
                work.default_style_preset,
                work.cover_url,
                serde_json::to_string(&work.sources)?,
                origin_to_str(&work.origin),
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
                    gender_to_str(&ch.gender),
                    role_to_str(&ch.role),
                    if ch.is_pinned { 1 } else { 0 },
                    ch.personality,
                    ch.speech_style,
                    formality_to_str(&ch.formality),
                    ch.address_rules,
                    serde_json::to_string(&ch.relationships)?,
                    serde_json::to_string(&ch.catchphrases)?,
                    ch.notes,
                    origin_to_str(&ch.origin),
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
                    category_to_str(&t.category),
                    t.gender,
                    t.notes,
                    serde_json::to_string(&t.forbidden_alternatives)?,
                    origin_to_str(&t.origin),
                    if t.is_locked { 1 } else { 0 },
                    t.created_at,
                    t.updated_at,
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn update_work(&self, work_id: &str, patch: WorkUpdatePatch) -> DbResult<Option<WorkArchiveItem>> {
        let Some(mut work) = self.get_work(work_id)? else {
            return Ok(None);
        };
        if let Some(t) = patch.canonical_title {
            work.canonical_title = t;
        }
        if let Some(at) = patch.arabic_title {
            work.arabic_title = at;
        }
        if let Some(mt) = patch.media_type {
            work.media_type = mt;
        }
        if let Some(al) = patch.aliases {
            work.aliases = al;
        }
        if let Some(syn) = patch.synopsis {
            work.synopsis = syn;
        }
        if let Some(wr) = patch.world_rules {
            work.world_rules = wr;
        }
        if let Some(dsp) = patch.default_style_preset {
            work.default_style_preset = dsp;
        }
        if let Some(cu) = patch.cover_url {
            work.cover_url = cu;
        }
        work.updated_at = now_unix_secs();
        self.save_work(&work)?;
        Ok(Some(work))
    }

    pub fn delete_work(&self, work_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        conn.execute("UPDATE projects SET work_id = NULL WHERE work_id = ?1", [work_id])?;
        let changed = conn.execute("DELETE FROM works WHERE id = ?1", [work_id])?;
        Ok(changed > 0)
    }

    pub fn upsert_work_character(&self, ch: &WorkCharacter) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "
            INSERT INTO work_characters (
                id, work_id, source_name, arabic_name, aliases_json, gender, role,
                is_pinned, personality, speech_style, formality, address_rules,
                relationships_json, catchphrases_json, notes, origin, is_locked,
                created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
            ON CONFLICT(id) DO UPDATE SET
                source_name = excluded.source_name,
                arabic_name = excluded.arabic_name,
                aliases_json = excluded.aliases_json,
                gender = excluded.gender,
                role = excluded.role,
                is_pinned = excluded.is_pinned,
                personality = excluded.personality,
                speech_style = excluded.speech_style,
                formality = excluded.formality,
                address_rules = excluded.address_rules,
                relationships_json = excluded.relationships_json,
                catchphrases_json = excluded.catchphrases_json,
                notes = excluded.notes,
                origin = excluded.origin,
                is_locked = excluded.is_locked,
                updated_at = excluded.updated_at
            ",
            params![
                ch.id,
                ch.work_id,
                ch.source_name,
                ch.arabic_name,
                serde_json::to_string(&ch.aliases)?,
                gender_to_str(&ch.gender),
                role_to_str(&ch.role),
                if ch.is_pinned { 1 } else { 0 },
                ch.personality,
                ch.speech_style,
                formality_to_str(&ch.formality),
                ch.address_rules,
                serde_json::to_string(&ch.relationships)?,
                serde_json::to_string(&ch.catchphrases)?,
                ch.notes,
                origin_to_str(&ch.origin),
                if ch.is_locked { 1 } else { 0 },
                ch.created_at,
                ch.updated_at,
            ],
        )?;
        conn.execute(
            "UPDATE works SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), ch.work_id],
        )?;
        Ok(())
    }

    pub fn delete_work_character(&self, work_id: &str, char_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute(
            "DELETE FROM work_characters WHERE work_id = ?1 AND id = ?2",
            params![work_id, char_id],
        )?;
        Ok(changed > 0)
    }

    pub fn upsert_work_term(&self, t: &WorkTerm) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "
            INSERT INTO work_terms (
                id, work_id, term, target, plural_term, plural_target, category,
                gender, notes, forbidden_alternatives_json, origin, is_locked,
                created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
            ON CONFLICT(id) DO UPDATE SET
                term = excluded.term,
                target = excluded.target,
                plural_term = excluded.plural_term,
                plural_target = excluded.plural_target,
                category = excluded.category,
                gender = excluded.gender,
                notes = excluded.notes,
                forbidden_alternatives_json = excluded.forbidden_alternatives_json,
                origin = excluded.origin,
                is_locked = excluded.is_locked,
                updated_at = excluded.updated_at
            ",
            params![
                t.id,
                t.work_id,
                t.term,
                t.target,
                t.plural_term,
                t.plural_target,
                category_to_str(&t.category),
                t.gender,
                t.notes,
                serde_json::to_string(&t.forbidden_alternatives)?,
                origin_to_str(&t.origin),
                if t.is_locked { 1 } else { 0 },
                t.created_at,
                t.updated_at,
            ],
        )?;
        conn.execute(
            "UPDATE works SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), t.work_id],
        )?;
        Ok(())
    }

    pub fn delete_work_term(&self, work_id: &str, term_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute(
            "DELETE FROM work_terms WHERE work_id = ?1 AND id = ?2",
            params![work_id, term_id],
        )?;
        Ok(changed > 0)
    }

    pub fn link_project_to_work(&self, work_id: &str, project_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute(
            "UPDATE projects SET work_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![work_id, now_unix_secs(), project_id],
        )?;
        Ok(changed > 0)
    }

    pub fn unlink_project_from_work(&self, project_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute(
            "UPDATE projects SET work_id = NULL, updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), project_id],
        )?;
        Ok(changed > 0)
    }

    /// Matches an incoming project title or filename against stored works & aliases.
    pub fn match_work_by_title(&self, title: &str) -> DbResult<Option<String>> {
        let norm_target = normalize_work_title(title);
        if norm_target.is_empty() {
            return Ok(None);
        }

        let conn = self.conn()?;
        let mut stmt =
            conn.prepare("SELECT id, canonical_title, arabic_title, aliases_json FROM works")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "[]".to_string()),
            ))
        })?;

        for row in rows {
            let (id, canonical, arabic, aliases_json) = row?;
            if normalize_work_title(&canonical) == norm_target
                || (!arabic.is_empty() && normalize_work_title(&arabic) == norm_target)
            {
                return Ok(Some(id));
            }
            if let Ok(aliases) = serde_json::from_str::<Vec<String>>(&aliases_json) {
                if aliases
                    .iter()
                    .any(|a| !a.trim().is_empty() && normalize_work_title(a) == norm_target)
                {
                    return Ok(Some(id));
                }
            }
        }
        Ok(None)
    }

    pub fn match_work_item_by_title(&self, title: &str) -> DbResult<Option<WorkArchiveItem>> {
        if let Some(id) = self.match_work_by_title(title)? {
            return self.get_work(&id);
        }
        Ok(None)
    }

    pub fn merge_research_into_work(
        &self,
        work_id: &str,
        incoming: &WorkArchiveItem,
    ) -> DbResult<Option<(WorkArchiveItem, MergeSummary)>> {
        let Some(mut existing) = self.get_work(work_id)? else {
            return Ok(None);
        };
        let mut summary = MergeSummary::default();
        let now = now_unix_secs();

        if existing.arabic_title.trim().is_empty() && !incoming.arabic_title.trim().is_empty() {
            existing.arabic_title = incoming.arabic_title.clone();
        }
        if existing.synopsis.trim().is_empty() && !incoming.synopsis.trim().is_empty() {
            existing.synopsis = incoming.synopsis.clone();
        }
        if existing.world_rules.trim().is_empty() && !incoming.world_rules.trim().is_empty() {
            existing.world_rules = incoming.world_rules.clone();
        }
        if existing.cover_url.trim().is_empty() && !incoming.cover_url.trim().is_empty() {
            existing.cover_url = incoming.cover_url.clone();
        }
        for al in &incoming.aliases {
            if !al.trim().is_empty()
                && !existing
                    .aliases
                    .iter()
                    .any(|e| normalize_work_title(e) == normalize_work_title(al))
            {
                existing.aliases.push(al.clone());
            }
        }
        for src in &incoming.sources {
            if !existing.sources.iter().any(|s| s.url == src.url && !src.url.is_empty()) {
                existing.sources.push(src.clone());
            }
        }

        let mut char_idx_by_name: HashMap<String, usize> = existing
            .characters
            .iter()
            .enumerate()
            .map(|(i, c)| (normalize_work_title(&c.source_name), i))
            .collect();

        for inc_ch in &incoming.characters {
            let key = normalize_work_title(&inc_ch.source_name);
            if key.is_empty() {
                continue;
            }
            if let Some(&idx) = char_idx_by_name.get(&key) {
                if existing.characters[idx].is_locked {
                    summary.skipped_locked_characters += 1;
                    continue;
                }
                let target = &mut existing.characters[idx];
                if !inc_ch.arabic_name.trim().is_empty() {
                    target.arabic_name = inc_ch.arabic_name.clone();
                }
                if inc_ch.gender != CharacterGender::Unknown {
                    target.gender = inc_ch.gender.clone();
                }
                for alias in &inc_ch.aliases {
                    let trimmed = alias.trim();
                    if !trimmed.is_empty()
                        && !target
                            .aliases
                            .iter()
                            .any(|e| e.trim().eq_ignore_ascii_case(trimmed))
                    {
                        target.aliases.push(trimmed.to_string());
                    }
                }
                if !inc_ch.personality.trim().is_empty() {
                    target.personality = inc_ch.personality.clone();
                }
                if !inc_ch.speech_style.trim().is_empty() {
                    target.speech_style = inc_ch.speech_style.clone();
                }
                if !inc_ch.address_rules.trim().is_empty() {
                    target.address_rules = inc_ch.address_rules.clone();
                }
                if !inc_ch.relationships.is_empty() {
                    target.relationships = inc_ch.relationships.clone();
                }
                if !inc_ch.catchphrases.is_empty() {
                    target.catchphrases = inc_ch.catchphrases.clone();
                }
                target.updated_at = now;
                summary.updated_characters += 1;
            } else {
                let mut cloned = inc_ch.clone();
                cloned.work_id = work_id.to_string();
                cloned.updated_at = now;
                char_idx_by_name.insert(key, existing.characters.len());
                existing.characters.push(cloned);
                summary.added_characters += 1;
            }
        }

        let mut term_idx_by_key: HashMap<String, usize> = existing
            .terms
            .iter()
            .enumerate()
            .map(|(i, t)| (t.term.trim().to_ascii_lowercase(), i))
            .collect();

        for inc_term in &incoming.terms {
            let key = inc_term.term.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            if let Some(&idx) = term_idx_by_key.get(&key) {
                if existing.terms[idx].is_locked {
                    summary.skipped_locked_terms += 1;
                    continue;
                }
                let target = &mut existing.terms[idx];
                if !inc_term.target.trim().is_empty() {
                    target.target = inc_term.target.clone();
                }
                if !inc_term.plural_term.trim().is_empty() {
                    target.plural_term = inc_term.plural_term.clone();
                }
                if !inc_term.plural_target.trim().is_empty() {
                    target.plural_target = inc_term.plural_target.clone();
                }
                if !inc_term.forbidden_alternatives.is_empty() {
                    target.forbidden_alternatives = inc_term.forbidden_alternatives.clone();
                }
                if !inc_term.notes.trim().is_empty() {
                    target.notes = inc_term.notes.clone();
                }
                target.updated_at = now;
                summary.updated_terms += 1;
            } else {
                let mut cloned = inc_term.clone();
                cloned.work_id = work_id.to_string();
                cloned.updated_at = now;
                term_idx_by_key.insert(key, existing.terms.len());
                existing.terms.push(cloned);
                summary.added_terms += 1;
            }
        }

        existing.updated_at = now;
        existing.last_researched_at = Some(now);
        self.save_work(&existing)?;
        Ok(Some((existing, summary)))
    }

    pub fn promote_work_terms(
        &self,
        work_id: &str,
        candidates: &[WorkTerm],
    ) -> DbResult<(usize, usize)> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut existing_keys = std::collections::HashSet::new();

        {
            let mut stmt =
                tx.prepare("SELECT LOWER(TRIM(term)) FROM work_terms WHERE work_id = ?1")?;
            let rows = stmt.query_map([work_id], |r| r.get::<_, String>(0))?;
            for item in rows {
                let k = item?;
                if !k.is_empty() {
                    existing_keys.insert(k);
                }
            }
        }
        {
            let mut stmt = tx.prepare(
                "SELECT LOWER(TRIM(source_name)) FROM work_characters WHERE work_id = ?1",
            )?;
            let rows = stmt.query_map([work_id], |r| r.get::<_, String>(0))?;
            for item in rows {
                let k = item?;
                if !k.is_empty() {
                    existing_keys.insert(k);
                }
            }
        }

        let now = now_unix_secs();
        let mut added = 0usize;
        let mut skipped = 0usize;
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
            for t in candidates {
                let term_trim = t.term.trim();
                let tgt_trim = t.target.trim();
                if term_trim.is_empty() || tgt_trim.is_empty() {
                    skipped += 1;
                    continue;
                }
                let key = term_trim.to_ascii_lowercase();
                if !existing_keys.insert(key) {
                    skipped += 1;
                    continue;
                }
                stmt.execute(params![
                    t.id,
                    work_id,
                    term_trim,
                    tgt_trim,
                    t.plural_term,
                    t.plural_target,
                    category_to_str(&t.category),
                    t.gender,
                    t.notes,
                    serde_json::to_string(&t.forbidden_alternatives)?,
                    origin_to_str(&t.origin),
                    if t.is_locked { 1 } else { 0 },
                    now,
                    now,
                ])?;
                added += 1;
            }
        }

        if added > 0 {
            tx.execute(
                "UPDATE works SET updated_at = ?1 WHERE id = ?2",
                params![now, work_id],
            )?;
        }
        tx.commit()?;
        Ok((added, skipped))
    }
}

pub fn export_work_csv_bom(work: &WorkArchiveItem) -> Vec<u8> {
    let mut csv = String::from("type,source,target,gender_or_category,notes,forbidden_or_rules\n");
    let esc = |s: &str| -> String {
        let replaced = s.replace('"', "\"\"");
        format!("\"{replaced}\"")
    };
    for ch in &work.characters {
        csv.push_str(&format!(
            "character,{},{},{},{},{}\n",
            esc(&ch.source_name),
            esc(&ch.arabic_name),
            esc(gender_to_str(&ch.gender)),
            esc(&ch.speech_style),
            esc(&ch.address_rules),
        ));
    }
    for t in &work.terms {
        csv.push_str(&format!(
            "term,{},{},{},{},{}\n",
            esc(&t.term),
            esc(&t.target),
            esc(category_to_str(&t.category)),
            esc(&t.notes),
            esc(&t.forbidden_alternatives.join("|")),
        ));
    }
    let mut bytes = Vec::with_capacity(3 + csv.len());
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(csv.as_bytes());
    bytes
}

pub fn normalize_work_title(raw: &str) -> String {
    raw.chars()
        .filter_map(|c| {
            let mapped = match c {
                'أ' | 'إ' | 'آ' => 'ا',
                'ة' => 'ه',
                'ى' => 'ي',
                '\u{0640}' | '\u{0670}' => return None,
                c if ('\u{064B}'..='\u{065F}').contains(&c) => return None,
                _ => c,
            };
            if mapped.is_alphanumeric() {
                Some(mapped.to_lowercase().next().unwrap_or(mapped))
            } else if mapped.is_whitespace() {
                Some(' ')
            } else {
                None
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
