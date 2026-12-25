use std::path::{Path, PathBuf};

use crate::{LocalAiError, LocalAiResult};

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

    use crate::{LocalAiError, LocalAiResult};

    /// RAII guard for a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    /// When dropped, the job handle is closed and Windows terminates all assigned child processes.
    pub struct JobObjectGuard {
        handle: HANDLE,
    }

    // SAFETY: A Windows Job Object HANDLE is an opaque kernel object handle that is safe to
    // transfer across threads and is not tied to thread-local state.
    unsafe impl Send for JobObjectGuard {}

    // SAFETY: `JobObjectGuard` only exposes immutable queries and closes the handle in `Drop`
    // (which requires `&mut self`), so shared `&JobObjectGuard` references have no interior
    // mutation or data races.
    unsafe impl Sync for JobObjectGuard {}

    impl JobObjectGuard {
        /// Creates a new Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
        pub fn new_kill_on_close() -> LocalAiResult<Self> {
            // SAFETY: Passing None for security attributes and PCWSTR::null() for name creates
            // an anonymous Job Object with default security attributes.
            let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(|e| {
                LocalAiError::Engine(format!("CreateJobObjectW failed: {e}"))
            })?;

            if handle.is_invalid() || handle.0.is_null() {
                // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
                let err = unsafe { GetLastError() };
                return Err(LocalAiError::Engine(format!(
                    "CreateJobObjectW returned invalid handle with error code {}",
                    err.0
                )));
            }

            let guard = Self { handle };

            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            // SAFETY: `info` is a valid, properly sized `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`
            // matching `JobObjectExtendedLimitInformation`, and `guard.handle` is a valid job handle.
            unsafe {
                SetInformationJobObject(
                    guard.handle,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&info).cast(),
                    u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                        .map_err(|e| {
                            LocalAiError::Engine(format!(
                                "Job object info size overflow: {e}"
                            ))
                        })?,
                )
            }
            .map_err(|e| {
                LocalAiError::Engine(format!("SetInformationJobObject failed: {e}"))
            })?;

            Ok(guard)
        }

        /// Returns `true` when the underlying handle is non-null and valid.
        pub fn is_valid(&self) -> bool {
            !self.handle.is_invalid() && !self.handle.0.is_null()
        }

        /// Assigns an existing process ID to this Job Object.
        pub fn assign_pid(&self, pid: u32) -> LocalAiResult<()> {
            if !self.is_valid() {
                return Err(LocalAiError::Engine(
                    "Cannot assign process to an invalid Job Object handle".to_string(),
                ));
            }

            // SAFETY: `OpenProcess` with `PROCESS_SET_QUOTA | PROCESS_TERMINATE` requests the
            // exact access rights required by `AssignProcessToJobObject`.
            let process_handle =
                unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) }.map_err(
                    |e| {
                        LocalAiError::Engine(format!(
                            "Failed to open process {pid} for Job Object assignment: {e}"
                        ))
                    },
                )?;

            if process_handle.is_invalid() || process_handle.0.is_null() {
                return Err(LocalAiError::Engine(format!(
                    "OpenProcess returned an invalid handle for pid {pid}"
                )));
            }

            // SAFETY: Both `self.handle` and `process_handle` are valid handles.
            let assign_result = unsafe { AssignProcessToJobObject(self.handle, process_handle) };

            // SAFETY: `process_handle` was opened in this function and is no longer needed.
            let _ = unsafe { CloseHandle(process_handle) };

            assign_result.map_err(|e| {
                LocalAiError::Engine(format!(
                    "AssignProcessToJobObject failed for pid {pid}: {e}"
                ))
            })
        }
    }

    impl Drop for JobObjectGuard {
        fn drop(&mut self) {
            if self.is_valid() {
                // SAFETY: `self.handle` is owned exclusively by this guard and has not been closed yet.
                let _ = unsafe { CloseHandle(self.handle) };
                self.handle = HANDLE::default();
            }
        }
    }

    pub fn to_short_windows_path(path: &Path) -> PathBuf {
        let mut wide_input: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide_input.push(0);

        // First pass: query required buffer length (including trailing NUL).
        // SAFETY: `wide_input` is NUL-terminated UTF-16. Passing `None` requests required length.
        let required = unsafe { GetShortPathNameW(PCWSTR(wide_input.as_ptr()), None) };
        if required == 0 {
            return path.to_path_buf();
        }

        let mut buffer = vec![0u16; required as usize];
        // Second pass: populate the short path.
        // SAFETY: `wide_input` is NUL-terminated UTF-16 and `buffer` has length `required`.
        let written =
            unsafe { GetShortPathNameW(PCWSTR(wide_input.as_ptr()), Some(&mut buffer)) };
        if written == 0 || (written as usize) >= buffer.len() {
            return path.to_path_buf();
        }

        let short_os = OsString::from_wide(&buffer[..written as usize]);
        PathBuf::from(short_os)
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::{Path, PathBuf};

    use crate::LocalAiResult;

    /// No-op Job Object guard for non-Windows platforms.
    pub struct JobObjectGuard;

    impl JobObjectGuard {
        pub fn new_kill_on_close() -> LocalAiResult<Self> {
            Ok(Self)
        }

        pub fn is_valid(&self) -> bool {
            true
        }

        pub fn assign_pid(&self, _pid: u32) -> LocalAiResult<()> {
            Ok(())
        }
    }

    pub fn to_short_windows_path(path: &Path) -> PathBuf {
        path.to_path_buf()
    }
}

pub use imp::JobObjectGuard;

/// Creates a kill-on-close Job Object and attaches the given process ID to it.
pub fn attach_child_pid(pid: u32) -> LocalAiResult<JobObjectGuard> {
    let guard = JobObjectGuard::new_kill_on_close()?;
    guard.assign_pid(pid)?;
    Ok(guard)
}

/// Creates a kill-on-close Job Object and attaches the given Tokio child process to it.
pub fn attach_child(child: &tokio::process::Child) -> LocalAiResult<JobObjectGuard> {
    let pid = child.id().ok_or_else(|| {
        LocalAiError::Engine("Cannot attach child process without a PID (already exited)".to_string())
    })?;
    attach_child_pid(pid)
}

/// Converts a Windows path (including Arabic/Unicode paths) to its 8.3 short path using
/// `GetShortPathNameW`. If 8.3 short names are disabled or the call fails, returns the original path.
pub fn to_short_windows_path(path: &Path) -> PathBuf {
    imp::to_short_windows_path(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_object_guard_create_and_drop_is_safe() {
        let guard = JobObjectGuard::new_kill_on_close().expect("create job object");
        assert!(guard.is_valid());
        drop(guard);

        // Creating and dropping multiple guards sequentially should never panic or double-close.
        for _ in 0..3 {
            let g = JobObjectGuard::new_kill_on_close().expect("create job object");
            assert!(g.is_valid());
        }
    }

    #[test]
    fn to_short_windows_path_handles_ascii_and_arabic_paths() {
        let dir = tempfile::tempdir().expect("tempdir");

        let ascii_file = dir.path().join("model_test.gguf");
        std::fs::write(&ascii_file, b"ok").expect("write ascii file");
        let ascii_short = to_short_windows_path(&ascii_file);
        assert!(ascii_short.exists(), "ascii short path should exist: {ascii_short:?}");

        let arabic_dir = dir.path().join("نماذج_الترجمة");
        std::fs::create_dir_all(&arabic_dir).expect("create arabic dir");
        let arabic_file = arabic_dir.join("نموذج_اختبار.gguf");
        std::fs::write(&arabic_file, b"ok").expect("write arabic file");

        let arabic_short = to_short_windows_path(&arabic_file);
        assert!(
            arabic_short.exists(),
            "arabic short path should exist: {arabic_short:?}"
        );
    }

    #[test]
    fn to_short_windows_path_returns_original_for_nonexistent_path() {
        let missing = PathBuf::from("C:\\nonexistent_subnova_dir_xyz\\ملف_غير_موجود.gguf");
        let result = to_short_windows_path(&missing);
        assert_eq!(result, missing);
    }
}
