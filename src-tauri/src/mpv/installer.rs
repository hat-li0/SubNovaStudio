use std::borrow::Cow;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use sevenz_rust2::{ArchiveReader, EntryDecision, Password};
use sha2::{Digest, Sha256};
use subnova_core::atomic_write_bytes;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

#[allow(dead_code)]
pub const LIBMPV_RELEASE_TAG: &str = "20261210";
pub const LIBMPV_ARCHIVE_NAME: &str = "mpv-dev-x86_64-20261210-git-afd386480c.7z";
pub const LIBMPV_DOWNLOAD_URL: &str = "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z";
pub const LIBMPV_EXPECTED_SIZE: u64 = 32_156_873;
pub const LIBMPV_EXPECTED_SHA256: &str =
    "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5";

pub const LIBMPV_DLL_NAME: &str = "libmpv-2.dll";
const MAX_EXTRACTED_DLL_BYTES: u64 = 256 * 1024 * 1024;
const HASH_READ_BUFFER_SIZE: usize = 64 * 1024;

pub const BUNDLED_CAIRO_TTF: &[u8] = include_bytes!("../../../frontend/public/fonts/Cairo.ttf");

/// Resolves the canonical per-user AppData data directory on Windows when
/// writable, otherwise falls back to the supplied `AppConfig` data directory.
pub fn resolve_user_data_dir(fallback_data_dir: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let candidate = PathBuf::from(appdata).join("SubNovaStudio").join("data");
            if std::fs::create_dir_all(&candidate).is_ok() {
                return candidate;
            }
        }
    }
    fallback_data_dir.to_path_buf()
}

/// Idempotently writes the bundled `Cairo.ttf` font bytes to disk inside
/// `<resolved_data_dir>/fonts/` so `libmpv`/`libass` can shape Arabic glyphs.
pub fn materialize_cairo_font(data_dir: &Path) -> std::io::Result<PathBuf> {
    let base_dir = resolve_user_data_dir(data_dir);
    let fonts_dir = base_dir.join("fonts");
    std::fs::create_dir_all(&fonts_dir)?;
    let font_path = fonts_dir.join("Cairo.ttf");
    let up_to_date = std::fs::metadata(&font_path)
        .map(|meta| meta.is_file() && meta.len() == BUNDLED_CAIRO_TTF.len() as u64)
        .unwrap_or(false);
    if !up_to_date {
        atomic_write_bytes(&font_path, BUNDLED_CAIRO_TTF)?;
    }
    Ok(fonts_dir)
}

/// Returns the canonical target directory for on-demand `libmpv-2.dll` storage.
pub fn mpv_install_dir(data_dir: &Path) -> PathBuf {
    resolve_user_data_dir(data_dir).join("mpv")
}

/// Detects an installed `libmpv-2.dll` using deterministic search priority:
/// 1. `SUBNOVA_LIBMPV_PATH` environment variable
/// 2. `<exe_dir>/libmpv-2.dll`
/// 3. `%APPDATA%\SubNovaStudio\data\mpv\libmpv-2.dll`
/// 4. `<data_dir>/mpv/libmpv-2.dll`
/// 5. `PATH` directories
/// 6. Common Windows mpv install paths (`C:\Program Files\mpv`, `C:\mpv`)
pub fn detect_libmpv(data_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(env_val) = std::env::var_os("SUBNOVA_LIBMPV_PATH") {
        let env_path = PathBuf::from(env_val);
        if !env_path.as_os_str().is_empty() {
            candidates.push(env_path.clone());
            candidates.push(env_path.join(LIBMPV_DLL_NAME));
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            candidates.push(exe_dir.join(LIBMPV_DLL_NAME));
        }
    }

    if let Some(appdata) = std::env::var_os("APPDATA") {
        candidates.push(
            PathBuf::from(appdata)
                .join("SubNovaStudio")
                .join("data")
                .join("mpv")
                .join(LIBMPV_DLL_NAME),
        );
    }

    candidates.push(data_dir.join("mpv").join(LIBMPV_DLL_NAME));

    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            if !dir.as_os_str().is_empty() {
                candidates.push(dir.join(LIBMPV_DLL_NAME));
            }
        }
    }

    candidates.push(PathBuf::from(r"C:\Program Files\mpv").join(LIBMPV_DLL_NAME));
    candidates.push(PathBuf::from(r"C:\Program Files (x86)\mpv").join(LIBMPV_DLL_NAME));
    candidates.push(PathBuf::from(r"C:\mpv").join(LIBMPV_DLL_NAME));

    detect_libmpv_in_candidates(&candidates)
}

fn detect_libmpv_in_candidates(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

/// Strictly validates an archive entry path against Zip-Slip / path traversal,
/// root paths, UNC paths, Windows drive prefixes, and NTFS alternate data streams.
pub fn validate_archive_entry_path(entry_name: &str) -> Result<PathBuf, String> {
    if entry_name.is_empty() {
        return Err("Archive entry path is empty".to_string());
    }
    if entry_name.contains('\0') {
        return Err("Archive entry path contains NUL byte".to_string());
    }
    if entry_name.starts_with('/') || entry_name.starts_with('\\') {
        return Err(format!(
            "Archive entry path starts with root separator: {entry_name}"
        ));
    }

    for comp in Path::new(entry_name).components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Archive entry path contains unsafe component: {entry_name}"
                ));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }

    let mut clean = PathBuf::new();
    for segment in entry_name.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(format!(
                "Archive entry path contains parent traversal `..`: {entry_name}"
            ));
        }
        if segment.contains(':') {
            return Err(format!(
                "Archive entry path contains drive prefix or stream colon: {entry_name}"
            ));
        }
        clean.push(segment);
    }

    if clean.as_os_str().is_empty() {
        return Err(format!(
            "Archive entry path resolves to empty path: {entry_name}"
        ));
    }

    Ok(clean)
}

fn is_libmpv_dll_entry(clean_rel_path: &Path) -> bool {
    clean_rel_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(LIBMPV_DLL_NAME))
}

fn validate_pe_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 2 || &bytes[..2] != b"MZ" {
        return Err("File is not a valid Windows PE DLL (missing MZ header)".to_string());
    }
    Ok(())
}

fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|err| format!("Failed to open {} for hashing: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; HASH_READ_BUFFER_SIZE];
    loop {
        let n = file.read(&mut buf).map_err(|err| {
            format!(
                "Failed reading {} during SHA-256 verification: {err}",
                path.display()
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Validates every entry inside a `.7z` archive against path traversal, extracts
/// `libmpv-2.dll` (root or nested), checks PE `MZ` header, and writes atomically.
pub fn extract_libmpv_from_7z(archive_path: &Path, target_dir: &Path) -> Result<PathBuf, String> {
    let mut reader = ArchiveReader::open(archive_path, Password::empty())
        .map_err(|err| format!("Failed to open 7z archive {}: {err}", archive_path.display()))?;

    for entry in &reader.archive().files {
        let raw_name = entry.name();
        if entry.is_directory() && (raw_name == "." || raw_name == "./" || raw_name == ".\\") {
            continue;
        }
        validate_archive_entry_path(raw_name)?;
    }

    let mut extracted_bytes: Option<Vec<u8>> = None;

    reader
        .for_each_entries_with_decision(|entry, data| {
            let raw_name = entry.name();
            if entry.is_directory() {
                if raw_name != "." && raw_name != "./" && raw_name != ".\\" {
                    validate_archive_entry_path(raw_name)
                        .map_err(|msg| sevenz_rust2::Error::Other(Cow::Owned(msg)))?;
                }
                return Ok(EntryDecision::Continue);
            }

            let clean_path = validate_archive_entry_path(raw_name)
                .map_err(|msg| sevenz_rust2::Error::Other(Cow::Owned(msg)))?;

            if is_libmpv_dll_entry(&clean_path) {
                let mut buf = Vec::new();
                let mut limited = data.take(MAX_EXTRACTED_DLL_BYTES.saturating_add(1));
                limited.read_to_end(&mut buf)?;
                if (buf.len() as u64) > MAX_EXTRACTED_DLL_BYTES {
                    return Err(sevenz_rust2::Error::Other(Cow::Owned(format!(
                        "{LIBMPV_DLL_NAME} exceeds maximum allowed size ({MAX_EXTRACTED_DLL_BYTES} bytes)"
                    ))));
                }
                extracted_bytes = Some(buf);
                return Ok(EntryDecision::Stop);
            }

            Ok(EntryDecision::Continue)
        })
        .map_err(|err| format!("Failed extracting {LIBMPV_DLL_NAME} from 7z archive: {err}"))?;

    let dll_bytes = extracted_bytes.ok_or_else(|| {
        format!(
            "{LIBMPV_DLL_NAME} was not found inside archive {}",
            archive_path.display()
        )
    })?;

    validate_pe_header(&dll_bytes)?;

    std::fs::create_dir_all(target_dir).map_err(|err| {
        format!(
            "Failed to create target directory {}: {err}",
            target_dir.display()
        )
    })?;

    let dest_path = target_dir.join(LIBMPV_DLL_NAME);
    atomic_write_bytes(&dest_path, &dll_bytes)
        .map_err(|err| format!("Failed writing {}: {err}", dest_path.display()))?;

    Ok(dest_path)
}

/// Downloads the pinned official `libmpv` `.7z` release with streaming progress
/// (`0.0..=100.0`), verifies exact SHA-256 integrity, safely extracts
/// `libmpv-2.dll`, and installs it atomically into `<target_dir>/libmpv-2.dll`.
pub async fn download_and_install_libmpv<F>(
    client: &reqwest::Client,
    target_dir: &Path,
    cancel: CancellationToken,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(f32) + Send + Sync + 'static,
{
    download_and_install_libmpv_from_url(
        client,
        LIBMPV_DOWNLOAD_URL,
        LIBMPV_EXPECTED_SIZE,
        LIBMPV_EXPECTED_SHA256,
        target_dir,
        cancel,
        on_progress,
    )
    .await
}

async fn download_and_install_libmpv_from_url<F>(
    client: &reqwest::Client,
    url: &str,
    expected_size: u64,
    expected_sha256: &str,
    target_dir: &Path,
    cancel: CancellationToken,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(f32) + Send + Sync + 'static,
{
    if cancel.is_cancelled() {
        return Err("libmpv download cancelled".to_string());
    }

    tokio::fs::create_dir_all(target_dir)
        .await
        .map_err(|err| format!("Failed to create {}: {err}", target_dir.display()))?;

    let part_path = target_dir.join(format!("{LIBMPV_ARCHIVE_NAME}.part"));
    let _ = tokio::fs::remove_file(&part_path).await;

    on_progress(0.0);

    let mut response = tokio::select! {
        _ = cancel.cancelled() => {
            return Err("libmpv download cancelled".to_string());
        }
        res = client.get(url).send() => {
            res.map_err(|err| format!("Failed to request libmpv archive: {err}"))?
        }
    };

    if !response.status().is_success() {
        return Err(format!(
            "libmpv download failed with HTTP status {}",
            response.status()
        ));
    }

    let total_bytes = response
        .content_length()
        .filter(|&len| len > 0)
        .unwrap_or(expected_size.max(1));

    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|err| format!("Failed to create {}: {err}", part_path.display()))?;

    let mut downloaded: u64 = 0;
    let mut last_percent: f32 = 0.0;

    let download_result: Result<(), String> = async {
        loop {
            let chunk_opt = tokio::select! {
                _ = cancel.cancelled() => {
                    return Err("libmpv download cancelled".to_string());
                }
                chunk_res = response.chunk() => {
                    chunk_res.map_err(|err| format!("Network error downloading libmpv: {err}"))?
                }
            };

            let Some(chunk) = chunk_opt else {
                break;
            };

            file.write_all(&chunk)
                .await
                .map_err(|err| format!("Disk write error while downloading libmpv: {err}"))?;

            downloaded = downloaded.saturating_add(chunk.len() as u64);
            let pct = ((downloaded as f64 / total_bytes as f64) * 90.0).clamp(0.0, 90.0) as f32;
            if pct > last_percent {
                last_percent = pct;
                on_progress(pct);
            }
        }
        file.flush()
            .await
            .map_err(|err| format!("Failed flushing libmpv archive: {err}"))?;
        Ok(())
    }
    .await;

    drop(file);

    if let Err(err) = download_result {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(err);
    }

    let part_for_work = part_path.clone();
    let target_for_work = target_dir.to_path_buf();
    let expected_hash_owned = expected_sha256.to_string();
    let cancel_for_work = cancel.clone();

    let extracted_path = tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        let cleanup = || {
            let _ = std::fs::remove_file(&part_for_work);
        };

        if cancel_for_work.is_cancelled() {
            cleanup();
            return Err("libmpv installation cancelled".to_string());
        }

        let actual_sha256 = match compute_file_sha256(&part_for_work) {
            Ok(hex) => hex,
            Err(err) => {
                cleanup();
                return Err(err);
            }
        };

        if !actual_sha256.eq_ignore_ascii_case(expected_hash_owned.trim()) {
            cleanup();
            return Err(format!(
                "libmpv archive SHA-256 mismatch: expected {expected_hash_owned}, got {actual_sha256}"
            ));
        }

        if cancel_for_work.is_cancelled() {
            cleanup();
            return Err("libmpv installation cancelled".to_string());
        }

        let extract_res = extract_libmpv_from_7z(&part_for_work, &target_for_work);
        cleanup();
        extract_res
    })
    .await
    .map_err(|err| {
        let _ = std::fs::remove_file(&part_path);
        format!("libmpv verification/extraction task panicked: {err}")
    })??;

    on_progress(100.0);
    Ok(extracted_path)
}

/// Validates a user-supplied local DLL (existence, `.dll` extension, and Windows
/// PE `MZ` header) and atomically copies it to `<target_dir>/libmpv-2.dll`.
pub fn install_libmpv_from_local_dll(
    source_dll: &Path,
    target_dir: &Path,
) -> Result<PathBuf, String> {
    if !source_dll.is_file() {
        return Err(format!(
            "Selected DLL does not exist: {}",
            source_dll.display()
        ));
    }

    let is_dll_ext = source_dll
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"));
    if !is_dll_ext {
        return Err(format!(
            "Selected file must be a .dll library: {}",
            source_dll.display()
        ));
    }

    let bytes = std::fs::read(source_dll)
        .map_err(|err| format!("Failed reading {}: {err}", source_dll.display()))?;
    validate_pe_header(&bytes)?;

    std::fs::create_dir_all(target_dir).map_err(|err| {
        format!(
            "Failed to create target directory {}: {err}",
            target_dir.display()
        )
    })?;

    let dest_path = target_dir.join(LIBMPV_DLL_NAME);
    atomic_write_bytes(&dest_path, &bytes)
        .map_err(|err| format!("Failed copying DLL to {}: {err}", dest_path.display()))?;

    Ok(dest_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn create_test_7z(archive_path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = ArchiveWriter::create(archive_path).unwrap();
        for (name, data) in entries {
            let entry = ArchiveEntry::new_file(name);
            writer
                .push_archive_entry(entry, Some(Cursor::new(*data)))
                .unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn bundled_cairo_font_is_non_empty_ttf() {
        assert!(BUNDLED_CAIRO_TTF.len() > 100_000);
        let header = &BUNDLED_CAIRO_TTF[..4];
        assert!(header == [0x00, 0x01, 0x00, 0x00] || header == b"OTTO" || header == b"true");
    }

    #[test]
    fn validate_archive_entry_path_rejects_traversal_root_and_drive_prefixes() {
        let bad_cases = [
            "",
            "../libmpv-2.dll",
            "mpv/../../libmpv-2.dll",
            r"mpv\..\libmpv-2.dll",
            "/libmpv-2.dll",
            r"\libmpv-2.dll",
            r"\\server\share\libmpv-2.dll",
            r"C:\Windows\libmpv-2.dll",
            "C:libmpv-2.dll",
            "dir/libmpv-2.dll:ads",
            "bad\0name/libmpv-2.dll",
            ".",
        ];
        for bad in bad_cases {
            assert!(
                validate_archive_entry_path(bad).is_err(),
                "expected rejection for `{bad}`"
            );
        }

        assert_eq!(
            validate_archive_entry_path("libmpv-2.dll").unwrap(),
            PathBuf::from("libmpv-2.dll")
        );
        assert!(is_libmpv_dll_entry(
            &validate_archive_entry_path(r"nested\bin\libmpv-2.dll").unwrap()
        ));
    }

    #[test]
    fn install_from_local_dll_validates_extension_and_mz_header() {
        let tmp = TempDir::new().unwrap();
        let target_dir = tmp.path().join("target");

        assert!(
            install_libmpv_from_local_dll(&tmp.path().join("missing.dll"), &target_dir).is_err()
        );

        let txt_file = tmp.path().join("libmpv-2.txt");
        std::fs::write(&txt_file, b"MZ12345").unwrap();
        assert!(install_libmpv_from_local_dll(&txt_file, &target_dir).is_err());

        let corrupt_dll = tmp.path().join("corrupt.dll");
        std::fs::write(&corrupt_dll, b"NOT_A_PE_FILE").unwrap();
        assert!(install_libmpv_from_local_dll(&corrupt_dll, &target_dir).is_err());

        let valid_dll = tmp.path().join("custom-mpv.dll");
        let payload = b"MZ\x90\x00\x03\x00\x00\x00test-libmpv-payload";
        std::fs::write(&valid_dll, payload).unwrap();
        let installed = install_libmpv_from_local_dll(&valid_dll, &target_dir).unwrap();
        assert_eq!(installed, target_dir.join(LIBMPV_DLL_NAME));
        assert_eq!(std::fs::read(&installed).unwrap(), payload);
    }

    #[tokio::test]
    async fn download_and_install_verifies_sha256_and_succeeds() {
        let tmp = TempDir::new().unwrap();
        let archive_src = tmp.path().join("fixture.7z");
        let dll_payload = b"MZ\x90\x00wiremock-libmpv";
        create_test_7z(&archive_src, &[("x86_64/libmpv-2.dll", dll_payload)]);
        let archive_bytes = std::fs::read(&archive_src).unwrap();
        let expected_sha = compute_file_sha256(&archive_src).unwrap();

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/libmpv.7z"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes.clone()))
            .mount(&server)
            .await;

        let client = reqwest::Client::new();
        let url = format!("{}/libmpv.7z", server.uri());

        let ok_dir = tmp.path().join("ok");
        let progress_points = Arc::new(Mutex::new(Vec::<f32>::new()));
        let progress_sink = Arc::clone(&progress_points);
        let installed = download_and_install_libmpv_from_url(
            &client,
            &url,
            archive_bytes.len() as u64,
            &expected_sha,
            &ok_dir,
            CancellationToken::new(),
            move |pct| {
                progress_sink.lock().unwrap().push(pct);
            },
        )
        .await
        .unwrap();

        assert_eq!(installed, ok_dir.join(LIBMPV_DLL_NAME));
        assert_eq!(std::fs::read(&installed).unwrap(), dll_payload);
        assert_eq!(progress_points.lock().unwrap().last().copied(), Some(100.0));
    }
}
