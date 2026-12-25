use crate::binary::find_binary;
use crate::process::{
    apply_no_window, kill_process_tree, read_capped_stderr, ProcessJobGuard, MAX_STDERR_BYTES,
};
use crate::whisper_catalog::{binary_release_spec, catalog_models, find_model, is_valid_sha256_hex};
use crate::{MediaError, MediaResult};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Instant;
use subnova_core::{
    atomic_replace_file, atomic_write_bytes, AppConfig, GpuInfo, HardwareProfile, SubtitleCue,
    WhisperDownloadResponse, WhisperModelInfo, WhisperStatusResponse, WhisperTranscribeRequest,
    WhisperTranscribeResponse, WordTiming,
};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

const MAX_WHISPER_STDOUT_BYTES: usize = 16 * 1024 * 1024;

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

fn whisper_exe_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    }
}

fn sha256_sidecar_path(bin_path: &Path) -> PathBuf {
    let mut os = bin_path.as_os_str().to_os_string();
    os.push(".sha256");
    PathBuf::from(os)
}

fn compute_sha256_hex(path: &Path) -> MediaResult<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(digest_to_hex(hasher.finalize()))
}

fn digest_to_hex(digest: impl AsRef<[u8]>) -> String {
    let bytes = digest.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn verify_optional_sha256_sidecar(bin_path: &Path) -> Option<bool> {
    let sidecar = sha256_sidecar_path(bin_path);
    if !sidecar.is_file() {
        return None;
    }
    let Ok(raw) = std::fs::read_to_string(&sidecar) else {
        return Some(false);
    };
    let Some(expected) = raw.split_whitespace().next() else {
        return Some(false);
    };
    let Ok(actual) = compute_sha256_hex(bin_path) else {
        return Some(false);
    };
    Some(actual.eq_ignore_ascii_case(expected))
}

fn find_in_system_path(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for name in candidates {
        let filename = if cfg!(target_os = "windows") && !name.to_ascii_lowercase().ends_with(".exe")
        {
            format!("{name}.exe")
        } else {
            (*name).to_string()
        };
        for dir in std::env::split_paths(&path_var) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let cand = dir.join(&filename);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn select_primary_gpu(hardware: Option<&HardwareProfile>) -> Option<&GpuInfo> {
    let gpus = &hardware?.gpus;
    gpus.iter()
        .max_by_key(|g| g.vram_mb.unwrap_or(0))
        .or_else(|| gpus.first())
}

pub fn resolve_whisper_binary(config: &AppConfig) -> (Option<PathBuf>, Option<String>, Option<bool>) {
    let managed = config.whisper_bin_dir().join(whisper_exe_name());
    if managed.is_file() {
        match verify_optional_sha256_sidecar(&managed) {
            Some(false) => {
                tracing::warn!(
                    path = %managed.display(),
                    "Managed whisper binary failed SHA-256 sidecar verification; rejecting"
                );
                return (None, None, Some(false));
            }
            verified => {
                return (Some(managed), Some("managed".to_string()), verified);
            }
        }
    }

    if let Some(system_bin) = find_in_system_path(&["whisper-cli", "whisper-cpp"]) {
        return (Some(system_bin), Some("system_path".to_string()), None);
    }

    (None, None, None)
}

pub fn get_whisper_status(
    config: &AppConfig,
    hardware: Option<&HardwareProfile>,
) -> WhisperStatusResponse {
    let (bin_path, bin_source, bin_sha_verified) = resolve_whisper_binary(config);
    let primary_gpu = select_primary_gpu(hardware);
    let gpu_vram_gb = primary_gpu
        .and_then(|g| g.vram_mb)
        .map(|mb| mb as f64 / 1024.0);
    let gpu_supported = primary_gpu.is_some();

    let models_dir = config.whisper_models_dir();
    let models = catalog_models()
        .into_iter()
        .map(|spec| {
            let local = models_dir.join(spec.filename);
            let installed = local.is_file();
            WhisperModelInfo {
                id: spec.id.to_string(),
                display_name: spec.display_name.to_string(),
                filename: spec.filename.to_string(),
                size_mb: spec.size_mb,
                min_vram_gb: spec.min_vram_gb,
                sha256: spec.sha256.to_string(),
                download_url: spec.download_url.to_string(),
                installed,
                local_path: installed.then(|| local.to_string_lossy().into_owned()),
            }
        })
        .collect();

    WhisperStatusResponse {
        binary_installed: bin_path.is_some(),
        binary_path: bin_path.map(|p| p.to_string_lossy().into_owned()),
        binary_source: bin_source,
        binary_sha256_verified: bin_sha_verified,
        gpu_supported,
        gpu_name: primary_gpu.map(|g| g.name.clone()),
        gpu_vram_gb,
        models,
        whisper_dir: config.whisper_dir().to_string_lossy().into_owned(),
    }
}

fn part_path_for(dest_path: &Path) -> PathBuf {
    let mut os = dest_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

fn parse_content_range(value: &str) -> (Option<u64>, Option<u64>) {
    let trimmed = value.trim();
    let Some((unit, rest)) = trimmed.split_once(' ') else {
        return (None, None);
    };
    if !unit.eq_ignore_ascii_case("bytes") {
        return (None, None);
    }
    let Some((range_part, total_part)) = rest.split_once('/') else {
        return (None, None);
    };
    let start = range_part
        .split_once('-')
        .and_then(|(s, _)| s.trim().parse::<u64>().ok());
    let total = total_part.trim().parse::<u64>().ok();
    (start, total)
}

fn hash_existing_file(path: &Path) -> MediaResult<(Sha256, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((hasher, total))
}

pub async fn download_file_verified(
    url: &str,
    dest_path: &Path,
    expected_sha256: &str,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u64, u64, u8),
) -> MediaResult<(u64, String)> {
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&expected) {
        return Err(MediaError::InvalidInput(format!(
            "Invalid expected SHA-256 hex digest: {expected_sha256}"
        )));
    }

    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let part_path = part_path_for(dest_path);

    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| MediaError::ProcessFailed(format!("Failed to create HTTP client: {e}")))?;

    let mut use_range = true;
    let mut restarted = false;

    let (mut response, mut file, mut hasher, mut downloaded, total_bytes) = loop {
        if let Some(token) = &cancel {
            if token.is_cancelled() {
                return Err(MediaError::Cancelled);
            }
        }

        let existing_len = if use_range && part_path.is_file() {
            std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };

        let mut req = client.get(url);
        if existing_len > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
        }

        let send_fut = req.send();
        let response = if let Some(token) = &cancel {
            tokio::select! {
                _ = token.cancelled() => return Err(MediaError::Cancelled),
                res = send_fut => res,
            }
        } else {
            send_fut.await
        }
        .map_err(|e| MediaError::ProcessFailed(format!("Download request failed: {e}")))?;

        let status = response.status();
        if status == reqwest::StatusCode::PARTIAL_CONTENT && existing_len > 0 {
            let (range_start, range_total) = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .map(parse_content_range)
                .unwrap_or((None, None));

            if let Some(start) = range_start {
                if start != existing_len {
                    let _ = std::fs::remove_file(&part_path);
                    if !restarted {
                        use_range = false;
                        restarted = true;
                        continue;
                    }
                    return Err(MediaError::ProcessFailed(format!(
                        "Server returned mismatched Content-Range start {start}, expected {existing_len}"
                    )));
                }
            }

            let total_bytes = range_total.unwrap_or_else(|| {
                existing_len.saturating_add(response.content_length().unwrap_or(0))
            });
            let (hasher, hashed_len) = hash_existing_file(&part_path)?;
            if hashed_len != existing_len {
                let _ = std::fs::remove_file(&part_path);
                if !restarted {
                    use_range = false;
                    restarted = true;
                    continue;
                }
                return Err(MediaError::ProcessFailed(
                    "Partial download changed size while resuming".to_string(),
                ));
            }
            let file = std::fs::OpenOptions::new().append(true).open(&part_path)?;
            break (response, file, hasher, existing_len, total_bytes);
        }

        if status == reqwest::StatusCode::OK
            || (status == reqwest::StatusCode::PARTIAL_CONTENT && existing_len == 0)
        {
            let total_bytes = response.content_length().unwrap_or(0);
            let file = std::fs::File::create(&part_path)?;
            break (response, file, Sha256::new(), 0u64, total_bytes);
        }

        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
            if let Ok(actual_sha) = compute_sha256_hex(&part_path) {
                if actual_sha.eq_ignore_ascii_case(&expected) {
                    atomic_replace_file(&part_path, dest_path)?;
                    on_progress(existing_len, existing_len, 100);
                    return Ok((existing_len, actual_sha));
                }
            }
            let _ = std::fs::remove_file(&part_path);
            if !restarted {
                use_range = false;
                restarted = true;
                continue;
            }
            return Err(MediaError::ProcessFailed(format!(
                "Download returned HTTP status {status}"
            )));
        }

        return Err(MediaError::ProcessFailed(format!(
            "Download returned HTTP status {status}"
        )));
    };

    let mut last_pct: Option<u8> = None;
    let mut last_emit: Option<Instant> = None;

    loop {
        if let Some(token) = &cancel {
            if token.is_cancelled() {
                let _ = file.flush();
                return Err(MediaError::Cancelled);
            }
        }

        let chunk_opt = if let Some(token) = &cancel {
            tokio::select! {
                _ = token.cancelled() => {
                    let _ = file.flush();
                    return Err(MediaError::Cancelled);
                }
                res = response.chunk() => res,
            }
        } else {
            response.chunk().await
        };

        let Some(chunk) = chunk_opt.map_err(|e| {
            let _ = file.flush();
            MediaError::ProcessFailed(format!("Download stream error: {e}"))
        })?
        else {
            break;
        };

        file.write_all(&chunk)?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        let pct = if total_bytes > 0 {
            ((downloaded as u128 * 100) / total_bytes as u128).min(100) as u8
        } else {
            0
        };
        let now = Instant::now();
        let elapsed_ok = last_emit
            .map(|t| now.duration_since(t) >= std::time::Duration::from_millis(150))
            .unwrap_or(true);
        let done = total_bytes > 0 && downloaded == total_bytes;
        if last_pct != Some(pct) || elapsed_ok || done {
            last_pct = Some(pct);
            last_emit = Some(now);
            on_progress(downloaded, total_bytes, pct);
        }
    }

    file.flush()?;
    file.sync_all()?;
    drop(file);

    let actual_sha = digest_to_hex(hasher.finalize());
    if !actual_sha.eq_ignore_ascii_case(&expected) {
        let _ = std::fs::remove_file(&part_path);
        return Err(MediaError::ProcessFailed(format!(
            "SHA-256 verification failed: expected {expected}, got {actual_sha}"
        )));
    }

    atomic_replace_file(&part_path, dest_path)?;
    Ok((downloaded, actual_sha))
}

fn is_whisper_runtime_file(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    lower == "whisper-cli.exe"
        || lower == "whisper-cli"
        || lower.ends_with(".dll")
        || lower.ends_with(".so")
        || lower.ends_with(".dylib")
}

pub fn extract_whisper_zip_safe(zip_path: &Path, dest_dir: &Path) -> MediaResult<PathBuf> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| MediaError::ParseError(format!("Invalid Whisper ZIP archive: {e}")))?;

    // Strict Zip-Slip check on EVERY archive entry before extracting anything.
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| MediaError::ParseError(format!("Failed to read ZIP entry {i}: {e}")))?;
        let Some(safe_path) = entry.enclosed_name() else {
            return Err(MediaError::InvalidInput(format!(
                "Unsafe ZIP entry path rejected: {}",
                entry.name()
            )));
        };
        if safe_path.is_absolute() {
            return Err(MediaError::InvalidInput(format!(
                "Absolute ZIP entry path rejected: {}",
                entry.name()
            )));
        }
    }

    std::fs::create_dir_all(dest_dir)?;
    let target_exe = whisper_exe_name();
    let mut extracted_exe: Option<PathBuf> = None;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| MediaError::ParseError(format!("Failed to open ZIP entry {i}: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let Some(safe_path) = entry.enclosed_name() else {
            return Err(MediaError::InvalidInput(format!(
                "Unsafe ZIP entry path rejected: {}",
                entry.name()
            )));
        };
        let Some(file_name) = safe_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_whisper_runtime_file(file_name) {
            continue;
        }

        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;

        let out_path = dest_dir.join(file_name);
        atomic_write_bytes(&out_path, &bytes)?;

        if file_name.eq_ignore_ascii_case(target_exe) {
            extracted_exe = Some(out_path);
        }
    }

    extracted_exe.ok_or_else(|| {
        MediaError::InvalidInput(format!(
            "Whisper archive did not contain required binary '{target_exe}'"
        ))
    })
}

pub async fn download_whisper_model(
    config: &AppConfig,
    model_id: &str,
    cancel: Option<CancellationToken>,
    on_progress: impl FnMut(u64, u64, u8),
) -> MediaResult<WhisperDownloadResponse> {
    let spec = find_model(model_id)
        .ok_or_else(|| MediaError::InvalidInput(format!("Unknown Whisper model id: {model_id}")))?;
    let models_dir = config.whisper_models_dir();
    std::fs::create_dir_all(&models_dir)?;
    let dest = models_dir.join(spec.filename);

    let (bytes_downloaded, sha256) =
        download_file_verified(spec.download_url, &dest, spec.sha256, cancel, on_progress)
            .await?;

    Ok(WhisperDownloadResponse {
        target: "model".to_string(),
        model_id: Some(spec.id.to_string()),
        installed_path: dest.to_string_lossy().into_owned(),
        sha256,
        bytes_downloaded,
    })
}

pub async fn download_whisper_binary(
    config: &AppConfig,
    cancel: Option<CancellationToken>,
    on_progress: impl FnMut(u64, u64, u8),
) -> MediaResult<WhisperDownloadResponse> {
    let spec = binary_release_spec();
    let tmp_dir = config.whisper_tmp_dir();
    let bin_dir = config.whisper_bin_dir();
    std::fs::create_dir_all(&tmp_dir)?;
    std::fs::create_dir_all(&bin_dir)?;

    let zip_path = tmp_dir.join(spec.archive_filename);
    let _zip_guard = TempFileGuard(zip_path.clone());

    let (bytes_downloaded, _archive_sha) =
        download_file_verified(spec.download_url, &zip_path, spec.sha256, cancel, on_progress)
            .await?;

    let zip_for_extract = zip_path.clone();
    let bin_dir_for_extract = bin_dir.clone();
    let exe_path = tokio::task::spawn_blocking(move || {
        extract_whisper_zip_safe(&zip_for_extract, &bin_dir_for_extract)
    })
    .await
    .map_err(|e| MediaError::ProcessFailed(format!("Whisper ZIP extraction task panicked: {e}")))??;

    let exe_sha = compute_sha256_hex(&exe_path)?;
    let sidecar = sha256_sidecar_path(&exe_path);
    atomic_write_bytes(&sidecar, format!("{exe_sha}\n").as_bytes())?;

    Ok(WhisperDownloadResponse {
        target: "binary".to_string(),
        model_id: None,
        installed_path: exe_path.to_string_lossy().into_owned(),
        sha256: exe_sha,
        bytes_downloaded,
    })
}

pub fn whisper_timestamp_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"^\s*\[(\d{2}):(\d{2}):(\d{2})[.,](\d{3})\s*-->\s*(\d{2}):(\d{2}):(\d{2})[.,](\d{3})\]\s*(.*)$",
    )
}

fn hms_ms_to_ms(h: &str, m: &str, s: &str, ms: &str) -> Option<i64> {
    let hours: i64 = h.parse().ok()?;
    let minutes: i64 = m.parse().ok()?;
    let seconds: i64 = s.parse().ok()?;
    let millis: i64 = ms.parse().ok()?;
    Some((((hours * 60) + minutes) * 60 + seconds) * 1000 + millis)
}

pub fn parse_whisper_output_cues(output: &str) -> Vec<SubtitleCue> {
    let Some(re) = whisper_timestamp_re() else {
        return Vec::new();
    };
    let mut cues = Vec::new();
    let mut next_id: i64 = 1;

    for line in output.lines() {
        let Some(caps) = re.captures(line) else {
            continue;
        };
        let text = caps.get(9).map(|m| m.as_str().trim()).unwrap_or("");
        if text.is_empty() {
            continue;
        }
        let (Some(h1), Some(m1), Some(s1), Some(ms1)) =
            (caps.get(1), caps.get(2), caps.get(3), caps.get(4))
        else {
            continue;
        };
        let (Some(h2), Some(m2), Some(s2), Some(ms2)) =
            (caps.get(5), caps.get(6), caps.get(7), caps.get(8))
        else {
            continue;
        };
        let Some(start_ms) = hms_ms_to_ms(h1.as_str(), m1.as_str(), s1.as_str(), ms1.as_str())
        else {
            continue;
        };
        let Some(raw_end_ms) = hms_ms_to_ms(h2.as_str(), m2.as_str(), s2.as_str(), ms2.as_str())
        else {
            continue;
        };
        let end_ms = raw_end_ms.max(start_ms + 50);

        cues.push(SubtitleCue {
            id: next_id,
            start_ms,
            end_ms,
            text: text.to_string(),
            ..SubtitleCue::default()
        });
        next_id += 1;
    }

    cues
}

fn is_special_whisper_token(trimmed: &str) -> bool {
    trimmed.is_empty()
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        || (trimmed.starts_with("<_") && trimmed.ends_with('>'))
}

pub fn parse_whisper_json_full_cues(json_str: &str) -> MediaResult<Vec<SubtitleCue>> {
    let root: serde_json::Value = serde_json::from_str(json_str)
        .map_err(|e| MediaError::ParseError(format!("Invalid Whisper JSON output: {e}")))?;
    let segments = root
        .get("transcription")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            MediaError::ParseError("Whisper JSON missing 'transcription' array".to_string())
        })?;

    let mut cues = Vec::new();
    let mut next_id: i64 = 1;

    for seg in segments {
        let text = seg
            .get("text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if text.is_empty() {
            continue;
        }
        let Some(offsets) = seg.get("offsets") else {
            continue;
        };
        let (Some(raw_from), Some(raw_to)) = (
            offsets.get("from").and_then(|v| v.as_i64()),
            offsets.get("to").and_then(|v| v.as_i64()),
        ) else {
            continue;
        };
        let start_ms = raw_from.max(0);
        let end_ms = raw_to.max(start_ms + 50);

        let word_timings = seg.get("tokens").and_then(|v| v.as_array()).and_then(|tokens| {
            let mut words: Vec<WordTiming> = Vec::new();
            let mut cur_word = String::new();
            let mut cur_start: i64 = 0;
            let mut cur_end: i64 = 0;
            let mut prob_sum: f32 = 0.0;
            let mut prob_count: u32 = 0;

            let flush = |words: &mut Vec<WordTiming>,
                         cur_word: &mut String,
                         cur_start: i64,
                         cur_end: i64,
                         prob_sum: &mut f32,
                         prob_count: &mut u32| {
                let w = cur_word.trim();
                if !w.is_empty() {
                    let probability = if *prob_count > 0 {
                        Some(*prob_sum / (*prob_count as f32))
                    } else {
                        None
                    };
                    words.push(WordTiming {
                        word: w.to_string(),
                        start_ms: cur_start.max(0),
                        end_ms: cur_end.max(cur_start.max(0)),
                        probability,
                    });
                }
                cur_word.clear();
                *prob_sum = 0.0;
                *prob_count = 0;
            };

            for tok in tokens {
                let Some(raw_tok_text) = tok.get("text").and_then(|v| v.as_str()) else {
                    continue;
                };
                let trimmed = raw_tok_text.trim();
                if is_special_whisper_token(trimmed) {
                    continue;
                }
                let tok_offsets = tok.get("offsets");
                let tok_from = tok_offsets
                    .and_then(|o| o.get("from"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(start_ms)
                    .max(0);
                let tok_to = tok_offsets
                    .and_then(|o| o.get("to"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(tok_from)
                    .max(tok_from);
                let tok_prob = tok.get("p").and_then(|v| v.as_f64()).map(|p| p as f32);

                let starts_new_word = raw_tok_text
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);

                if !cur_word.is_empty() && starts_new_word {
                    flush(
                        &mut words,
                        &mut cur_word,
                        cur_start,
                        cur_end,
                        &mut prob_sum,
                        &mut prob_count,
                    );
                }

                if cur_word.is_empty() {
                    cur_start = tok_from;
                    cur_end = tok_to;
                    cur_word.push_str(trimmed);
                } else {
                    cur_end = cur_end.max(tok_to);
                    cur_word.push_str(trimmed);
                }

                if let Some(p) = tok_prob {
                    prob_sum += p;
                    prob_count += 1;
                }
            }

            if !cur_word.is_empty() {
                flush(
                    &mut words,
                    &mut cur_word,
                    cur_start,
                    cur_end,
                    &mut prob_sum,
                    &mut prob_count,
                );
            }

            (!words.is_empty()).then_some(words)
        });

        cues.push(SubtitleCue {
            id: next_id,
            start_ms,
            end_ms,
            text: text.to_string(),
            word_timings,
            ..SubtitleCue::default()
        });
        next_id += 1;
    }

    Ok(cues)
}

pub fn discover_vocal_isolation_onnx_model(models_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(models_dir).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx"))
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

pub fn build_whisper_audio_extract_args(
    media_path: &Path,
    wav_path: &Path,
    vocal_isolation: bool,
) -> Vec<String> {
    let mut args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-i".to_string(),
        media_path.to_string_lossy().into_owned(),
        "-vn".to_string(),
        "-ac".to_string(),
        "1".to_string(),
        "-ar".to_string(),
        "16000".to_string(),
    ];
    if vocal_isolation {
        args.push("-af".to_string());
        args.push("highpass=f=120,lowpass=f=7500,afftdn=nf=-25".to_string());
    }
    args.push("-c:a".to_string());
    args.push("pcm_s16le".to_string());
    args.push(wav_path.to_string_lossy().into_owned());
    args
}

pub fn build_ascii_temp_wav_path(tmp_dir: &Path) -> PathBuf {
    tmp_dir.join(format!("whisper_{}.wav", uuid::Uuid::new_v4().simple()))
}

async fn read_capped_stdout(
    stdout: Option<tokio::process::ChildStdout>,
    max_bytes: usize,
) -> String {
    let Some(mut out) = stdout else {
        return String::new();
    };
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    while let Ok(n) = out.read(&mut chunk).await {
        if n == 0 {
            break;
        }
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            continue;
        }
        let take = n.min(remaining);
        buf.extend_from_slice(&chunk[..take]);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

async fn run_command_with_cancel(
    mut cmd: tokio::process::Command,
    cancel: Option<&CancellationToken>,
    timeout: std::time::Duration,
) -> MediaResult<(std::process::ExitStatus, String, String)> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| MediaError::ProcessFailed(format!("Failed to spawn subprocess: {e}")))?;
    let _job_guard = ProcessJobGuard::attach(&child);

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stdout_task = tokio::spawn(read_capped_stdout(stdout, MAX_WHISPER_STDOUT_BYTES));
    let stderr_task = tokio::spawn(read_capped_stderr(stderr, MAX_STDERR_BYTES));

    let status = if let Some(token) = cancel {
        tokio::select! {
            _ = token.cancelled() => {
                kill_process_tree(&mut child).await;
                stdout_task.abort();
                stderr_task.abort();
                let _ = stdout_task.await;
                let _ = stderr_task.await;
                return Err(MediaError::Cancelled);
            }
            res = tokio::time::timeout(timeout, child.wait()) => {
                match res {
                    Ok(wait_res) => {
                        wait_res.map_err(|e| MediaError::ProcessFailed(format!("Failed waiting for process: {e}")))?
                    }
                    Err(_) => {
                        kill_process_tree(&mut child).await;
                        stdout_task.abort();
                        stderr_task.abort();
                        let _ = stdout_task.await;
                        let _ = stderr_task.await;
                        return Err(MediaError::Timeout(timeout.as_secs()));
                    }
                }
            }
        }
    } else {
        match tokio::time::timeout(timeout, child.wait()).await {
            Ok(wait_res) => {
                wait_res.map_err(|e| MediaError::ProcessFailed(format!("Failed waiting for process: {e}")))?
            }
            Err(_) => {
                kill_process_tree(&mut child).await;
                stdout_task.abort();
                stderr_task.abort();
                let _ = stdout_task.await;
                let _ = stderr_task.await;
                return Err(MediaError::Timeout(timeout.as_secs()));
            }
        }
    };

    let out_str = stdout_task.await.unwrap_or_default();
    let err_str = stderr_task.await.unwrap_or_default();
    Ok((status, out_str, err_str))
}

fn build_whisper_cmd(
    bin_path: &Path,
    model_path: &Path,
    wav_path: &Path,
    language: Option<&str>,
    use_gpu: bool,
    json_output_prefix: Option<&Path>,
) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(bin_path);
    cmd.arg("-m").arg(model_path);
    cmd.arg("-f").arg(wav_path);
    if let Some(lang) = language {
        let trimmed = lang.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto") {
            cmd.arg("-l").arg(trimmed);
        }
    }
    if !use_gpu {
        cmd.arg("--no-gpu");
    }
    if let Some(prefix) = json_output_prefix {
        cmd.arg("-ojf").arg("-of").arg(prefix);
    }
    cmd.arg("-np");
    cmd
}

pub async fn transcribe_media(
    config: &AppConfig,
    req: &WhisperTranscribeRequest,
    hardware: Option<&HardwareProfile>,
    cancel: Option<CancellationToken>,
    mut on_progress: impl FnMut(u8, &str),
) -> MediaResult<(Vec<SubtitleCue>, WhisperTranscribeResponse)> {
    let started = Instant::now();
    let media_path = PathBuf::from(&req.media_path);
    if !media_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Media file not found: {}",
            req.media_path
        )));
    }

    let model_spec = find_model(&req.model_id).ok_or_else(|| {
        MediaError::InvalidInput(format!("Unknown Whisper model id: {}", req.model_id))
    })?;
    let model_path = config.whisper_models_dir().join(model_spec.filename);
    if !model_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Whisper model '{}' is not installed at {}",
            req.model_id,
            model_path.display()
        )));
    }

    let (bin_opt, _source, sha_status) = resolve_whisper_binary(config);
    let bin_path = bin_opt.ok_or_else(|| {
        if sha_status == Some(false) {
            MediaError::BinaryNotFound(
                "Managed whisper-cli failed SHA-256 verification".to_string(),
            )
        } else {
            MediaError::BinaryNotFound("whisper-cli".to_string())
        }
    })?;

    let tmp_dir = config.whisper_tmp_dir();
    std::fs::create_dir_all(&tmp_dir)?;
    let ascii_wav = build_ascii_temp_wav_path(&tmp_dir);
    let _wav_guard = TempFileGuard(ascii_wav.clone());

    if req.vocal_isolation {
        if let Some(onnx_path) =
            discover_vocal_isolation_onnx_model(&config.vocal_isolation_models_dir())
        {
            tracing::info!(
                model = %onnx_path.display(),
                "Discovered optional vocal isolation ONNX model; falling back to FFmpeg filter chain"
            );
        } else {
            tracing::info!(
                "No vocal isolation ONNX model found; using FFmpeg vocal isolation filter chain"
            );
        }
    }

    on_progress(10, "Extracting 16 kHz mono audio...");
    let ffmpeg_bin = find_binary("ffmpeg");
    let ff_args = build_whisper_audio_extract_args(&media_path, &ascii_wav, req.vocal_isolation);
    let mut ff_cmd = tokio::process::Command::new(&ffmpeg_bin);
    ff_cmd.args(&ff_args);

    let (ff_status, _ff_out, ff_err) = run_command_with_cancel(
        ff_cmd,
        cancel.as_ref(),
        std::time::Duration::from_secs(300),
    )
    .await?;
    if !ff_status.success() {
        return Err(MediaError::ProcessFailed(format!(
            "FFmpeg audio extraction failed (code {:?}): {}",
            ff_status.code(),
            ff_err.trim()
        )));
    }

    let primary_gpu = select_primary_gpu(hardware);
    let gpu_vram_gb = primary_gpu
        .and_then(|g| g.vram_mb)
        .map(|mb| mb as f64 / 1024.0)
        .unwrap_or(0.0);
    let want_gpu = req
        .use_gpu
        .unwrap_or_else(|| primary_gpu.is_some() && gpu_vram_gb >= model_spec.min_vram_gb);

    let (json_output_prefix, _json_guard) = if req.word_timestamps {
        let prefix = tmp_dir.join(format!("whisper_{}", uuid::Uuid::new_v4().simple()));
        let mut json_os = prefix.as_os_str().to_os_string();
        json_os.push(".json");
        let json_path = PathBuf::from(json_os);
        (Some(prefix), Some(TempFileGuard(json_path)))
    } else {
        (None, None)
    };

    on_progress(
        35,
        if want_gpu {
            "Running Whisper transcription (GPU)..."
        } else {
            "Running Whisper transcription (CPU)..."
        },
    );

    let (status, stdout, stderr) = run_command_with_cancel(
        build_whisper_cmd(
            &bin_path,
            &model_path,
            &ascii_wav,
            req.language.as_deref(),
            want_gpu,
            json_output_prefix.as_deref(),
        ),
        cancel.as_ref(),
        std::time::Duration::from_secs(3600),
    )
    .await?;

    let (final_stdout, used_gpu, gpu_fallback_to_cpu, fallback_reason) = if status.success() {
        (stdout, want_gpu, false, None)
    } else if want_gpu {
        let reason = format!(
            "GPU run failed (exit {:?}): {}",
            status.code(),
            stderr.trim()
        );
        tracing::warn!(reason = %reason, "Whisper GPU run failed; retrying once on CPU");
        on_progress(55, "GPU failed; retrying transcription on CPU...");

        let (cpu_status, cpu_stdout, cpu_stderr) = run_command_with_cancel(
            build_whisper_cmd(
                &bin_path,
                &model_path,
                &ascii_wav,
                req.language.as_deref(),
                false,
                json_output_prefix.as_deref(),
            ),
            cancel.as_ref(),
            std::time::Duration::from_secs(3600),
        )
        .await?;

        if !cpu_status.success() {
            return Err(MediaError::ProcessFailed(format!(
                "Whisper failed on GPU ({reason}) and CPU fallback (exit {:?}): {}",
                cpu_status.code(),
                cpu_stderr.trim()
            )));
        }
        (cpu_stdout, false, true, Some(reason))
    } else {
        return Err(MediaError::ProcessFailed(format!(
            "Whisper transcription failed (exit {:?}): {}",
            status.code(),
            stderr.trim()
        )));
    };

    on_progress(90, "Parsing Whisper timestamps...");
    let cues = if let Some(ref prefix) = json_output_prefix {
        let mut json_os = prefix.as_os_str().to_os_string();
        json_os.push(".json");
        let json_path = PathBuf::from(json_os);
        match std::fs::read_to_string(&json_path) {
            Ok(raw_json) => match parse_whisper_json_full_cues(&raw_json) {
                Ok(parsed) => parsed,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        path = %json_path.display(),
                        "Failed to parse Whisper -ojf JSON; falling back to stdout timestamps"
                    );
                    parse_whisper_output_cues(&final_stdout)
                }
            },
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    path = %json_path.display(),
                    "Whisper -ojf JSON file missing or unreadable; falling back to stdout timestamps"
                );
                parse_whisper_output_cues(&final_stdout)
            }
        }
    } else {
        parse_whisper_output_cues(&final_stdout)
    };
    let duration_ms = started.elapsed().as_millis() as u64;

    on_progress(100, "Transcription complete.");
    let response = WhisperTranscribeResponse {
        project_id: req.project_id.clone(),
        cue_count: cues.len(),
        used_gpu,
        gpu_fallback_to_cpu,
        fallback_reason,
        duration_ms,
    };
    Ok((cues, response))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn sha256_of(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        digest_to_hex(hasher.finalize())
    }

    #[test]
    fn whisper_timestamp_re_compiles() {
        assert!(whisper_timestamp_re().is_some());
    }

    #[test]
    fn parse_whisper_output_cues_parses_arabic_and_english_and_skips_blanks() {
        let output = "\
whisper_init_from_file: loading model
[00:00:01.000 --> 00:00:03.500]  Hello world!
[00:00:03.600 --> 00:00:04.000]   
[00:00:05,250 --> 00:00:05,260] مرحباً بالعالم
";
        let cues = parse_whisper_output_cues(output);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].id, 1);
        assert_eq!(cues[0].start_ms, 1000);
        assert_eq!(cues[0].end_ms, 3500);
        assert_eq!(cues[0].text, "Hello world!");

        assert_eq!(cues[1].id, 2);
        assert_eq!(cues[1].start_ms, 5250);
        assert_eq!(cues[1].end_ms, 5300); // clamped to >= start_ms + 50
        assert_eq!(cues[1].text, "مرحباً بالعالم");
    }

    #[test]
    fn build_ascii_temp_wav_path_is_pure_ascii() {
        let tmp = PathBuf::from("C:\\tmp\\subnova");
        let wav = build_ascii_temp_wav_path(&tmp);
        let name = wav
            .file_name()
            .and_then(|n| n.to_str())
            .expect("valid file name");
        assert!(name.is_ascii(), "expected pure ASCII temp name, got {name}");
        assert!(name.ends_with(".wav"));
    }

    #[test]
    fn temp_file_guard_removes_file_on_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file_path = dir.path().join("temp_test.wav");
        std::fs::write(&file_path, b"wav").expect("write");
        assert!(file_path.exists());
        {
            let _guard = TempFileGuard(file_path.clone());
            assert!(file_path.exists());
        }
        assert!(!file_path.exists());
    }

    #[tokio::test]
    async fn download_file_verified_rejects_bad_sha256_and_cleans_up() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/model.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"corrupted payload".to_vec()))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("model.bin");
        let wrong_sha = "0000000000000000000000000000000000000000000000000000000000000000";

        let res = download_file_verified(
            &format!("{}/model.bin", server.uri()),
            &dest,
            wrong_sha,
            None,
            |_, _, _| {},
        )
        .await;
        assert!(res.is_err());
        assert!(!dest.exists());

        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read_dir")
            .filter_map(|e| e.ok())
            .collect();
        assert!(leftovers.is_empty(), "expected no leftover temp files");
    }

    #[tokio::test]
    async fn download_file_verified_succeeds_with_matching_sha256() {
        let body = b"valid whisper weights bytes".to_vec();
        let expected_sha = sha256_of(&body);

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/model.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("model.bin");
        let mut saw_100 = false;

        let (bytes, actual_sha) = download_file_verified(
            &format!("{}/model.bin", server.uri()),
            &dest,
            &expected_sha,
            None,
            |_done, _total, pct| {
                if pct == 100 {
                    saw_100 = true;
                }
            },
        )
        .await
        .expect("download should succeed");

        assert_eq!(bytes, body.len() as u64);
        assert_eq!(actual_sha, expected_sha);
        assert!(saw_100);
        assert_eq!(std::fs::read(&dest).expect("read"), body);
    }

    #[tokio::test]
    async fn download_file_verified_resumes_from_part_with_range_206() {
        let full_body = b"first-half-of-model|second-half-of-model".to_vec();
        let split = 19usize;
        let first_half = &full_body[..split];
        let second_half = &full_body[split..];
        let expected_sha = sha256_of(&full_body);

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/model.bin"))
            .and(wiremock::matchers::header(
                "range",
                format!("bytes={split}-").as_str(),
            ))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header(
                        "content-range",
                        format!("bytes {split}-{}/{}", full_body.len() - 1, full_body.len())
                            .as_str(),
                    )
                    .set_body_bytes(second_half.to_vec()),
            )
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("model.bin");
        let part = part_path_for(&dest);
        std::fs::write(&part, first_half).expect("write partial");

        let mut saw_100 = false;
        let (bytes, actual_sha) = download_file_verified(
            &format!("{}/model.bin", server.uri()),
            &dest,
            &expected_sha,
            None,
            |_done, total, pct| {
                assert_eq!(total, full_body.len() as u64);
                if pct == 100 {
                    saw_100 = true;
                }
            },
        )
        .await
        .expect("resume download should succeed");

        assert_eq!(bytes, full_body.len() as u64);
        assert_eq!(actual_sha, expected_sha);
        assert!(saw_100);
        assert_eq!(std::fs::read(&dest).expect("read dest"), full_body);
        assert!(!part.exists(), ".part file should be removed after rename");
    }

    #[tokio::test]
    async fn download_file_verified_restarts_when_server_ignores_range_with_200() {
        let full_body = b"fresh-complete-model-payload".to_vec();
        let expected_sha = sha256_of(&full_body);

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/model.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(full_body.clone()))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("model.bin");
        let part = part_path_for(&dest);
        std::fs::write(&part, b"stale-partial").expect("write stale partial");

        let (bytes, actual_sha) = download_file_verified(
            &format!("{}/model.bin", server.uri()),
            &dest,
            &expected_sha,
            None,
            |_, _, _| {},
        )
        .await
        .expect("restart on 200 should succeed");

        assert_eq!(bytes, full_body.len() as u64);
        assert_eq!(actual_sha, expected_sha);
        assert_eq!(std::fs::read(&dest).expect("read dest"), full_body);
        assert!(!part.exists(), ".part file should be removed after rename");
    }

    #[tokio::test]
    async fn download_file_verified_cancellation_preserves_part_and_resumes() {
        let full_body = b"part-one-bytes|part-two-bytes".to_vec();
        let split = 15usize;
        let first_half = &full_body[..split];
        let second_half = &full_body[split..];
        let expected_sha = sha256_of(&full_body);

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/model.bin"))
            .and(wiremock::matchers::header(
                "range",
                format!("bytes={split}-").as_str(),
            ))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header(
                        "content-range",
                        format!("bytes {split}-{}/{}", full_body.len() - 1, full_body.len())
                            .as_str(),
                    )
                    .set_body_bytes(second_half.to_vec()),
            )
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().expect("tempdir");
        let dest = dir.path().join("model.bin");
        let part = part_path_for(&dest);
        std::fs::write(&part, first_half).expect("write partial");

        let token = CancellationToken::new();
        token.cancel();

        let err = download_file_verified(
            &format!("{}/model.bin", server.uri()),
            &dest,
            &expected_sha,
            Some(token),
            |_, _, _| {},
        )
        .await
        .expect_err("cancelled download should return Err");

        assert!(matches!(err, MediaError::Cancelled));
        assert!(part.exists(), ".part file must be preserved on cancellation");
        assert_eq!(std::fs::read(&part).expect("read part"), first_half);
        assert!(!dest.exists());

        let (bytes, actual_sha) = download_file_verified(
            &format!("{}/model.bin", server.uri()),
            &dest,
            &expected_sha,
            None,
            |_, _, _| {},
        )
        .await
        .expect("subsequent resume should succeed");

        assert_eq!(bytes, full_body.len() as u64);
        assert_eq!(actual_sha, expected_sha);
        assert_eq!(std::fs::read(&dest).expect("read dest"), full_body);
        assert!(!part.exists());
    }

    #[test]
    fn extract_whisper_zip_safe_rejects_zip_slip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip_path = dir.path().join("evil.zip");
        let dest_dir = dir.path().join("out");

        let file = std::fs::File::create(&zip_path).expect("create zip");
        let mut writer = ZipWriter::new(file);
        writer
            .start_file("../evil.exe", SimpleFileOptions::default())
            .expect("start_file");
        writer.write_all(b"boom").expect("write");
        writer.finish().expect("finish");

        let err = extract_whisper_zip_safe(&zip_path, &dest_dir);
        assert!(err.is_err());
        assert!(!dir.path().join("evil.exe").exists());
    }

    #[test]
    fn extract_whisper_zip_safe_extracts_exe_and_dlls() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip_path = dir.path().join("whisper.zip");
        let dest_dir = dir.path().join("bin");

        let exe_name = whisper_exe_name();
        let file = std::fs::File::create(&zip_path).expect("create zip");
        let mut writer = ZipWriter::new(file);

        for (entry_name, content) in [
            (format!("Release/{exe_name}"), b"exe-bytes".as_slice()),
            ("Release/whisper.dll".to_string(), b"whisper-dll".as_slice()),
            ("Release/ggml.dll".to_string(), b"ggml-dll".as_slice()),
            ("Release/README.txt".to_string(), b"ignore me".as_slice()),
        ] {
            writer
                .start_file(&entry_name, SimpleFileOptions::default())
                .expect("start_file");
            writer.write_all(content).expect("write");
        }
        writer.finish().expect("finish");

        let extracted = extract_whisper_zip_safe(&zip_path, &dest_dir).expect("extract");
        assert_eq!(extracted, dest_dir.join(exe_name));
        assert_eq!(std::fs::read(&extracted).expect("read exe"), b"exe-bytes");
        assert_eq!(
            std::fs::read(dest_dir.join("whisper.dll")).expect("read whisper.dll"),
            b"whisper-dll"
        );
        assert_eq!(
            std::fs::read(dest_dir.join("ggml.dll")).expect("read ggml.dll"),
            b"ggml-dll"
        );
        assert!(!dest_dir.join("README.txt").exists());
    }

    #[test]
    fn get_whisper_status_detects_installed_model_and_missing_binary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut config = AppConfig::for_test(dir.path(), None);
        config.data_dir = dir.path().join("isolated_data");
        std::fs::create_dir_all(config.whisper_models_dir()).expect("mkdir models");
        let base_path = config.whisper_models_dir().join("ggml-base.bin");
        std::fs::write(&base_path, b"weights").expect("write model");

        let status = get_whisper_status(&config, None);
        let base = status
            .models
            .iter()
            .find(|m| m.id == "base")
            .expect("base model present");
        assert!(base.installed);
        assert_eq!(
            base.local_path.as_deref(),
            Some(base_path.to_string_lossy().as_ref())
        );

        let small = status
            .models
            .iter()
            .find(|m| m.id == "small")
            .expect("small model present");
        assert!(!small.installed);
        assert!(small.local_path.is_none());

        assert_eq!(
            status.whisper_dir,
            config.whisper_dir().to_string_lossy().as_ref()
        );
        // Binary may or may not exist in system PATH; assert consistent fields.
        assert_eq!(status.binary_installed, status.binary_path.is_some());
    }

    #[test]
    fn parse_whisper_json_full_cues_merges_subwords_and_skips_special_tokens() {
        let json = r#"{
            "transcription": [
                {
                    "offsets": { "from": 1000, "to": 2800 },
                    "text": " Playing together",
                    "tokens": [
                        { "text": "[_BEG_]", "offsets": { "from": 1000, "to": 1000 }, "p": 0.99 },
                        { "text": " Play", "offsets": { "from": 1000, "to": 1400 }, "p": 0.90 },
                        { "text": "ing", "offsets": { "from": 1400, "to": 1700 }, "p": 0.80 },
                        { "text": " together", "offsets": { "from": 1750, "to": 2700 }, "p": 0.95 },
                        { "text": "<_TT_140>", "offsets": { "from": 2700, "to": 2800 }, "p": 1.0 }
                    ]
                },
                {
                    "offsets": { "from": 3000, "to": 4200 },
                    "text": "مرحباً بالعالم",
                    "tokens": [
                        { "text": "مرحباً", "offsets": { "from": 3000, "to": 3500 }, "p": 0.92 },
                        { "text": " بالعالم", "offsets": { "from": 3550, "to": 4200 }, "p": 0.88 }
                    ]
                },
                {
                    "offsets": { "from": 5000, "to": 5500 },
                    "text": "   "
                }
            ]
        }"#;

        let cues = parse_whisper_json_full_cues(json).expect("valid whisper json");
        assert_eq!(cues.len(), 2);

        assert_eq!(cues[0].id, 1);
        assert_eq!(cues[0].start_ms, 1000);
        assert_eq!(cues[0].end_ms, 2800);
        assert_eq!(cues[0].text, "Playing together");
        let w0 = cues[0].word_timings.as_ref().expect("word_timings present");
        assert_eq!(w0.len(), 2);
        assert_eq!(w0[0].word, "Playing");
        assert_eq!(w0[0].start_ms, 1000);
        assert_eq!(w0[0].end_ms, 1700);
        assert!(w0[0].probability.expect("prob") > 0.84 && w0[0].probability.expect("prob") < 0.86);
        assert_eq!(w0[1].word, "together");
        assert_eq!(w0[1].start_ms, 1750);
        assert_eq!(w0[1].end_ms, 2700);

        assert_eq!(cues[1].id, 2);
        let w1 = cues[1].word_timings.as_ref().expect("arabic word_timings");
        assert_eq!(w1.len(), 2);
        assert_eq!(w1[0].word, "مرحباً");
        assert_eq!(w1[1].word, "بالعالم");
    }

    #[test]
    fn parse_whisper_json_full_cues_rejects_invalid_json() {
        assert!(parse_whisper_json_full_cues("{not-json").is_err());
        assert!(parse_whisper_json_full_cues(r#"{"other": []}"#).is_err());
    }

    #[test]
    fn discover_vocal_isolation_onnx_model_finds_onnx_or_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(discover_vocal_isolation_onnx_model(&dir.path().join("missing")).is_none());
        assert!(discover_vocal_isolation_onnx_model(dir.path()).is_none());

        std::fs::write(dir.path().join("readme.txt"), b"info").expect("write txt");
        assert!(discover_vocal_isolation_onnx_model(dir.path()).is_none());

        let onnx = dir.path().join("uvr_mdx.onnx");
        std::fs::write(&onnx, b"onnx-stub").expect("write onnx");
        assert_eq!(discover_vocal_isolation_onnx_model(dir.path()), Some(onnx));
    }

    #[test]
    fn build_whisper_audio_extract_args_toggles_vocal_isolation_filter() {
        let media = Path::new("input.mkv");
        let wav = Path::new("out.wav");

        let plain = build_whisper_audio_extract_args(media, wav, false);
        assert!(!plain.iter().any(|a| a == "-af"));
        assert_eq!(plain.last().map(String::as_str), Some("out.wav"));

        let isolated = build_whisper_audio_extract_args(media, wav, true);
        let af_idx = isolated.iter().position(|a| a == "-af").expect("-af present");
        assert_eq!(
            isolated.get(af_idx + 1).map(String::as_str),
            Some("highpass=f=120,lowpass=f=7500,afftdn=nf=-25")
        );
    }
}
