use crate::binary::find_binary;
use crate::ffprobe::FfprobeInspector;
use crate::process::{
    apply_no_window, clamp_monotonic_progress, kill_process_tree, read_capped_stderr,
    ProcessJobGuard, MAX_STDERR_BYTES,
};
use crate::{MediaError, MediaResult};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, UNIX_EPOCH};
use subnova_core::{atomic_write_bytes, TrackType, WaveformPeaksResponse};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

pub const SAMPLE_RATE_HZ: u32 = 8_000;
pub const DEFAULT_PEAKS_PER_SECOND: u32 = 20;
pub const MIN_PEAKS_PER_SECOND: u32 = 5;
pub const MAX_PEAKS_PER_SECOND: u32 = 50;
pub const MAX_PEAKS: usize = 24_000;

const PCM_READ_BUFFER_BYTES: usize = 16 * 1024;
const FFMPEG_EXIT_TIMEOUT_SECS: u64 = 30;

pub fn waveform_cache_key(
    media_path: &Path,
    file_size: u64,
    modified_nanos: u128,
    peaks_per_second: u32,
) -> String {
    let canonical = std::fs::canonicalize(media_path).unwrap_or_else(|_| media_path.to_path_buf());
    let path_str = canonical.to_string_lossy();

    let mut hasher = Sha256::new();
    hasher.update(path_str.as_bytes());
    hasher.update([0u8]);
    hasher.update(file_size.to_le_bytes());
    hasher.update([0u8]);
    hasher.update(modified_nanos.to_le_bytes());
    hasher.update([0u8]);
    hasher.update(peaks_per_second.to_le_bytes());
    hasher.update([0u8]);
    hasher.update(SAMPLE_RATE_HZ.to_le_bytes());

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

pub fn normalize_and_downsample_peaks(raw_peaks: &[u16], max_peaks: usize) -> Vec<u8> {
    if raw_peaks.is_empty() || max_peaks == 0 {
        return Vec::new();
    }

    let buckets: Vec<u16> = if raw_peaks.len() <= max_peaks {
        raw_peaks.to_vec()
    } else {
        let chunk_size = raw_peaks.len().div_ceil(max_peaks);
        raw_peaks
            .chunks(chunk_size)
            .map(|chunk| chunk.iter().copied().max().unwrap_or(0))
            .collect()
    };

    let max_val = buckets.iter().copied().max().unwrap_or(0);
    if max_val == 0 {
        return vec![0u8; buckets.len()];
    }

    let denom = u64::from(max_val);
    buckets
        .into_iter()
        .map(|v| ((u64::from(v) * 255 + denom / 2) / denom).min(255) as u8)
        .collect()
}

fn fold_adjacent_pairs(buckets: &mut Vec<u16>) {
    let len = buckets.len();
    let mut write_idx = 0usize;
    let mut read_idx = 0usize;
    while read_idx < len {
        let a = buckets[read_idx];
        let b = if read_idx + 1 < len {
            buckets[read_idx + 1]
        } else {
            0
        };
        buckets[write_idx] = a.max(b);
        write_idx += 1;
        read_idx += 2;
    }
    buckets.truncate(write_idx);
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
    .map_err(|e| MediaError::ProcessFailed(format!("Waveform cache writer task failed: {e}")))??;
    Ok(())
}

pub async fn extract_waveform_peaks(
    media_path: &Path,
    waveforms_dir: &Path,
    inspector: &FfprobeInspector,
    peaks_per_second: u32,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<WaveformPeaksResponse> {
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

    let pps = peaks_per_second.clamp(MIN_PEAKS_PER_SECOND, MAX_PEAKS_PER_SECOND);
    let meta = std::fs::metadata(media_path)?;
    let file_size = meta.len();
    let modified_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let key = waveform_cache_key(media_path, file_size, modified_nanos, pps);
    let cache_path = waveforms_dir.join(format!("{key}.peaks.json"));

    if cache_path.is_file() {
        let cache_read_path = cache_path.clone();
        let cached_bytes = tokio::task::spawn_blocking(move || std::fs::read(&cache_read_path))
            .await
            .ok()
            .and_then(Result::ok);
        if let Some(bytes) = cached_bytes {
            if let Ok(mut cached_resp) = serde_json::from_slice::<WaveformPeaksResponse>(&bytes) {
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
    let duration_ms = (duration_sec * 1000.0).round() as u64;
    let has_audio = probe.tracks.iter().any(|t| t.track_type == TrackType::Audio);

    if !has_audio {
        let peak_len = (((duration_ms as f64 / 1000.0) * f64::from(pps))
            .ceil()
            .max(1.0) as usize)
            .min(MAX_PEAKS);
        let response = WaveformPeaksResponse {
            media_path: media_path.to_string_lossy().into_owned(),
            duration_ms,
            sample_rate_hz: SAMPLE_RATE_HZ,
            peaks_per_second: pps,
            peaks: vec![0u8; peak_len],
            cached: false,
        };
        if let Ok(json_bytes) = serde_json::to_vec(&response) {
            if let Err(err) = persist_cache_atomic(cache_path, json_bytes).await {
                tracing::warn!(error = %err, "Failed to persist silent waveform cache");
            }
        }
        on_progress(100);
        return Ok(response);
    }

    let ffmpeg = find_binary("ffmpeg");
    let sample_rate_arg = SAMPLE_RATE_HZ.to_string();
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-i",
        media_path.to_string_lossy().as_ref(),
        "-vn",
        "-sn",
        "-dn",
        "-map",
        "0:a:0",
        "-ac",
        "1",
        "-ar",
        &sample_rate_arg,
        "-f",
        "s16le",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| MediaError::ProcessFailed(format!("Failed to spawn ffmpeg: {e}")))?;
    let _job_guard = ProcessJobGuard::attach(&child);
    let stderr_task = tokio::spawn(read_capped_stderr(child.stderr.take(), MAX_STDERR_BYTES));
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| MediaError::ProcessFailed("Failed to capture ffmpeg stdout".to_string()))?;

    let mut buf = [0u8; PCM_READ_BUFFER_BYTES];
    let mut carry: Option<u8> = None;
    let mut samples_per_bucket: usize = (SAMPLE_RATE_HZ / pps).max(1) as usize;
    let mut current_bucket_max: u16 = 0;
    let mut current_bucket_count: usize = 0;
    let mut total_samples: u64 = 0;
    let estimated_total_samples: u64 = ((duration_sec * f64::from(SAMPLE_RATE_HZ)).round()) as u64;
    let mut max_pct: u8 = 0;
    let mut buckets: Vec<u16> = Vec::new();

    let mut push_sample = |sample: i16| -> u64 {
        let abs = sample.unsigned_abs();
        if abs > current_bucket_max {
            current_bucket_max = abs;
        }
        current_bucket_count += 1;
        total_samples = total_samples.saturating_add(1);

        if current_bucket_count >= samples_per_bucket {
            buckets.push(current_bucket_max);
            current_bucket_max = 0;
            current_bucket_count = 0;

            if buckets.len() > MAX_PEAKS {
                fold_adjacent_pairs(&mut buckets);
                samples_per_bucket = samples_per_bucket.saturating_mul(2);
            }
        }
        total_samples
    };

    loop {
        tokio::select! {
            _ = wait_for_cancel(cancel.as_ref()) => {
                kill_process_tree(&mut child).await;
                let _ = stderr_task.await;
                return Err(MediaError::Cancelled);
            }
            read_res = stdout.read(&mut buf) => {
                let n = match read_res {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        kill_process_tree(&mut child).await;
                        let _ = stderr_task.await;
                        return Err(MediaError::Io(e));
                    }
                };

                let mut idx = 0usize;
                let mut seen_samples = 0u64;
                if let Some(prev) = carry.take() {
                    let sample = i16::from_le_bytes([prev, buf[0]]);
                    seen_samples = push_sample(sample);
                    idx = 1;
                }

                while idx + 1 < n {
                    let sample = i16::from_le_bytes([buf[idx], buf[idx + 1]]);
                    seen_samples = push_sample(sample);
                    idx += 2;
                }

                if idx < n {
                    carry = Some(buf[idx]);
                }

                if estimated_total_samples > 0 && seen_samples > 0 {
                    let pct = ((seen_samples.saturating_mul(99)) / estimated_total_samples)
                        .min(99) as u8;
                    if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, pct) {
                        on_progress(next_pct);
                    }
                }
            }
        }
    }

    if current_bucket_count > 0 {
        buckets.push(current_bucket_max);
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
            let _ = stderr_task.await;
            return Err(MediaError::Timeout(FFMPEG_EXIT_TIMEOUT_SECS));
        }
    };

    let stderr_tail = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let msg = stderr_tail.trim();
        let detail = if msg.is_empty() {
            format!("ffmpeg waveform extraction exited with status {status}")
        } else {
            format!("ffmpeg waveform extraction failed: {msg}")
        };
        return Err(MediaError::ProcessFailed(detail));
    }

    let peaks = normalize_and_downsample_peaks(&buckets, MAX_PEAKS);
    let response = WaveformPeaksResponse {
        media_path: media_path.to_string_lossy().into_owned(),
        duration_ms,
        sample_rate_hz: SAMPLE_RATE_HZ,
        peaks_per_second: pps,
        peaks,
        cached: false,
    };

    if let Ok(json_bytes) = serde_json::to_vec(&response) {
        if let Err(err) = persist_cache_atomic(cache_path, json_bytes).await {
            tracing::warn!(error = %err, "Failed to persist waveform cache");
        }
    }

    on_progress(100);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_and_downsample_handles_empty_zeros_scaling_and_downsampling() {
        assert!(normalize_and_downsample_peaks(&[], MAX_PEAKS).is_empty());
        assert_eq!(normalize_and_downsample_peaks(&[0, 0, 0], 10), vec![0, 0, 0]);
        assert_eq!(normalize_and_downsample_peaks(&[0, 500, 1000], 10), vec![0, 128, 255]);

        let large: Vec<u16> = (0..100).map(|i| i as u16).collect();
        let down = normalize_and_downsample_peaks(&large, 10);
        assert!(down.len() <= 10);
        assert_eq!(down.last().copied(), Some(255));
        assert!(down[0] < down[down.len() - 1]);
    }

    #[test]
    fn waveform_cache_key_invalidates_on_metadata_or_pps_change() {
        let path = Path::new("C:/media/sample.mkv");
        let base = waveform_cache_key(path, 1_000, 2_000, 20);
        let diff_size = waveform_cache_key(path, 1_001, 2_000, 20);
        let diff_mtime = waveform_cache_key(path, 1_000, 2_001, 20);
        let diff_pps = waveform_cache_key(path, 1_000, 2_000, 25);

        assert_eq!(base.len(), 64);
        assert_ne!(base, diff_size);
        assert_ne!(base, diff_mtime);
        assert_ne!(base, diff_pps);
    }

    #[test]
    fn waveform_cache_key_handles_arabic_unicode_and_emoji_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let media = dir.path().join("حلقة_٠١_🎬_test.mkv");
        std::fs::write(&media, b"fake-media-bytes").expect("write unicode file");

        let meta = std::fs::metadata(&media).expect("metadata");
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);

        let key1 = waveform_cache_key(&media, meta.len(), mtime_ns, DEFAULT_PEAKS_PER_SECOND);
        let key2 = waveform_cache_key(&media, meta.len(), mtime_ns, DEFAULT_PEAKS_PER_SECOND);
        assert_eq!(key1.len(), 64);
        assert_eq!(key1, key2);
    }

    #[tokio::test]
    async fn extract_waveform_peaks_returns_cached_hit_from_preseeded_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let media = dir.path().join("episode_cache_test.mkv");
        let waveforms_dir = dir.path().join("waveforms");
        std::fs::create_dir_all(&waveforms_dir).expect("create waveforms dir");
        std::fs::write(&media, b"dummy-video").expect("write dummy video");

        let meta = std::fs::metadata(&media).expect("metadata");
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let key = waveform_cache_key(&media, meta.len(), mtime_ns, DEFAULT_PEAKS_PER_SECOND);
        let cache_file = waveforms_dir.join(format!("{key}.peaks.json"));

        let seeded = WaveformPeaksResponse {
            media_path: media.to_string_lossy().into_owned(),
            duration_ms: 4_500,
            sample_rate_hz: SAMPLE_RATE_HZ,
            peaks_per_second: DEFAULT_PEAKS_PER_SECOND,
            peaks: vec![12, 88, 255, 40],
            cached: false,
        };
        let bytes = serde_json::to_vec(&seeded).expect("serialize seeded");
        std::fs::write(&cache_file, bytes).expect("write cache file");

        let inspector = FfprobeInspector::new();
        let mut progress_values = Vec::new();
        let result = extract_waveform_peaks(
            &media,
            &waveforms_dir,
            &inspector,
            DEFAULT_PEAKS_PER_SECOND,
            None,
            |pct| progress_values.push(pct),
        )
        .await
        .expect("cached reload should succeed");

        assert!(result.cached);
        assert_eq!(result.duration_ms, 4_500);
        assert_eq!(result.sample_rate_hz, SAMPLE_RATE_HZ);
        assert_eq!(result.peaks_per_second, DEFAULT_PEAKS_PER_SECOND);
        assert_eq!(result.peaks, vec![12, 88, 255, 40]);
        assert_eq!(progress_values.last().copied(), Some(100));
    }
}
