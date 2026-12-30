use crate::{backup_database_if_exists, Database, DbResult, SQLITE_IN_CHUNK_SIZE};
use rusqlite::{params, types::Value, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use subnova_core::{
    now_unix_secs, CueLabelPatchItem, CueReviewStatus, GenderLabel, GlossaryEntry, LabelSource,
    Project, ProjectSummary, SubtitleCue,
};

const CUE_SELECT_COLUMNS: &str = "id, start_ms, end_ms, text, translated_text, speaker, style,
                   layer, margin_l, margin_r, margin_v, effect, raw_tags, review_status,
                   word_timings_json,
                   classified_speaker, speaker_gender, addressee, addressee_gender,
                   label_confidence, label_source, manually_edited";

fn map_cue_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SubtitleCue> {
    let word_timings = row
        .get::<_, Option<String>>(14)?
        .and_then(|s| serde_json::from_str(&s).ok());
    let speaker_gender = row
        .get::<_, Option<String>>(16)?
        .and_then(|s| GenderLabel::parse_opt(&s));
    let addressee_gender = row
        .get::<_, Option<String>>(18)?
        .and_then(|s| GenderLabel::parse_opt(&s));
    let label_confidence = row.get::<_, Option<f64>>(19)?.map(|v| v as f32);
    let label_source = row
        .get::<_, Option<String>>(20)?
        .and_then(|s| LabelSource::parse(&s));
    let manually_edited = row.get::<_, Option<i64>>(21)?.unwrap_or(0) != 0;
    Ok(SubtitleCue {
        id: row.get(0)?,
        start_ms: row.get(1)?,
        end_ms: row.get(2)?,
        text: row.get(3)?,
        translated_text: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        speaker: row.get(5)?,
        style: row.get(6)?,
        layer: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
        margin_l: row.get::<_, Option<i64>>(8)?.unwrap_or(0),
        margin_r: row.get::<_, Option<i64>>(9)?.unwrap_or(0),
        margin_v: row.get::<_, Option<i64>>(10)?.unwrap_or(0),
        effect: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        raw_tags: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        review_status: CueReviewStatus::parse(
            &row.get::<_, Option<String>>(13)?.unwrap_or_default(),
        ),
        word_timings,
        classified_speaker: row.get(15)?,
        speaker_gender,
        addressee: row.get(17)?,
        addressee_gender,
        label_confidence,
        label_source,
        manually_edited,
    })
}

fn merge_opt_string(existing: Option<String>, patch: &Option<Option<String>>) -> Option<String> {
    match patch {
        None => existing,
        Some(None) => None,
        Some(Some(v)) => {
            let t = v.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
    }
}

fn merge_opt_gender(
    existing: Option<GenderLabel>,
    patch: &Option<Option<GenderLabel>>,
) -> Option<GenderLabel> {
    match patch {
        None => existing,
        Some(None) => None,
        Some(Some(g)) => Some(*g),
    }
}

#[derive(Debug, Clone, Default)]
pub struct CueUpdate {
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub text: Option<String>,
    pub translated_text: Option<String>,
    pub speaker: Option<Option<String>>,
    pub review_status: Option<CueReviewStatus>,
    pub manually_edited: Option<bool>,
}

impl Database {
    pub fn list_projects(&self) -> DbResult<Vec<ProjectSummary>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "
            SELECT
                p.id, p.name, p.work_id, p.media_path, p.media_duration_sec,
                p.source_dir, p.original_filename, p.source_lang, p.target_lang,
                p.style_preset, p.created_at, p.updated_at,
                (SELECT COUNT(*) FROM cues c WHERE c.project_id = p.id) AS cue_count,
                (SELECT COUNT(*) FROM cues c WHERE c.project_id = p.id AND TRIM(COALESCE(c.translated_text, '')) != '') AS translated_count
            FROM projects p
            ORDER BY p.updated_at DESC
            ",
        )?;

        let rows = stmt.query_map([], |row| {
            let media_path: Option<String> = row.get(3)?;
            let media_filename = Project::derive_media_filename(media_path.as_deref());
            Ok(ProjectSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                work_id: row.get(2)?,
                media_path,
                media_filename,
                media_duration_sec: row.get(4)?,
                source_dir: row.get(5)?,
                original_filename: row.get(6)?,
                source_lang: row.get::<_, Option<String>>(7)?.unwrap_or_else(|| "English".to_string()),
                target_lang: row.get::<_, Option<String>>(8)?.unwrap_or_else(|| "Arabic".to_string()),
                style_preset: row
                    .get::<_, Option<String>>(9)?
                    .unwrap_or_else(|| "modern_standard_arabic".to_string()),
                created_at: row.get::<_, Option<f64>>(10)?.unwrap_or(0.0),
                updated_at: row.get::<_, Option<f64>>(11)?.unwrap_or(0.0),
                cue_count: row.get::<_, i64>(12)?.max(0) as usize,
                translated_count: row.get::<_, i64>(13)?.max(0) as usize,
                cues: Vec::new(),
                glossary: Vec::new(),
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn create_project(&self, project: &Project) -> DbResult<Project> {
        self.save_project(project)?;
        Ok(project.clone())
    }

    pub fn get_project(&self, project_id: &str) -> DbResult<Option<Project>> {
        let conn = self.conn()?;
        let row = conn
            .query_row(
                "
                SELECT id, name, work_id, series_bible_id, media_path, media_duration_sec,
                       source_dir, original_filename, raw_ass_header,
                       source_lang, target_lang, style_preset, created_at, updated_at,
                       speaker_map_json
                FROM projects
                WHERE id = ?1
                ",
                [project_id],
                |row| {
                    let media_path: Option<String> = row.get(4)?;
                    let media_filename = Project::derive_media_filename(media_path.as_deref());
                    let speaker_map: std::collections::HashMap<String, String> = row
                        .get::<_, Option<String>>(14)?
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .unwrap_or_default();
                    Ok(Project {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        work_id: row.get(2)?,
                        series_bible_id: row.get(3)?,
                        media_path,
                        media_filename,
                        media_duration_sec: row.get(5)?,
                        source_dir: row.get(6)?,
                        original_filename: row.get(7)?,
                        raw_ass_header: row.get(8)?,
                        source_lang: row
                            .get::<_, Option<String>>(9)?
                            .unwrap_or_else(|| "English".to_string()),
                        target_lang: row
                            .get::<_, Option<String>>(10)?
                            .unwrap_or_else(|| "Arabic".to_string()),
                        style_preset: row
                            .get::<_, Option<String>>(11)?
                            .unwrap_or_else(|| "modern_standard_arabic".to_string()),
                        created_at: row.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
                        updated_at: row.get::<_, Option<f64>>(13)?.unwrap_or(0.0),
                        cues: Vec::new(),
                        glossary: Vec::new(),
                        speaker_map,
                    })
                },
            )
            .optional()?;

        let Some(mut project) = row else {
            return Ok(None);
        };

        let cue_sql = format!(
            "SELECT {CUE_SELECT_COLUMNS} FROM cues WHERE project_id = ?1 ORDER BY start_ms ASC, id ASC"
        );
        let mut cue_stmt = conn.prepare(&cue_sql)?;
        let cue_rows = cue_stmt.query_map([project_id], map_cue_row)?;
        for c in cue_rows {
            project.cues.push(c?);
        }

        let mut glos_stmt = conn.prepare(
            "
            SELECT term, target, notes, gender, category, keep_original
            FROM glossary
            WHERE project_id = ?1
            ",
        )?;
        let glos_rows = glos_stmt.query_map([project_id], |row| {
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
        for g in glos_rows {
            project.glossary.push(g?);
        }

        Ok(Some(project))
    }

    pub fn save_project(&self, project: &Project) -> DbResult<()> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        let speaker_map_json = if project.speaker_map.is_empty() {
            None
        } else {
            serde_json::to_string(&project.speaker_map).ok()
        };

        tx.execute(
            "
            INSERT INTO projects (
                id, name, work_id, series_bible_id, media_path, media_duration_sec,
                source_dir, original_filename, raw_ass_header,
                source_lang, target_lang, style_preset, created_at, updated_at,
                speaker_map_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                work_id = excluded.work_id,
                series_bible_id = excluded.series_bible_id,
                media_path = excluded.media_path,
                media_duration_sec = excluded.media_duration_sec,
                source_dir = excluded.source_dir,
                original_filename = excluded.original_filename,
                raw_ass_header = excluded.raw_ass_header,
                source_lang = excluded.source_lang,
                target_lang = excluded.target_lang,
                style_preset = excluded.style_preset,
                updated_at = excluded.updated_at,
                speaker_map_json = excluded.speaker_map_json
            ",
            params![
                project.id,
                project.name,
                project.work_id,
                project.series_bible_id,
                project.media_path,
                Project::normalize_duration(project.media_duration_sec),
                project.source_dir,
                project.original_filename,
                project.raw_ass_header,
                project.source_lang,
                project.target_lang,
                project.style_preset,
                project.created_at,
                project.updated_at,
                speaker_map_json,
            ],
        )?;

        tx.execute("DELETE FROM cues WHERE project_id = ?1", [&project.id])?;
        {
            let mut stmt = tx.prepare_cached(
                "
                INSERT INTO cues (
                    id, project_id, start_ms, end_ms, text, translated_text,
                    speaker, style, layer, margin_l, margin_r, margin_v, effect, raw_tags,
                    review_status, word_timings_json,
                    classified_speaker, speaker_gender, addressee, addressee_gender,
                    label_confidence, label_source, manually_edited
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)
                ",
            )?;
            for cue in &project.cues {
                let norm = cue.clone().normalized();
                let word_timings_json = norm
                    .word_timings
                    .as_ref()
                    .and_then(|wt| serde_json::to_string(wt).ok());
                stmt.execute(params![
                    norm.id,
                    project.id,
                    norm.start_ms,
                    norm.end_ms,
                    norm.text,
                    norm.translated_text,
                    norm.speaker,
                    norm.style,
                    norm.layer,
                    norm.margin_l,
                    norm.margin_r,
                    norm.margin_v,
                    norm.effect,
                    norm.raw_tags,
                    norm.review_status.as_str(),
                    word_timings_json,
                    norm.classified_speaker,
                    norm.speaker_gender.map(|g| g.as_str()),
                    norm.addressee,
                    norm.addressee_gender.map(|g| g.as_str()),
                    norm.label_confidence.map(|v| v as f64),
                    norm.label_source.map(|s| s.as_str()),
                    i64::from(norm.manually_edited),
                ])?;
            }
        }

        tx.execute("DELETE FROM glossary WHERE project_id = ?1", [&project.id])?;
        {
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
            for entry in &project.glossary {
                let term = entry.term.trim();
                let target = entry.target.trim();
                if term.is_empty() || target.is_empty() {
                    continue;
                }
                stmt.execute(params![
                    project.id,
                    term,
                    target,
                    entry.notes,
                    entry.gender,
                    entry.category,
                    if entry.keep_original { 1 } else { 0 },
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn update_project_source_dir(&self, project_id: &str, source_dir: &str) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE projects SET source_dir = ?1, updated_at = ?2 WHERE id = ?3",
            params![source_dir, now_unix_secs(), project_id],
        )?;
        Ok(())
    }

    pub fn update_cue(
        &self,
        project_id: &str,
        cue_id: i64,
        patch: CueUpdate,
    ) -> DbResult<Option<SubtitleCue>> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let select_sql = format!("SELECT {CUE_SELECT_COLUMNS} FROM cues WHERE project_id = ?1 AND id = ?2");
        let existing = tx
            .query_row(&select_sql, params![project_id, cue_id], map_cue_row)
            .optional()?;

        let Some(mut cue) = existing else {
            return Ok(None);
        };

        if let Some(s) = patch.start_ms {
            cue.start_ms = s.max(0);
        }
        if let Some(e) = patch.end_ms {
            cue.end_ms = e.max(0);
        }
        cue.end_ms = cue.end_ms.max(cue.start_ms);

        if let Some(t) = patch.text {
            cue.text = t;
        }
        if let Some(tr) = patch.translated_text {
            cue.translated_text = tr;
        }
        if let Some(sp) = patch.speaker {
            cue.speaker = sp;
        }
        if let Some(rs) = patch.review_status {
            cue.review_status = rs;
        }
        if let Some(me) = patch.manually_edited {
            cue.manually_edited = me;
        }

        tx.execute(
            "
            UPDATE cues
            SET start_ms = ?1, end_ms = ?2, text = ?3, translated_text = ?4, speaker = ?5, review_status = ?6, manually_edited = ?7
            WHERE project_id = ?8 AND id = ?9
            ",
            params![
                cue.start_ms,
                cue.end_ms,
                cue.text,
                cue.translated_text,
                cue.speaker,
                cue.review_status.as_str(),
                i64::from(cue.manually_edited),
                project_id,
                cue_id
            ],
        )?;
        tx.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), project_id],
        )?;
        tx.commit()?;

        Ok(Some(cue))
    }

    pub fn get_cues_by_ids(
        &self,
        project_id: &str,
        cue_ids: &[i64],
    ) -> DbResult<Vec<SubtitleCue>> {
        let mut out = Vec::new();
        if cue_ids.is_empty() {
            return Ok(out);
        }
        let conn = self.conn()?;
        for chunk in cue_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT {CUE_SELECT_COLUMNS} FROM cues WHERE project_id = ? AND id IN ({placeholders}) ORDER BY start_ms ASC, id ASC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let mut params_vec = Vec::with_capacity(chunk.len() + 1);
            params_vec.push(Value::Text(project_id.to_string()));
            for id in chunk {
                params_vec.push(Value::Integer(*id));
            }
            let rows = stmt.query_map(rusqlite::params_from_iter(params_vec), map_cue_row)?;
            for row in rows {
                out.push(row?);
            }
        }
        out.sort_by_key(|c| (c.start_ms, c.id));
        Ok(out)
    }

    pub fn update_cue_labels_immediate(
        &self,
        project_id: &str,
        patches: &[CueLabelPatchItem],
        mark_manual: bool,
    ) -> DbResult<(usize, Vec<i64>)> {
        self.update_cue_labels_guarded(project_id, patches, mark_manual, false, false)
    }

    pub fn update_cue_labels_guarded(
        &self,
        project_id: &str,
        patches: &[CueLabelPatchItem],
        mark_manual: bool,
        skip_reviewed: bool,
        skip_manual: bool,
    ) -> DbResult<(usize, Vec<i64>)> {
        if patches.is_empty() {
            return Ok((0, Vec::new()));
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut updated_count = 0usize;
        let mut skipped_locked_ids = Vec::new();
        {
            let mut select_stmt = tx.prepare_cached(
                "
                SELECT review_status, classified_speaker, speaker_gender, addressee,
                       addressee_gender, label_confidence, label_source
                FROM cues
                WHERE project_id = ?1 AND id = ?2
                ",
            )?;
            let mut update_stmt = tx.prepare_cached(
                "
                UPDATE cues
                SET classified_speaker = ?1,
                    speaker_gender = ?2,
                    addressee = ?3,
                    addressee_gender = ?4,
                    label_confidence = ?5,
                    label_source = ?6
                WHERE project_id = ?7 AND id = ?8
                ",
            )?;
            for patch in patches {
                let row = select_stmt
                    .query_row(params![project_id, patch.cue_id], |r| {
                        Ok((
                            CueReviewStatus::parse(
                                &r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                            ),
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?
                                .and_then(|s| GenderLabel::parse_opt(&s)),
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?
                                .and_then(|s| GenderLabel::parse_opt(&s)),
                            r.get::<_, Option<f64>>(5)?,
                            r.get::<_, Option<String>>(6)?
                                .and_then(|s| LabelSource::parse(&s)),
                        ))
                    })
                    .optional()?;
                let Some((
                    review_status,
                    cur_speaker,
                    cur_speaker_gender,
                    cur_addressee,
                    cur_addressee_gender,
                    cur_confidence,
                    cur_source,
                )) = row
                else {
                    continue;
                };
                if review_status.is_locked()
                    || (skip_reviewed && review_status == CueReviewStatus::Reviewed)
                    || (skip_manual && cur_source == Some(LabelSource::Manual))
                {
                    skipped_locked_ids.push(patch.cue_id);
                    continue;
                }

                let incoming_source = if mark_manual {
                    Some(LabelSource::Manual)
                } else {
                    match &patch.label_source {
                        None => None,
                        Some(None) => None,
                        Some(Some(s)) => Some(*s),
                    }
                };
                let incoming_lower_precedence = match (cur_source, incoming_source) {
                    (Some(cur), Some(inc)) => inc.precedence_rank() < cur.precedence_rank(),
                    _ => false,
                };

                let next_speaker = if incoming_lower_precedence && cur_speaker.is_some() {
                    cur_speaker
                } else {
                    merge_opt_string(cur_speaker, &patch.classified_speaker)
                };
                let next_speaker_gender = if incoming_lower_precedence
                    && cur_speaker_gender.is_some_and(|g| g.is_known())
                {
                    cur_speaker_gender
                } else {
                    merge_opt_gender(cur_speaker_gender, &patch.speaker_gender)
                };
                let next_addressee = if incoming_lower_precedence && cur_addressee.is_some() {
                    cur_addressee
                } else {
                    merge_opt_string(cur_addressee, &patch.addressee)
                };
                let next_addressee_gender = if incoming_lower_precedence
                    && cur_addressee_gender.is_some_and(|g| g.is_known())
                {
                    cur_addressee_gender
                } else {
                    merge_opt_gender(cur_addressee_gender, &patch.addressee_gender)
                };
                let next_confidence = if incoming_lower_precedence && cur_confidence.is_some() {
                    cur_confidence
                } else {
                    match &patch.label_confidence {
                        None => cur_confidence,
                        Some(None) => None,
                        Some(Some(v)) => {
                            if v.is_finite() {
                                Some((*v as f64).clamp(0.0, 1.0))
                            } else {
                                None
                            }
                        }
                    }
                };
                let all_semantic_none = next_speaker.is_none()
                    && next_speaker_gender.is_none()
                    && next_addressee.is_none()
                    && next_addressee_gender.is_none()
                    && next_confidence.is_none();
                let explicit_clear_source = matches!(patch.label_source, Some(None));
                let next_source = if mark_manual && !(all_semantic_none && explicit_clear_source) {
                    Some(LabelSource::Manual)
                } else if incoming_lower_precedence {
                    cur_source
                } else {
                    match &patch.label_source {
                        None => cur_source,
                        Some(None) => None,
                        Some(Some(s)) => Some(*s),
                    }
                };

                update_stmt.execute(params![
                    next_speaker,
                    next_speaker_gender.map(|g| g.as_str()),
                    next_addressee,
                    next_addressee_gender.map(|g| g.as_str()),
                    next_confidence,
                    next_source.map(|s| s.as_str()),
                    project_id,
                    patch.cue_id,
                ])?;
                updated_count += 1;
            }
        }
        if updated_count > 0 {
            tx.execute(
                "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
                params![now_unix_secs(), project_id],
            )?;
        }
        tx.commit()?;
        Ok((updated_count, skipped_locked_ids))
    }

    pub fn clear_cue_labels_immediate(
        &self,
        project_id: &str,
        ai_only: bool,
        cue_ids: Option<&[i64]>,
    ) -> DbResult<(Vec<i64>, Vec<i64>)> {
        let filter_set: Option<HashSet<i64>> = cue_ids.map(|ids| ids.iter().copied().collect());
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut cleared_ids = Vec::new();
        let mut skipped_locked_ids = Vec::new();
        {
            let mut select_stmt = tx.prepare(
                "
                SELECT id, review_status, classified_speaker, speaker_gender, addressee,
                       addressee_gender, label_confidence, label_source
                FROM cues
                WHERE project_id = ?1
                ORDER BY start_ms ASC, id ASC
                ",
            )?;
            let rows = select_stmt.query_map([project_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    CueReviewStatus::parse(&r.get::<_, Option<String>>(1)?.unwrap_or_default()),
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<f64>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })?;
            let mut to_clear = Vec::new();
            for item in rows {
                let (id, review_status, cs, sg, ad, ag, lc, ls) = item?;
                if let Some(ref set) = filter_set {
                    if !set.contains(&id) {
                        continue;
                    }
                }
                if review_status.is_locked() {
                    skipped_locked_ids.push(id);
                    continue;
                }
                if cs.is_none()
                    && sg.is_none()
                    && ad.is_none()
                    && ag.is_none()
                    && lc.is_none()
                    && ls.is_none()
                {
                    continue;
                }
                if ai_only && ls.as_deref() != Some("ai_prepass") {
                    continue;
                }
                to_clear.push(id);
            }
            drop(select_stmt);

            let mut clear_stmt = tx.prepare_cached(
                "
                UPDATE cues
                SET classified_speaker = NULL,
                    speaker_gender = NULL,
                    addressee = NULL,
                    addressee_gender = NULL,
                    label_confidence = NULL,
                    label_source = NULL
                WHERE project_id = ?1 AND id = ?2
                ",
            )?;
            for id in to_clear {
                clear_stmt.execute(params![project_id, id])?;
                cleared_ids.push(id);
            }
        }
        if !cleared_ids.is_empty() {
            tx.execute(
                "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
                params![now_unix_secs(), project_id],
            )?;
        }
        tx.commit()?;
        Ok((cleared_ids, skipped_locked_ids))
    }

    pub fn update_project_speaker_map(
        &self,
        project_id: &str,
        speaker_map: &std::collections::HashMap<String, String>,
    ) -> DbResult<bool> {
        let json = if speaker_map.is_empty() {
            None
        } else {
            Some(serde_json::to_string(speaker_map)?)
        };
        let conn = self.conn()?;
        let updated = conn.execute(
            "UPDATE projects SET speaker_map_json = ?2, updated_at = ?3 WHERE id = ?1",
            params![project_id, json, now_unix_secs()],
        )?;
        Ok(updated > 0)
    }

    pub fn update_cue_timing(
        &self,
        project_id: &str,
        cue_id: i64,
        start_ms: i64,
        end_ms: i64,
        prevent_overlap: bool,
    ) -> DbResult<Option<SubtitleCue>> {
        const MIN_CUE_DURATION_MS: i64 = 50;
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let select_sql = format!("SELECT {CUE_SELECT_COLUMNS} FROM cues WHERE project_id = ?1 AND id = ?2");
        let existing = tx
            .query_row(&select_sql, params![project_id, cue_id], map_cue_row)
            .optional()?;

        let Some(mut cue) = existing else {
            return Ok(None);
        };

        let anchor_start = cue.start_ms;
        let mut s = start_ms.max(0);
        let mut e = end_ms.max(s.saturating_add(MIN_CUE_DURATION_MS));

        if prevent_overlap {
            let prev_end: Option<i64> = tx
                .query_row(
                    "
                    SELECT end_ms FROM cues
                    WHERE project_id = ?1 AND id != ?2
                      AND (start_ms < ?3 OR (start_ms = ?3 AND id < ?2))
                    ORDER BY start_ms DESC, id DESC
                    LIMIT 1
                    ",
                    params![project_id, cue_id, anchor_start],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(pe) = prev_end {
                s = s.max(pe.max(0));
            }

            let next_start: Option<i64> = tx
                .query_row(
                    "
                    SELECT start_ms FROM cues
                    WHERE project_id = ?1 AND id != ?2
                      AND (start_ms > ?3 OR (start_ms = ?3 AND id > ?2))
                    ORDER BY start_ms ASC, id ASC
                    LIMIT 1
                    ",
                    params![project_id, cue_id, anchor_start],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(ns) = next_start {
                if ns >= s.saturating_add(MIN_CUE_DURATION_MS) {
                    e = e.min(ns);
                }
            }
            e = e.max(s.saturating_add(MIN_CUE_DURATION_MS));
        }

        cue.start_ms = s;
        cue.end_ms = e;

        tx.execute(
            "UPDATE cues SET start_ms = ?1, end_ms = ?2 WHERE project_id = ?3 AND id = ?4",
            params![cue.start_ms, cue.end_ms, project_id, cue_id],
        )?;
        tx.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), project_id],
        )?;
        tx.commit()?;

        Ok(Some(cue))
    }

    pub fn delete_project(&self, project_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute("DELETE FROM projects WHERE id = ?1", [project_id])?;
        Ok(changed > 0)
    }

    pub fn upsert_glossary_entries(
        &self,
        project_id: &str,
        entries: &[GlossaryEntry],
    ) -> DbResult<usize> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut count = 0usize;
        {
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
            for entry in entries {
                let term = entry.term.trim();
                let target = entry.target.trim();
                if term.is_empty() || target.is_empty() {
                    continue;
                }
                stmt.execute(params![
                    project_id,
                    term,
                    target,
                    entry.notes,
                    entry.gender,
                    entry.category,
                    if entry.keep_original { 1 } else { 0 },
                ])?;
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn get_cached_translations(&self, keys: &[String]) -> DbResult<HashMap<String, String>> {
        let mut out = HashMap::new();
        if keys.is_empty() {
            return Ok(out);
        }
        let conn = self.conn()?;
        for chunk in keys.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT cache_key, translated_text FROM translation_cache WHERE cache_key IN ({placeholders})"
            );
            let mut stmt = conn.prepare(&sql)?;
            let params_vec: Vec<Value> = chunk.iter().cloned().map(Value::Text).collect();
            let rows = stmt.query_map(rusqlite::params_from_iter(params_vec), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for r in rows {
                let (k, v) = r?;
                out.insert(k, v);
            }
        }
        Ok(out)
    }

    pub fn get_cached_translations_for_langs(
        &self,
        keys: &[String],
        source_lang: &str,
        target_lang: &str,
    ) -> DbResult<HashMap<String, String>> {
        let mut out = HashMap::new();
        if keys.is_empty() {
            return Ok(out);
        }
        let src_id = subnova_core::languages::canonical_lang_id_or(source_lang, "en");
        let tgt_id = subnova_core::languages::canonical_lang_id_or(target_lang, "ar");
        let conn = self.conn()?;
        for chunk in keys.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT cache_key, source_text, translated_text
                 FROM translation_cache
                 WHERE source_lang = ? AND target_lang = ? AND cache_key IN ({placeholders})"
            );
            let mut stmt = conn.prepare(&sql)?;
            let mut params_vec: Vec<Value> = Vec::with_capacity(chunk.len() + 2);
            params_vec.push(Value::Text(src_id.to_string()));
            params_vec.push(Value::Text(tgt_id.to_string()));
            for k in chunk {
                params_vec.push(Value::Text(k.clone()));
            }
            let rows = stmt.query_map(rusqlite::params_from_iter(params_vec), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for r in rows {
                let (k, src, tgt) = r?;
                if is_valid_cache_translation_for_langs(&src, &tgt, src_id, tgt_id) {
                    out.insert(k, tgt);
                }
            }
        }
        Ok(out)
    }

    pub fn put_cached_translations(
        &self,
        entries: &[(String, String, String, String, String)],
    ) -> DbResult<usize> {
        let with_langs: Vec<(String, String, String, String, String, String, String)> = entries
            .iter()
            .map(|(k, s, t, m, p)| {
                (
                    k.clone(),
                    s.clone(),
                    t.clone(),
                    m.clone(),
                    p.clone(),
                    "en".to_string(),
                    "ar".to_string(),
                )
            })
            .collect();
        self.put_cached_translations_for_langs(&with_langs)
    }

    pub fn put_cached_translations_for_langs(
        &self,
        entries: &[(String, String, String, String, String, String, String)],
    ) -> DbResult<usize> {
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_unix_secs();
        let mut inserted = 0usize;
        {
            let mut stmt = tx.prepare_cached(
                "
                INSERT INTO translation_cache (
                    cache_key, source_text, translated_text, model, style_preset,
                    source_lang, target_lang, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(cache_key) DO UPDATE SET
                    translated_text = excluded.translated_text,
                    source_lang = excluded.source_lang,
                    target_lang = excluded.target_lang,
                    updated_at = excluded.updated_at
                ",
            )?;
            for (key, source_text, translated_text, model, style_preset, source_lang, target_lang) in
                entries
            {
                let src_id = subnova_core::languages::canonical_lang_id_or(source_lang, "en");
                let tgt_id = subnova_core::languages::canonical_lang_id_or(target_lang, "ar");
                if !is_valid_cache_translation_for_langs(source_text, translated_text, src_id, tgt_id)
                {
                    continue;
                }
                stmt.execute(params![
                    key,
                    source_text,
                    translated_text,
                    model,
                    style_preset,
                    src_id,
                    tgt_id,
                    now
                ])?;
                inserted += 1;
            }
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn clear_cues_translations(&self, project_id: &str, cue_ids: &[i64]) -> DbResult<usize> {
        if cue_ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut cleared = 0usize;
        for chunk in cue_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "UPDATE cues SET translated_text = '' WHERE project_id = ? AND id IN ({placeholders}) AND COALESCE(review_status, 'draft') != 'locked'"
            );
            let mut params_vec = Vec::with_capacity(chunk.len() + 1);
            params_vec.push(Value::Text(project_id.to_string()));
            for id in chunk {
                params_vec.push(Value::Integer(*id));
            }
            cleared += tx.execute(&sql, rusqlite::params_from_iter(params_vec))?;
        }
        tx.commit()?;
        Ok(cleared)
    }

    pub fn cleanup_polluted_translation_cache(&self) -> DbResult<usize> {
        let _ = backup_database_if_exists(&self.db_path, "cache_cleanup")?;
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT cache_key, source_text, translated_text,
                    COALESCE(source_lang, 'en'), COALESCE(target_lang, 'ar')
             FROM translation_cache",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut bad_keys = Vec::new();
        for row in rows {
            let (key, src, tgt, src_lang, tgt_lang) = row?;
            if !is_valid_cache_translation_for_langs(&src, &tgt, &src_lang, &tgt_lang) {
                bad_keys.push(key);
            }
        }
        drop(stmt);

        if bad_keys.is_empty() {
            return Ok(0);
        }

        let mut deleted = 0usize;
        for chunk in bad_keys.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!("DELETE FROM translation_cache WHERE cache_key IN ({placeholders})");
            let params_vec: Vec<Value> = chunk.iter().cloned().map(Value::Text).collect();
            deleted += conn.execute(&sql, rusqlite::params_from_iter(params_vec))?;
        }
        conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA optimize;")?;
        Ok(deleted)
    }

    pub fn load_session_cache(
        &self,
        session_id: &str,
    ) -> DbResult<Vec<(String, String, String, String)>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT target_lang, model, dedup_key, translated_text FROM session_translation_cache WHERE session_id = ?1",
        )?;
        let rows = stmt.query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_session_cache_entry(
        &self,
        session_id: &str,
        target_lang: &str,
        model: &str,
        dedup_key: &str,
        source_text: &str,
        translated_text: &str,
    ) -> DbResult<()> {
        let entry = [(
            session_id.to_string(),
            target_lang.to_string(),
            model.to_string(),
            dedup_key.to_string(),
            source_text.to_string(),
            translated_text.to_string(),
        )];
        let _ = self.upsert_session_cache_entries(&entry)?;
        Ok(())
    }

    pub fn upsert_session_cache_entries(
        &self,
        entries: &[(String, String, String, String, String, String)],
    ) -> DbResult<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;
        let now = now_unix_secs();
        let mut count = 0usize;
        {
            let mut stmt = tx.prepare(
                "
                INSERT INTO session_translation_cache (
                    session_id, target_lang, model, dedup_key, source_text, translated_text, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(session_id, target_lang, model, dedup_key) DO UPDATE SET
                    source_text = excluded.source_text,
                    translated_text = excluded.translated_text,
                    updated_at = excluded.updated_at
                ",
            )?;
            for (session_id, target_lang, model, dedup_key, source_text, translated_text) in entries {
                count += stmt.execute(params![
                    session_id,
                    target_lang,
                    model,
                    dedup_key,
                    source_text,
                    translated_text,
                    now
                ])?;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn upsert_translation_checkpoint(
        &self,
        project_id: &str,
        job_id: &str,
        status: &str,
        last_completed_cue_id: i64,
    ) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "
            INSERT INTO translation_checkpoints (
                project_id, job_id, status, last_completed_cue_id, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(project_id) DO UPDATE SET
                job_id = excluded.job_id,
                status = excluded.status,
                last_completed_cue_id = excluded.last_completed_cue_id,
                updated_at = excluded.updated_at
            ",
            params![project_id, job_id, status, last_completed_cue_id, now_unix_secs()],
        )?;
        Ok(())
    }

    pub fn get_translation_checkpoint(
        &self,
        project_id: &str,
    ) -> DbResult<Option<TranslationCheckpoint>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT project_id, job_id, status, last_completed_cue_id, updated_at
             FROM translation_checkpoints WHERE project_id = ?1",
        )?;
        let mut rows = stmt.query([project_id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(TranslationCheckpoint {
                project_id: row.get(0)?,
                job_id: row.get(1)?,
                status: row.get(2)?,
                last_completed_cue_id: row.get(3)?,
                updated_at: row.get(4)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn delete_translation_checkpoint(&self, project_id: &str) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM translation_checkpoints WHERE project_id = ?1",
            [project_id],
        )?;
        Ok(())
    }

    pub fn count_session_cache(&self, session_id: &str) -> DbResult<usize> {
        let conn = self.conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM session_translation_cache WHERE session_id = ?1",
            [session_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn clear_session_cache(&self, session_id: &str) -> DbResult<usize> {
        let conn = self.conn()?;
        let deleted = conn.execute(
            "DELETE FROM session_translation_cache WHERE session_id = ?1",
            [session_id],
        )?;
        Ok(deleted)
    }

    pub fn update_cues_translations(
        &self,
        project_id: &str,
        updates: &[(i64, String)],
    ) -> DbResult<usize> {
        if updates.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut updated = 0usize;
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE cues SET translated_text = ?1 WHERE project_id = ?2 AND id = ?3 AND COALESCE(review_status, 'draft') != 'locked'",
            )?;
            for (cue_id, tr) in updates {
                updated += stmt.execute(params![tr, project_id, cue_id])?;
            }
        }
        tx.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), project_id],
        )?;
        tx.commit()?;
        Ok(updated)
    }

    /// Applies second-pass review patches atomically while refusing to overwrite
    /// any cue that is `reviewed`, `locked`, or marked `manually_edited`.
    /// Returns the cue IDs actually updated in SQLite.
    pub fn apply_review_pass_patches(
        &self,
        project_id: &str,
        patches: &[(i64, String)],
    ) -> DbResult<Vec<i64>> {
        if patches.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut applied_ids = Vec::new();
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE cues
                 SET translated_text = ?1
                 WHERE project_id = ?2
                   AND id = ?3
                   AND COALESCE(review_status, 'draft') NOT IN ('reviewed', 'locked')
                   AND COALESCE(manually_edited, 0) = 0",
            )?;
            for (cue_id, tr) in patches {
                if stmt.execute(params![tr, project_id, cue_id])? > 0 {
                    applied_ids.push(*cue_id);
                }
            }
        }
        if !applied_ids.is_empty() {
            tx.execute(
                "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
                params![now_unix_secs(), project_id],
            )?;
        }
        tx.commit()?;
        Ok(applied_ids)
    }

    pub fn create_project_snapshot(
        &self,
        project_id: &str,
        label: &str,
        trigger_type: &str,
        model_info: &str,
    ) -> DbResult<Option<ProjectSnapshotSummary>> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(1);

        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM projects WHERE id = ?1",
            [project_id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Ok(None);
        }

        let entries: Vec<SnapshotCueEntry> = {
            let mut stmt = tx.prepare(
                "SELECT id, translated_text, review_status,
                        classified_speaker, speaker_gender, addressee,
                        addressee_gender, label_confidence, label_source
                 FROM cues WHERE project_id = ?1 ORDER BY start_ms ASC, id ASC",
            )?;
            let rows = stmt.query_map([project_id], |row| {
                Ok(SnapshotCueEntry {
                    cue_id: row.get(0)?,
                    translated_text: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    review_status: CueReviewStatus::parse(
                        &row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ),
                    classified_speaker: row.get(3)?,
                    speaker_gender: row
                        .get::<_, Option<String>>(4)?
                        .and_then(|s| GenderLabel::parse_opt(&s)),
                    addressee: row.get(5)?,
                    addressee_gender: row
                        .get::<_, Option<String>>(6)?
                        .and_then(|s| GenderLabel::parse_opt(&s)),
                    label_confidence: row.get::<_, Option<f64>>(7)?.map(|v| v as f32),
                    label_source: row
                        .get::<_, Option<String>>(8)?
                        .and_then(|s| LabelSource::parse(&s)),
                })
            })?;
            let mut out = Vec::new();
            for item in rows {
                out.push(item?);
            }
            out
        };

        let created_at = now_unix_secs();
        let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("snap-{}-{seq}", (created_at * 1000.0) as u64);
        let cues_json = serde_json::to_string(&entries)?;
        let cue_count = entries.len();
        let clean_label = if label.trim().is_empty() {
            "Manual Snapshot"
        } else {
            label.trim()
        };
        let clean_trigger = if trigger_type.trim().is_empty() {
            "manual"
        } else {
            trigger_type.trim()
        };

        tx.execute(
            "
            INSERT INTO project_snapshots (
                id, project_id, label, trigger_type, model_info, cues_json, cue_count, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ",
            params![
                id,
                project_id,
                clean_label,
                clean_trigger,
                model_info.trim(),
                cues_json,
                cue_count as i64,
                created_at,
            ],
        )?;

        // Enforce per-project cap (oldest pruned first, deterministic tiebreak by rowid)
        tx.execute(
            "
            DELETE FROM project_snapshots
            WHERE project_id = ?1
              AND id NOT IN (
                  SELECT id FROM project_snapshots
                  WHERE project_id = ?1
                  ORDER BY created_at DESC, rowid DESC
                  LIMIT ?2
              )
            ",
            params![project_id, MAX_SNAPSHOTS_PER_PROJECT as i64],
        )?;

        tx.commit()?;
        Ok(Some(ProjectSnapshotSummary {
            id,
            project_id: project_id.to_string(),
            label: clean_label.to_string(),
            trigger_type: clean_trigger.to_string(),
            model_info: model_info.trim().to_string(),
            cue_count,
            created_at,
        }))
    }

    pub fn list_project_snapshots(
        &self,
        project_id: &str,
    ) -> DbResult<Vec<ProjectSnapshotSummary>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "
            SELECT id, project_id, label, trigger_type, model_info, cue_count, created_at
            FROM project_snapshots
            WHERE project_id = ?1
            ORDER BY created_at DESC, rowid DESC
            ",
        )?;
        let rows = stmt.query_map([project_id], |row| {
            Ok(ProjectSnapshotSummary {
                id: row.get(0)?,
                project_id: row.get(1)?,
                label: row.get(2)?,
                trigger_type: row.get(3)?,
                model_info: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                cue_count: row.get::<_, i64>(5)?.max(0) as usize,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn get_project_snapshot(
        &self,
        project_id: &str,
        snapshot_id: &str,
    ) -> DbResult<Option<ProjectSnapshot>> {
        let conn = self.conn()?;
        let row = conn
            .query_row(
                "
                SELECT id, project_id, label, trigger_type, model_info, cues_json, cue_count, created_at
                FROM project_snapshots
                WHERE project_id = ?1 AND id = ?2
                ",
                params![project_id, snapshot_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        row.get::<_, String>(5)?,
                        row.get::<_, i64>(6)?.max(0) as usize,
                        row.get::<_, f64>(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, proj_id, label, trigger_type, model_info, cues_json, cue_count, created_at)) =
            row
        else {
            return Ok(None);
        };
        let cues: Vec<SnapshotCueEntry> = serde_json::from_str(&cues_json).unwrap_or_default();
        Ok(Some(ProjectSnapshot {
            id,
            project_id: proj_id,
            label,
            trigger_type,
            model_info,
            cue_count,
            created_at,
            cues,
        }))
    }

    pub fn delete_project_snapshot(&self, project_id: &str, snapshot_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute(
            "DELETE FROM project_snapshots WHERE project_id = ?1 AND id = ?2",
            params![project_id, snapshot_id],
        )?;
        Ok(changed > 0)
    }

    pub fn restore_project_snapshot(
        &self,
        project_id: &str,
        snapshot_id: &str,
        cue_ids: Option<&[i64]>,
    ) -> DbResult<Option<SnapshotRestoreResult>> {
        let Some(snapshot) = self.get_project_snapshot(project_id, snapshot_id)? else {
            return Ok(None);
        };
        let filter_set: Option<std::collections::HashSet<i64>> =
            cue_ids.map(|ids| ids.iter().copied().collect());

        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        struct CurrentCueState {
            review_status: CueReviewStatus,
            translated_text: String,
            classified_speaker: Option<String>,
            speaker_gender: Option<GenderLabel>,
            addressee: Option<String>,
            addressee_gender: Option<GenderLabel>,
            label_confidence: Option<f64>,
            label_source: Option<LabelSource>,
        }
        let mut current_map: HashMap<i64, CurrentCueState> = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT id, review_status, translated_text,
                        classified_speaker, speaker_gender, addressee,
                        addressee_gender, label_confidence, label_source
                 FROM cues WHERE project_id = ?1",
            )?;
            let rows = stmt.query_map([project_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    CurrentCueState {
                        review_status: CueReviewStatus::parse(
                            &r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        ),
                        translated_text: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        classified_speaker: r.get(3)?,
                        speaker_gender: r
                            .get::<_, Option<String>>(4)?
                            .and_then(|s| GenderLabel::parse_opt(&s)),
                        addressee: r.get(5)?,
                        addressee_gender: r
                            .get::<_, Option<String>>(6)?
                            .and_then(|s| GenderLabel::parse_opt(&s)),
                        label_confidence: r.get(7)?,
                        label_source: r
                            .get::<_, Option<String>>(8)?
                            .and_then(|s| LabelSource::parse(&s)),
                    },
                ))
            })?;
            for item in rows {
                let (id, st) = item?;
                current_map.insert(id, st);
            }
        }

        let mut restored_count = 0usize;
        let mut skipped_locked_ids = Vec::new();
        {
            let mut upd = tx.prepare_cached(
                "UPDATE cues
                 SET translated_text = ?1,
                     classified_speaker = ?2,
                     speaker_gender = ?3,
                     addressee = ?4,
                     addressee_gender = ?5,
                     label_confidence = ?6,
                     label_source = ?7
                 WHERE project_id = ?8 AND id = ?9
                   AND COALESCE(review_status, 'draft') != 'locked'",
            )?;
            for entry in &snapshot.cues {
                if let Some(ref set) = filter_set {
                    if !set.contains(&entry.cue_id) {
                        continue;
                    }
                }
                let Some(cur) = current_map.get(&entry.cue_id) else {
                    continue;
                };
                if cur.review_status.is_locked() {
                    skipped_locked_ids.push(entry.cue_id);
                    continue;
                }
                let conf_same = match (cur.label_confidence, entry.label_confidence) {
                    (None, None) => true,
                    (Some(a), Some(b)) => (a as f32 - b).abs() < 1e-6,
                    _ => false,
                };
                let unchanged = cur.translated_text == entry.translated_text
                    && cur.classified_speaker == entry.classified_speaker
                    && cur.speaker_gender == entry.speaker_gender
                    && cur.addressee == entry.addressee
                    && cur.addressee_gender == entry.addressee_gender
                    && conf_same
                    && cur.label_source == entry.label_source;
                if unchanged {
                    continue;
                }
                restored_count += upd.execute(params![
                    entry.translated_text,
                    entry.classified_speaker,
                    entry.speaker_gender.map(|g| g.as_str()),
                    entry.addressee,
                    entry.addressee_gender.map(|g| g.as_str()),
                    entry.label_confidence.map(|v| v as f64),
                    entry.label_source.map(|s| s.as_str()),
                    project_id,
                    entry.cue_id,
                ])?;
            }
        }

        if restored_count > 0 {
            tx.execute(
                "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
                params![now_unix_secs(), project_id],
            )?;
        }
        tx.commit()?;

        Ok(Some(SnapshotRestoreResult {
            restored_count,
            skipped_locked_ids,
        }))
    }

    pub fn search_work_translation_memory(
        &self,
        work_id: &str,
        query: &str,
        approved_only: bool,
        limit: usize,
    ) -> DbResult<Vec<WorkTmHit>> {
        let conn = self.conn()?;
        let cap = limit.clamp(1, 100) as i64;
        let q_trim = query.trim();
        let status_clause = if approved_only {
            "AND COALESCE(c.review_status, 'draft') IN ('reviewed', 'locked')"
        } else {
            ""
        };

        let mut out = Vec::new();
        if q_trim.is_empty() {
            let sql = format!(
                "
                SELECT c.project_id, p.name, c.id, c.text, c.translated_text, c.speaker, c.review_status
                FROM cues c
                INNER JOIN projects p ON p.id = c.project_id
                WHERE p.work_id = ?1
                  AND TRIM(COALESCE(c.translated_text, '')) != ''
                  {status_clause}
                ORDER BY
                  CASE COALESCE(c.review_status, 'draft')
                    WHEN 'locked' THEN 0
                    WHEN 'reviewed' THEN 1
                    ELSE 2
                  END,
                  p.updated_at DESC,
                  c.id ASC
                LIMIT ?2
                "
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![work_id, cap], |row| {
                Ok(WorkTmHit {
                    project_id: row.get(0)?,
                    project_name: row.get(1)?,
                    cue_id: row.get(2)?,
                    source_text: row.get(3)?,
                    translated_text: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    speaker: row.get(5)?,
                    review_status: CueReviewStatus::parse(
                        &row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    ),
                })
            })?;
            for item in rows {
                out.push(item?);
            }
        } else {
            let escaped = q_trim
                .to_lowercase()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let like_pat = format!("%{escaped}%");
            let raw_escaped = q_trim
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let raw_pat = format!("%{raw_escaped}%");
            let sql = format!(
                "
                SELECT c.project_id, p.name, c.id, c.text, c.translated_text, c.speaker, c.review_status
                FROM cues c
                INNER JOIN projects p ON p.id = c.project_id
                WHERE p.work_id = ?1
                  AND TRIM(COALESCE(c.translated_text, '')) != ''
                  {status_clause}
                  AND (
                    LOWER(c.text) LIKE ?2 ESCAPE '\\'
                    OR c.translated_text LIKE ?3 ESCAPE '\\'
                    OR LOWER(COALESCE(c.speaker, '')) LIKE ?2 ESCAPE '\\'
                  )
                ORDER BY
                  CASE COALESCE(c.review_status, 'draft')
                    WHEN 'locked' THEN 0
                    WHEN 'reviewed' THEN 1
                    ELSE 2
                  END,
                  p.updated_at DESC,
                  c.id ASC
                LIMIT ?4
                "
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![work_id, like_pat, raw_pat, cap], |row| {
                Ok(WorkTmHit {
                    project_id: row.get(0)?,
                    project_name: row.get(1)?,
                    cue_id: row.get(2)?,
                    source_text: row.get(3)?,
                    translated_text: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    speaker: row.get(5)?,
                    review_status: CueReviewStatus::parse(
                        &row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    ),
                })
            })?;
            for item in rows {
                out.push(item?);
            }
        }
        Ok(out)
    }

    pub fn load_work_cue_pairs(
        &self,
        work_id: &str,
        approved_only: bool,
    ) -> DbResult<(usize, Vec<(String, String)>)> {
        let conn = self.conn()?;
        let ep_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM projects WHERE work_id = ?1",
            [work_id],
            |r| r.get(0),
        )?;
        let status_clause = if approved_only {
            "AND COALESCE(c.review_status, 'draft') IN ('reviewed', 'locked')"
        } else {
            ""
        };
        let sql = format!(
            "
            SELECT c.text, c.translated_text
            FROM cues c
            INNER JOIN projects p ON p.id = c.project_id
            WHERE p.work_id = ?1
              AND TRIM(COALESCE(c.translated_text, '')) != ''
              {status_clause}
            ORDER BY p.updated_at DESC, c.id ASC
            LIMIT 5000
            "
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([work_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        })?;
        let mut pairs = Vec::new();
        for item in rows {
            pairs.push(item?);
        }
        Ok((ep_count.max(0) as usize, pairs))
    }
}

#[derive(Debug, Clone)]
pub struct TranslationCheckpoint {
    pub project_id: String,
    pub job_id: Option<String>,
    pub status: Option<String>,
    pub last_completed_cue_id: Option<i64>,
    pub updated_at: Option<f64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkTmHit {
    pub project_id: String,
    pub project_name: String,
    pub cue_id: i64,
    pub source_text: String,
    pub translated_text: String,
    pub speaker: Option<String>,
    pub review_status: CueReviewStatus,
}

pub const MAX_SNAPSHOTS_PER_PROJECT: usize = 10;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct SnapshotCueEntry {
    pub cue_id: i64,
    pub translated_text: String,
    #[serde(default)]
    pub review_status: CueReviewStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classified_speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_gender: Option<GenderLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressee_gender: Option<GenderLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_confidence: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_source: Option<LabelSource>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProjectSnapshotSummary {
    pub id: String,
    pub project_id: String,
    pub label: String,
    pub trigger_type: String,
    pub model_info: String,
    pub cue_count: usize,
    pub created_at: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProjectSnapshot {
    pub id: String,
    pub project_id: String,
    pub label: String,
    pub trigger_type: String,
    pub model_info: String,
    pub cue_count: usize,
    pub created_at: f64,
    pub cues: Vec<SnapshotCueEntry>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SnapshotRestoreResult {
    pub restored_count: usize,
    pub skipped_locked_ids: Vec<i64>,
}

pub fn make_translation_cache_key(
    source_text: &str,
    model: &str,
    style_preset: &str,
    glossary_hash: &str,
) -> String {
    make_translation_cache_key_for_langs(source_text, model, style_preset, glossary_hash, "en", "ar")
}

pub fn make_translation_cache_key_for_langs(
    source_text: &str,
    model: &str,
    style_preset: &str,
    glossary_hash: &str,
    source_lang: &str,
    target_lang: &str,
) -> String {
    let src_id = subnova_core::languages::canonical_lang_id_or(source_lang, "en");
    let tgt_id = subnova_core::languages::canonical_lang_id_or(target_lang, "ar");
    let payload = if src_id == "en" && tgt_id == "ar" {
        format!(
            "{}|{}|{}|{}",
            source_text.trim(),
            model.trim(),
            style_preset.trim(),
            glossary_hash
        )
    } else {
        format!(
            "{}|{}|{}|{}|{}|{}",
            source_text.trim(),
            model.trim(),
            style_preset.trim(),
            glossary_hash,
            src_id,
            tgt_id
        )
    };
    let mut hasher = Sha256::new();
    hasher.update(payload.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn is_valid_cache_translation(source_text: &str, translated_text: &str) -> bool {
    is_valid_cache_translation_for_langs(source_text, translated_text, "en", "ar")
}

pub fn is_valid_cache_translation_for_langs(
    source_text: &str,
    translated_text: &str,
    source_lang: &str,
    target_lang: &str,
) -> bool {
    let tgt = translated_text.trim();
    if tgt.is_empty() {
        return false;
    }
    let src = source_text.trim();
    let src_has_letters = src.chars().any(|c| c.is_alphabetic());
    if src_has_letters && src.to_lowercase() == tgt.to_lowercase() {
        return false;
    }
    let tgt_id = subnova_core::languages::canonical_lang_id_or(target_lang, "ar");
    let src_id = subnova_core::languages::canonical_lang_id_or(source_lang, "en");
    if tgt_id == "ar" {
        let src_has_latin_word = has_latin_word(src);
        let tgt_has_arabic = tgt.chars().any(is_arabic_char);
        if src_has_latin_word && !tgt_has_arabic && has_latin_word(tgt) {
            return false;
        }
    }
    if src_has_letters && src_id != tgt_id && !subnova_core::languages::text_matches_target_script(tgt, tgt_id) {
        return false;
    }
    true
}

fn is_arabic_char(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

fn has_latin_word(s: &str) -> bool {
    let mut run = 0usize;
    for c in s.chars() {
        if c.is_ascii_alphabetic() {
            run += 1;
            if run >= 2 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_polluted_translation_cache_removes_bad_entries_without_vacuum() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test_cache_cleanup.sqlite3");
        let db = Database::open(&db_path).unwrap();

        // Insert directly so polluted rows can exist in the table.
        {
            let conn = db.conn().unwrap();
            conn.execute(
                "INSERT INTO translation_cache (cache_key, source_text, translated_text, model, style_preset, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params!["good", "Hello world", "مرحبا بالعالم", "m1", "p1", 1.0],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO translation_cache (cache_key, source_text, translated_text, model, style_preset, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params!["bad_echo", "Hello world", "Hello world", "m1", "p1", 1.0],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO translation_cache (cache_key, source_text, translated_text, model, style_preset, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params!["bad_latin", "Good morning", "Buenos dias", "m1", "p1", 1.0],
            )
            .unwrap();
        }

        let deleted = db.cleanup_polluted_translation_cache().unwrap();
        assert_eq!(deleted, 2);

        let remaining = db
            .get_cached_translations(&[
                "good".to_string(),
                "bad_echo".to_string(),
                "bad_latin".to_string(),
            ])
            .unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining.get("good").map(String::as_str), Some("مرحبا بالعالم"));
    }

    fn seed_timing_project(db: &Database) -> String {
        let project_id = "proj-timing".to_string();
        let project = Project {
            id: project_id.clone(),
            name: "Timing Test".to_string(),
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
            created_at: now_unix_secs(),
            updated_at: now_unix_secs(),
            cues: vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "One".to_string(),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 2500,
                    end_ms: 3500,
                    text: "Two".to_string(),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 4000,
                    end_ms: 5000,
                    text: "Three".to_string(),
                    ..Default::default()
                },
            ],
            glossary: vec![],
            speaker_map: Default::default(),
        };
        db.save_project(&project).unwrap();
        project_id
    }

    #[test]
    fn update_cue_timing_enforces_min_50ms_duration() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("timing_min.sqlite3")).unwrap();
        let pid = seed_timing_project(&db);

        let updated = db.update_cue_timing(&pid, 2, 2600, 2500, false).unwrap().unwrap();
        assert_eq!(updated.start_ms, 2600);
        assert_eq!(updated.end_ms, 2650);

        let missing = db.update_cue_timing(&pid, 999, 100, 200, true).unwrap();
        assert!(missing.is_none());
    }

    #[test]
    fn update_cue_timing_clamps_against_neighbors_when_prevent_overlap_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("timing_overlap.sqlite3")).unwrap();
        let pid = seed_timing_project(&db);

        let clamped = db.update_cue_timing(&pid, 2, 1500, 4600, true).unwrap().unwrap();
        assert_eq!(clamped.start_ms, 2000);
        assert_eq!(clamped.end_ms, 4000);

        let allowed = db.update_cue_timing(&pid, 2, 1500, 4600, false).unwrap().unwrap();
        assert_eq!(allowed.start_ms, 1500);
        assert_eq!(allowed.end_ms, 4600);
    }

    #[test]
    fn update_cue_labels_guarded_protects_locked_reviewed_and_manual_cues() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("label_guard.sqlite3")).unwrap();
        let pid = "p-label-guard".to_string();
        let proj = Project {
            id: pid.clone(),
            name: "Label Guard".to_string(),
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
            cues: vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1000,
                    text: "Unlabeled".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "Manual".to_string(),
                    classified_speaker: Some("Kael".to_string()),
                    speaker_gender: Some(GenderLabel::Male),
                    label_source: Some(LabelSource::Manual),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 2000,
                    end_ms: 3000,
                    text: "Reviewed".to_string(),
                    review_status: CueReviewStatus::Reviewed,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 4,
                    start_ms: 3000,
                    end_ms: 4000,
                    text: "Locked".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
            ],
            glossary: vec![],
            speaker_map: HashMap::new(),
        };
        db.save_project(&proj).unwrap();

        let patches: Vec<CueLabelPatchItem> = [1, 2, 3, 4]
            .into_iter()
            .map(|id| CueLabelPatchItem {
                cue_id: id,
                classified_speaker: Some(Some("Lyra".to_string())),
                speaker_gender: Some(Some(GenderLabel::Female)),
                addressee: Some(None),
                addressee_gender: Some(Some(GenderLabel::Unknown)),
                label_confidence: Some(Some(0.9)),
                label_source: Some(Some(LabelSource::AiPrepass)),
            })
            .collect();

        let (updated, skipped) = db
            .update_cue_labels_guarded(&pid, &patches, false, true, true)
            .unwrap();
        assert_eq!(updated, 1);
        assert_eq!(skipped, vec![2, 3, 4]);

        let reloaded = db.get_project(&pid).unwrap().unwrap();
        assert_eq!(reloaded.cues[0].classified_speaker.as_deref(), Some("Lyra"));
        assert_eq!(reloaded.cues[1].classified_speaker.as_deref(), Some("Kael"));
        assert_eq!(reloaded.cues[1].label_source, Some(LabelSource::Manual));
        assert!(reloaded.cues[2].classified_speaker.is_none());
        assert!(reloaded.cues[3].classified_speaker.is_none());
    }

    #[test]
    fn apply_review_pass_patches_protects_reviewed_locked_and_manual_cues() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("review_guard.sqlite3")).unwrap();
        let pid = "p-review-guard".to_string();
        let proj = Project {
            id: pid.clone(),
            name: "Review Guard Test".to_string(),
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
            cues: vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 1000,
                    text: "Draft line".to_string(),
                    translated_text: "مسودة".to_string(),
                    review_status: CueReviewStatus::Draft,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "Reviewed line".to_string(),
                    translated_text: "مراجعة".to_string(),
                    review_status: CueReviewStatus::Reviewed,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 2000,
                    end_ms: 3000,
                    text: "Locked line".to_string(),
                    translated_text: "مقفلة".to_string(),
                    review_status: CueReviewStatus::Locked,
                    ..Default::default()
                },
                SubtitleCue {
                    id: 4,
                    start_ms: 3000,
                    end_ms: 4000,
                    text: "Manual draft line".to_string(),
                    translated_text: "تعديل يدوي".to_string(),
                    review_status: CueReviewStatus::Draft,
                    manually_edited: true,
                    ..Default::default()
                },
            ],
            glossary: vec![],
            speaker_map: HashMap::new(),
        };
        db.save_project(&proj).unwrap();

        let applied = db
            .apply_review_pass_patches(
                &pid,
                &[
                    (1, "مسودة مصححة".to_string()),
                    (2, "محاولة تغيير مراجعة".to_string()),
                    (3, "محاولة تغيير مقفلة".to_string()),
                    (4, "محاولة تغيير يدوية".to_string()),
                ],
            )
            .unwrap();
        assert_eq!(applied, vec![1]);

        let reloaded = db.get_project(&pid).unwrap().unwrap();
        assert_eq!(reloaded.cues[0].translated_text, "مسودة مصححة");
        assert_eq!(reloaded.cues[1].translated_text, "مراجعة");
        assert_eq!(reloaded.cues[2].translated_text, "مقفلة");
        assert_eq!(reloaded.cues[3].translated_text, "تعديل يدوي");

        db.update_cue(
            &pid,
            1,
            CueUpdate {
                translated_text: Some("تحرير المستخدم".to_string()),
                manually_edited: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let applied2 = db
            .apply_review_pass_patches(&pid, &[(1, "كتابة فوق المستخدم".to_string())])
            .unwrap();
        assert!(applied2.is_empty());
        let reloaded2 = db.get_project(&pid).unwrap().unwrap();
        assert_eq!(reloaded2.cues[0].translated_text, "تحرير المستخدم");
        assert!(reloaded2.cues[0].manually_edited);
    }

    #[test]
    fn restore_project_snapshot_counts_only_actually_changed_unlocked_cues() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("snapshot_restore_counts.sqlite3")).unwrap();
        let pid = "proj-snap-counts".to_string();
        let mut project = Project {
            id: pid.clone(),
            name: "Snapshot Count Test".to_string(),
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
            created_at: now_unix_secs(),
            updated_at: now_unix_secs(),
            cues: vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "One".to_string(),
                    translated_text: "A0".to_string(),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 2500,
                    end_ms: 3500,
                    text: "Two".to_string(),
                    translated_text: "B0".to_string(),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 4000,
                    end_ms: 5000,
                    text: "Three".to_string(),
                    translated_text: "C0".to_string(),
                    ..Default::default()
                },
            ],
            glossary: vec![],
            speaker_map: Default::default(),
        };
        db.save_project(&project).unwrap();

        let snap = db
            .create_project_snapshot(&pid, "before", "manual", "")
            .unwrap()
            .unwrap();

        project.cues[0].translated_text = "A1".to_string();
        project.cues[1].translated_text = "B1".to_string();
        project.cues[2].translated_text = "C1".to_string();
        project.cues[2].review_status = CueReviewStatus::Locked;
        db.save_project(&project).unwrap();

        let first = db
            .restore_project_snapshot(&pid, &snap.id, Some(&[1]))
            .unwrap()
            .unwrap();
        assert_eq!(first.restored_count, 1);
        assert!(first.skipped_locked_ids.is_empty());

        let second = db
            .restore_project_snapshot(&pid, &snap.id, None)
            .unwrap()
            .unwrap();
        assert_eq!(second.restored_count, 1);
        assert_eq!(second.skipped_locked_ids, vec![3]);

        let reloaded = db.get_project(&pid).unwrap().unwrap();
        let tr = |id: i64| {
            reloaded
                .cues
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.translated_text.as_str())
        };
        assert_eq!(tr(1), Some("A0"));
        assert_eq!(tr(2), Some("B0"));
        assert_eq!(tr(3), Some("C1"));

        let third = db
            .restore_project_snapshot(&pid, &snap.id, None)
            .unwrap()
            .unwrap();
        assert_eq!(third.restored_count, 0);
        assert_eq!(third.skipped_locked_ids, vec![3]);
    }

    #[test]
    fn multilingual_translation_cache_isolates_pairs_and_keeps_valid_non_arabic() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("lang_cache.sqlite3")).unwrap();

        let key_es = make_translation_cache_key_for_langs("Good morning", "m1", "p1", "gh", "English", "Spanish");
        let key_ar = make_translation_cache_key_for_langs("Good morning", "m1", "p1", "gh", "English", "Arabic");
        assert_ne!(key_es, key_ar);

        let inserted = db
            .put_cached_translations_for_langs(&[
                (
                    key_es.clone(),
                    "Good morning".to_string(),
                    "Buenos días".to_string(),
                    "m1".to_string(),
                    "p1".to_string(),
                    "English".to_string(),
                    "Spanish".to_string(),
                ),
                (
                    key_ar.clone(),
                    "Good morning".to_string(),
                    "صباح الخير".to_string(),
                    "m1".to_string(),
                    "p1".to_string(),
                    "en".to_string(),
                    "ar".to_string(),
                ),
            ])
            .unwrap();
        assert_eq!(inserted, 2);

        // Cleanup must keep valid Spanish and Arabic rows
        let deleted = db.cleanup_polluted_translation_cache().unwrap();
        assert_eq!(deleted, 0);

        let es_hits = db
            .get_cached_translations_for_langs(&[key_es.clone(), key_ar.clone()], "en", "es")
            .unwrap();
        assert_eq!(es_hits.len(), 1);
        assert_eq!(es_hits.get(&key_es).map(String::as_str), Some("Buenos días"));

        let ar_hits = db
            .get_cached_translations_for_langs(&[key_es, key_ar.clone()], "English", "Arabic")
            .unwrap();
        assert_eq!(ar_hits.len(), 1);
        assert_eq!(ar_hits.get(&key_ar).map(String::as_str), Some("صباح الخير"));
    }

    #[test]
    fn update_cue_labels_guarded_respects_label_source_precedence_rank() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("precedence.sqlite3")).unwrap();
        let pid = "p-prec".to_string();
        let proj = Project {
            id: pid.clone(),
            name: "Precedence".to_string(),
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
            created_at: 0.0,
            updated_at: 0.0,
            cues: vec![SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "Hello".to_string(),
                classified_speaker: Some("Eren".to_string()),
                speaker_gender: Some(GenderLabel::Male),
                label_source: Some(LabelSource::AiPrepass),
                ..Default::default()
            }],
            glossary: vec![],
            speaker_map: HashMap::new(),
        };
        db.save_project(&proj).unwrap();

        // Heuristic (rank 1) must NOT overwrite AiPrepass (rank 4) speaker/gender,
        // but MAY fill missing addressee fields without downgrading label_source.
        let patch = CueLabelPatchItem {
            cue_id: 1,
            classified_speaker: Some(Some("WrongName".to_string())),
            speaker_gender: Some(Some(GenderLabel::Female)),
            addressee: Some(Some("Mikasa".to_string())),
            addressee_gender: Some(Some(GenderLabel::Female)),
            label_confidence: Some(Some(0.5)),
            label_source: Some(Some(LabelSource::Heuristic)),
        };
        db.update_cue_labels_guarded(&pid, &[patch], false, false, false)
            .unwrap();
        let reloaded = db.get_project(&pid).unwrap().unwrap();
        assert_eq!(reloaded.cues[0].classified_speaker.as_deref(), Some("Eren"));
        assert_eq!(reloaded.cues[0].speaker_gender, Some(GenderLabel::Male));
        assert_eq!(reloaded.cues[0].addressee.as_deref(), Some("Mikasa"));
        assert_eq!(reloaded.cues[0].addressee_gender, Some(GenderLabel::Female));
        assert_eq!(reloaded.cues[0].label_source, Some(LabelSource::AiPrepass));
    }

    #[test]
    fn translation_cache_isolates_language_pairs_and_preserves_non_arabic_on_purge() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("lang_cache.sqlite3")).unwrap();

        let k_ja_en = make_translation_cache_key_for_langs(
            "ありがとう",
            "gpt-5",
            "natural",
            "gh1",
            "ja",
            "en",
        );
        let k_en_es = make_translation_cache_key_for_langs(
            "Hello there",
            "gpt-5",
            "natural",
            "gh1",
            "en",
            "es",
        );
        let k_en_ar_polluted = make_translation_cache_key_for_langs(
            "Good morning everyone",
            "gpt-5",
            "natural",
            "gh1",
            "en",
            "ar",
        );

        let inserted = db
            .put_cached_translations_for_langs(&[
                (
                    k_ja_en.clone(),
                    "ありがとう".to_string(),
                    "Thank you".to_string(),
                    "gpt-5".to_string(),
                    "natural".to_string(),
                    "Japanese".to_string(),
                    "English".to_string(),
                ),
                (
                    k_en_es.clone(),
                    "Hello there".to_string(),
                    "¡Hola!".to_string(),
                    "gpt-5".to_string(),
                    "natural".to_string(),
                    "English".to_string(),
                    "Spanish".to_string(),
                ),
            ])
            .unwrap();
        assert_eq!(inserted, 2);

        // Manually inject a polluted Latin translation for an en->ar row
        {
            let conn = db.conn().unwrap();
            conn.execute(
                "INSERT INTO translation_cache (cache_key, source_text, translated_text, model, style_preset, source_lang, target_lang, updated_at)
                 VALUES (?1, 'Good morning everyone', 'Good morning all', 'gpt-5', 'natural', 'en', 'ar', 1)",
                [&k_en_ar_polluted],
            )
            .unwrap();
        }

        let purged = db.cleanup_polluted_translation_cache().unwrap();
        assert_eq!(purged, 1, "only polluted en->ar entry should be purged");

        let ja_en_hits = db
            .get_cached_translations_for_langs(&[k_ja_en.clone()], "ja", "en")
            .unwrap();
        assert_eq!(ja_en_hits.get(&k_ja_en).map(String::as_str), Some("Thank you"));

        let en_es_hits = db
            .get_cached_translations_for_langs(&[k_en_es.clone()], "en", "es")
            .unwrap();
        assert_eq!(en_es_hits.get(&k_en_es).map(String::as_str), Some("¡Hola!"));

        // Wrong target language lookup must not hit
        let wrong_lang = db
            .get_cached_translations_for_langs(&[k_ja_en], "ja", "ar")
            .unwrap();
        assert!(wrong_lang.is_empty());
    }
}
