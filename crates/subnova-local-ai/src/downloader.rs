use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{RANGE, CONTENT_RANGE};
use reqwest::StatusCode;
use sha2::{Digest, Sha256};
use sysinfo::Disks;
use tokio::fs::OpenOptions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use super::{DownloadPhase, DownloadProgressEvent, LocalAiError, LocalAiResult};

const GIB: u64 = 1024 * 1024 * 1024;
const SAFETY_MARGIN_BYTES: u64 = 2 * GIB;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);
const HASH_BUFFER_SIZE: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct DownloadController {
    paused: Arc<AtomicBool>,
    cancel_token: CancellationToken,
}

impl Default for DownloadController {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadController {
    pub fn new() -> Self {
        Self {
            paused: Arc::new(AtomicBool::new(false)),
            cancel_token: CancellationToken::new(),
        }
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn cancel(&self) {
        self.cancel_token.cancel();
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_token.is_cancelled()
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel_token.clone()
    }
}

pub fn required_disk_bytes(file_size: u64) -> u64 {
    let scaled = file_size.saturating_mul(12) / 10;
    scaled.saturating_add(SAFETY_MARGIN_BYTES)
}

pub fn part_path_for(dest_path: &Path) -> PathBuf {
    let mut os = dest_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

fn normalize_path_for_prefix_match(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s
    }
}

fn available_disk_space_for(target_dir: &Path) -> Option<u64> {
    let mut probe = target_dir;
    while !probe.exists() {
        match probe.parent() {
            Some(parent) => probe = parent,
            None => break,
        }
    }

    let resolved = std::fs::canonicalize(probe).unwrap_or_else(|_| probe.to_path_buf());
    let target_norm = normalize_path_for_prefix_match(&resolved);

    // On Windows canonicalize may prepend `\\?\`; strip it so mount points match.
    let target_clean = target_norm
        .strip_prefix("\\\\?\\")
        .unwrap_or(&target_norm)
        .to_string();

    let disks = Disks::new_with_refreshed_list();
    let mut best_match: Option<(usize, u64)> = None;

    for disk in disks.list() {
        let mount_norm = normalize_path_for_prefix_match(disk.mount_point());
        let mount_clean = mount_norm
            .strip_prefix("\\\\?\\")
            .unwrap_or(&mount_norm);
        if target_clean.starts_with(mount_clean) {
            let len = mount_clean.len();
            if best_match.map(|(best_len, _)| len > best_len).unwrap_or(true) {
                best_match = Some((len, disk.available_space()));
            }
        }
    }

    best_match.map(|(_, avail)| avail)
}

pub fn check_disk_space(target_dir: &Path, required_bytes: u64) -> LocalAiResult<()> {
    let available_bytes = available_disk_space_for(target_dir).ok_or_else(|| {
        LocalAiError::Download(format!(
            "Could not determine available disk space for {}",
            target_dir.display()
        ))
    })?;

    if available_bytes < required_bytes {
        return Err(LocalAiError::InsufficientDiskSpace {
            required_bytes,
            available_bytes,
        });
    }

    Ok(())
}

pub async fn verify_file_sha256(path: &Path, expected_hex: &str) -> LocalAiResult<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_BUFFER_SIZE];

    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }

    let digest = hasher.finalize();
    let actual = format!("{:x}", digest);

    if actual != expected {
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        return Err(LocalAiError::ChecksumMismatch {
            filename,
            expected,
            actual,
        });
    }

    Ok(())
}

fn calc_percent(downloaded: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
}

fn calc_speed_and_eta(
    session_bytes: u64,
    elapsed: Duration,
    downloaded: u64,
    total: u64,
) -> (f64, Option<u64>) {
    let secs = elapsed.as_secs_f64();
    if secs <= 0.0 || session_bytes == 0 {
        return (0.0, None);
    }
    let bytes_per_sec = session_bytes as f64 / secs;
    let speed_mb_s = bytes_per_sec / (1024.0 * 1024.0);
    let eta_secs = if total > downloaded && bytes_per_sec > 0.0 {
        Some(((total - downloaded) as f64 / bytes_per_sec).ceil() as u64)
    } else {
        None
    };
    (speed_mb_s, eta_secs)
}

fn parse_content_range_total(header_val: Option<&reqwest::header::HeaderValue>) -> Option<u64> {
    let text = header_val?.to_str().ok()?;
    let slash = text.rsplit('/').next()?.trim();
    if slash == "*" {
        return None;
    }
    slash.parse::<u64>().ok()
}

#[allow(clippy::too_many_arguments)]
fn build_progress(
    task_id: &str,
    item_id: &str,
    item_label_ar: &str,
    phase: DownloadPhase,
    downloaded_bytes: u64,
    total_bytes: u64,
    speed_mb_s: f64,
    eta_secs: Option<u64>,
    error: Option<String>,
) -> DownloadProgressEvent {
    DownloadProgressEvent {
        task_id: task_id.to_string(),
        item_id: item_id.to_string(),
        item_label_ar: item_label_ar.to_string(),
        phase,
        downloaded_bytes,
        total_bytes,
        percent: calc_percent(downloaded_bytes, total_bytes),
        speed_mb_s,
        eta_secs,
        error,
    }
}

async fn atomic_replace(src: &Path, dest: &Path) -> LocalAiResult<()> {
    match tokio::fs::rename(src, dest).await {
        Ok(()) => Ok(()),
        Err(first_err) => {
            if tokio::fs::metadata(dest).await.is_ok() {
                tokio::fs::remove_file(dest).await?;
                tokio::fs::rename(src, dest).await?;
                Ok(())
            } else {
                Err(LocalAiError::Io(first_err))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn verify_and_finalize<F>(
    part_path: &Path,
    dest_path: &Path,
    expected_sha256: &str,
    task_id: &str,
    item_id: &str,
    item_label_ar: &str,
    total_bytes: u64,
    on_progress: &mut F,
) -> LocalAiResult<PathBuf>
where
    F: FnMut(DownloadProgressEvent),
{
    on_progress(build_progress(
        task_id,
        item_id,
        item_label_ar,
        DownloadPhase::Verifying,
        total_bytes,
        total_bytes,
        0.0,
        None,
        None,
    ));

    if !expected_sha256.trim().is_empty() {
        if let Err(err) = verify_file_sha256(part_path, expected_sha256).await {
            let _ = tokio::fs::remove_file(part_path).await;
            on_progress(build_progress(
                task_id,
                item_id,
                item_label_ar,
                DownloadPhase::Failed,
                0,
                total_bytes,
                0.0,
                None,
                Some(err.to_string()),
            ));
            return Err(err);
        }
    }

    atomic_replace(part_path, dest_path).await?;

    on_progress(build_progress(
        task_id,
        item_id,
        item_label_ar,
        DownloadPhase::Completed,
        total_bytes,
        total_bytes,
        0.0,
        Some(0),
        None,
    ));

    Ok(dest_path.to_path_buf())
}

#[allow(clippy::too_many_arguments)]
pub async fn download_file_resumable<F>(
    client: &reqwest::Client,
    task_id: &str,
    item_id: &str,
    item_label_ar: &str,
    url: &str,
    dest_path: &Path,
    expected_size: u64,
    expected_sha256: &str,
    controller: &DownloadController,
    skip_disk_check: bool,
    mut on_progress: F,
) -> LocalAiResult<PathBuf>
where
    F: FnMut(DownloadProgressEvent),
{
    if controller.is_cancelled() {
        on_progress(build_progress(
            task_id,
            item_id,
            item_label_ar,
            DownloadPhase::Cancelled,
            0,
            expected_size,
            0.0,
            None,
            None,
        ));
        return Err(LocalAiError::Cancelled);
    }

    if controller.is_paused() {
        on_progress(build_progress(
            task_id,
            item_id,
            item_label_ar,
            DownloadPhase::Paused,
            0,
            expected_size,
            0.0,
            None,
            None,
        ));
        return Err(LocalAiError::Paused);
    }

    let parent_dir = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    tokio::fs::create_dir_all(parent_dir).await?;

    if !skip_disk_check {
        let required = required_disk_bytes(expected_size);
        check_disk_space(parent_dir, required)?;
    }

    let part_path = part_path_for(dest_path);
    let existing_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    if expected_size > 0 && existing_len == expected_size {
        return verify_and_finalize(
            &part_path,
            dest_path,
            expected_sha256,
            task_id,
            item_id,
            item_label_ar,
            expected_size,
            &mut on_progress,
        )
        .await;
    }

    let mut request = client.get(url);
    if existing_len > 0 {
        request = request.header(RANGE, format!("bytes={existing_len}-"));
    }

    let cancel_token = controller.cancel_token();
    let mut response = tokio::select! {
        _ = cancel_token.cancelled() => {
            on_progress(build_progress(
                task_id,
                item_id,
                item_label_ar,
                DownloadPhase::Cancelled,
                existing_len,
                expected_size,
                0.0,
                None,
                None,
            ));
            return Err(LocalAiError::Cancelled);
        }
        res = request.send() => res?,
    };

    let status = response.status();
    let (mut file, mut downloaded, total_bytes) = match status {
        StatusCode::RANGE_NOT_SATISFIABLE => {
            if existing_len > 0 && (expected_size == 0 || existing_len == expected_size) {
                let final_total = if expected_size > 0 {
                    expected_size
                } else {
                    existing_len
                };
                return verify_and_finalize(
                    &part_path,
                    dest_path,
                    expected_sha256,
                    task_id,
                    item_id,
                    item_label_ar,
                    final_total,
                    &mut on_progress,
                )
                .await;
            }
            return Err(LocalAiError::Download(format!(
                "Server returned 416 Range Not Satisfiable for {url} (existing={existing_len}, expected={expected_size})"
            )));
        }
        StatusCode::PARTIAL_CONTENT => {
            let total = if expected_size > 0 {
                expected_size
            } else {
                parse_content_range_total(response.headers().get(CONTENT_RANGE))
                    .unwrap_or_else(|| existing_len.saturating_add(response.content_length().unwrap_or(0)))
            };
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .await?;
            (f, existing_len, total)
        }
        StatusCode::OK => {
            let total = if expected_size > 0 {
                expected_size
            } else {
                response.content_length().unwrap_or(0)
            };
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part_path)
                .await?;
            (f, 0u64, total)
        }
        other => {
            return Err(LocalAiError::Download(format!(
                "HTTP {other} while downloading {url}"
            )));
        }
    };

    on_progress(build_progress(
        task_id,
        item_id,
        item_label_ar,
        DownloadPhase::Downloading,
        downloaded,
        total_bytes,
        0.0,
        None,
        None,
    ));

    let started = Instant::now();
    let mut last_emit = started;
    let mut session_bytes: u64 = 0;

    loop {
        if controller.is_paused() {
            file.flush().await?;
            drop(file);
            on_progress(build_progress(
                task_id,
                item_id,
                item_label_ar,
                DownloadPhase::Paused,
                downloaded,
                total_bytes,
                0.0,
                None,
                None,
            ));
            return Err(LocalAiError::Paused);
        }

        let maybe_chunk = tokio::select! {
            _ = cancel_token.cancelled() => {
                file.flush().await?;
                drop(file);
                on_progress(build_progress(
                    task_id,
                    item_id,
                    item_label_ar,
                    DownloadPhase::Cancelled,
                    downloaded,
                    total_bytes,
                    0.0,
                    None,
                    None,
                ));
                return Err(LocalAiError::Cancelled);
            }
            chunk_res = response.chunk() => chunk_res?,
        };

        let Some(chunk) = maybe_chunk else {
            break;
        };

        file.write_all(&chunk).await?;
        let chunk_len = chunk.len() as u64;
        downloaded = downloaded.saturating_add(chunk_len);
        session_bytes = session_bytes.saturating_add(chunk_len);

        let now = Instant::now();
        if now.duration_since(last_emit) >= PROGRESS_INTERVAL {
            let (speed_mb_s, eta_secs) =
                calc_speed_and_eta(session_bytes, now.duration_since(started), downloaded, total_bytes);
            on_progress(build_progress(
                task_id,
                item_id,
                item_label_ar,
                DownloadPhase::Downloading,
                downloaded,
                total_bytes,
                speed_mb_s,
                eta_secs,
                None,
            ));
            last_emit = now;
        }
    }

    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    let final_total = if total_bytes > 0 {
        total_bytes
    } else {
        downloaded
    };

    verify_and_finalize(
        &part_path,
        dest_path,
        expected_sha256,
        task_id,
        item_id,
        item_label_ar,
        final_total,
        &mut on_progress,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use tempfile::tempdir;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sha256_hex(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        format!("{:x}", h.finalize())
    }

    #[test]
    fn required_disk_bytes_adds_margin() {
        let size = 10 * 1024 * 1024 * 1024u64; // 10 GiB
        let required = required_disk_bytes(size);
        let expected = 12 * 1024 * 1024 * 1024u64 + 2 * 1024 * 1024 * 1024u64;
        assert_eq!(required, expected);
    }

    #[test]
    fn disk_space_guard_rejects_huge_requirement() {
        let dir = tempdir().unwrap();
        let err = check_disk_space(dir.path(), u64::MAX).unwrap_err();
        assert!(matches!(err, LocalAiError::InsufficientDiskSpace { .. }));
    }

    #[tokio::test]
    async fn resumes_partial_download_with_range_206() {
        let server = MockServer::start().await;
        let full_payload = b"Hello, resumable SubNova downloader world!";
        let expected_hash = sha256_hex(full_payload);
        let partial_len = 10usize;
        let remaining = &full_payload[partial_len..];

        Mock::given(method("GET"))
            .and(path("/model.gguf"))
            .and(header("Range", format!("bytes={partial_len}-").as_str()))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header(
                        "Content-Range",
                        format!(
                            "bytes {}-{}/{}",
                            partial_len,
                            full_payload.len() - 1,
                            full_payload.len()
                        )
                        .as_str(),
                    )
                    .set_body_bytes(remaining.to_vec()),
            )
            .mount(&server)
            .await;

        let dir = tempdir().unwrap();
        let dest = dir.path().join("model.gguf");
        let part = part_path_for(&dest);
        tokio::fs::write(&part, &full_payload[..partial_len])
            .await
            .unwrap();

        let client = reqwest::Client::new();
        let controller = DownloadController::new();
        let mut events = Vec::new();
        let url = format!("{}/model.gguf", server.uri());

        let result_path = download_file_resumable(
            &client,
            "task-1",
            "model-1",
            "نموذج تجريبي",
            &url,
            &dest,
            full_payload.len() as u64,
            &expected_hash,
            &controller,
            true,
            |ev| events.push(ev),
        )
        .await
        .unwrap();

        assert_eq!(result_path, dest);
        assert!(!part.exists());
        let written = tokio::fs::read(&dest).await.unwrap();
        assert_eq!(written.as_slice(), full_payload);
        assert!(events.iter().any(|e| e.phase == DownloadPhase::Verifying));
        assert!(events.iter().any(|e| e.phase == DownloadPhase::Completed));
    }

    #[tokio::test]
    async fn restarts_from_zero_when_server_returns_200() {
        let server = MockServer::start().await;
        let full_payload = b"Complete fresh payload ignoring range";
        let expected_hash = sha256_hex(full_payload);

        Mock::given(method("GET"))
            .and(path("/engine.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(full_payload.to_vec()))
            .mount(&server)
            .await;

        let dir = tempdir().unwrap();
        let dest = dir.path().join("engine.zip");
        let part = part_path_for(&dest);
        tokio::fs::write(&part, b"STALE_PARTIAL").await.unwrap();

        let client = reqwest::Client::new();
        let controller = DownloadController::new();
        let url = format!("{}/engine.zip", server.uri());

        let result_path = download_file_resumable(
            &client,
            "task-2",
            "engine-1",
            "محرك تجريبي",
            &url,
            &dest,
            full_payload.len() as u64,
            &expected_hash,
            &controller,
            true,
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(result_path, dest);
        let written = tokio::fs::read(&dest).await.unwrap();
        assert_eq!(written.as_slice(), full_payload);
    }

    #[tokio::test]
    async fn checksum_mismatch_deletes_part_file() {
        let server = MockServer::start().await;
        let payload = b"corrupted data bytes";
        let wrong_hash = "0000000000000000000000000000000000000000000000000000000000000000";

        Mock::given(method("GET"))
            .and(path("/bad.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.to_vec()))
            .mount(&server)
            .await;

        let dir = tempdir().unwrap();
        let dest = dir.path().join("bad.bin");
        let part = part_path_for(&dest);

        let client = reqwest::Client::new();
        let controller = DownloadController::new();
        let url = format!("{}/bad.bin", server.uri());

        let err = download_file_resumable(
            &client,
            "task-3",
            "bad-1",
            "ملف تالف",
            &url,
            &dest,
            payload.len() as u64,
            wrong_hash,
            &controller,
            true,
            |_| {},
        )
        .await
        .unwrap_err();

        assert!(matches!(err, LocalAiError::ChecksumMismatch { .. }));
        assert!(!part.exists());
        assert!(!dest.exists());
    }
}
