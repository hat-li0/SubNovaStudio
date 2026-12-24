use crate::binary::find_binary;
use crate::ffprobe::FfprobeInspector;
use crate::process::{
    apply_no_window, clamp_monotonic_progress, kill_process_tree, parse_ffmpeg_stderr_time_sec,
    ProcessJobGuard, MAX_STDERR_BYTES,
};
use crate::{MediaError, MediaResult};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};
use subnova_core::{atomic_write_bytes, SceneDetectResponse, TrackType};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_SCENE_THRESHOLD: f64 = 0.35;
pub const MIN_SCENE_THRESHOLD: f64 = 0.10;
pub const MAX_SCENE_THRESHOLD: f64 = 0.90;

const MIN_CUT_GAP_MS: i64 = 200;
const STDERR_READ_BUFFER_BYTES: usize = 8 * 1024;
const FFMPEG_EXIT_TIMEOUT_SECS: u64 = 30;

fn showinfo_pts_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"pts_time:(\d+(?:\.\d+)?)")
}

fn clamp_threshold(threshold: f64) -> f64 {
    if !threshold.is_finite() {
        DEFAULT_SCENE_THRESHOLD
    } else {
        threshold.clamp(MIN_SCENE_THRESHOLD, MAX_SCENE_THRESHOLD)
    }
}

pub fn scene_cache_key(
    media_path: &Path,
    file_size: u64,
    modified_nanos: u128,
    threshold: f64,
) -> String {
    let canonical = std::fs::canonicalize(media_path).unwrap_or_else(|_| media_path.to_path_buf());
    let path_str = canonical.to_string_lossy();
    let clamped = clamp_threshold(threshold);
    let threshold_key = format!("{clamped:.4}");

    let mut hasher = Sha256::new();
    hasher.update(path_str.as_bytes());
    hasher.update([0u8]);
    hasher.update(file_size.to_le_bytes());
    hasher.update([0u8]);
    hasher.update(modified_nanos.to_le_bytes());
    hasher.update([0u8]);
    hasher.update(threshold_key.as_bytes());

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn dedupe_cuts_ms(mut cuts: Vec<i64>) -> Vec<i64> {
    cuts.retain(|&ms| ms >= 0);
    cuts.sort_unstable();
    let mut deduped: Vec<i64> = Vec::with_capacity(cuts.len());
    for ms in cuts {
        if let Some(&last) = deduped.last() {
            if ms - last < MIN_CUT_GAP_MS {
                continue;
            }
        }
        deduped.push(ms);
    }
    deduped
}

fn extract_pts_ms_from_line(line: &str) -> Option<i64> {
    let re = showinfo_pts_re()?;
    let caps = re.captures(line)?;
    let sec: f64 = caps.get(1)?.as_str().parse().ok()?;
    if !sec.is_finite() || sec < 0.0 {
        return None;
    }
    Some((sec * 1000.0).round() as i64)
}

pub fn parse_showinfo_pts_ms(stderr: &str) -> Vec<i64> {
    let Some(re) = showinfo_pts_re() else {
        return Vec::new();
    };
    let mut raw: Vec<i64> = Vec::new();
    for caps in re.captures_iter(stderr) {
        if let Some(m) = caps.get(1) {
            if let Ok(sec) = m.as_str().parse::<f64>() {
                if sec.is_finite() && sec >= 0.0 {
                    raw.push((sec * 1000.0).round() as i64);
                }
            }
        }
    }
    dedupe_cuts_ms(raw)
}

async fn wait_for_cancel(cancel: Option<&CancellationToken>) {
    match cancel {
        Some(token) => token.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

async fn persist_cache_atomic(
    cache_path: std::path::PathBuf,
    payload: Vec<u8>,
) -> MediaResult<()> {
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        if let Some(parent) = cache_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        atomic_write_bytes(&cache_path, &payload)
    })
    .await
    .map_err(|e| MediaError::ProcessFailed(format!("Scene cache writer task failed: {e}")))??;
    Ok(())
}

fn append_capped_tail(tail: &mut Vec<u8>, bytes: &[u8], max_bytes: usize) {
    if max_bytes == 0 || bytes.is_empty() {
        return;
    }
    if bytes.len() >= max_bytes {
        tail.clear();
        tail.extend_from_slice(&bytes[bytes.len() - max_bytes..]);
    } else {
        let overflow = (tail.len() + bytes.len()).saturating_sub(max_bytes);
        if overflow > 0 {
            tail.drain(..overflow);
        }
        tail.extend_from_slice(bytes);
    }
}

fn tail_to_string(tail: &[u8]) -> String {
    let mut start = 0;
    while start < tail.len() && (tail[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    String::from_utf8_lossy(&tail[start..]).into_owned()
}

pub async fn detect_scene_cuts(
    media_path: &Path,
    scenes_dir: &Path,
    inspector: &FfprobeInspector,
    threshold: f64,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<SceneDetectResponse> {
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

    let threshold = clamp_threshold(threshold);
    let meta = std::fs::metadata(media_path)?;
    let file_size = meta.len();
    let modified_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let key = scene_cache_key(media_path, file_size, modified_nanos, threshold);
    let cache_path = scenes_dir.join(format!("{key}.scenes.json"));

    if cache_path.is_file() {
        let cache_read_path = cache_path.clone();
        let cached_bytes = tokio::task::spawn_blocking(move || std::fs::read(&cache_read_path))
            .await
            .ok()
            .and_then(Result::ok);
        if let Some(bytes) = cached_bytes {
            if let Ok(mut cached_resp) = serde_json::from_slice::<SceneDetectResponse>(&bytes) {
                cached_resp.cached = true;
                on_progress(100);
                return Ok(cached_resp);
            }
        }
    }

    let probe = inspector.inspect(media_path, cancel.clone()).await?;
    let duration_sec = if probe.duration.is_finite() {
        probe.duration.max(0.0)
    } else {
        0.0
    };
    let has_video = probe.tracks.iter().any(|t| t.track_type == TrackType::Video);

    if !has_video {
        let response = SceneDetectResponse {
            media_path: media_path.to_string_lossy().into_owned(),
            threshold,
            cuts_ms: Vec::new(),
            cached: false,
        };
        if let Ok(json_bytes) = serde_json::to_vec(&response) {
            if let Err(err) = persist_cache_atomic(cache_path, json_bytes).await {
                tracing::warn!(error = %err, "Failed to persist empty scene cache");
            }
        }
        on_progress(100);
        return Ok(response);
    }

    let ffmpeg = find_binary("ffmpeg");
    let vf_arg = format!("select='gt(scene,{threshold:.4})',showinfo");
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args([
        "-v",
        "info",
        "-i",
        media_path.to_string_lossy().as_ref(),
        "-an",
        "-sn",
        "-dn",
        "-vf",
        &vf_arg,
        "-f",
        "null",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| MediaError::ProcessFailed(format!("Failed to spawn ffmpeg: {e}")))?;
    let _job_guard = ProcessJobGuard::attach(&child);
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| MediaError::ProcessFailed("Failed to capture ffmpeg stderr".to_string()))?;

    let mut buf = [0u8; STDERR_READ_BUFFER_BYTES];
    let mut line_buf: Vec<u8> = Vec::new();
    let mut stderr_tail: Vec<u8> = Vec::new();
    let mut raw_cuts: Vec<i64> = Vec::new();
    let mut max_pct: u8 = 0;

    let mut process_line = |line_bytes: &[u8]| {
        let line = String::from_utf8_lossy(line_bytes);
        if let Some(ms) = extract_pts_ms_from_line(&line) {
            raw_cuts.push(ms);
        }
        if duration_sec > 0.0 {
            if let Some(cur_sec) = parse_ffmpeg_stderr_time_sec(&line) {
                let pct = ((cur_sec / duration_sec) * 99.0).clamp(0.0, 99.0) as u8;
                if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, pct) {
                    on_progress(next_pct);
                }
            }
        }
    };

    loop {
        tokio::select! {
            _ = wait_for_cancel(cancel.as_ref()) => {
                kill_process_tree(&mut child).await;
                return Err(MediaError::Cancelled);
            }
            read_res = stderr.read(&mut buf) => {
                let n = match read_res {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        kill_process_tree(&mut child).await;
                        return Err(MediaError::Io(e));
                    }
                };

                let chunk = &buf[..n];
                append_capped_tail(&mut stderr_tail, chunk, MAX_STDERR_BYTES);

                for &b in chunk {
                    if b == b'\n' || b == b'\r' {
                        if !line_buf.is_empty() {
                            process_line(&line_buf);
                            line_buf.clear();
                        }
                    } else if line_buf.len() < 4096 {
                        line_buf.push(b);
                    }
                }
            }
        }
    }

    if !line_buf.is_empty() {
        process_line(&line_buf);
    }

    let status = match tokio::time::timeout(
        Duration::from_secs(FFMPEG_EXIT_TIMEOUT_SECS),
        child.wait(),
    )
    .await
    {
        Ok(res) => res?,
        Err(_) => {
            kill_process_tree(&mut child).await;
            return Err(MediaError::Timeout(FFMPEG_EXIT_TIMEOUT_SECS));
        }
    };

    if !status.success() {
        let stderr_str = tail_to_string(&stderr_tail);
        let msg = stderr_str.trim();
        let detail = if msg.is_empty() {
            format!("ffmpeg scene detection exited with status {status}")
        } else {
            format!("ffmpeg scene detection failed: {msg}")
        };
        return Err(MediaError::ProcessFailed(detail));
    }

    let cuts_ms = dedupe_cuts_ms(raw_cuts);
    let response = SceneDetectResponse {
        media_path: media_path.to_string_lossy().into_owned(),
        threshold,
        cuts_ms,
        cached: false,
    };

    if let Ok(json_bytes) = serde_json::to_vec(&response) {
        if let Err(err) = persist_cache_atomic(cache_path, json_bytes).await {
            tracing::warn!(error = %err, "Failed to persist scene cache");
        }
    }

    on_progress(100);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regex_compiles() {
        assert!(showinfo_pts_re().is_some());
    }

    #[test]
    fn parse_showinfo_pts_ms_sorts_and_collapses_nearby_cuts() {
        let stderr = r#"
[Parsed_showinfo_1 @ 000001] n:   0 pts:  45000 pts_time:1.500000 pos:123 fmt:yuv420p
[Parsed_showinfo_1 @ 000001] n:   1 pts:  46000 pts_time:1.650000 pos:456 fmt:yuv420p
[Parsed_showinfo_1 @ 000001] n:   2 pts:  15000 pts_time:0.5 pos:789 fmt:yuv420p
[Parsed_showinfo_1 @ 000001] n:   3 pts:  90000 pts_time:3.000 pos:999 fmt:yuv420p
[Parsed_showinfo_1 @ 000001] n:   4 pts:  96000 pts_time:3.200 pos:1001 fmt:yuv420p
"#;
        let cuts = parse_showinfo_pts_ms(stderr);
        assert_eq!(cuts, vec![500, 1500, 3000, 3200]);
    }

    #[test]
    fn parse_showinfo_pts_ms_handles_empty_input() {
        assert!(parse_showinfo_pts_ms("").is_empty());
        assert!(parse_showinfo_pts_ms("no pts tokens here").is_empty());
    }

    #[test]
    fn scene_cache_key_invalidates_on_metadata_or_threshold_change() {
        let path = Path::new("C:/media/sample.mkv");
        let base = scene_cache_key(path, 1_000, 2_000, 0.35);
        let diff_size = scene_cache_key(path, 1_001, 2_000, 0.35);
        let diff_mtime = scene_cache_key(path, 1_000, 2_001, 0.35);
        let diff_threshold = scene_cache_key(path, 1_000, 2_000, 0.40);
        let clamped_low_a = scene_cache_key(path, 1_000, 2_000, 0.01);
        let clamped_low_b = scene_cache_key(path, 1_000, 2_000, MIN_SCENE_THRESHOLD);

        assert_eq!(base.len(), 64);
        assert_ne!(base, diff_size);
        assert_ne!(base, diff_mtime);
        assert_ne!(base, diff_threshold);
        assert_eq!(clamped_low_a, clamped_low_b);
    }

    #[tokio::test]
    async fn detect_scene_cuts_returns_cached_hit_from_preseeded_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let media = dir.path().join("episode_scene_cache.mkv");
        let scenes_dir = dir.path().join("scenes");
        std::fs::create_dir_all(&scenes_dir).expect("create scenes dir");
        std::fs::write(&media, b"dummy-video").expect("write dummy video");

        let meta = std::fs::metadata(&media).expect("metadata");
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let key = scene_cache_key(&media, meta.len(), mtime_ns, DEFAULT_SCENE_THRESHOLD);
        let cache_file = scenes_dir.join(format!("{key}.scenes.json"));

        let seeded = SceneDetectResponse {
            media_path: media.to_string_lossy().into_owned(),
            threshold: DEFAULT_SCENE_THRESHOLD,
            cuts_ms: vec![1200, 3400, 7800],
            cached: false,
        };
        let bytes = serde_json::to_vec(&seeded).expect("serialize seeded");
        std::fs::write(&cache_file, bytes).expect("write cache file");

        let inspector = FfprobeInspector::new();
        let mut progress_values = Vec::new();
        let result = detect_scene_cuts(
            &media,
            &scenes_dir,
            &inspector,
            DEFAULT_SCENE_THRESHOLD,
            None,
            |pct| progress_values.push(pct),
        )
        .await
        .expect("cached reload should succeed");

        assert!(result.cached);
        assert_eq!(result.threshold, DEFAULT_SCENE_THRESHOLD);
        assert_eq!(result.cuts_ms, vec![1200, 3400, 7800]);
        assert_eq!(progress_values.last().copied(), Some(100));
    }
}
