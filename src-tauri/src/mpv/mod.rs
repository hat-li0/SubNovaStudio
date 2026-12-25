pub mod ffi;
pub mod hwnd_host;
pub mod installer;
pub mod player;

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tokio_util::sync::CancellationToken;

use crate::mpv::hwnd_host::MpvHwndHost;
use crate::mpv::player::MpvPlayer;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvStatusPayload {
    pub available: bool,
    pub dll_path: Option<String>,
    pub initialized: bool,
    pub installing: bool,
    pub install_progress: f32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MpvInstallProgressEvent {
    pub progress: f32,
    pub installing: bool,
    pub error: Option<String>,
}

pub struct MpvManager {
    data_dir: PathBuf,
    app_handle: Mutex<Option<AppHandle>>,
    dll_path: Mutex<Option<PathBuf>>,
    installing: Mutex<bool>,
    install_progress: Mutex<f32>,
    last_error: Mutex<Option<String>>,
    cancel_install: Mutex<Option<CancellationToken>>,
    pending_bounds: Mutex<Option<(i32, i32, i32, i32)>>,
    pending_visible: Mutex<bool>,
    hwnd_host: Mutex<Option<MpvHwndHost>>,
    player: Mutex<Option<MpvPlayer>>,
}

impl MpvManager {
    pub fn new(data_dir: PathBuf) -> Self {
        let detected = installer::detect_libmpv(&data_dir);
        let _ = installer::materialize_cairo_font(&data_dir);
        Self {
            data_dir,
            app_handle: Mutex::new(None),
            dll_path: Mutex::new(detected),
            installing: Mutex::new(false),
            install_progress: Mutex::new(0.0),
            last_error: Mutex::new(None),
            cancel_install: Mutex::new(None),
            pending_bounds: Mutex::new(None),
            pending_visible: Mutex::new(false),
            hwnd_host: Mutex::new(None),
            player: Mutex::new(None),
        }
    }

    pub fn set_app_handle(&self, handle: AppHandle) {
        if let Ok(mut guard) = self.app_handle.lock() {
            *guard = Some(handle);
        }
    }

    pub fn status(&self) -> MpvStatusPayload {
        let dll = self.dll_path.lock().ok().and_then(|g| g.clone());
        let initialized = self.player.lock().map(|g| g.is_some()).unwrap_or(false);
        let installing = self.installing.lock().map(|g| *g).unwrap_or(false);
        let install_progress = self.install_progress.lock().map(|g| *g).unwrap_or(0.0);
        let error = self.last_error.lock().ok().and_then(|g| g.clone());
        MpvStatusPayload {
            available: dll.is_some(),
            dll_path: dll.map(|p| p.to_string_lossy().to_string()),
            initialized,
            installing,
            install_progress,
            error,
        }
    }

    fn set_error(&self, err: Option<String>) {
        if let Ok(mut g) = self.last_error.lock() {
            *g = err;
        }
    }

    fn ensure_initialized(&self) -> Result<(), String> {
        if self.player.lock().map(|g| g.is_some()).unwrap_or(false) {
            return Ok(());
        }

        let dll_path = {
            let mut dll_guard = self
                .dll_path
                .lock()
                .map_err(|_| "mpv dll_path lock poisoned".to_string())?;
            if dll_guard.is_none() {
                *dll_guard = installer::detect_libmpv(&self.data_dir);
            }
            dll_guard.clone()
        }
        .ok_or_else(|| "libmpv-2.dll is not installed or detected".to_string())?;

        let fonts_dir = installer::materialize_cairo_font(&self.data_dir)
            .map_err(|err| format!("Failed to materialize Cairo.ttf font: {err}"))?;

        let app_handle = self
            .app_handle
            .lock()
            .map_err(|_| "mpv app_handle lock poisoned".to_string())?
            .clone()
            .ok_or_else(|| "Tauri AppHandle is not initialized".to_string())?;

        let main_window = app_handle
            .get_webview_window("main")
            .ok_or_else(|| "Main WebviewWindow is not available".to_string())?;

        let host_hwnd = {
            let mut host_guard = self
                .hwnd_host
                .lock()
                .map_err(|_| "mpv hwnd_host lock poisoned".to_string())?;
            if host_guard.is_none() {
                let host = MpvHwndHost::create_on_main_thread(
                    &main_window,
                    Some(app_handle.clone()),
                )?;
                if let Ok(bounds_guard) = self.pending_bounds.lock() {
                    if let Some((x, y, w, h)) = *bounds_guard {
                        let _ = host.set_bounds(x, y, w, h);
                    }
                }
                if let Ok(vis_guard) = self.pending_visible.lock() {
                    let _ = host.set_visible(*vis_guard);
                }
                *host_guard = Some(host);
            }
            host_guard.as_ref().map(MpvHwndHost::raw_hwnd).unwrap_or(0)
        };

        let player = MpvPlayer::new(
            &dll_path,
            &fonts_dir,
            &self.data_dir,
            host_hwnd,
            Some(app_handle),
        )
        .inspect_err(|err| {
            self.set_error(Some(err.clone()));
        })?;

        if let Ok(mut player_guard) = self.player.lock() {
            *player_guard = Some(player);
        }
        self.set_error(None);
        Ok(())
    }

    pub async fn install(self: &Arc<Self>) -> Result<MpvStatusPayload, String> {
        let cancel = CancellationToken::new();
        if let Ok(mut guard) = self.installing.lock() {
            if *guard {
                return Ok(self.status());
            }
            *guard = true;
        }
        if let Ok(mut g) = self.install_progress.lock() {
            *g = 0.0;
        }
        self.set_error(None);
        if let Ok(mut g) = self.cancel_install.lock() {
            *g = Some(cancel.clone());
        }

        let target_dir = installer::mpv_install_dir(&self.data_dir);
        let client = reqwest::Client::new();
        let this = Arc::clone(self);
        let res = installer::download_and_install_libmpv(&client, &target_dir, cancel, move |pct| {
            if let Ok(mut g) = this.install_progress.lock() {
                *g = pct;
            }
            if let Ok(handle_guard) = this.app_handle.lock() {
                if let Some(app) = handle_guard.as_ref() {
                    let _ = app.emit(
                        "mpv://install-progress",
                        MpvInstallProgressEvent {
                            progress: pct,
                            installing: pct < 100.0,
                            error: None,
                        },
                    );
                }
            }
        })
        .await;

        if let Ok(mut guard) = self.installing.lock() {
            *guard = false;
        }
        match res {
            Ok(path) => {
                if let Ok(mut g) = self.dll_path.lock() {
                    *g = Some(path);
                }
                Ok(self.status())
            }
            Err(err) => {
                self.set_error(Some(err.clone()));
                Err(err)
            }
        }
    }

    pub fn install_from_dll_path(&self, src: &Path) -> Result<MpvStatusPayload, String> {
        let target_dir = installer::mpv_install_dir(&self.data_dir);
        let dest = installer::install_libmpv_from_local_dll(src, &target_dir)?;
        if let Ok(mut g) = self.dll_path.lock() {
            *g = Some(dest);
        }
        self.set_error(None);
        Ok(self.status())
    }

    pub fn load(&self, path: &str) -> Result<(), String> {
        if path.trim().is_empty() {
            return Err("Video path cannot be empty".to_string());
        }
        self.ensure_initialized()?;
        let guard = self
            .player
            .lock()
            .map_err(|_| "mpv player lock poisoned".to_string())?;
        let Some(player) = guard.as_ref() else {
            return Err("mpv player failed to initialize".to_string());
        };
        player.load(path).inspect_err(|err| {
            self.set_error(Some(err.clone()));
        })
    }

    pub fn set_bounds(&self, x: i32, y: i32, width: i32, height: i32) -> Result<(), String> {
        if let Ok(mut guard) = self.pending_bounds.lock() {
            *guard = Some((x, y, width, height));
        }
        if let Ok(guard) = self.hwnd_host.lock() {
            if let Some(host) = guard.as_ref() {
                return host.set_bounds(x, y, width, height);
            }
        }
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        if let Ok(mut guard) = self.pending_visible.lock() {
            *guard = visible;
        }
        if let Ok(guard) = self.hwnd_host.lock() {
            if let Some(host) = guard.as_ref() {
                return host.set_visible(visible);
            }
        }
        Ok(())
    }

    pub fn set_playing(&self, playing: bool) -> Result<(), String> {
        if let Ok(guard) = self.player.lock() {
            if let Some(player) = guard.as_ref() {
                return player.set_playing(playing);
            }
        }
        Ok(())
    }

    pub fn seek(&self, position_ms: f64) -> Result<(), String> {
        if let Ok(guard) = self.player.lock() {
            if let Some(player) = guard.as_ref() {
                return player.seek(position_ms);
            }
        }
        Ok(())
    }

    pub fn set_rate(&self, rate: f64) -> Result<(), String> {
        if let Ok(guard) = self.player.lock() {
            if let Some(player) = guard.as_ref() {
                return player.set_rate(rate);
            }
        }
        Ok(())
    }

    pub fn set_volume(&self, volume: f64, muted: bool) -> Result<(), String> {
        if let Ok(guard) = self.player.lock() {
            if let Some(player) = guard.as_ref() {
                return player.set_volume(volume, muted);
            }
        }
        Ok(())
    }

    pub fn sync_ass(&self, ass_content: &str) -> Result<(), String> {
        if let Ok(guard) = self.player.lock() {
            if let Some(player) = guard.as_ref() {
                return player.sync_ass(ass_content);
            }
        }
        Ok(())
    }

    pub fn unload(&self) -> Result<(), String> {
        if let Ok(guard) = self.player.lock() {
            if let Some(player) = guard.as_ref() {
                return player.unload();
            }
        }
        Ok(())
    }

    /// Strict teardown order:
    /// 1. Cancel any active libmpv download
    /// 2. Shut down and drop `MpvPlayer` (`mpv_terminate_destroy` + drop `Library`)
    /// 3. Destroy child `MpvHwndHost` on Tauri's main UI thread
    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.cancel_install.lock() {
            if let Some(token) = guard.take() {
                token.cancel();
            }
        }

        let player = self.player.lock().ok().and_then(|mut g| g.take());
        if let Some(p) = player {
            p.shutdown();
            drop(p);
        }

        let app_handle = self.app_handle.lock().ok().and_then(|g| g.clone());
        let host = self.hwnd_host.lock().ok().and_then(|mut g| g.take());
        if let Some(h) = host {
            h.destroy_on_main_thread(app_handle.as_ref());
            drop(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpv::player::{ass_preview_path, is_empty_ass, MpvStateEvent};
    use tempfile::TempDir;

    #[test]
    fn mpv_manager_status_reflects_initial_state() {
        let tmp = TempDir::new().unwrap();
        let manager = MpvManager::new(tmp.path().to_path_buf());
        let st = manager.status();
        assert!(!st.initialized);
        assert!(!st.installing);
        assert_eq!(st.install_progress, 0.0);
        assert!(st.error.is_none());
    }

    #[test]
    fn mpv_manager_caches_bounds_and_visibility_before_init() {
        let tmp = TempDir::new().unwrap();
        let manager = MpvManager::new(tmp.path().to_path_buf());
        assert!(manager.set_bounds(10, 20, 1280, 720).is_ok());
        assert!(manager.set_visible(true).is_ok());
        assert!(manager.set_playing(true).is_ok());
        assert!(manager.seek(1500.0).is_ok());
        assert!(manager.set_rate(1.25).is_ok());
        assert!(manager.set_volume(80.0, false).is_ok());
        assert!(manager.sync_ass("").is_ok());
        assert!(manager.unload().is_ok());
        manager.shutdown();
    }

    #[test]
    fn mpv_manager_load_rejects_empty_path() {
        let tmp = TempDir::new().unwrap();
        let manager = MpvManager::new(tmp.path().to_path_buf());
        assert!(manager.load("").is_err());
        assert!(manager.load("   ").is_err());
    }

    #[test]
    fn sync_ass_helpers_handle_empty_and_arabic_paths() {
        assert!(is_empty_ass(""));
        assert!(is_empty_ass("   \n\t  "));
        assert!(!is_empty_ass("[Script Info]\nTitle: الحلقة الأولى"));

        let base = PathBuf::from(r"C:\مجلد البيانات\SubNova Studio");
        let preview = ass_preview_path(&base);
        assert_eq!(
            preview,
            base.join("mpv").join("live_preview.ass")
        );
    }

    #[test]
    fn mpv_state_event_serializes_camel_case_keys() {
        let ev = MpvStateEvent {
            loaded: true,
            playing: true,
            position_ms: 1234.5,
            duration_ms: 99000.0,
            playback_rate: 1.5,
            volume: 85.0,
            muted: false,
            video_width: 1920,
            video_height: 1080,
            ended: false,
            error: None,
        };
        let json = serde_json::to_value(&ev).unwrap();
        assert_eq!(json["loaded"], true);
        assert_eq!(json["playing"], true);
        assert_eq!(json["positionMs"], 1234.5);
        assert_eq!(json["durationMs"], 99000.0);
        assert_eq!(json["playbackRate"], 1.5);
        assert_eq!(json["volume"], 85.0);
        assert_eq!(json["muted"], false);
        assert_eq!(json["videoWidth"], 1920);
        assert_eq!(json["videoHeight"], 1080);
        assert_eq!(json["ended"], false);
        assert!(json["error"].is_null());
    }
}
