use crate::{Database, DbResult};
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;
use subnova_core::{
    BatchEpisode, BatchEpisodeQaSummary, BatchEpisodeStatus, BatchFileType, BatchJob,
    BatchJobStatus, BatchOutputMode, BatchSubFormat, CueReviewStatus, GenderLabel, LabelSource,
    SubtitleCue, TranslationConfig,
};

#[derive(Debug, Clone)]
pub struct BatchEpisodeCueState {
    pub cue_id: i64,
    pub translated_text: String,
    pub review_status: CueReviewStatus,
    pub classified_speaker: Option<String>,
    pub speaker_gender: Option<GenderLabel>,
    pub addressee: Option<String>,
    pub addressee_gender: Option<GenderLabel>,
    pub label_confidence: Option<f32>,
    pub label_source: Option<LabelSource>,
}

fn job_status_to_str(s: &BatchJobStatus) -> &'static str {
    match s {
        BatchJobStatus::Idle => "idle",
        BatchJobStatus::Running => "running",
        BatchJobStatus::Paused => "paused",
        BatchJobStatus::Cancelling => "cancelling",
        BatchJobStatus::Completed => "completed",
        BatchJobStatus::Cancelled => "cancelled",
        BatchJobStatus::Failed => "failed",
    }
}

fn str_to_job_status(s: &str) -> BatchJobStatus {
    match s {
        "running" => BatchJobStatus::Running,
        "paused" => BatchJobStatus::Paused,
        "cancelling" => BatchJobStatus::Cancelling,
        "completed" => BatchJobStatus::Completed,
        "cancelled" => BatchJobStatus::Cancelled,
        "failed" => BatchJobStatus::Failed,
        _ => BatchJobStatus::Idle,
    }
}

fn ep_status_to_str(s: &BatchEpisodeStatus) -> &'static str {
    match s {
        BatchEpisodeStatus::Pending => "pending",
        BatchEpisodeStatus::Extracting => "extracting",
        BatchEpisodeStatus::Translating => "translating",
        BatchEpisodeStatus::Muxing => "muxing",
        BatchEpisodeStatus::Completed => "completed",
        BatchEpisodeStatus::Failed => "failed",
        BatchEpisodeStatus::Skipped => "skipped",
    }
}

fn str_to_ep_status(s: &str) -> BatchEpisodeStatus {
    match s {
        "extracting" => BatchEpisodeStatus::Extracting,
        "translating" => BatchEpisodeStatus::Translating,
        "muxing" => BatchEpisodeStatus::Muxing,
        "completed" => BatchEpisodeStatus::Completed,
        "failed" => BatchEpisodeStatus::Failed,
        "skipped" => BatchEpisodeStatus::Skipped,
        _ => BatchEpisodeStatus::Pending,
    }
}

fn output_mode_to_str(m: &BatchOutputMode) -> &'static str {
    match m {
        BatchOutputMode::SubtitleOnly => "subtitle_only",
        BatchOutputMode::SoftMux => "soft_mux",
        BatchOutputMode::Both => "both",
    }
}

fn str_to_output_mode(s: &str) -> BatchOutputMode {
    match s {
        "subtitle_only" => BatchOutputMode::SubtitleOnly,
        "soft_mux" => BatchOutputMode::SoftMux,
        _ => BatchOutputMode::Both,
    }
}

fn sub_format_to_str(f: &BatchSubFormat) -> &'static str {
    match f {
        BatchSubFormat::Ass => "ass",
        BatchSubFormat::Srt => "srt",
    }
}

fn str_to_sub_format(s: &str) -> BatchSubFormat {
    match s {
        "srt" => BatchSubFormat::Srt,
        _ => BatchSubFormat::Ass,
    }
}

impl Database {
    pub fn save_batch_job(&self, job: &BatchJob) -> DbResult<()> {
        let mut redacted_cfg = job.config.clone();
        redacted_cfg.api_key = None;
        let config_json = serde_json::to_string(&redacted_cfg)?;

        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        tx.execute(
            "
            INSERT INTO batch_jobs (
                id, folder_path, name, status, config_json, output_mode, sub_format,
                continue_on_error, output_dir, output_suffix, glossary_project_id, work_id,
                series_bible_id,
                preserve_source_style, bidi_rlm_anchor,
                run_qa_gate, auto_fix_before_export, pause_export_on_errors,
                current_episode_index,
                total_episodes, completed_episodes, failed_episodes, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
            ON CONFLICT(id) DO UPDATE SET
                folder_path = excluded.folder_path,
                name = excluded.name,
                status = excluded.status,
                config_json = excluded.config_json,
                output_mode = excluded.output_mode,
                sub_format = excluded.sub_format,
                continue_on_error = excluded.continue_on_error,
                output_dir = excluded.output_dir,
                output_suffix = excluded.output_suffix,
                glossary_project_id = excluded.glossary_project_id,
                work_id = excluded.work_id,
                series_bible_id = excluded.series_bible_id,
                preserve_source_style = excluded.preserve_source_style,
                bidi_rlm_anchor = excluded.bidi_rlm_anchor,
                run_qa_gate = excluded.run_qa_gate,
                auto_fix_before_export = excluded.auto_fix_before_export,
                pause_export_on_errors = excluded.pause_export_on_errors,
                current_episode_index = excluded.current_episode_index,
                total_episodes = excluded.total_episodes,
                completed_episodes = excluded.completed_episodes,
                failed_episodes = excluded.failed_episodes,
                updated_at = excluded.updated_at
            ",
            params![
                job.id,
                job.folder_path,
                job.name,
                job_status_to_str(&job.status),
                config_json,
                output_mode_to_str(&job.output_mode),
                sub_format_to_str(&job.sub_format),
                if job.continue_on_error { 1 } else { 0 },
                job.output_dir,
                job.output_suffix,
                job.glossary_project_id,
                job.work_id,
                job.series_bible_id,
                if job.preserve_source_style { 1 } else { 0 },
                if job.bidi_rlm_anchor { 1 } else { 0 },
                if job.run_qa_gate { 1 } else { 0 },
                if job.auto_fix_before_export { 1 } else { 0 },
                if job.pause_export_on_errors { 1 } else { 0 },
                job.current_episode_index as i64,
                job.total_episodes as i64,
                job.completed_episodes as i64,
                job.failed_episodes as i64,
                job.created_at,
                job.updated_at,
            ],
        )?;

        tx.execute("DELETE FROM batch_episodes WHERE batch_id = ?1", [&job.id])?;
        {
            let mut stmt = tx.prepare_cached(
                "
                INSERT INTO batch_episodes (
                    id, batch_id, file_path, filename, file_type, order_index, selected,
                    stream_index, codec_name, matched_sub_path, status, project_id,
                    total_cues, completed_cues, failed_cues, error_message,
                    output_path, output_sub_path, output_video_path, custom_output_name,
                    qa_summary_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
                ",
            )?;
            for ep in &job.episodes {
                let ft = match ep.file_type {
                    BatchFileType::Video => "video",
                    BatchFileType::Subtitle => "subtitle",
                };
                let qa_json = ep
                    .qa_summary
                    .as_ref()
                    .and_then(|s| serde_json::to_string(s).ok());
                stmt.execute(params![
                    ep.id,
                    job.id,
                    ep.file_path,
                    ep.filename,
                    ft,
                    ep.order_index as i64,
                    if ep.selected { 1 } else { 0 },
                    ep.stream_index,
                    ep.codec_name,
                    ep.matched_sub_path,
                    ep_status_to_str(&ep.status),
                    ep.project_id,
                    ep.total_cues as i64,
                    ep.completed_cues as i64,
                    ep.failed_cues as i64,
                    ep.error_message,
                    ep.output_path,
                    ep.output_sub_path,
                    ep.output_video_path,
                    ep.custom_output_name,
                    qa_json,
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn get_batch_job(&self, batch_id: &str) -> DbResult<Option<BatchJob>> {
        let conn = self.conn()?;
        let row = conn
            .query_row(
                "
                SELECT id, folder_path, name, status, config_json, output_mode, sub_format,
                       continue_on_error, output_dir, output_suffix, glossary_project_id, work_id,
                       preserve_source_style, bidi_rlm_anchor, current_episode_index,
                       total_episodes, completed_episodes, failed_episodes, created_at, updated_at,
                       run_qa_gate, auto_fix_before_export, pause_export_on_errors, series_bible_id
                FROM batch_jobs
                WHERE id = ?1
                ",
                [batch_id],
                |row| {
                    let cfg_json: String = row.get(4)?;
                    Ok((
                        (
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            cfg_json,
                            row.get::<_, String>(5)?,
                            row.get::<_, String>(6)?,
                            row.get::<_, i64>(7)?,
                            row.get::<_, Option<String>>(8)?,
                            row.get::<_, Option<String>>(9)?,
                            row.get::<_, Option<String>>(10)?,
                            row.get::<_, Option<String>>(11)?,
                            row.get::<_, i64>(12)?,
                            row.get::<_, i64>(13)?,
                            row.get::<_, i64>(14)?,
                            row.get::<_, i64>(15)?,
                            row.get::<_, i64>(16)?,
                            row.get::<_, i64>(17)?,
                            row.get::<_, f64>(18)?,
                            row.get::<_, f64>(19)?,
                        ),
                        row.get::<_, Option<i64>>(20)?.unwrap_or(1) != 0,
                        row.get::<_, Option<i64>>(21)?.unwrap_or(0) != 0,
                        row.get::<_, Option<i64>>(22)?.unwrap_or(0) != 0,
                        row.get::<_, Option<String>>(23)?,
                    ))
                },
            )
            .optional()?;

        let Some((
            (
                id,
                folder_path,
                name,
                status_s,
                cfg_json,
                out_mode_s,
                sub_fmt_s,
                cont_err,
                output_dir,
                output_suffix,
                glossary_project_id,
                work_id,
                preserve_style,
                bidi_rlm,
                curr_idx,
                total_ep,
                comp_ep,
                fail_ep,
                created_at,
                updated_at,
            ),
            run_qa_gate,
            auto_fix_before_export,
            pause_export_on_errors,
            series_bible_id,
        )) = row
        else {
            return Ok(None);
        };

        let config: TranslationConfig = serde_json::from_str(&cfg_json)?;
        let episodes = self.load_batch_episodes_with_conn(&conn, &id)?;

        Ok(Some(BatchJob {
            id,
            folder_path,
            name,
            status: str_to_job_status(&status_s),
            config,
            output_mode: str_to_output_mode(&out_mode_s),
            sub_format: str_to_sub_format(&sub_fmt_s),
            continue_on_error: cont_err != 0,
            output_dir,
            output_suffix: output_suffix.unwrap_or_else(|| ".ara".to_string()),
            glossary_project_id,
            work_id,
            series_bible_id,
            preserve_source_style: preserve_style != 0,
            bidi_rlm_anchor: bidi_rlm != 0,
            run_qa_gate,
            auto_fix_before_export,
            pause_export_on_errors,
            created_at,
            updated_at,
            current_episode_index: curr_idx.max(0) as usize,
            total_episodes: total_ep.max(0) as usize,
            completed_episodes: comp_ep.max(0) as usize,
            failed_episodes: fail_ep.max(0) as usize,
            episodes,
        }))
    }

    fn load_batch_episodes_with_conn(
        &self,
        conn: &rusqlite::Connection,
        batch_id: &str,
    ) -> DbResult<Vec<BatchEpisode>> {
        let mut stmt = conn.prepare(
            "
            SELECT id, batch_id, file_path, filename, file_type, order_index, selected,
                   stream_index, codec_name, matched_sub_path, status, project_id,
                   total_cues, completed_cues, failed_cues, error_message,
                   output_path, output_sub_path, output_video_path, custom_output_name,
                   qa_summary_json
            FROM batch_episodes
            WHERE batch_id = ?1
            ORDER BY order_index ASC
            ",
        )?;
        let rows = stmt.query_map([batch_id], |row| {
            let ft_s: String = row.get(4)?;
            let st_s: String = row.get(10)?;
            let qa_raw: Option<String> = row.get(20)?;
            let qa_summary: Option<BatchEpisodeQaSummary> =
                qa_raw.and_then(|s| serde_json::from_str(&s).ok());
            Ok(BatchEpisode {
                id: row.get(0)?,
                batch_id: row.get(1)?,
                file_path: row.get(2)?,
                filename: row.get(3)?,
                file_type: if ft_s == "subtitle" {
                    BatchFileType::Subtitle
                } else {
                    BatchFileType::Video
                },
                order_index: row.get::<_, i64>(5)?.max(0) as usize,
                selected: row.get::<_, i64>(6)? != 0,
                stream_index: row.get(7)?,
                codec_name: row.get(8)?,
                matched_sub_path: row.get(9)?,
                status: str_to_ep_status(&st_s),
                project_id: row.get(11)?,
                total_cues: row.get::<_, i64>(12)?.max(0) as usize,
                completed_cues: row.get::<_, i64>(13)?.max(0) as usize,
                failed_cues: row.get::<_, i64>(14)?.max(0) as usize,
                error_message: row.get(15)?,
                output_path: row.get(16)?,
                output_sub_path: row.get(17)?,
                output_video_path: row.get(18)?,
                custom_output_name: row.get(19)?,
                qa_summary,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_batch_jobs(&self) -> DbResult<Vec<BatchJob>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT id FROM batch_jobs ORDER BY updated_at DESC")?;
        let ids: Vec<String> = stmt
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        drop(conn);

        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(job) = self.get_batch_job(&id)? {
                out.push(job);
            }
        }
        Ok(out)
    }

    pub fn delete_batch_job(&self, batch_id: &str) -> DbResult<bool> {
        let conn = self.conn()?;
        let changed = conn.execute("DELETE FROM batch_jobs WHERE id = ?1", [batch_id])?;
        Ok(changed > 0)
    }

    pub fn update_batch_episode(&self, ep: &BatchEpisode) -> DbResult<()> {
        let conn = self.conn()?;
        let qa_json = ep
            .qa_summary
            .as_ref()
            .and_then(|s| serde_json::to_string(s).ok());
        conn.execute(
            "
            UPDATE batch_episodes
            SET status = ?1, project_id = ?2, total_cues = ?3, completed_cues = ?4,
                failed_cues = ?5, error_message = ?6, output_path = ?7,
                output_sub_path = ?8, output_video_path = ?9, qa_summary_json = ?10
            WHERE batch_id = ?11 AND id = ?12
            ",
            params![
                ep_status_to_str(&ep.status),
                ep.project_id,
                ep.total_cues as i64,
                ep.completed_cues as i64,
                ep.failed_cues as i64,
                ep.error_message,
                ep.output_path,
                ep.output_sub_path,
                ep.output_video_path,
                qa_json,
                ep.batch_id,
                ep.id,
            ],
        )?;
        Ok(())
    }

    pub fn save_batch_episode_cues(
        &self,
        batch_id: &str,
        episode_id: &str,
        updates: &[(i64, String)],
    ) -> DbResult<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "
                INSERT INTO batch_episode_cues (batch_id, episode_id, cue_id, translated_text)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(batch_id, episode_id, cue_id) DO UPDATE SET
                    translated_text = excluded.translated_text
                ",
            )?;
            for (cue_id, tr) in updates {
                stmt.execute(params![batch_id, episode_id, cue_id, tr])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_batch_episode_cues(
        &self,
        batch_id: &str,
        episode_id: &str,
    ) -> DbResult<HashMap<i64, String>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT cue_id, translated_text FROM batch_episode_cues WHERE batch_id = ?1 AND episode_id = ?2",
        )?;
        let rows = stmt.query_map(params![batch_id, episode_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            out.insert(k, v);
        }
        Ok(out)
    }

    pub fn clear_batch_episode_cues(&self, batch_id: &str, episode_id: &str) -> DbResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM batch_episode_cues WHERE batch_id = ?1 AND episode_id = ?2",
            params![batch_id, episode_id],
        )?;
        Ok(())
    }

    pub fn save_batch_episode_cue_states(
        &self,
        batch_id: &str,
        episode_id: &str,
        cues: &[SubtitleCue],
    ) -> DbResult<()> {
        if cues.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "
                INSERT INTO batch_episode_cues (
                    batch_id, episode_id, cue_id, translated_text,
                    review_status, classified_speaker, speaker_gender,
                    addressee, addressee_gender, label_confidence, label_source
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(batch_id, episode_id, cue_id) DO UPDATE SET
                    translated_text = excluded.translated_text,
                    review_status = excluded.review_status,
                    classified_speaker = excluded.classified_speaker,
                    speaker_gender = excluded.speaker_gender,
                    addressee = excluded.addressee,
                    addressee_gender = excluded.addressee_gender,
                    label_confidence = excluded.label_confidence,
                    label_source = excluded.label_source
                ",
            )?;
            for cue in cues {
                stmt.execute(params![
                    batch_id,
                    episode_id,
                    cue.id,
                    cue.translated_text,
                    cue.review_status.as_str(),
                    cue.classified_speaker,
                    cue.speaker_gender.map(|g| g.as_str()),
                    cue.addressee,
                    cue.addressee_gender.map(|g| g.as_str()),
                    cue.label_confidence.map(|v| v as f64),
                    cue.label_source.map(|s| s.as_str()),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_batch_episode_cue_states(
        &self,
        batch_id: &str,
        episode_id: &str,
    ) -> DbResult<HashMap<i64, BatchEpisodeCueState>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT cue_id, translated_text,
                    COALESCE(review_status, 'draft'),
                    classified_speaker, speaker_gender,
                    addressee, addressee_gender,
                    label_confidence, label_source
             FROM batch_episode_cues
             WHERE batch_id = ?1 AND episode_id = ?2",
        )?;
        let rows = stmt.query_map(params![batch_id, episode_id], |row| {
            let cue_id: i64 = row.get(0)?;
            Ok((
                cue_id,
                BatchEpisodeCueState {
                    cue_id,
                    translated_text: row.get::<_, String>(1)?,
                    review_status: CueReviewStatus::parse(&row.get::<_, String>(2)?),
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
                },
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            out.insert(k, v);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_episode_cue_states_persist_review_and_gender_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("batch_states.sqlite3")).unwrap();
        let job = BatchJob {
            id: "batch-1".to_string(),
            folder_path: "/tmp".to_string(),
            name: "Batch".to_string(),
            status: BatchJobStatus::Running,
            config: serde_json::from_str("{}").unwrap(),
            output_mode: BatchOutputMode::SubtitleOnly,
            sub_format: BatchSubFormat::Ass,
            continue_on_error: true,
            output_dir: None,
            output_suffix: ".ara".to_string(),
            glossary_project_id: None,
            work_id: None,
            series_bible_id: None,
            preserve_source_style: true,
            bidi_rlm_anchor: true,
            run_qa_gate: true,
            auto_fix_before_export: false,
            pause_export_on_errors: false,
            created_at: 0.0,
            updated_at: 0.0,
            current_episode_index: 0,
            total_episodes: 1,
            completed_episodes: 0,
            failed_episodes: 0,
            episodes: vec![],
        };
        db.save_batch_job(&job).unwrap();

        let cue = SubtitleCue {
            id: 7,
            start_ms: 0,
            end_ms: 2000,
            text: "Are you sure?".to_string(),
            translated_text: "هل أنتِ متأكدة؟".to_string(),
            review_status: CueReviewStatus::Flagged,
            classified_speaker: Some("Eren".to_string()),
            speaker_gender: Some(GenderLabel::Male),
            addressee: Some("Mikasa".to_string()),
            addressee_gender: Some(GenderLabel::Female),
            label_confidence: Some(0.92),
            label_source: Some(LabelSource::AiPrepass),
            ..Default::default()
        };
        db.save_batch_episode_cue_states("batch-1", "ep-1", &[cue])
            .unwrap();

        let states = db.load_batch_episode_cue_states("batch-1", "ep-1").unwrap();
        let st = states.get(&7).unwrap();
        assert_eq!(st.translated_text, "هل أنتِ متأكدة؟");
        assert_eq!(st.review_status, CueReviewStatus::Flagged);
        assert_eq!(st.classified_speaker.as_deref(), Some("Eren"));
        assert_eq!(st.speaker_gender, Some(GenderLabel::Male));
        assert_eq!(st.addressee.as_deref(), Some("Mikasa"));
        assert_eq!(st.addressee_gender, Some(GenderLabel::Female));
        assert_eq!(st.label_source, Some(LabelSource::AiPrepass));
    }
}
