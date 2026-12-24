use crate::binary::find_binary;
use crate::process::{apply_no_window, kill_process_tree, read_capped_stderr, ProcessJobGuard, MAX_STDERR_BYTES};
use crate::{MediaError, MediaResult};
use base64::Engine;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use subnova_core::{SubtitleCue, VisualFrameAttachment};
use tokio_util::sync::CancellationToken;

pub const MAX_VLM_FRAME_WIDTH: u32 = 640;
pub const MAX_VLM_FRAME_BYTES: usize = 120 * 1024;
pub const MAX_VLM_FRAMES_PER_BATCH: usize = 3;
pub const FRAME_EXTRACT_TIMEOUT_SECS: u64 = 15;

const DEFAULT_VLM_MAX_CUE_CHARS: usize = 32;
const FALLBACK_VLM_FRAME_WIDTH: u32 = 480;
const PRIMARY_JPEG_QSCALE: u8 = 6;
const FALLBACK_JPEG_QSCALE: u8 = 10;

struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn ass_override_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"\{[^}]*\}")
}

fn visible_cue_text(raw: &str) -> String {
    let stripped = ass_override_re()
        .map(|re| re.replace_all(raw, ""))
        .unwrap_or_else(|| std::borrow::Cow::Borrowed(raw));
    stripped
        .replace("\\N", " ")
        .replace("\\n", " ")
        .replace("\\h", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Selects short/ambiguous cues suitable for visual frame context.
/// When `max_cue_chars == 0`, defaults to 32 visible characters.
/// Always caps the returned count to `max_frames.min(MAX_VLM_FRAMES_PER_BATCH)`.
pub fn select_ambiguous_vlm_cue_ids(
    cues: &[SubtitleCue],
    max_cue_chars: usize,
    max_frames: usize,
) -> Vec<i64> {
    let char_limit = if max_cue_chars == 0 {
        DEFAULT_VLM_MAX_CUE_CHARS
    } else {
        max_cue_chars
    };
    let frame_limit = max_frames.min(MAX_VLM_FRAMES_PER_BATCH);
    if frame_limit == 0 {
        return Vec::new();
    }

    let mut selected = Vec::with_capacity(frame_limit);
    for cue in cues {
        if selected.len() >= frame_limit {
            break;
        }
        let visible = visible_cue_text(&cue.text);
        if !visible.is_empty() && visible.chars().count() <= char_limit {
            selected.push(cue.id);
        }
    }
    selected
}

async fn wait_for_cancel(cancel: Option<&CancellationToken>) {
    match cancel {
        Some(token) => token.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

async fn run_ffmpeg_frame_extract(
    ffmpeg: &Path,
    media_path: &Path,
    timestamp_sec: &str,
    max_width: u32,
    qscale: u8,
    output_path: &Path,
    cancel: Option<&CancellationToken>,
) -> MediaResult<()> {
    let scale_filter = format!("scale='min({max_width},iw)':-2");
    let q_str = qscale.to_string();

    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args([
        "-y",
        "-v",
        "error",
        "-ss",
        timestamp_sec,
        "-i",
        media_path.to_string_lossy().as_ref(),
        "-frames:v",
        "1",
        "-vf",
        &scale_filter,
        "-q:v",
        &q_str,
        "-f",
        "image2",
        output_path.to_string_lossy().as_ref(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| MediaError::ProcessFailed(format!("Failed to spawn ffmpeg: {e}")))?;
    let _job_guard = ProcessJobGuard::attach(&child);
    let stderr_pipe = child.stderr.take();

    let stderr_task = tokio::spawn(async move { read_capped_stderr(stderr_pipe, MAX_STDERR_BYTES).await });

    let status = tokio::select! {
        _ = wait_for_cancel(cancel) => {
            kill_process_tree(&mut child).await;
            stderr_task.abort();
            return Err(MediaError::Cancelled);
        }
        res = tokio::time::timeout(
            Duration::from_secs(FRAME_EXTRACT_TIMEOUT_SECS),
            child.wait(),
        ) => {
            match res {
                Ok(wait_res) => wait_res?,
                Err(_) => {
                    kill_process_tree(&mut child).await;
                    stderr_task.abort();
                    return Err(MediaError::Timeout(FRAME_EXTRACT_TIMEOUT_SECS));
                }
            }
        }
    };

    let stderr_text = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let msg = stderr_text.trim();
        let detail = if msg.is_empty() {
            format!("ffmpeg frame extract exited with status {status}")
        } else {
            format!("ffmpeg frame extract failed: {msg}")
        };
        return Err(MediaError::ProcessFailed(detail));
    }

    Ok(())
}

pub async fn extract_frame_jpeg_base64(
    media_path: &Path,
    timestamp_ms: i64,
    cue_id: i64,
    cancel: Option<CancellationToken>,
) -> MediaResult<VisualFrameAttachment> {
    if !media_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Media file does not exist: {}",
            media_path.display()
        )));
    }
    if cancel
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(MediaError::Cancelled);
    }

    let safe_ts_ms = timestamp_ms.max(0);
    let timestamp_sec = format!("{:.3}", safe_ts_ms as f64 / 1000.0);
    let ffmpeg = find_binary("ffmpeg");

    let tmp_path = std::env::temp_dir().join(format!("subnova_vlm_{}.jpg", uuid::Uuid::new_v4()));
    let _tmp_guard = TempFileGuard::new(tmp_path.clone());

    run_ffmpeg_frame_extract(
        &ffmpeg,
        media_path,
        &timestamp_sec,
        MAX_VLM_FRAME_WIDTH,
        PRIMARY_JPEG_QSCALE,
        _tmp_guard.path(),
        cancel.as_ref(),
    )
    .await?;

    let mut jpeg_bytes = tokio::fs::read(_tmp_guard.path()).await?;
    if jpeg_bytes.len() > MAX_VLM_FRAME_BYTES {
        run_ffmpeg_frame_extract(
            &ffmpeg,
            media_path,
            &timestamp_sec,
            FALLBACK_VLM_FRAME_WIDTH,
            FALLBACK_JPEG_QSCALE,
            _tmp_guard.path(),
            cancel.as_ref(),
        )
        .await?;
        jpeg_bytes = tokio::fs::read(_tmp_guard.path()).await?;
    }

    if jpeg_bytes.is_empty() {
        return Err(MediaError::ProcessFailed(format!(
            "Extracted empty frame at {safe_ts_ms}ms for cue {cue_id}"
        )));
    }
    if jpeg_bytes.len() > MAX_VLM_FRAME_BYTES {
        return Err(MediaError::ProcessFailed(format!(
            "Extracted frame exceeds {MAX_VLM_FRAME_BYTES} byte limit ({} bytes) for cue {cue_id}",
            jpeg_bytes.len()
        )));
    }

    let base64_jpeg = base64::engine::general_purpose::STANDARD.encode(&jpeg_bytes);
    Ok(VisualFrameAttachment {
        cue_id,
        timestamp_ms: safe_ts_ms,
        mime_type: "image/jpeg".to_string(),
        base64_jpeg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: i64, text: &str) -> SubtitleCue {
        SubtitleCue {
            id,
            start_ms: 0,
            end_ms: 1000,
            text: text.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn select_ambiguous_respects_default_threshold_and_batch_cap() {
        let cues = vec![
            cue(1, "This is a much longer subtitle sentence that definitely exceeds thirty-two chars."),
            cue(2, "Wait!"),
            cue(3, "Stop right there."),
            cue(4, "Who?"),
            cue(5, "Run!"),
        ];
        // max_cue_chars = 0 -> default 32; max_frames = 10 -> capped to MAX_VLM_FRAMES_PER_BATCH (3)
        let selected = select_ambiguous_vlm_cue_ids(&cues, 0, 10);
        assert_eq!(selected, vec![2, 3, 4]);
    }

    #[test]
    fn select_ambiguous_respects_custom_char_threshold_and_frame_limit() {
        let cues = vec![
            cue(10, "Hello there"),       // 11 chars
            cue(11, "Yes!"),              // 4 chars
            cue(12, "{\\i1}No!{\\i0}"),   // 3 visible chars
            cue(13, "{\\an8}   "),        // empty visible text
            cue(14, "Go!"),               // 3 chars
        ];
        let selected = select_ambiguous_vlm_cue_ids(&cues, 5, 2);
        assert_eq!(selected, vec![11, 12]);
    }

    #[test]
    fn select_ambiguous_returns_empty_when_max_frames_zero() {
        let cues = vec![cue(1, "Hi")];
        assert!(select_ambiguous_vlm_cue_ids(&cues, 32, 0).is_empty());
    }
}
