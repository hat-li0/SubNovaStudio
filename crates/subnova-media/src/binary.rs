use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use subnova_core::{BinaryResolutionInfo, BinarySource};

pub const CREATE_NO_WINDOW: u32 = 0x08000000;

fn exe_filename(name: &str) -> String {
    if cfg!(target_os = "windows") && !name.to_ascii_lowercase().ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn target_triple() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "aarch64-pc-windows-msvc"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "x86_64-apple-darwin"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else {
        ""
    }
}

fn sidecar_filename(name: &str) -> Option<String> {
    let triple = target_triple();
    if triple.is_empty() {
        return None;
    }
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    if cfg!(target_os = "windows") {
        Some(format!("{stem}-{triple}.exe"))
    } else {
        Some(format!("{stem}-{triple}"))
    }
}

fn verify_optional_sha256(bin_path: &Path) -> Option<bool> {
    let mut os = bin_path.as_os_str().to_os_string();
    os.push(".sha256");
    let sha_path = PathBuf::from(os);
    if !sha_path.is_file() {
        return None;
    }
    let Ok(expected_raw) = std::fs::read_to_string(&sha_path) else {
        return Some(false);
    };
    let Some(expected) = expected_raw.split_whitespace().next() else {
        return Some(false);
    };
    let Ok(mut file) = std::fs::File::open(bin_path) else {
        return Some(false);
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return Some(false),
        }
    }
    let digest = hasher.finalize();
    let mut actual_hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut actual_hex, "{b:02x}");
    }
    Some(actual_hex.eq_ignore_ascii_case(expected))
}

fn find_in_path_var(exe_name: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let path_var = path_var?;
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let cand = dir.join(exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn resolve_binary_with_roots(
    name: &str,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    app_data_dir: Option<&Path>,
    path_var: Option<&OsStr>,
) -> BinaryResolutionInfo {
    let exe_name = exe_filename(name);
    let mut sidecar_candidates = Vec::new();
    if let Some(parent) = exe_dir {
        if let Some(triple_name) = sidecar_filename(name) {
            sidecar_candidates.push(parent.join(triple_name));
        }
        sidecar_candidates.push(parent.join(&exe_name));
        sidecar_candidates.push(parent.join("resources").join(&exe_name));
        sidecar_candidates.push(parent.join("resources").join("ffmpeg").join("bin").join(&exe_name));
    }
    if let Some(dir) = cwd {
        sidecar_candidates.push(dir.join("resources").join(&exe_name));
        sidecar_candidates.push(dir.join("resources").join("ffmpeg").join("bin").join(&exe_name));
    }

    for cand in sidecar_candidates {
        if cand.is_file() {
            return BinaryResolutionInfo {
                name: name.to_string(),
                available: true,
                source: BinarySource::Sidecar,
                resolved_path: Some(cand.to_string_lossy().into_owned()),
                version: String::new(),
                sha256_verified: None,
                diagnostic_code: None,
                action_hint_en: None,
                action_hint_ar: None,
            };
        }
    }

    let mut sha256_rejected = false;
    if let Some(data_dir) = app_data_dir {
        let cand = data_dir.join("bin").join(&exe_name);
        if cand.is_file() {
            match verify_optional_sha256(&cand) {
                Some(false) => {
                    tracing::warn!(path = %cand.display(), "Managed binary SHA-256 verification failed");
                    sha256_rejected = true;
                }
                sha_status => {
                    return BinaryResolutionInfo {
                        name: name.to_string(),
                        available: true,
                        source: BinarySource::ManagedAppData,
                        resolved_path: Some(cand.to_string_lossy().into_owned()),
                        version: String::new(),
                        sha256_verified: sha_status,
                        diagnostic_code: None,
                        action_hint_en: None,
                        action_hint_ar: None,
                    };
                }
            }
        }
    }

    if let Some(cand) = find_in_path_var(&exe_name, path_var) {
        return BinaryResolutionInfo {
            name: name.to_string(),
            available: true,
            source: BinarySource::SystemPath,
            resolved_path: Some(cand.to_string_lossy().into_owned()),
            version: String::new(),
            sha256_verified: if sha256_rejected { Some(false) } else { None },
            diagnostic_code: if sha256_rejected {
                Some("sha256_mismatch".to_string())
            } else {
                None
            },
            action_hint_en: if sha256_rejected {
                Some(format!(
                    "Managed {name} failed SHA-256 verification; fell back to system PATH."
                ))
            } else {
                None
            },
            action_hint_ar: if sha256_rejected {
                Some(format!(
                    "فشل التحقق من بصمة SHA-256 لملف {name} المُدار؛ تم الرجوع إلى نسخة النظام."
                ))
            } else {
                None
            },
        };
    }

    if sha256_rejected {
        BinaryResolutionInfo {
            name: name.to_string(),
            available: false,
            source: BinarySource::Missing,
            resolved_path: None,
            version: String::new(),
            sha256_verified: Some(false),
            diagnostic_code: Some("sha256_mismatch".to_string()),
            action_hint_en: Some(format!(
                "Managed {name} failed SHA-256 verification and no fallback was found. Reinstall {name} or check its .sha256 file."
            )),
            action_hint_ar: Some(format!(
                "فشل التحقق من بصمة SHA-256 لملف {name} المُدار ولم يُعثر على بديل. أعد تثبيت {name} أو تحقق من ملف .sha256."
            )),
        }
    } else {
        BinaryResolutionInfo {
            name: name.to_string(),
            available: false,
            source: BinarySource::Missing,
            resolved_path: None,
            version: String::new(),
            sha256_verified: None,
            diagnostic_code: Some("binary_missing".to_string()),
            action_hint_en: Some(format!(
                "Install {name} or place it in the application resources/bin folder and ensure it is available on PATH."
            )),
            action_hint_ar: Some(format!(
                "قم بتثبيت {name} أو وضعه داخل مجلد موارد التطبيق resources أو bin وتأكد من توفره في متغير PATH."
            )),
        }
    }
}

pub fn resolve_binary_with_diagnostics(
    name: &str,
    app_data_dir: Option<&Path>,
) -> BinaryResolutionInfo {
    let exe_path = std::env::current_exe().ok();
    let exe_dir = exe_path.as_deref().and_then(|p| p.parent());
    let cwd = std::env::current_dir().ok();
    let path_var = std::env::var_os("PATH");
    resolve_binary_with_roots(name, exe_dir, cwd.as_deref(), app_data_dir, path_var.as_deref())
}

pub fn find_binary(name: &str) -> PathBuf {
    resolve_binary_with_diagnostics(name, None)
        .resolved_path
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(name))
}

pub async fn probe_binary_detailed(
    name: &str,
    app_data_dir: Option<&Path>,
) -> BinaryResolutionInfo {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;

    let mut info = resolve_binary_with_diagnostics(name, app_data_dir);
    if !info.available {
        return info;
    }

    let bin = info
        .resolved_path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(name));
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("-version")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::process::apply_no_window(&mut cmd);

    let Ok(mut child) = cmd.spawn() else {
        info.available = false;
        info.version.clear();
        info.diagnostic_code = Some("binary_spawn_failed".to_string());
        info.action_hint_en = Some(format!(
            "Found {name} but failed to launch it. Check file permissions and antivirus exclusions."
        ));
        info.action_hint_ar = Some(format!(
            "تم العثور على {name} لكن تعذر تشغيله. تحقق من الصلاحيات وإعدادات برنامج الحماية."
        ));
        return info;
    };
    let _job_guard = crate::process::ProcessJobGuard::attach(&child);
    let stdout_pipe = child.stdout.take();

    let read_fut = async {
        let mut out_bytes = Vec::new();
        if let Some(mut so) = stdout_pipe {
            let _ = so.read_to_end(&mut out_bytes).await;
        }
        let status = child.wait().await;
        (status, out_bytes)
    };

    match tokio::time::timeout(Duration::from_secs(3), read_fut).await {
        Ok((Ok(status), out_bytes)) if status.success() => {
            let stdout = String::from_utf8_lossy(&out_bytes);
            let first = stdout.lines().next().unwrap_or("available").trim();
            info.version = first.to_string();
        }
        Ok(_) => {
            info.available = false;
            info.version.clear();
            info.diagnostic_code = Some("binary_probe_failed".to_string());
            info.action_hint_en = Some(format!(
                "{name} exited with an error during version check. Reinstall or replace the binary."
            ));
            info.action_hint_ar = Some(format!(
                "أنهى {name} فحص الإصدار بخطأ. أعد تثبيت الملف التنفيذي أو استبدله."
            ));
        }
        Err(_) => {
            crate::process::kill_process_tree(&mut child).await;
            info.available = false;
            info.version.clear();
            info.diagnostic_code = Some("binary_probe_timeout".to_string());
            info.action_hint_en = Some(format!(
                "{name} timed out during version check. Check whether the binary is blocked or corrupted."
            ));
            info.action_hint_ar = Some(format!(
                "انتهت مهلة فحص إصدار {name}. تحقق مما إذا كان الملف معطوباً أو محظوراً."
            ));
        }
    }
    info
}

pub async fn probe_binary_version(name: &str) -> (bool, String) {
    let info = probe_binary_detailed(name, None).await;
    (info.available, info.version)
}

pub fn is_bitmap_codec(codec_name: &str) -> bool {
    matches!(
        codec_name.trim().to_ascii_lowercase().as_str(),
        "hdmv_pgs_subtitle"
            | "dvd_subtitle"
            | "dvb_subtitle"
            | "xsub"
            | "pgssub"
            | "dvdsub"
            | "vobsub"
            | "pgs"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256_hex(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        let mut out = String::with_capacity(digest.len() * 2);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    }

    #[test]
    fn sidecar_takes_precedence_over_managed_and_path() {
        let exe_dir = tempfile::tempdir().expect("exe tempdir");
        let app_data = tempfile::tempdir().expect("app data tempdir");
        let path_dir = tempfile::tempdir().expect("path tempdir");
        let exe_name = exe_filename("ffmpeg");

        let sidecar_path = exe_dir.path().join(&exe_name);
        std::fs::write(&sidecar_path, b"sidecar").expect("write sidecar");

        let managed_bin_dir = app_data.path().join("bin");
        std::fs::create_dir_all(&managed_bin_dir).expect("create managed bin dir");
        std::fs::write(managed_bin_dir.join(&exe_name), b"managed").expect("write managed");

        std::fs::write(path_dir.path().join(&exe_name), b"system").expect("write system");

        let info = resolve_binary_with_roots(
            "ffmpeg",
            Some(exe_dir.path()),
            None,
            Some(app_data.path()),
            Some(path_dir.path().as_os_str()),
        );
        assert!(info.available);
        assert_eq!(info.source, BinarySource::Sidecar);
        assert_eq!(
            info.resolved_path.as_deref(),
            Some(sidecar_path.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn managed_binary_passes_valid_sha256() {
        let exe_dir = tempfile::tempdir().expect("exe tempdir");
        let app_data = tempfile::tempdir().expect("app data tempdir");
        let exe_name = exe_filename("ffprobe");

        let managed_bin_dir = app_data.path().join("bin");
        std::fs::create_dir_all(&managed_bin_dir).expect("create managed bin dir");
        let bin_path = managed_bin_dir.join(&exe_name);
        let payload = b"valid-managed-binary";
        std::fs::write(&bin_path, payload).expect("write managed bin");

        let mut sha_os = bin_path.as_os_str().to_os_string();
        sha_os.push(".sha256");
        std::fs::write(PathBuf::from(sha_os), format!("{}  {exe_name}\n", sha256_hex(payload)))
            .expect("write sha256");

        let info = resolve_binary_with_roots(
            "ffprobe",
            Some(exe_dir.path()),
            None,
            Some(app_data.path()),
            None,
        );
        assert!(info.available);
        assert_eq!(info.source, BinarySource::ManagedAppData);
        assert_eq!(info.sha256_verified, Some(true));
        assert_eq!(info.diagnostic_code, None);
        assert_eq!(
            info.resolved_path.as_deref(),
            Some(bin_path.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn managed_binary_rejects_mismatched_sha256() {
        let exe_dir = tempfile::tempdir().expect("exe tempdir");
        let app_data = tempfile::tempdir().expect("app data tempdir");
        let exe_name = exe_filename("ffmpeg");

        let managed_bin_dir = app_data.path().join("bin");
        std::fs::create_dir_all(&managed_bin_dir).expect("create managed bin dir");
        let bin_path = managed_bin_dir.join(&exe_name);
        std::fs::write(&bin_path, b"corrupted-binary").expect("write managed bin");

        let mut sha_os = bin_path.as_os_str().to_os_string();
        sha_os.push(".sha256");
        std::fs::write(
            PathBuf::from(sha_os),
            "0000000000000000000000000000000000000000000000000000000000000000",
        )
        .expect("write bad sha256");

        let info = resolve_binary_with_roots(
            "ffmpeg",
            Some(exe_dir.path()),
            None,
            Some(app_data.path()),
            None,
        );
        assert!(!info.available);
        assert_eq!(info.source, BinarySource::Missing);
        assert_eq!(info.sha256_verified, Some(false));
        assert_eq!(info.diagnostic_code.as_deref(), Some("sha256_mismatch"));
        assert!(info.action_hint_en.as_deref().is_some_and(|s| !s.is_empty()));
        assert!(info.action_hint_ar.as_deref().is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn missing_binary_returns_bilingual_hints() {
        let exe_dir = tempfile::tempdir().expect("exe tempdir");
        let info = resolve_binary_with_roots(
            "nonexistent-tool",
            Some(exe_dir.path()),
            None,
            None,
            None,
        );
        assert!(!info.available);
        assert_eq!(info.source, BinarySource::Missing);
        assert_eq!(info.resolved_path, None);
        assert_eq!(info.sha256_verified, None);
        assert_eq!(info.diagnostic_code.as_deref(), Some("binary_missing"));
        assert!(info.action_hint_en.as_deref().is_some_and(|s| s.contains("nonexistent-tool")));
        assert!(info.action_hint_ar.as_deref().is_some_and(|s| s.contains("nonexistent-tool")));
    }
}
