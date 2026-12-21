use crate::binary::{find_binary, is_bitmap_codec};
use crate::ffprobe::FfprobeInspector;
use crate::process::{
    apply_no_window, atomic_temp_sibling, clamp_monotonic_progress, commit_temp_file,
    kill_process_tree, parse_ffmpeg_progress_us, read_capped_stderr, ProcessJobGuard,
    MAX_STDERR_BYTES,
};
use crate::{MediaError, MediaResult};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use subnova_core::{get_clean_stem, TrackType};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct WaveformResult {
    pub audio_path: PathBuf,
    pub filename: String,
    pub cached: bool,
}

async fn run_ffmpeg_with_progress(
    args: &[String],
    timeout_secs: u64,
    duration_sec: f64,
    cancel: Option<CancellationToken>,
    partial_path: &Path,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<()> {
    if cancel.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
        let _ = fs::remove_file(partial_path);
        return Err(MediaError::Cancelled);
    }

    let ffmpeg_bin = find_binary("ffmpeg");
    let mut cmd = tokio::process::Command::new(&ffmpeg_bin);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            MediaError::BinaryNotFound("ffmpeg".to_string())
        } else {
            MediaError::Io(e)
        }
    })?;
    let _job = ProcessJobGuard::attach(&child);

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stderr_task = tokio::spawn(read_capped_stderr(stderr_pipe, MAX_STDERR_BYTES));

    let mut max_pct: u8 = 0;
    let run_fut = async {
        if let Some(so) = stdout_pipe {
            let mut lines = BufReader::new(so).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if duration_sec > 0.0 {
                    if let Some(us) = parse_ffmpeg_progress_us(&line) {
                        let pct = ((us as f64 / 1_000_000.0) / duration_sec * 100.0)
                            .clamp(0.0, 99.0) as u8;
                        if let Some(next) = clamp_monotonic_progress(&mut max_pct, pct) {
                            on_progress(next);
                        }
                    }
                }
            }
        }
        child.wait().await
    };

    let status = tokio::select! {
        _ = async {
            if let Some(ref tok) = cancel {
                tok.cancelled().await;
            } else {
                std::future::pending::<()>().await;
            }
        } => {
            kill_process_tree(&mut child).await;
            let _ = fs::remove_file(partial_path);
            return Err(MediaError::Cancelled);
        }
        res = tokio::time::timeout(Duration::from_secs(timeout_secs), run_fut) => {
            match res {
                Ok(st) => st.map_err(MediaError::Io)?,
                Err(_) => {
                    kill_process_tree(&mut child).await;
                    let _ = fs::remove_file(partial_path);
                    return Err(MediaError::Timeout(timeout_secs));
                }
            }
        }
    };

    let stderr_text = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let _ = fs::remove_file(partial_path);
        return Err(MediaError::ProcessFailed(if stderr_text.trim().is_empty() {
            format!("ffmpeg exited with status {status}")
        } else {
            stderr_text.trim().to_string()
        }));
    }

    on_progress(100);
    Ok(())
}

pub async fn extract_subtitle_track(
    media_path: &Path,
    stream_index: i64,
    codec_name: &str,
    out_dir: &Path,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<PathBuf> {
    if is_bitmap_codec(codec_name) {
        return Err(MediaError::BitmapSubtitleUnsupported(
            codec_name.to_string(),
        ));
    }
    if !media_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Media file not found: {}",
            media_path.display()
        )));
    }
    fs::create_dir_all(out_dir)?;

    let target_ext = match codec_name.trim().to_ascii_lowercase().as_str() {
        "ass" | "ssa" => "ass",
        _ => "srt",
    };

    let final_path = out_dir.join(format!("extract_{}.{target_ext}", uuid::Uuid::new_v4()));
    let tmp_path = atomic_temp_sibling(&final_path);
    let copy_args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-i".to_string(),
        media_path.to_string_lossy().to_string(),
        "-map".to_string(),
        format!("0:{stream_index}"),
        "-vn".to_string(),
        "-an".to_string(),
        "-dn".to_string(),
        "-c:s".to_string(),
        "copy".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        tmp_path.to_string_lossy().to_string(),
    ];

    match run_ffmpeg_with_progress(&copy_args, 120, 0.0, cancel.clone(), &tmp_path, |p| {
        on_progress(p)
    })
    .await
    {
        Ok(()) if tmp_path.exists() => {
            commit_temp_file(&tmp_path, &final_path)?;
            return Ok(final_path);
        }
        Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
        Err(MediaError::Timeout(t)) => return Err(MediaError::Timeout(t)),
        Err(MediaError::BinaryNotFound(b)) => return Err(MediaError::BinaryNotFound(b)),
        _ => {
            let _ = fs::remove_file(&tmp_path);
        }
    }

    let transcode_args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-i".to_string(),
        media_path.to_string_lossy().to_string(),
        "-map".to_string(),
        format!("0:{stream_index}"),
        "-vn".to_string(),
        "-an".to_string(),
        "-dn".to_string(),
        "-c:s".to_string(),
        target_ext.to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        tmp_path.to_string_lossy().to_string(),
    ];

    run_ffmpeg_with_progress(&transcode_args, 120, 0.0, cancel, &tmp_path, on_progress).await?;
    commit_temp_file(&tmp_path, &final_path)?;
    Ok(final_path)
}

pub fn waveform_cache_filename(media_path: &Path) -> String {
    let raw_name = media_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "media".to_string());
    let stem = get_clean_stem(&raw_name);
    let mut hasher = Sha256::new();
    hasher.update(media_path.to_string_lossy().as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let short_hash = &digest[..8];
    format!("{stem}_{short_hash}_waveform.mp3")
}

pub async fn extract_waveform_audio(
    inspector: &FfprobeInspector,
    media_path: &Path,
    media_dir: &Path,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<WaveformResult> {
    if cancel.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
        return Err(MediaError::Cancelled);
    }
    if !media_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Media file not found: {}",
            media_path.display()
        )));
    }
    fs::create_dir_all(media_dir)?;

    let filename = waveform_cache_filename(media_path);
    let final_path = media_dir.join(&filename);

    if final_path.is_file() {
        if let (Ok(src_meta), Ok(wav_meta)) = (fs::metadata(media_path), fs::metadata(&final_path)) {
            if wav_meta.len() > 0 {
                if let (Ok(src_m), Ok(wav_m)) = (src_meta.modified(), wav_meta.modified()) {
                    if wav_m >= src_m {
                        on_progress(100);
                        return Ok(WaveformResult {
                            audio_path: final_path,
                            filename,
                            cached: true,
                        });
                    }
                }
            }
        }
    }

    let probe = inspector.inspect(media_path, cancel.clone()).await?;
    let has_audio = probe.tracks.iter().any(|t| t.track_type == TrackType::Audio);
    let duration_sec = probe.duration.max(1.0);

    let tmp_path = atomic_temp_sibling(&final_path);

    if has_audio {
        let args = vec![
            "-y".to_string(),
            "-v".to_string(),
            "error".to_string(),
            "-i".to_string(),
            media_path.to_string_lossy().to_string(),
            "-vn".to_string(),
            "-sn".to_string(),
            "-dn".to_string(),
            "-map".to_string(),
            "0:a:0".to_string(),
            "-ac".to_string(),
            "1".to_string(),
            "-ar".to_string(),
            "11025".to_string(),
            "-c:a".to_string(),
            "mp3".to_string(),
            "-b:a".to_string(),
            "32k".to_string(),
            "-compression_level".to_string(),
            "0".to_string(),
            "-progress".to_string(),
            "pipe:1".to_string(),
            "-nostats".to_string(),
            tmp_path.to_string_lossy().to_string(),
        ];

        match run_ffmpeg_with_progress(&args, 120, duration_sec, cancel.clone(), &tmp_path, |p| {
            on_progress(p)
        })
        .await
        {
            Ok(()) => {
                commit_temp_file(&tmp_path, &final_path)?;
                return Ok(WaveformResult {
                    audio_path: final_path,
                    filename,
                    cached: false,
                });
            }
            Err(MediaError::Cancelled) => return Err(MediaError::Cancelled),
            Err(MediaError::Timeout(t)) => return Err(MediaError::Timeout(t)),
            Err(MediaError::BinaryNotFound(b)) => return Err(MediaError::BinaryNotFound(b)),
            Err(_) => {
                let _ = fs::remove_file(&tmp_path);
            }
        }
    }

    let silent_args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-f".to_string(),
        "lavfi".to_string(),
        "-i".to_string(),
        "anullsrc=r=11025:cl=mono".to_string(),
        "-t".to_string(),
        format!("{duration_sec:.3}"),
        "-c:a".to_string(),
        "mp3".to_string(),
        "-b:a".to_string(),
        "32k".to_string(),
        "-compression_level".to_string(),
        "0".to_string(),
        tmp_path.to_string_lossy().to_string(),
    ];

    run_ffmpeg_with_progress(&silent_args, 60, duration_sec, cancel, &tmp_path, on_progress).await?;
    commit_temp_file(&tmp_path, &final_path)?;

    Ok(WaveformResult {
        audio_path: final_path,
        filename,
        cached: false,
    })
}
