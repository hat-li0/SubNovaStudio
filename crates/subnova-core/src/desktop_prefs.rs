use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DesktopPerformancePrefs {
    #[serde(default = "default_true")]
    pub disable_webview_gpu: bool,
    #[serde(default = "default_true")]
    pub lower_backend_priority: bool,
    #[serde(default)]
    pub active_webview_gpu_disabled: Option<bool>,
    #[serde(default)]
    pub restart_required: bool,
}

fn default_true() -> bool {
    true
}

impl Default for DesktopPerformancePrefs {
    fn default() -> Self {
        Self {
            disable_webview_gpu: true,
            lower_backend_priority: true,
            active_webview_gpu_disabled: None,
            restart_required: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedDesktopPrefs {
    disable_webview_gpu: bool,
    lower_backend_priority: bool,
}

pub fn load_desktop_prefs(path: &Path) -> DesktopPerformancePrefs {
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<PersistedDesktopPrefs>(&raw) {
            Ok(p) => DesktopPerformancePrefs {
                disable_webview_gpu: p.disable_webview_gpu,
                lower_backend_priority: p.lower_backend_priority,
                active_webview_gpu_disabled: None,
                restart_required: false,
            },
            Err(_) => DesktopPerformancePrefs::default(),
        },
        Err(_) => DesktopPerformancePrefs::default(),
    }
}

pub fn save_desktop_prefs(path: &Path, prefs: &DesktopPerformancePrefs) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let persisted = PersistedDesktopPrefs {
        disable_webview_gpu: prefs.disable_webview_gpu,
        lower_backend_priority: prefs.lower_backend_priority,
    };
    let json = serde_json::to_string_pretty(&persisted)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    crate::fs_atomic::atomic_write_bytes(path, json.as_bytes())
}

pub fn apply_process_priority(lower: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        };
        let class = if lower {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        // SAFETY: GetCurrentProcess returns a pseudo-handle valid for the calling process.
        unsafe { SetPriorityClass(GetCurrentProcess(), class) != 0 }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = lower;
        false
    }
}

pub fn is_rtss_active() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{OpenFileMappingW, FILE_MAP_READ};
        let name: Vec<u16> = "RTSSSharedMemoryV2\0".encode_utf16().collect();
        // SAFETY: name is null-terminated UTF-16 string; returned handle is closed if non-null.
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
            if !handle.is_null() {
                CloseHandle(handle);
                return true;
            }
            false
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}
