use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;
use zip::ZipArchive;

use super::downloader::{
    check_disk_space, download_file_resumable, required_disk_bytes, DownloadController,
};
use super::{
    BackendKind, DownloadPhase, DownloadProgressEvent, EngineReleaseSpec, LocalAiError,
    LocalAiResult,
};

const SELF_TEST_TIMEOUT: Duration = Duration::from_secs(15);
const SPAWN_LOCK_MAX_ATTEMPTS: usize = 4;
const SPAWN_LOCK_RETRY_DELAY: Duration = Duration::from_millis(350);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfTestOutcome {
    Passed,
    GpuFailedCpuModeWorked { reason: String },
    NeedsCpuBinaryFallback { reason: String },
}

fn is_transient_spawn_lock(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(32) || err.kind() == std::io::ErrorKind::PermissionDenied
}

async fn spawn_with_lock_retry<T, F>(mut op: F) -> std::io::Result<T>
where
    F: FnMut() -> std::io::Result<T>,
{
    let mut attempt = 0usize;
    loop {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) => {
                attempt += 1;
                if attempt >= SPAWN_LOCK_MAX_ATTEMPTS || !is_transient_spawn_lock(&err) {
                    return Err(err);
                }
                tokio::time::sleep(SPAWN_LOCK_RETRY_DELAY).await;
            }
        }
    }
}

fn validate_safe_relative_path(raw_name: &str, enclosed: Option<&Path>) -> LocalAiResult<PathBuf> {
    if raw_name.contains('\0') {
        return Err(LocalAiError::Install(format!(
            "Unsafe zip entry containing NUL byte: {raw_name}"
        )));
    }

    if raw_name.starts_with('/') || raw_name.starts_with('\\') {
        return Err(LocalAiError::Install(format!(
            "Unsafe absolute zip entry rejected: {raw_name}"
        )));
    }

    let raw_path = Path::new(raw_name);
    for comp in raw_path.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(LocalAiError::Install(format!(
                    "Unsafe zip entry path traversal rejected: {raw_name}"
                )));
            }
            Component::Normal(_) | Component::CurDir => {}
        }
    }

    let Some(safe_rel) = enclosed else {
        return Err(LocalAiError::Install(format!(
            "Unsafe zip entry rejected by enclosed_name: {raw_name}"
        )));
    };

    for comp in safe_rel.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(LocalAiError::Install(format!(
                    "Unsafe normalized zip entry rejected: {raw_name}"
                )));
            }
        }
    }

    Ok(safe_rel.to_path_buf())
}

pub fn extract_zip_safe(zip_path: &Path, dest_dir: &Path) -> LocalAiResult<Vec<PathBuf>> {
    std::fs::create_dir_all(dest_dir)?;

    let file = std::fs::File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| LocalAiError::Install(format!("Failed to open zip archive {}: {e}", zip_path.display())))?;

    let mut extracted = Vec::new();

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| LocalAiError::Install(format!("Failed to read zip entry #{i}: {e}")))?;

        let raw_name = entry.name().to_string();

        if entry
            .unix_mode()
            .is_some_and(|mode| (mode & 0o170000) == 0o120000)
        {
            return Err(LocalAiError::Install(format!(
                "Unsafe symlink zip entry rejected: {raw_name}"
            )));
        }

        let enclosed = entry.enclosed_name();
        let rel_path = validate_safe_relative_path(&raw_name, enclosed.as_deref())?;
        let out_path = dest_dir.join(&rel_path);

        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        extracted.push(out_path);
    }

    Ok(extracted)
}

fn names_match(file_name: &std::ffi::OsStr, target: &str) -> bool {
    let candidate = file_name.to_string_lossy();
    if cfg!(windows) {
        candidate.eq_ignore_ascii_case(target)
    } else {
        candidate == target
    }
}

fn find_exe_recursive(dir: &Path, exe_name: &str) -> LocalAiResult<Option<PathBuf>> {
    let direct = dir.join(exe_name);
    if direct.is_file() {
        return Ok(Some(direct));
    }

    let entries = std::fs::read_dir(dir)?;
    let mut subdirs = Vec::new();

    for entry_res in entries {
        let entry = entry_res?;
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name() {
                if names_match(name, exe_name) {
                    return Ok(Some(path));
                }
            }
        } else if path.is_dir() {
            subdirs.push(path);
        }
    }

    for sub in subdirs {
        if let Some(found) = find_exe_recursive(&sub, exe_name)? {
            return Ok(Some(found));
        }
    }

    Ok(None)
}

#[allow(clippy::too_many_arguments)]
pub async fn install_engine_release<F>(
    client: &reqwest::Client,
    task_id: &str,
    release: &EngineReleaseSpec,
    bin_dir: &Path,
    tmp_dir: &Path,
    controller: &DownloadController,
    skip_disk_check: bool,
    mut on_progress: F,
) -> LocalAiResult<PathBuf>
where
    F: FnMut(DownloadProgressEvent),
{
    if release.archives.is_empty() {
        return Err(LocalAiError::Install(format!(
            "Engine release {} has no archives to install",
            release.tag
        )));
    }

    tokio::fs::create_dir_all(tmp_dir).await?;
    tokio::fs::create_dir_all(bin_dir).await?;

    let combined_size = release
        .archives
        .iter()
        .fold(0u64, |acc, archive| acc.saturating_add(archive.size_bytes));

    if !skip_disk_check {
        let required = required_disk_bytes(combined_size);
        check_disk_space(bin_dir, required)?;
        if tmp_dir != bin_dir {
            check_disk_space(tmp_dir, required)?;
        }
    }

    let mut archive_paths = Vec::with_capacity(release.archives.len());

    for archive in &release.archives {
        let dest_archive = tmp_dir.join(&archive.filename);
        let label = format!("تحميل محرك الذكاء ({})", archive.filename);
        let downloaded = download_file_resumable(
            client,
            task_id,
            &archive.filename,
            &label,
            &archive.url,
            &dest_archive,
            archive.size_bytes,
            &archive.sha256,
            controller,
            true,
            &mut on_progress,
        )
        .await?;
        archive_paths.push(downloaded);
    }

    on_progress(DownloadProgressEvent {
        task_id: task_id.to_string(),
        item_id: release.tag.clone(),
        item_label_ar: "فك ضغط ملفات المحرك".to_string(),
        phase: DownloadPhase::Extracting,
        downloaded_bytes: combined_size,
        total_bytes: combined_size,
        percent: 100.0,
        speed_mb_s: 0.0,
        eta_secs: None,
        error: None,
    });

    let dest_owned = bin_dir.to_path_buf();
    let archives_owned = archive_paths.clone();
    tokio::task::spawn_blocking(move || -> LocalAiResult<()> {
        for zip_path in &archives_owned {
            extract_zip_safe(zip_path, &dest_owned)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| LocalAiError::Install(format!("Archive extraction task failed: {e}")))??;

    for zip_path in &archive_paths {
        let _ = tokio::fs::remove_file(zip_path).await;
    }

    let exe_name = release.exe_name.clone();
    let bin_owned = bin_dir.to_path_buf();
    let found = tokio::task::spawn_blocking(move || find_exe_recursive(&bin_owned, &exe_name))
        .await
        .map_err(|e| LocalAiError::Install(format!("Executable lookup task failed: {e}")))??;

    found.ok_or_else(|| {
        LocalAiError::Install(format!(
            "Executable {} not found after extracting release {}",
            release.exe_name, release.tag
        ))
    })
}

async fn run_probe(exe_path: &Path, args: &[&str]) -> Result<(), String> {
    let child = spawn_with_lock_retry(|| {
        let mut cmd = Command::new(exe_path);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        cmd.spawn()
    })
    .await
    .map_err(|e| format!("Failed to spawn {}: {e}", exe_path.display()))?;

    let output = tokio::time::timeout(SELF_TEST_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| format!("Self-test timed out after {}s", SELF_TEST_TIMEOUT.as_secs()))?
        .map_err(|e| format!("Failed to wait on {}: {e}", exe_path.display()))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };

    let code_str = output
        .status
        .code()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "terminated".to_string());

    if detail.is_empty() {
        Err(format!("Exited with status {code_str}"))
    } else {
        let truncated: String = detail.chars().take(400).collect();
        Err(format!("Exited with status {code_str}: {truncated}"))
    }
}

pub async fn self_test_engine(exe_path: &Path, backend: BackendKind) -> LocalAiResult<SelfTestOutcome> {
    match run_probe(exe_path, &["--list-devices"]).await {
        Ok(()) => Ok(SelfTestOutcome::Passed),
        Err(primary_reason) => {
            if backend.is_gpu() {
                match run_probe(exe_path, &["--device", "none", "--list-devices"]).await {
                    Ok(()) => Ok(SelfTestOutcome::GpuFailedCpuModeWorked {
                        reason: primary_reason,
                    }),
                    Err(cpu_reason) => Ok(SelfTestOutcome::NeedsCpuBinaryFallback {
                        reason: format!(
                            "{primary_reason}; CPU-mode retry also failed: {cpu_reason}"
                        ),
                    }),
                }
            } else {
                Ok(SelfTestOutcome::NeedsCpuBinaryFallback {
                    reason: primary_reason,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArchiveSpec;
    use sha2::{Digest, Sha256};
    use std::io::Write;
    use tempfile::tempdir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut buf);
            let options = SimpleFileOptions::default();
            for (name, content) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(content).unwrap();
            }
            writer.finish().unwrap();
        }
        buf.into_inner()
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        format!("{:x}", h.finalize())
    }

    #[tokio::test]
    async fn installs_multi_archive_release_into_same_bin_dir() {
        let server = MockServer::start().await;

        let main_zip = make_zip_bytes(&[
            ("llama-server.exe", b"FAKE_EXE"),
            ("llama.dll", b"FAKE_LLAMA_DLL"),
        ]);
        let cudart_zip = make_zip_bytes(&[
            ("cudart64_12.dll", b"FAKE_CUDART"),
            ("cublas64_12.dll", b"FAKE_CUBLAS"),
        ]);

        Mock::given(method("GET"))
            .and(path("/main.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(main_zip.clone()))
            .mount(&server)
            .await;

        Mock::given(method("GET"))
            .and(path("/cudart.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(cudart_zip.clone()))
            .mount(&server)
            .await;

        let release = EngineReleaseSpec {
            backend: BackendKind::Cuda,
            tag: "b-test".to_string(),
            exe_name: "llama-server.exe".to_string(),
            archives: vec![
                ArchiveSpec {
                    filename: "main.zip".to_string(),
                    url: format!("{}/main.zip", server.uri()),
                    size_bytes: main_zip.len() as u64,
                    sha256: sha256_hex(&main_zip),
                },
                ArchiveSpec {
                    filename: "cudart.zip".to_string(),
                    url: format!("{}/cudart.zip", server.uri()),
                    size_bytes: cudart_zip.len() as u64,
                    sha256: sha256_hex(&cudart_zip),
                },
            ],
        };

        let dir = tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        let tmp_dir = dir.path().join("tmp");
        let client = reqwest::Client::new();
        let controller = DownloadController::new();
        let mut phases = Vec::new();

        let exe_path = install_engine_release(
            &client,
            "install-1",
            &release,
            &bin_dir,
            &tmp_dir,
            &controller,
            true,
            |ev| phases.push(ev.phase),
        )
        .await
        .unwrap();

        assert_eq!(exe_path, bin_dir.join("llama-server.exe"));
        assert!(bin_dir.join("llama-server.exe").is_file());
        assert!(bin_dir.join("llama.dll").is_file());
        assert!(bin_dir.join("cudart64_12.dll").is_file());
        assert!(bin_dir.join("cublas64_12.dll").is_file());
        assert!(phases.contains(&DownloadPhase::Extracting));
    }

    #[test]
    fn rejects_zip_slip_traversal() {
        let evil_zip = make_zip_bytes(&[("../evil.txt", b"PWNED")]);
        let dir = tempdir().unwrap();
        let zip_path = dir.path().join("evil.zip");
        let dest_dir = dir.path().join("extract");
        std::fs::write(&zip_path, &evil_zip).unwrap();

        let err = extract_zip_safe(&zip_path, &dest_dir).unwrap_err();
        assert!(matches!(err, LocalAiError::Install(_)));
        assert!(!dir.path().join("evil.txt").exists());
    }

    #[tokio::test]
    async fn retries_transient_spawn_lock_and_stops_on_not_found() {
        let mut attempts = 0usize;
        let ok = spawn_with_lock_retry(|| {
            attempts += 1;
            if attempts < 3 {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "locked by AV",
                ))
            } else {
                Ok("spawned")
            }
        })
        .await;
        assert_eq!(ok.unwrap(), "spawned");
        assert_eq!(attempts, 3);

        let mut nf_attempts = 0usize;
        let err = spawn_with_lock_retry::<(), _>(|| {
            nf_attempts += 1;
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "missing binary",
            ))
        })
        .await
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(nf_attempts, 1);
    }
}
