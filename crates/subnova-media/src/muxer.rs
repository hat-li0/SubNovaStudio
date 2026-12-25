use crate::binary::find_binary;
use crate::process::{
    apply_no_window, atomic_temp_sibling, clamp_monotonic_progress, commit_temp_file,
    kill_process_tree, parse_ffmpeg_progress_us, parse_ffmpeg_stderr_time_sec, read_capped_stderr,
    ProcessJobGuard, MAX_STDERR_BYTES,
};
use crate::{MediaError, MediaResult};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use subnova_core::GpuEncoderCapabilities;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;

static GPU_ENCODERS_CACHE: OnceCell<GpuEncoderCapabilities> = OnceCell::const_new();

const HARDWARE_ENCODER_PRIORITY: &[&str] = &["h264_nvenc", "h264_amf", "h264_qsv"];

pub fn parse_gpu_encoders_output(output: &str) -> GpuEncoderCapabilities {
    let mut available: Vec<String> = Vec::new();
    for &candidate in HARDWARE_ENCODER_PRIORITY {
        let found = output.lines().any(|line| {
            line.split_whitespace().any(|tok| tok == candidate)
        });
        if found {
            available.push(candidate.to_string());
        }
    }
    available.push("libx264".to_string());
    let recommended = available
        .first()
        .cloned()
        .unwrap_or_else(|| "libx264".to_string());
    GpuEncoderCapabilities {
        available,
        recommended,
    }
}

pub async fn probe_gpu_encoders() -> GpuEncoderCapabilities {
    GPU_ENCODERS_CACHE
        .get_or_init(|| async {
            let ffmpeg_bin = find_binary("ffmpeg");
            let mut cmd = tokio::process::Command::new(&ffmpeg_bin);
            cmd.args(["-hide_banner", "-encoders"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            apply_no_window(&mut cmd);

            let Ok(mut child) = cmd.spawn() else {
                return GpuEncoderCapabilities {
                    available: vec!["libx264".to_string()],
                    recommended: "libx264".to_string(),
                };
            };
            let _job_guard = ProcessJobGuard::attach(&child);
            let stdout_pipe = child.stdout.take();

            let probe_fut = async {
                let mut stdout_bytes = Vec::new();
                if let Some(mut so) = stdout_pipe {
                    use tokio::io::AsyncReadExt;
                    let _ = so.read_to_end(&mut stdout_bytes).await;
                }
                let status = child.wait().await;
                (status, stdout_bytes)
            };

            let res = tokio::time::timeout(Duration::from_secs(10), probe_fut).await;
            match res {
                Ok((Ok(status), stdout_bytes)) if status.success() => {
                    let stdout = String::from_utf8_lossy(&stdout_bytes);
                    parse_gpu_encoders_output(&stdout)
                }
                Ok(_) => GpuEncoderCapabilities {
                    available: vec!["libx264".to_string()],
                    recommended: "libx264".to_string(),
                },
                Err(_) => {
                    kill_process_tree(&mut child).await;
                    GpuEncoderCapabilities {
                        available: vec!["libx264".to_string()],
                        recommended: "libx264".to_string(),
                    }
                }
            }
        })
        .await
        .clone()
}

pub fn build_hard_burn_encoder_args(encoder: &str, preset: &str, crf: u8) -> Vec<String> {
    let enc = encoder.trim().to_ascii_lowercase();
    match enc.as_str() {
        "h264_nvenc" => vec![
            "-c:v".to_string(),
            "h264_nvenc".to_string(),
            "-preset".to_string(),
            "p4".to_string(),
            "-rc".to_string(),
            "vbr".to_string(),
            "-cq".to_string(),
            crf.to_string(),
            "-b:v".to_string(),
            "0".to_string(),
        ],
        "h264_amf" => vec![
            "-c:v".to_string(),
            "h264_amf".to_string(),
            "-quality".to_string(),
            "balanced".to_string(),
            "-rc".to_string(),
            "cqp".to_string(),
            "-qp_i".to_string(),
            crf.to_string(),
            "-qp_p".to_string(),
            crf.to_string(),
        ],
        "h264_qsv" => vec![
            "-c:v".to_string(),
            "h264_qsv".to_string(),
            "-preset".to_string(),
            "medium".to_string(),
            "-global_quality".to_string(),
            crf.to_string(),
        ],
        _ => vec![
            "-c:v".to_string(),
            "libx264".to_string(),
            "-preset".to_string(),
            preset.to_string(),
            "-crf".to_string(),
            crf.to_string(),
        ],
    }
}

pub fn escape_ffmpeg_filter_path(path: &Path) -> String {
    let forward = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(forward.len() + 16);
    for ch in forward.chars() {
        match ch {
            ':' => out.push_str("\\:"),
            '[' => out.push_str("\\["),
            ']' => out.push_str("\\]"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '=' => out.push_str("\\="),
            '\'' => out.push_str("'\\\\\\''"),
            other => out.push(other),
        }
    }
    out
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    #[cfg(target_os = "windows")]
    {
        ca.to_string_lossy().eq_ignore_ascii_case(&cb.to_string_lossy())
    }
    #[cfg(not(target_os = "windows"))]
    {
        ca == cb
    }
}

pub fn resolve_safe_output_path(
    video_path: &Path,
    desired_output: &Path,
    suffix: &str,
) -> PathBuf {
    if !paths_refer_to_same_file(video_path, desired_output) {
        return desired_output.to_path_buf();
    }
    let parent = desired_output.parent().unwrap_or_else(|| Path::new("."));
    let stem = desired_output
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let ext = desired_output
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "mkv".to_string());
    parent.join(format!("{stem}{suffix}.{ext}"))
}

#[allow(clippy::too_many_arguments)]
pub async fn soft_mux(
    video_path: &Path,
    subtitle_path: &Path,
    desired_output: &Path,
    target_format: &str,
    language: &str,
    track_title: &str,
    duration_sec: f64,
    cancel: Option<CancellationToken>,
    on_progress: impl FnMut(u8),
) -> MediaResult<PathBuf> {
    soft_mux_with_fonts(
        video_path,
        subtitle_path,
        desired_output,
        target_format,
        language,
        track_title,
        &[],
        duration_sec,
        cancel,
        on_progress,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn soft_mux_with_fonts(
    video_path: &Path,
    subtitle_path: &Path,
    desired_output: &Path,
    target_format: &str,
    language: &str,
    track_title: &str,
    font_attachments: &[(&Path, &str, &str)],
    duration_sec: f64,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<PathBuf> {
    if cancel.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
        return Err(MediaError::Cancelled);
    }
    if !video_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Video file not found: {}",
            video_path.display()
        )));
    }
    if !subtitle_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Subtitle file not found: {}",
            subtitle_path.display()
        )));
    }

    let safe_output = resolve_safe_output_path(video_path, desired_output, "_muxed");
    if let Some(parent) = safe_output.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_output = atomic_temp_sibling(&safe_output);

    let fmt_lower = target_format.trim().to_ascii_lowercase();
    let mut args = vec![
        "-y".to_string(),
        "-i".to_string(),
        video_path.to_string_lossy().to_string(),
        "-i".to_string(),
        subtitle_path.to_string_lossy().to_string(),
        "-map".to_string(),
        "0:v?".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
        "-map".to_string(),
        "1:0".to_string(),
        "-map".to_string(),
        "0:s?".to_string(),
        "-map".to_string(),
        "0:t?".to_string(),
        "-c:v".to_string(),
        "copy".to_string(),
        "-c:a".to_string(),
        "copy".to_string(),
    ];

    if fmt_lower == "mp4" {
        args.extend(["-c:s".to_string(), "mov_text".to_string()]);
    } else {
        args.extend([
            "-c:s:0".to_string(),
            "copy".to_string(),
            "-c:s".to_string(),
            "copy".to_string(),
        ]);
    }

    args.extend([
        "-disposition:s".to_string(),
        "0".to_string(),
        "-disposition:s:0".to_string(),
        "default".to_string(),
        "-metadata:s:s:0".to_string(),
        format!("language={language}"),
        "-metadata:s:s:0".to_string(),
        format!("title={track_title}"),
    ]);

    if fmt_lower != "mp4" {
        let mut attach_idx = 0usize;
        for (font_path, mime_type, filename) in font_attachments {
            if !font_path.is_file() {
                continue;
            }
            args.extend([
                "-attach".to_string(),
                font_path.to_string_lossy().to_string(),
                format!("-metadata:s:t:{attach_idx}"),
                format!("mimetype={mime_type}"),
                format!("-metadata:s:t:{attach_idx}"),
                format!("filename={filename}"),
            ]);
            attach_idx += 1;
        }
    }

    args.extend([
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        tmp_output.to_string_lossy().to_string(),
    ]);

    let ffmpeg_bin = find_binary("ffmpeg");
    let mut cmd = tokio::process::Command::new(&ffmpeg_bin);
    cmd.args(&args)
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
            let _ = fs::remove_file(&tmp_output);
            return Err(MediaError::Cancelled);
        }
        res = tokio::time::timeout(Duration::from_secs(600), run_fut) => {
            match res {
                Ok(st) => st.map_err(MediaError::Io)?,
                Err(_) => {
                    kill_process_tree(&mut child).await;
                    let _ = fs::remove_file(&tmp_output);
                    return Err(MediaError::Timeout(600));
                }
            }
        }
    };

    let stderr_text = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let _ = fs::remove_file(&tmp_output);
        return Err(MediaError::ProcessFailed(if stderr_text.trim().is_empty() {
            format!("ffmpeg soft-mux exited with status {status}")
        } else {
            stderr_text.trim().to_string()
        }));
    }

    commit_temp_file(&tmp_output, &safe_output)?;
    on_progress(100);
    Ok(safe_output)
}

#[allow(clippy::too_many_arguments)]
pub async fn hard_burn(
    video_path: &Path,
    subtitle_path: &Path,
    desired_output: &Path,
    preset: &str,
    crf: u8,
    duration_sec: f64,
    cancel: Option<CancellationToken>,
    on_progress: impl FnMut(u8),
) -> MediaResult<PathBuf> {
    let (path, _encoder) = hard_burn_with_encoder(
        video_path,
        subtitle_path,
        desired_output,
        preset,
        crf,
        Some("libx264"),
        duration_sec,
        cancel,
        on_progress,
    )
    .await?;
    Ok(path)
}

#[allow(clippy::too_many_arguments)]
pub async fn hard_burn_with_encoder(
    video_path: &Path,
    subtitle_path: &Path,
    desired_output: &Path,
    preset: &str,
    crf: u8,
    preferred_encoder: Option<&str>,
    duration_sec: f64,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8),
) -> MediaResult<(PathBuf, String)> {
    if cancel.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
        return Err(MediaError::Cancelled);
    }
    if !video_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Video file not found: {}",
            video_path.display()
        )));
    }
    if !subtitle_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Subtitle file not found: {}",
            subtitle_path.display()
        )));
    }

    let safe_output = resolve_safe_output_path(video_path, desired_output, "_hardsub");
    if let Some(parent) = safe_output.parent() {
        fs::create_dir_all(parent)?;
    }

    let chosen_encoder = match preferred_encoder
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
    {
        Some(enc) => enc.to_ascii_lowercase(),
        None => probe_gpu_encoders().await.recommended,
    };

    let first_attempt = run_hard_burn_attempt(
        video_path,
        subtitle_path,
        &safe_output,
        &chosen_encoder,
        preset,
        crf,
        duration_sec,
        cancel.as_ref(),
        &mut on_progress,
    )
    .await;

    match first_attempt {
        Ok(()) => Ok((safe_output, chosen_encoder)),
        Err(MediaError::ProcessFailed(msg)) if chosen_encoder != "libx264" => {
            tracing::warn!(
                encoder = %chosen_encoder,
                error = %msg,
                "Hardware encoder failed during hard-burn; retrying with libx264"
            );
            run_hard_burn_attempt(
                video_path,
                subtitle_path,
                &safe_output,
                "libx264",
                preset,
                crf,
                duration_sec,
                cancel.as_ref(),
                &mut on_progress,
            )
            .await?;
            Ok((safe_output, "libx264".to_string()))
        }
        Err(e) => Err(e),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_hard_burn_attempt(
    video_path: &Path,
    subtitle_path: &Path,
    safe_output: &Path,
    encoder: &str,
    preset: &str,
    crf: u8,
    duration_sec: f64,
    cancel: Option<&CancellationToken>,
    on_progress: &mut impl FnMut(u8),
) -> MediaResult<()> {
    let tmp_output = atomic_temp_sibling(safe_output);

    let escaped_sub = escape_ffmpeg_filter_path(subtitle_path);
    let mut args = vec![
        "-y".to_string(),
        "-i".to_string(),
        video_path.to_string_lossy().to_string(),
        "-vf".to_string(),
        format!("subtitles=filename='{escaped_sub}'"),
    ];
    args.extend(build_hard_burn_encoder_args(encoder, preset, crf));
    args.extend([
        "-c:a".to_string(),
        "copy".to_string(),
        tmp_output.to_string_lossy().to_string(),
    ]);

    let ffmpeg_bin = find_binary("ffmpeg");
    let mut cmd = tokio::process::Command::new(&ffmpeg_bin);
    cmd.args(&args)
        .stdout(Stdio::null())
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

    let stderr_pipe = child.stderr.take();
    let mut last_err_lines: Vec<String> = Vec::new();
    let mut max_pct: u8 = 0;

    let run_fut = async {
        if let Some(se) = stderr_pipe {
            let mut lines = BufReader::new(se).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if duration_sec > 0.0 {
                    if let Some(t_sec) = parse_ffmpeg_stderr_time_sec(&line) {
                        let pct = (t_sec / duration_sec * 100.0).clamp(0.0, 99.0) as u8;
                        if let Some(next) = clamp_monotonic_progress(&mut max_pct, pct) {
                            on_progress(next);
                        }
                    }
                }
                if last_err_lines.len() >= 10 {
                    last_err_lines.remove(0);
                }
                last_err_lines.push(line);
            }
        }
        child.wait().await
    };

    let status = tokio::select! {
        _ = async {
            if let Some(tok) = cancel {
                tok.cancelled().await;
            } else {
                std::future::pending::<()>().await;
            }
        } => {
            kill_process_tree(&mut child).await;
            let _ = fs::remove_file(&tmp_output);
            return Err(MediaError::Cancelled);
        }
        res = tokio::time::timeout(Duration::from_secs(600), run_fut) => {
            match res {
                Ok(st) => st.map_err(MediaError::Io)?,
                Err(_) => {
                    kill_process_tree(&mut child).await;
                    let _ = fs::remove_file(&tmp_output);
                    return Err(MediaError::Timeout(600));
                }
            }
        }
    };

    if !status.success() {
        let _ = fs::remove_file(&tmp_output);
        let msg = last_err_lines.join("\n");
        return Err(MediaError::ProcessFailed(if msg.trim().is_empty() {
            format!("ffmpeg hard-burn ({encoder}) exited with status {status}")
        } else {
            msg
        }));
    }

    commit_temp_file(&tmp_output, safe_output)?;
    on_progress(100);
    Ok(())
}
