use crate::binary::find_binary;
use crate::process::{
    apply_no_window, clamp_monotonic_progress, kill_process_tree, read_capped_stderr,
    ProcessJobGuard, MAX_STDERR_BYTES,
};
use crate::{MediaError, MediaResult};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use subnova_core::{DiarizationClusterSummary, SubtitleCue};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

pub const SAMPLE_RATE_HZ: u32 = 8_000;
pub const DEFAULT_MAX_SPEAKERS: usize = 6;
const FFMPEG_TIMEOUT_SECS: u64 = 180;
const PCM_READ_BUFFER_BYTES: usize = 16 * 1024;
const FEATURE_DIM: usize = 8;
const KMEANS_MAX_ITERS: usize = 40;
/// 4 hours at 8 kHz mono.
const MAX_SAMPLES: usize = 8_000 * 3_600 * 4;
const BAND_FREQS_HZ: [f32; 4] = [250.0, 700.0, 1_400.0, 2_800.0];

#[derive(Debug, Clone)]
pub struct DiarizationResult {
    pub backend: String,
    pub assignments: HashMap<i64, String>,
    pub clusters: Vec<DiarizationClusterSummary>,
}

fn has_onnx_model(models_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(models_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let p = entry.path();
        p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx"))
    })
}

fn goertzel_power(samples: &[f32], freq_hz: f32, sample_rate_hz: f32) -> f32 {
    if samples.is_empty() || sample_rate_hz <= 0.0 {
        return 0.0;
    }
    let omega = 2.0 * PI * freq_hz / sample_rate_hz;
    let coeff = 2.0 * omega.cos();
    let mut s_prev = 0.0f32;
    let mut s_prev2 = 0.0f32;
    for &x in samples {
        let s = x + coeff * s_prev - s_prev2;
        s_prev2 = s_prev;
        s_prev = s;
    }
    let power = s_prev2 * s_prev2 + s_prev * s_prev - coeff * s_prev * s_prev2;
    (power.max(0.0)) / (samples.len() as f32)
}

fn pitch_autocorr_proxy(samples: &[f32], sample_rate_hz: u32) -> f32 {
    if samples.len() < 120 || sample_rate_hz == 0 {
        return 0.0;
    }
    let min_lag = (sample_rate_hz / 400).max(1) as usize;
    let max_lag = ((sample_rate_hz / 75) as usize).min(samples.len() / 2);
    if max_lag <= min_lag {
        return 0.0;
    }

    let window = samples.len().min(1_024);
    let slice = &samples[..window];
    let energy: f32 = slice.iter().map(|&x| x * x).sum();
    if energy <= 1e-8 {
        return 0.0;
    }

    let mut best_corr = 0.0f32;
    let mut best_lag = min_lag;
    let max_effective_lag = max_lag.min(window.saturating_sub(1));
    for lag in min_lag..=max_effective_lag {
        let n = window - lag;
        let mut dot = 0.0f32;
        for i in 0..n {
            dot += slice[i] * slice[i + lag];
        }
        let corr = dot / energy;
        if corr > best_corr {
            best_corr = corr;
            best_lag = lag;
        }
    }

    if best_corr < 0.05 {
        return 0.0;
    }
    (best_lag as f32 - min_lag as f32) / ((max_lag - min_lag).max(1) as f32)
}

fn extract_cue_feature(pcm: &[i16], start_ms: i64, end_ms: i64) -> Option<[f32; FEATURE_DIM]> {
    if pcm.is_empty() || end_ms <= start_ms {
        return None;
    }
    let sr = SAMPLE_RATE_HZ as usize;
    let start_idx = ((start_ms.max(0) as u64).saturating_mul(sr as u64) / 1000) as usize;
    let end_idx = ((end_ms.max(0) as u64).saturating_mul(sr as u64) / 1000) as usize;
    if start_idx >= pcm.len() {
        return None;
    }
    let clamped_end = end_idx.min(pcm.len());
    if clamped_end <= start_idx {
        return None;
    }

    let raw = &pcm[start_idx..clamped_end];
    // Cap per-cue analysis window to 4 seconds centered to keep Goertzel fast.
    let max_win = sr * 4;
    let slice = if raw.len() > max_win {
        let offset = (raw.len() - max_win) / 2;
        &raw[offset..offset + max_win]
    } else {
        raw
    };

    let mut samples = Vec::with_capacity(slice.len());
    let mut sum_sq = 0.0f32;
    let mut zero_crossings = 0usize;
    let mut prev = 0.0f32;
    for (i, &s) in slice.iter().enumerate() {
        let v = (s as f32) / 32_768.0;
        samples.push(v);
        sum_sq += v * v;
        if i > 0 && ((prev >= 0.0 && v < 0.0) || (prev < 0.0 && v >= 0.0)) {
            zero_crossings += 1;
        }
        prev = v;
    }

    let n = samples.len() as f32;
    let rms = (sum_sq / n).sqrt();
    let zcr = if samples.len() > 1 {
        (zero_crossings as f32) / ((samples.len() - 1) as f32)
    } else {
        0.0
    };

    let sr_f = SAMPLE_RATE_HZ as f32;
    let mut band_log = [0.0f32; 4];
    let mut band_pow_sum = 0.0f32;
    let mut weighted_freq_sum = 0.0f32;
    for (i, &freq) in BAND_FREQS_HZ.iter().enumerate() {
        let p = goertzel_power(&samples, freq, sr_f);
        band_log[i] = (p + 1e-6).ln();
        band_pow_sum += p;
        weighted_freq_sum += p * freq;
    }

    let spectral_centroid = if band_pow_sum > 1e-9 {
        (weighted_freq_sum / band_pow_sum) / (sr_f * 0.5)
    } else {
        0.0
    };
    let pitch_proxy = pitch_autocorr_proxy(&samples, SAMPLE_RATE_HZ);

    Some([
        rms,
        zcr,
        band_log[0],
        band_log[1],
        band_log[2],
        band_log[3],
        spectral_centroid,
        pitch_proxy,
    ])
}

fn sq_dist(a: &[f32; FEATURE_DIM], b: &[f32; FEATURE_DIM]) -> f32 {
    let mut acc = 0.0f32;
    for i in 0..FEATURE_DIM {
        let d = a[i] - b[i];
        acc += d * d;
    }
    acc
}

fn z_normalize(features: &[[f32; FEATURE_DIM]]) -> Vec<[f32; FEATURE_DIM]> {
    let n = features.len() as f32;
    if n == 0.0 {
        return Vec::new();
    }
    let mut mean = [0.0f32; FEATURE_DIM];
    for f in features {
        for i in 0..FEATURE_DIM {
            if f[i].is_finite() {
                mean[i] += f[i];
            }
        }
    }
    for m in &mut mean {
        *m /= n;
    }

    let mut var = [0.0f32; FEATURE_DIM];
    for f in features {
        for i in 0..FEATURE_DIM {
            if f[i].is_finite() {
                let d = f[i] - mean[i];
                var[i] += d * d;
            }
        }
    }

    let mut std_dev = [1.0f32; FEATURE_DIM];
    for i in 0..FEATURE_DIM {
        let sd = (var[i] / n).sqrt();
        std_dev[i] = if sd > 1e-6 { sd } else { 1.0 };
    }

    features
        .iter()
        .map(|f| {
            let mut out = [0.0f32; FEATURE_DIM];
            for i in 0..FEATURE_DIM {
                let val = if f[i].is_finite() { f[i] } else { mean[i] };
                out[i] = (val - mean[i]) / std_dev[i];
            }
            out
        })
        .collect()
}

pub fn cluster_speaker_features(
    cue_features: &[(i64, [f32; FEATURE_DIM])],
    max_speakers: usize,
) -> HashMap<i64, String> {
    let mut assignments = HashMap::with_capacity(cue_features.len());
    if cue_features.is_empty() {
        return assignments;
    }

    let k = max_speakers.clamp(1, 12).min(cue_features.len());
    if k == 1 {
        for &(cue_id, _) in cue_features {
            assignments.insert(cue_id, "SPEAKER_01".to_string());
        }
        return assignments;
    }

    let raw: Vec<[f32; FEATURE_DIM]> = cue_features.iter().map(|(_, f)| *f).collect();
    let points = z_normalize(&raw);

    // Deterministic k-means++ seeding: start with index 0, then iteratively pick
    // the point with maximum minimum squared distance to existing centroids.
    let mut centroids: Vec<[f32; FEATURE_DIM]> = Vec::with_capacity(k);
    centroids.push(points[0]);
    for _ in 1..k {
        let mut best_idx = 0usize;
        let mut best_dist = -1.0f32;
        for (idx, p) in points.iter().enumerate() {
            let min_d = centroids
                .iter()
                .map(|c| sq_dist(p, c))
                .fold(f32::INFINITY, f32::min);
            if min_d > best_dist {
                best_dist = min_d;
                best_idx = idx;
            }
        }
        centroids.push(points[best_idx]);
    }

    let mut labels = vec![0usize; points.len()];
    for _ in 0..KMEANS_MAX_ITERS {
        let mut changed = false;
        for (idx, p) in points.iter().enumerate() {
            let mut best_cluster = 0usize;
            let mut best_d = f32::INFINITY;
            for (c_idx, c) in centroids.iter().enumerate() {
                let d = sq_dist(p, c);
                if d < best_d {
                    best_d = d;
                    best_cluster = c_idx;
                }
            }
            if labels[idx] != best_cluster {
                labels[idx] = best_cluster;
                changed = true;
            }
        }
        if !changed {
            break;
        }

        let mut sums = vec![[0.0f32; FEATURE_DIM]; k];
        let mut counts = vec![0usize; k];
        for (idx, p) in points.iter().enumerate() {
            let c = labels[idx];
            counts[c] += 1;
            for d in 0..FEATURE_DIM {
                sums[c][d] += p[d];
            }
        }
        for c in 0..k {
            if counts[c] > 0 {
                let inv = 1.0 / (counts[c] as f32);
                for d in 0..FEATURE_DIM {
                    centroids[c][d] = sums[c][d] * inv;
                }
            }
        }
    }

    // Relabel clusters SPEAKER_01, SPEAKER_02, ... ordered by first appearance.
    let mut tag_map: HashMap<usize, String> = HashMap::new();
    let mut next_num = 1usize;
    for (idx, &(cue_id, _)) in cue_features.iter().enumerate() {
        let raw_cluster = labels[idx];
        let tag = tag_map.entry(raw_cluster).or_insert_with(|| {
            let t = format!("SPEAKER_{next_num:02}");
            next_num += 1;
            t
        });
        assignments.insert(cue_id, tag.clone());
    }

    assignments
}

async fn wait_for_cancel(cancel: Option<&CancellationToken>) {
    match cancel {
        Some(token) => token.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

async fn extract_pcm_8k_mono(
    media_path: &Path,
    max_samples: usize,
    cancel: Option<&CancellationToken>,
    max_pct: &mut u8,
    on_progress: &mut impl FnMut(u8),
) -> MediaResult<Vec<i16>> {
    let ffmpeg = find_binary("ffmpeg");
    let sr_arg = SAMPLE_RATE_HZ.to_string();
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-i",
        media_path.to_string_lossy().as_ref(),
        "-vn",
        "-ac",
        "1",
        "-ar",
        &sr_arg,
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

    let target_samples = max_samples.clamp(1, MAX_SAMPLES);
    let mut pcm: Vec<i16> = Vec::with_capacity(target_samples.min(SAMPLE_RATE_HZ as usize * 120));
    let mut buf = [0u8; PCM_READ_BUFFER_BYTES];
    let mut carry: Option<u8> = None;
    let deadline = Instant::now() + Duration::from_secs(FFMPEG_TIMEOUT_SECS);
    let mut capped = false;

    loop {
        let now = Instant::now();
        if now >= deadline {
            kill_process_tree(&mut child).await;
            let _ = stderr_task.await;
            return Err(MediaError::Timeout(FFMPEG_TIMEOUT_SECS));
        }
        let remaining = deadline.saturating_duration_since(now);

        tokio::select! {
            _ = wait_for_cancel(cancel) => {
                kill_process_tree(&mut child).await;
                let _ = stderr_task.await;
                return Err(MediaError::Cancelled);
            }
            read_res = tokio::time::timeout(remaining, stdout.read(&mut buf)) => {
                let n = match read_res {
                    Err(_) => {
                        kill_process_tree(&mut child).await;
                        let _ = stderr_task.await;
                        return Err(MediaError::Timeout(FFMPEG_TIMEOUT_SECS));
                    }
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => n,
                    Ok(Err(e)) => {
                        kill_process_tree(&mut child).await;
                        let _ = stderr_task.await;
                        return Err(MediaError::Io(e));
                    }
                };

                let mut idx = 0usize;
                if let Some(prev) = carry.take() {
                    if pcm.len() >= target_samples {
                        capped = true;
                    } else {
                        pcm.push(i16::from_le_bytes([prev, buf[0]]));
                        idx = 1;
                    }
                }

                while !capped && idx + 1 < n {
                    if pcm.len() >= target_samples {
                        capped = true;
                        break;
                    }
                    pcm.push(i16::from_le_bytes([buf[idx], buf[idx + 1]]));
                    idx += 2;
                }

                if capped {
                    kill_process_tree(&mut child).await;
                    break;
                }

                if idx < n {
                    carry = Some(buf[idx]);
                }

                let pct = ((pcm.len().saturating_mul(75)) / target_samples).min(75) as u8;
                if let Some(next_pct) = clamp_monotonic_progress(max_pct, pct) {
                    on_progress(next_pct);
                }
            }
        }
    }

    if capped {
        let _ = stderr_task.await;
    } else {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let status = match tokio::time::timeout(remaining, child.wait()).await {
            Ok(res) => res?,
            Err(_) => {
                kill_process_tree(&mut child).await;
                let _ = stderr_task.await;
                return Err(MediaError::Timeout(FFMPEG_TIMEOUT_SECS));
            }
        };
        let stderr_tail = stderr_task.await.unwrap_or_default();
        if !status.success() {
            let msg = stderr_tail.trim();
            let detail = if msg.is_empty() {
                format!("ffmpeg diarization audio extraction exited with status {status}")
            } else {
                format!("ffmpeg diarization audio extraction failed: {msg}")
            };
            return Err(MediaError::ProcessFailed(detail));
        }
    }

    Ok(pcm)
}

fn build_cluster_summaries(
    ordered_cues: &[SubtitleCue],
    assignments: &HashMap<i64, String>,
) -> Vec<DiarizationClusterSummary> {
    let mut grouped: HashMap<String, (usize, i64, Vec<i64>)> = HashMap::new();
    for cue in ordered_cues {
        if let Some(tag) = assignments.get(&cue.id) {
            let dur = cue.end_ms.saturating_sub(cue.start_ms).max(0);
            let entry = grouped.entry(tag.clone()).or_insert((0, 0, Vec::new()));
            entry.0 += 1;
            entry.1 = entry.1.saturating_add(dur);
            if entry.2.len() < 5 {
                entry.2.push(cue.id);
            }
        }
    }

    let mut clusters: Vec<DiarizationClusterSummary> = grouped
        .into_iter()
        .map(
            |(speaker_tag, (cue_count, total_duration_ms, sample_cue_ids))| {
                DiarizationClusterSummary {
                    speaker_tag,
                    cue_count,
                    total_duration_ms,
                    sample_cue_ids,
                }
            },
        )
        .collect();
    clusters.sort_by(|a, b| a.speaker_tag.cmp(&b.speaker_tag));
    clusters
}

pub async fn diarize_project_cues(
    media_path: &Path,
    cues: &[SubtitleCue],
    models_dir: &Path,
    max_speakers: usize,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<DiarizationResult> {
    if !media_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Media file does not exist: {}",
            media_path.display()
        )));
    }
    let meta = std::fs::metadata(media_path)?;
    if meta.len() == 0 {
        return Err(MediaError::InvalidInput(format!(
            "Media file is empty: {}",
            media_path.display()
        )));
    }
    if cancel
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(MediaError::Cancelled);
    }

    let backend = if has_onnx_model(models_dir) {
        tracing::info!(
            models_dir = %models_dir.display(),
            "ONNX diarization model detected; using rust_acoustic_fallback in current runtime"
        );
        "rust_acoustic_fallback".to_string()
    } else {
        "rust_acoustic_fallback".to_string()
    };

    if cues.is_empty() {
        on_progress(100);
        return Ok(DiarizationResult {
            backend,
            assignments: HashMap::new(),
            clusters: Vec::new(),
        });
    }

    let mut ordered_cues = cues.to_vec();
    ordered_cues.sort_by_key(|c| (c.start_ms, c.id));

    let max_end_ms = ordered_cues
        .iter()
        .map(|c| c.end_ms)
        .max()
        .unwrap_or(0)
        .max(1_000);
    let max_samples = (((max_end_ms as u64).saturating_mul(u64::from(SAMPLE_RATE_HZ)) / 1000)
        .saturating_add(u64::from(SAMPLE_RATE_HZ)) as usize)
        .min(MAX_SAMPLES);

    let mut max_pct: u8 = 0;
    let pcm = extract_pcm_8k_mono(
        media_path,
        max_samples,
        cancel.as_ref(),
        &mut max_pct,
        &mut on_progress,
    )
    .await?;

    if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, 85) {
        on_progress(next_pct);
    }

    let cues_for_task = ordered_cues.clone();
    let max_spk = if max_speakers == 0 {
        DEFAULT_MAX_SPEAKERS
    } else {
        max_speakers.clamp(1, 12)
    };

    let assignments = tokio::task::spawn_blocking(move || {
        let mut features = Vec::with_capacity(cues_for_task.len());
        for cue in &cues_for_task {
            if let Some(vec8) = extract_cue_feature(&pcm, cue.start_ms, cue.end_ms) {
                features.push((cue.id, vec8));
            }
        }
        cluster_speaker_features(&features, max_spk)
    })
    .await
    .map_err(|e| MediaError::ProcessFailed(format!("Diarization clustering task failed: {e}")))?;

    let clusters = build_cluster_summaries(&ordered_cues, &assignments);
    if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, 100) {
        on_progress(next_pct);
    }

    Ok(DiarizationResult {
        backend,
        assignments,
        clusters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_empty_returns_empty_map() {
        assert!(cluster_speaker_features(&[], 4).is_empty());
    }

    #[test]
    fn cluster_separates_two_distinct_acoustic_profiles_in_order() {
        let low_voice = [0.2f32, 0.05, -2.0, -3.5, -5.0, -6.0, 0.12, 0.85];
        let high_voice = [0.6f32, 0.28, -5.5, -3.0, -1.5, -1.2, 0.58, 0.20];

        let features = vec![
            (10, high_voice),
            (20, low_voice),
            (30, high_voice),
            (40, low_voice),
        ];

        let map = cluster_speaker_features(&features, 2);
        assert_eq!(map.get(&10).map(String::as_str), Some("SPEAKER_01"));
        assert_eq!(map.get(&30).map(String::as_str), Some("SPEAKER_01"));
        assert_eq!(map.get(&20).map(String::as_str), Some("SPEAKER_02"));
        assert_eq!(map.get(&40).map(String::as_str), Some("SPEAKER_02"));

        // Deterministic across repeated runs.
        assert_eq!(map, cluster_speaker_features(&features, 2));
    }

    #[test]
    fn cluster_clamps_max_speakers_bounds() {
        let features: Vec<(i64, [f32; FEATURE_DIM])> = (0..16)
            .map(|i| {
                let v = i as f32;
                (i, [v, v * 0.5, v, 0.0, 0.0, 0.0, v * 0.1, v * 0.05])
            })
            .collect();

        // 0 clamps to 1
        let one = cluster_speaker_features(&features, 0);
        let unique_one: std::collections::HashSet<&str> =
            one.values().map(String::as_str).collect();
        assert_eq!(unique_one.len(), 1);
        assert!(unique_one.contains("SPEAKER_01"));

        // 50 clamps to 12
        let twelve = cluster_speaker_features(&features, 50);
        let unique_twelve: std::collections::HashSet<&str> =
            twelve.values().map(String::as_str).collect();
        assert!(unique_twelve.len() <= 12);
        assert!(unique_twelve.len() >= 2);
    }

    #[test]
    fn build_cluster_summaries_counts_durations_and_samples() {
        let cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 0,
                end_ms: 1500,
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 2000,
                end_ms: 3000,
                ..Default::default()
            },
            SubtitleCue {
                id: 3,
                start_ms: 3500,
                end_ms: 5000,
                ..Default::default()
            },
        ];
        let mut assignments = HashMap::new();
        assignments.insert(1, "SPEAKER_01".to_string());
        assignments.insert(2, "SPEAKER_02".to_string());
        assignments.insert(3, "SPEAKER_01".to_string());

        let summaries = build_cluster_summaries(&cues, &assignments);
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].speaker_tag, "SPEAKER_01");
        assert_eq!(summaries[0].cue_count, 2);
        assert_eq!(summaries[0].total_duration_ms, 3000);
        assert_eq!(summaries[0].sample_cue_ids, vec![1, 3]);
        assert_eq!(summaries[1].speaker_tag, "SPEAKER_02");
        assert_eq!(summaries[1].cue_count, 1);
        assert_eq!(summaries[1].total_duration_ms, 1000);
    }
}
