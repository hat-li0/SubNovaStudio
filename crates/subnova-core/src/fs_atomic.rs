use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

#[cfg(target_os = "windows")]
const MAX_REPLACE_ATTEMPTS: u32 = 5;
#[cfg(target_os = "windows")]
const REPLACE_RETRY_BASE_MS: u64 = 25;
#[cfg(target_os = "windows")]
const ERROR_ACCESS_DENIED: i32 = 5;
#[cfg(target_os = "windows")]
const ERROR_SHARING_VIOLATION: i32 = 32;

/// Atomically replaces `dst` with `src`.
///
/// On Windows, uses `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`
/// and a short bounded retry loop for transient antivirus/indexer sharing locks.
/// Handles Arabic, Unicode, spaces, parentheses, and emoji paths via UTF-16 `encode_wide`.
#[cfg(target_os = "windows")]
pub fn atomic_replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let src_w: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut last_err = None;
    for attempt in 1..=MAX_REPLACE_ATTEMPTS {
        // SAFETY: `src_w` and `dst_w` are valid NUL-terminated UTF-16 buffers that outlive
        // the `MoveFileExW` call and contain no interior NUL bytes from Windows OS paths.
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }

        let err = std::io::Error::last_os_error();
        let is_transient = matches!(
            err.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)
        );
        last_err = Some(err);

        if !is_transient || attempt == MAX_REPLACE_ATTEMPTS {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(
            REPLACE_RETRY_BASE_MS.saturating_mul(u64::from(attempt)),
        ));
    }

    Err(last_err.unwrap_or_else(|| std::io::Error::other("MoveFileExW failed")))
}

#[cfg(not(target_os = "windows"))]
pub fn atomic_replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::rename(src, dst)
}

/// Writes `bytes` to `path` atomically by writing to a unique sibling temp file,
/// flushing with `sync_all`, closing the handle, and replacing `path` via `atomic_replace_file`.
///
/// On any failure before completion, attempts to remove the temp file so callers never leave
/// corrupted targets or dangling temp files behind.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let tmp_path = parent.join(format!(".tmp_{}_{}", uuid::Uuid::new_v4(), file_name));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        // Explicitly close the temp file handle before MoveFileExW on Windows.
        drop(file);
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = atomic_replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_overwrites_existing_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("sample.srt");

        atomic_write_bytes(&target, b"first version").expect("initial write");
        assert_eq!(fs::read(&target).expect("read first"), b"first version");

        atomic_write_bytes(&target, b"second version").expect("overwrite write");
        assert_eq!(fs::read(&target).expect("read second"), b"second version");
    }

    #[test]
    fn atomic_write_handles_arabic_unicode_spaces_parens_emoji_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nested = dir.path().join("مجلد تجربة (الحلقة 01) 🎬");
        let target = nested.join("ترجمة عربية (معدّلة) ✨.ass");

        let payload = "مرحبا بالعالم — 测试 — テスト".as_bytes();
        atomic_write_bytes(&target, payload).expect("unicode write");
        assert_eq!(fs::read(&target).expect("read unicode"), payload);

        let payload2 = "تحديث جديد (2) 🚀".as_bytes();
        atomic_write_bytes(&target, payload2).expect("unicode overwrite");
        assert_eq!(fs::read(&target).expect("read unicode 2"), payload2);
    }

    #[test]
    fn atomic_write_preserves_original_when_replace_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target_dir = dir.path().join("occupied_dir");
        fs::create_dir_all(&target_dir).expect("create dir");
        let marker = target_dir.join("keep.txt");
        fs::write(&marker, b"keep").expect("write marker");

        let err = atomic_write_bytes(&target_dir, b"should fail");
        assert!(err.is_err(), "replacing a directory with a file must fail");
        assert_eq!(fs::read(&marker).expect("marker intact"), b"keep");

        // Ensure no leftover .tmp_ files remain in parent directory.
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .expect("read_dir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp_"))
            .collect();
        assert!(leftovers.is_empty(), "temp file should be cleaned up on failure");
    }
}
