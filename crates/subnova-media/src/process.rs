use crate::binary::CREATE_NO_WINDOW;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MAX_STDERR_BYTES: usize = 64 * 1024;

pub struct ProcessJobGuard {
    #[cfg(target_os = "windows")]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// SAFETY: `ProcessJobGuard` holds an owned Windows Job Object kernel handle that is
// never aliased and is closed exactly once in `Drop::drop(&mut self)`. Windows kernel
// handles are safe to transfer to or reference from another thread.
#[cfg(target_os = "windows")]
unsafe impl Send for ProcessJobGuard {}

// SAFETY: `ProcessJobGuard` provides no interior mutability; `&ProcessJobGuard` cannot
// mutate or close the underlying kernel handle.
#[cfg(target_os = "windows")]
unsafe impl Sync for ProcessJobGuard {}

impl ProcessJobGuard {
    pub fn attach(child: &tokio::process::Child) -> Option<Self> {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            };
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
            };

            let pid = child.id()?;
            // SAFETY: All Win32 pointers are either null or point to live, properly aligned
            // stack values for the duration of each call. Every non-null kernel handle acquired
            // below is closed on all error paths; `proc_handle` is always closed immediately
            // after `AssignProcessToJobObject`, and `job` ownership transfers to `Self` (closed
            // in `Drop`).
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    let err = std::io::Error::last_os_error();
                    tracing::warn!(pid, error = %err, "CreateJobObjectW failed");
                    return None;
                }

                // SAFETY: `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` is a plain C struct where all-zero
                // is a valid initial representation.
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

                let set_ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set_ok == 0 {
                    let err = std::io::Error::last_os_error();
                    CloseHandle(job);
                    tracing::warn!(pid, error = %err, "SetInformationJobObject failed");
                    return None;
                }

                let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if proc_handle.is_null() {
                    let err = std::io::Error::last_os_error();
                    CloseHandle(job);
                    tracing::warn!(pid, error = %err, "OpenProcess failed");
                    return None;
                }

                let assign_ok = AssignProcessToJobObject(job, proc_handle);
                let assign_err = if assign_ok == 0 {
                    Some(std::io::Error::last_os_error())
                } else {
                    None
                };
                CloseHandle(proc_handle);
                if let Some(err) = assign_err {
                    CloseHandle(job);
                    tracing::warn!(pid, error = %err, "AssignProcessToJobObject failed");
                    return None;
                }

                Some(Self { handle: job })
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = child;
            Some(Self {})
        }
    }
}

impl Drop for ProcessJobGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        // SAFETY: `self.handle` is either null or the sole valid Job Object handle owned
        // by this guard. Nulling it after `CloseHandle` prevents accidental double-close.
        unsafe {
            if !self.handle.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

pub async fn read_capped_stderr(
    stderr: Option<tokio::process::ChildStderr>,
    max_bytes: usize,
) -> String {
    use tokio::io::AsyncReadExt;

    let Some(mut se) = stderr else {
        return String::new();
    };

    let mut tail: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];

    while let Ok(n) = se.read(&mut chunk).await {
        if n == 0 {
            break;
        }
        if max_bytes == 0 {
            continue;
        }
        if n >= max_bytes {
            tail.clear();
            tail.extend_from_slice(&chunk[n - max_bytes..n]);
        } else {
            let overflow = (tail.len() + n).saturating_sub(max_bytes);
            if overflow > 0 {
                tail.drain(..overflow);
            }
            tail.extend_from_slice(&chunk[..n]);
        }
    }

    let mut start = 0;
    while start < tail.len() && (tail[start] & 0b1100_0000) == 0b1000_0000 {
        start += 1;
    }
    String::from_utf8_lossy(&tail[start..]).into_owned()
}

pub fn atomic_temp_sibling(final_path: &Path) -> PathBuf {
    let parent = final_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = final_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    parent.join(format!(".tmp_{}_{}", uuid::Uuid::new_v4(), file_name))
}

pub fn commit_temp_file(tmp: &Path, final_path: &Path) -> std::io::Result<()> {
    subnova_core::fs_atomic::atomic_replace_file(tmp, final_path)
}

pub fn clamp_monotonic_progress(max_pct: &mut u8, pct: u8) -> Option<u8> {
    if pct > *max_pct {
        *max_pct = pct;
        Some(pct)
    } else {
        None
    }
}

pub fn apply_no_window(cmd: &mut tokio::process::Command) {
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

pub async fn kill_process_tree(child: &mut tokio::process::Child) {
    #[cfg(target_os = "windows")]
    if let Some(pid) = child.id() {
        let mut kill_cmd = tokio::process::Command::new("taskkill");
        kill_cmd.args(["/F", "/T", "/PID", &pid.to_string()]);
        kill_cmd.creation_flags(CREATE_NO_WINDOW);
        kill_cmd.kill_on_drop(true);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), kill_cmd.output()).await;
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

fn out_time_hms_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"out_time=(\d+):(\d+):(\d+(?:\.\d+)?)")
}

fn stderr_time_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"time=(\d+):(\d+):(\d+(?:\.\d+)?)")
}

pub fn parse_ffmpeg_progress_us(line: &str) -> Option<u64> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("out_time_us=") {
        if let Ok(us) = rest.trim().parse::<i64>() {
            if us >= 0 {
                return Some(us as u64);
            }
        }
    }
    if let Some(caps) = out_time_hms_re().and_then(|re| re.captures(trimmed)) {
        let h: f64 = caps[1].parse().ok()?;
        let m: f64 = caps[2].parse().ok()?;
        let s: f64 = caps[3].parse().ok()?;
        let total_sec = (h * 3600.0) + (m * 60.0) + s;
        if total_sec >= 0.0 {
            return Some((total_sec * 1_000_000.0) as u64);
        }
    }
    None
}

pub fn parse_ffmpeg_stderr_time_sec(line: &str) -> Option<f64> {
    let caps = stderr_time_re()?.captures(line)?;
    let h: f64 = caps[1].parse().ok()?;
    let m: f64 = caps[2].parse().ok()?;
    let s: f64 = caps[3].parse().ok()?;
    Some((h * 3600.0) + (m * 60.0) + s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regex_helpers_compile() {
        assert!(out_time_hms_re().is_some());
        assert!(stderr_time_re().is_some());
    }

    #[test]
    fn parse_ffmpeg_time_helpers() {
        assert_eq!(
            parse_ffmpeg_progress_us("out_time=00:01:02.500000"),
            Some(62_500_000)
        );
        assert_eq!(parse_ffmpeg_progress_us("out_time_us=12345"), Some(12345));
        assert_eq!(
            parse_ffmpeg_stderr_time_sec("frame=12 time=00:02:03.25 bitrate=100k"),
            Some(123.25)
        );
    }
}
