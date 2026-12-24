use crate::binary::find_binary;
use crate::process::{
    apply_no_window, clamp_monotonic_progress, kill_process_tree, read_capped_stderr,
    ProcessJobGuard, MAX_STDERR_BYTES,
};
use crate::{MediaError, MediaResult};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use subnova_core::SubtitleCue;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

pub const SAMPLE_RATE_HZ: u32 = 8_000;
pub const DEFAULT_FRAME_MS: u32 = 20;
/// 4 hours at 20 ms/frame (50 frames/sec).
pub const MAX_AUDIO_FRAMES: usize = 720_000;

const FFMPEG_TIMEOUT_SECS: u64 = 180;
const PCM_READ_BUFFER_BYTES: usize = 16 * 1024;
const MIN_DRIFT_SPAN_MS: i64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioSyncAlignment {
    pub offset_ms: i64,
    pub drift_scale: f64,
    pub confidence: f64,
}

fn rms_frames_to_vad(rms_frames: &[f32]) -> Vec<f32> {
    if rms_frames.is_empty() {
        return Vec::new();
    }

    let mut sorted: Vec<f32> = rms_frames
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect();
    if sorted.is_empty() {
        return vec![0.0; rms_frames.len()];
    }
    sorted.sort_by(|a, b| a.total_cmp(b));

    let n = sorted.len();
    let noise_floor = sorted[(n.saturating_sub(1) * 20) / 100];
    let signal_ceil = sorted[(n.saturating_sub(1) * 95) / 100];
    let denom = signal_ceil - noise_floor;

    if signal_ceil <= 1e-4 || denom <= 1e-4 || signal_ceil <= noise_floor * 1.15 {
        return vec![0.0; rms_frames.len()];
    }

    rms_frames
        .iter()
        .map(|&rms| {
            if !rms.is_finite() || rms <= noise_floor {
                return 0.0;
            }
            let norm = ((rms - noise_floor) / denom).clamp(0.0, 1.0);
            if norm < 0.08 {
                0.0
            } else {
                norm
            }
        })
        .collect()
}

pub fn compute_vad_envelope(pcm_samples: &[i16], sample_rate_hz: u32, frame_ms: u32) -> Vec<f32> {
    if pcm_samples.is_empty() || sample_rate_hz == 0 || frame_ms == 0 {
        return Vec::new();
    }

    let samples_per_frame =
        ((u64::from(sample_rate_hz) * u64::from(frame_ms)) / 1000).max(1) as usize;
    let mut rms_frames = Vec::with_capacity(
        pcm_samples
            .len()
            .div_ceil(samples_per_frame)
            .min(MAX_AUDIO_FRAMES),
    );

    for chunk in pcm_samples.chunks(samples_per_frame) {
        if rms_frames.len() >= MAX_AUDIO_FRAMES {
            break;
        }
        let mut sum_sq = 0.0f64;
        for &s in chunk {
            let v = f64::from(s) / 32_768.0;
            sum_sq += v * v;
        }
        let rms = (sum_sq / chunk.len() as f64).sqrt() as f32;
        rms_frames.push(rms);
    }

    rms_frames_to_vad(&rms_frames)
}

pub fn build_cue_activity_envelope(
    cues: &[SubtitleCue],
    total_frames: usize,
    frame_ms: u32,
) -> Vec<f32> {
    let mut env = vec![0.0f32; total_frames];
    if cues.is_empty() || total_frames == 0 || frame_ms == 0 {
        return env;
    }

    let fms = i64::from(frame_ms);
    for cue in cues {
        if cue.end_ms <= cue.start_ms || cue.end_ms <= 0 {
            continue;
        }
        let start_ms = cue.start_ms.max(0);
        let end_ms = cue.end_ms.max(start_ms);
        let start_frame = (start_ms / fms) as usize;
        let end_frame = ((end_ms + fms - 1) / fms) as usize;
        if start_frame >= total_frames {
            continue;
        }
        let clamped_end = end_frame.min(total_frames);
        for slot in &mut env[start_frame..clamped_end] {
            *slot = 1.0;
        }
    }

    env
}

struct CenteredAudioPrefix {
    len: usize,
    prefix: Vec<f64>,
    variance: f64,
}

impl CenteredAudioPrefix {
    fn from_vad(audio_vad: &[f32]) -> Option<Self> {
        let len = audio_vad.len();
        if len == 0 {
            return None;
        }
        let mut sum = 0.0f64;
        for &v in audio_vad {
            if v.is_finite() {
                sum += f64::from(v);
            }
        }
        let mean = sum / len as f64;

        let mut prefix = Vec::with_capacity(len + 1);
        prefix.push(0.0f64);
        let mut acc = 0.0f64;
        let mut variance = 0.0f64;
        for &v in audio_vad {
            let val = if v.is_finite() { f64::from(v) } else { 0.0 };
            let centered = val - mean;
            acc += centered;
            variance += centered * centered;
            prefix.push(acc);
        }

        if variance <= 1e-6 {
            return None;
        }

        Some(Self {
            len,
            prefix,
            variance,
        })
    }

    #[inline]
    fn score_intervals(&self, intervals: &[(i64, i64)], lag_frames: i64, total_cue_frames: f64) -> f64 {
        let n = self.len as f64;
        let k = total_cue_frames;
        if k <= 0.0 || k >= n {
            return 0.0;
        }

        let denom = (self.variance * k * (1.0 - k / n)).sqrt();
        if denom <= 1e-9 {
            return 0.0;
        }

        let max_idx = self.len as i64;
        let mut dot = 0.0f64;
        for &(s, e) in intervals {
            let cs = (s + lag_frames).clamp(0, max_idx) as usize;
            let ce = (e + lag_frames).clamp(0, max_idx) as usize;
            if ce > cs {
                dot += self.prefix[ce] - self.prefix[cs];
            }
        }

        (dot / denom).clamp(-1.0, 1.0)
    }
}

fn build_scaled_cue_intervals(
    cue_spans_ms: &[(i64, i64)],
    frame_ms: f64,
    drift_scale: f64,
) -> (Vec<(i64, i64)>, f64) {
    let mut raw: Vec<(i64, i64)> = Vec::with_capacity(cue_spans_ms.len());
    for &(s_ms, e_ms) in cue_spans_ms {
        let sf = ((s_ms as f64 * drift_scale) / frame_ms).floor() as i64;
        let ef = ((e_ms as f64 * drift_scale) / frame_ms).ceil() as i64;
        if ef > sf {
            raw.push((sf, ef));
        }
    }
    if raw.is_empty() {
        return (Vec::new(), 0.0);
    }

    raw.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(i64, i64)> = Vec::with_capacity(raw.len());
    let mut cur = raw[0];
    for &(s, e) in &raw[1..] {
        if s <= cur.1 {
            if e > cur.1 {
                cur.1 = e;
            }
        } else {
            merged.push(cur);
            cur = (s, e);
        }
    }
    merged.push(cur);

    let total_frames: i64 = merged.iter().map(|&(s, e)| e - s).sum();
    (merged, total_frames as f64)
}

fn insert_top_candidate(top: &mut Vec<(f64, i64)>, score: f64, lag: i64, min_sep: i64, limit: usize) {
    if top.iter().any(|&(_, l)| (l - lag).abs() < min_sep) {
        if let Some(existing) = top.iter_mut().find(|&&mut (_, l)| (l - lag).abs() < min_sep) {
            if score > existing.0 {
                *existing = (score, lag);
            }
        }
    } else {
        top.push((score, lag));
    }
    top.sort_by(|a, b| b.0.total_cmp(&a.0));
    if top.len() > limit {
        top.truncate(limit);
    }
}

fn search_best_lag(
    audio: &CenteredAudioPrefix,
    intervals: &[(i64, i64)],
    total_cue_frames: f64,
    min_lag: i64,
    max_lag: i64,
    coarse_step: i64,
    top_k: usize,
) -> (f64, i64) {
    if intervals.is_empty() || total_cue_frames <= 0.0 {
        return (0.0, 0);
    }
    let step = coarse_step.max(1);
    let mut top: Vec<(f64, i64)> = Vec::with_capacity(top_k + 1);

    let mut lag = min_lag;
    while lag <= max_lag {
        let score = audio.score_intervals(intervals, lag, total_cue_frames);
        insert_top_candidate(&mut top, score, lag, step.max(2), top_k);
        lag = match lag.checked_add(step) {
            Some(next) => next,
            None => break,
        };
    }

    if step == 1 {
        return top.first().copied().unwrap_or((0.0, 0));
    }

    let mut best_score = f64::NEG_INFINITY;
    let mut best_lag = 0i64;
    for &(_, center_lag) in &top {
        let lo = (center_lag - step).max(min_lag);
        let hi = (center_lag + step).min(max_lag);
        for l in lo..=hi {
            let score = audio.score_intervals(intervals, l, total_cue_frames);
            if score > best_score {
                best_score = score;
                best_lag = l;
            }
        }
    }

    if best_score.is_finite() {
        (best_score, best_lag)
    } else {
        (0.0, 0)
    }
}

fn search_lag_local(
    audio: &CenteredAudioPrefix,
    intervals: &[(i64, i64)],
    total_cue_frames: f64,
    center_lag: i64,
    radius: i64,
    min_lag: i64,
    max_lag: i64,
) -> (f64, i64) {
    let lo = (center_lag - radius).max(min_lag);
    let hi = (center_lag + radius).min(max_lag);
    let mut best_score = f64::NEG_INFINITY;
    let mut best_lag = center_lag.clamp(min_lag, max_lag);
    for l in lo..=hi {
        let score = audio.score_intervals(intervals, l, total_cue_frames);
        if score > best_score {
            best_score = score;
            best_lag = l;
        }
    }
    if best_score.is_finite() {
        (best_score, best_lag)
    } else {
        (0.0, 0)
    }
}

pub fn align_envelopes_dp(
    audio_vad: &[f32],
    cues: &[SubtitleCue],
    frame_ms: u32,
    max_offset_ms: i64,
    allow_drift: bool,
) -> AudioSyncAlignment {
    if audio_vad.is_empty() || cues.is_empty() || frame_ms == 0 {
        return AudioSyncAlignment {
            offset_ms: 0,
            drift_scale: 1.0,
            confidence: 0.0,
        };
    }

    let Some(audio_prefix) = CenteredAudioPrefix::from_vad(audio_vad) else {
        return AudioSyncAlignment {
            offset_ms: 0,
            drift_scale: 1.0,
            confidence: 0.0,
        };
    };

    let cue_spans_ms: Vec<(i64, i64)> = cues
        .iter()
        .filter(|c| c.end_ms > c.start_ms && c.end_ms > 0)
        .map(|c| (c.start_ms.max(0), c.end_ms.max(0)))
        .collect();
    if cue_spans_ms.is_empty() {
        return AudioSyncAlignment {
            offset_ms: 0,
            drift_scale: 1.0,
            confidence: 0.0,
        };
    }

    let fms_f64 = f64::from(frame_ms);
    let max_off = max_offset_ms.max(0);
    let max_lag_frames = (max_off / i64::from(frame_ms)).min(audio_vad.len() as i64);
    let min_lag_frames = -max_lag_frames;

    let avg_dur_frames = {
        let total_ms: i64 = cue_spans_ms.iter().map(|&(s, e)| e - s).sum();
        ((total_ms as f64 / cue_spans_ms.len() as f64) / fms_f64)
            .round()
            .max(1.0) as i64
    };
    let coarse_step = if max_lag_frames > 25 {
        (avg_dur_frames / 3).clamp(2, 6)
    } else {
        1
    };

    // Baseline: global constant offset with drift_scale = 1.0.
    let (base_intervals, base_total) = build_scaled_cue_intervals(&cue_spans_ms, fms_f64, 1.0);
    let (base_score, base_lag) = search_best_lag(
        &audio_prefix,
        &base_intervals,
        base_total,
        min_lag_frames,
        max_lag_frames,
        coarse_step,
        6,
    );

    let mut best_score = base_score;
    let mut best_lag = base_lag;
    let mut best_scale = 1.0f64;

    let min_start = cue_spans_ms.iter().map(|&(s, _)| s).min().unwrap_or(0);
    let max_end = cue_spans_ms.iter().map(|&(_, e)| e).max().unwrap_or(0);
    let cue_span_ms = max_end - min_start;

    if allow_drift && cue_span_ms >= MIN_DRIFT_SPAN_MS {
        let mut candidates: Vec<f64> = vec![
            23.976_023_976 / 25.0,
            25.0 / 23.976_023_976,
            24.0 / 25.0,
            25.0 / 24.0,
            23.976_023_976 / 24.0,
            24.0 / 23.976_023_976,
            24.0 / 29.970_029_97,
            25.0 / 29.970_029_97,
            29.970_029_97 / 25.0,
        ];
        // Uniform grid over 0.95..=1.05 with step 0.005
        for i in 0..=20 {
            candidates.push(0.95 + (i as f64) * 0.005);
        }

        let mut drift_coarse_score = base_score;
        let mut drift_coarse_scale = 1.0f64;
        let mut drift_coarse_lag = base_lag;
        let drift_coarse_step = if max_lag_frames > 30 {
            (avg_dur_frames / 2).clamp(3, 10)
        } else {
            1
        };

        for scale in candidates {
            if (scale - 1.0).abs() < 1e-6 || !(0.94..=1.06).contains(&scale) {
                continue;
            }
            let (intervals, total) = build_scaled_cue_intervals(&cue_spans_ms, fms_f64, scale);
            let (score, lag) = search_best_lag(
                &audio_prefix,
                &intervals,
                total,
                min_lag_frames,
                max_lag_frames,
                drift_coarse_step,
                4,
            );
            if score > drift_coarse_score {
                drift_coarse_score = score;
                drift_coarse_scale = scale;
                drift_coarse_lag = lag;
            }
        }

        // Fine refinement stage 1: step 0.001 around best coarse drift scale.
        let mut refined_score = drift_coarse_score;
        let mut refined_scale = drift_coarse_scale;
        let mut refined_lag = drift_coarse_lag;
        for step_i in -6..=6 {
            let scale = (drift_coarse_scale + (step_i as f64) * 0.001).clamp(0.94, 1.06);
            let (intervals, total) = build_scaled_cue_intervals(&cue_spans_ms, fms_f64, scale);
            let (score, lag) = search_lag_local(
                &audio_prefix,
                &intervals,
                total,
                drift_coarse_lag,
                50,
                min_lag_frames,
                max_lag_frames,
            );
            if score > refined_score {
                refined_score = score;
                refined_scale = scale;
                refined_lag = lag;
            }
        }

        // Fine refinement stage 2: step 0.0002 around stage 1 best.
        let stage1_scale = refined_scale;
        let stage1_lag = refined_lag;
        for step_i in -6..=6 {
            let scale = (stage1_scale + (step_i as f64) * 0.0002).clamp(0.94, 1.06);
            let (intervals, total) = build_scaled_cue_intervals(&cue_spans_ms, fms_f64, scale);
            let (score, lag) = search_lag_local(
                &audio_prefix,
                &intervals,
                total,
                stage1_lag,
                25,
                min_lag_frames,
                max_lag_frames,
            );
            if score > refined_score {
                refined_score = score;
                refined_scale = scale;
                refined_lag = lag;
            }
        }

        // Only accept non-1.0 drift when it meaningfully improves correlation.
        if (refined_scale - 1.0).abs() >= 1e-4 && refined_score > base_score + 0.015 {
            best_score = refined_score;
            best_scale = refined_scale;
            best_lag = refined_lag;
        }
    }

    let confidence = if best_score.is_finite() {
        best_score.clamp(0.0, 1.0)
    } else {
        0.0
    };

    AudioSyncAlignment {
        offset_ms: best_lag.saturating_mul(i64::from(frame_ms)),
        drift_scale: best_scale,
        confidence,
    }
}

async fn wait_for_cancel(cancel: Option<&CancellationToken>) {
    match cancel {
        Some(token) => token.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

pub async fn estimate_audio_sync(
    media_path: &Path,
    cues: &[SubtitleCue],
    max_offset_ms: i64,
    allow_drift: bool,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<AudioSyncAlignment> {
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
    if cues.is_empty() {
        on_progress(100);
        return Ok(AudioSyncAlignment {
            offset_ms: 0,
            drift_scale: 1.0,
            confidence: 0.0,
        });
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

    let samples_per_frame =
        ((u64::from(SAMPLE_RATE_HZ) * u64::from(DEFAULT_FRAME_MS)) / 1000).max(1) as usize;
    let estimated_end_ms = cues.iter().map(|c| c.end_ms).max().unwrap_or(0).max(1_000);
    let estimated_frames =
        ((estimated_end_ms as u64) / u64::from(DEFAULT_FRAME_MS)).max(1) as usize;

    let mut buf = [0u8; PCM_READ_BUFFER_BYTES];
    let mut carry: Option<u8> = None;
    let mut frame_sum_sq = 0.0f64;
    let mut frame_sample_count = 0usize;
    let mut rms_frames: Vec<f32> = Vec::with_capacity(estimated_frames.min(MAX_AUDIO_FRAMES));
    let mut max_pct: u8 = 0;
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
            _ = wait_for_cancel(cancel.as_ref()) => {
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
                    let sample = i16::from_le_bytes([prev, buf[0]]);
                    let v = f64::from(sample) / 32_768.0;
                    frame_sum_sq += v * v;
                    frame_sample_count += 1;
                    if frame_sample_count >= samples_per_frame {
                        let rms = (frame_sum_sq / frame_sample_count as f64).sqrt() as f32;
                        rms_frames.push(rms);
                        frame_sum_sq = 0.0;
                        frame_sample_count = 0;
                    }
                    idx = 1;
                }

                while idx + 1 < n {
                    if rms_frames.len() >= MAX_AUDIO_FRAMES {
                        capped = true;
                        break;
                    }
                    let sample = i16::from_le_bytes([buf[idx], buf[idx + 1]]);
                    let v = f64::from(sample) / 32_768.0;
                    frame_sum_sq += v * v;
                    frame_sample_count += 1;
                    if frame_sample_count >= samples_per_frame {
                        let rms = (frame_sum_sq / frame_sample_count as f64).sqrt() as f32;
                        rms_frames.push(rms);
                        frame_sum_sq = 0.0;
                        frame_sample_count = 0;
                    }
                    idx += 2;
                }

                if capped {
                    kill_process_tree(&mut child).await;
                    break;
                }

                if idx < n {
                    carry = Some(buf[idx]);
                }

                let pct = ((rms_frames.len().saturating_mul(80)) / estimated_frames).min(80) as u8;
                if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, pct) {
                    on_progress(next_pct);
                }
            }
        }
    }

    if !capped && frame_sample_count > 0 && rms_frames.len() < MAX_AUDIO_FRAMES {
        let rms = (frame_sum_sq / frame_sample_count as f64).sqrt() as f32;
        rms_frames.push(rms);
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
                format!("ffmpeg audio sync extraction exited with status {status}")
            } else {
                format!("ffmpeg audio sync extraction failed: {msg}")
            };
            return Err(MediaError::ProcessFailed(detail));
        }
    }

    if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, 85) {
        on_progress(next_pct);
    }

    let cues_owned = cues.to_vec();
    let alignment = tokio::task::spawn_blocking(move || {
        let vad = rms_frames_to_vad(&rms_frames);
        align_envelopes_dp(&vad, &cues_owned, DEFAULT_FRAME_MS, max_offset_ms, allow_drift)
    })
    .await
    .map_err(|e| MediaError::ProcessFailed(format!("Audio alignment task failed: {e}")))?;

    if let Some(next_pct) = clamp_monotonic_progress(&mut max_pct, 100) {
        on_progress(next_pct);
    }
    Ok(alignment)
}
