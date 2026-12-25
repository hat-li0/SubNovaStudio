//! Embedded `libmpv` `wid` player wrapper with ~30 Hz `mpv://state` telemetry.

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use subnova_core::atomic_write_bytes;
use tauri::{AppHandle, Emitter};

use crate::mpv::ffi::{
    MpvApi, MpvEventLogMessage, MpvHandle, MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED,
    MPV_EVENT_LOG_MESSAGE, MPV_EVENT_NONE, MPV_EVENT_SHUTDOWN,
};

pub const MPV_STATE_EVENT_NAME: &str = "mpv://state";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MpvStateEvent {
    pub loaded: bool,
    pub playing: bool,
    pub position_ms: f64,
    pub duration_ms: f64,
    pub playback_rate: f64,
    pub volume: f64,
    pub muted: bool,
    pub video_width: i64,
    pub video_height: i64,
    pub ended: bool,
    pub error: Option<String>,
}

impl Default for MpvStateEvent {
    fn default() -> Self {
        Self {
            loaded: false,
            playing: false,
            position_ms: 0.0,
            duration_ms: 0.0,
            playback_rate: 1.0,
            volume: 100.0,
            muted: false,
            video_width: 0,
            video_height: 0,
            ended: false,
            error: None,
        }
    }
}

/// Returns `true` when ASS subtitle content is empty or whitespace-only.
pub fn is_empty_ass(ass_content: &str) -> bool {
    ass_content.trim().is_empty()
}

/// Returns the canonical path used for live ASS subtitle preview reload.
pub fn ass_preview_path(data_dir: &Path) -> PathBuf {
    data_dir.join("mpv").join("live_preview.ass")
}

/// Returns the libmpv `"pause"` flag corresponding to a requested playing state.
pub fn pause_flag_for_playing(playing: bool) -> bool {
    !playing
}

/// Normalizes volume to libmpv's `0.0..=100.0` range.
///
/// Values in `0.0..=1.0` are treated as normalized ratios and scaled to `0..=100`.
pub fn normalize_mpv_volume(volume: f64) -> f64 {
    if !volume.is_finite() || volume <= 0.0 {
        0.0
    } else if volume <= 1.0 {
        (volume * 100.0).clamp(0.0, 100.0)
    } else {
        volume.clamp(0.0, 100.0)
    }
}

/// Wrapper for a raw libmpv pointer. Thread-safety is enforced by `MpvPlayer`'s
/// `RwLock` + shutdown ordering (event thread joined before `mpv_terminate_destroy`).
#[derive(Clone, Copy)]
struct RawMpvCtx(*mut MpvHandle);

// SAFETY: libmpv guarantees thread-safe access to `mpv_handle` for commands,
// properties, `mpv_wakeup`, and a single `mpv_wait_event` consumer thread.
// Destruction only occurs after the consumer thread is joined and while holding
// the exclusive write lock on `ctx`.
unsafe impl Send for RawMpvCtx {}
unsafe impl Sync for RawMpvCtx {}

struct SharedPlaybackFlags {
    stop: AtomicBool,
    loaded: AtomicBool,
    ended: AtomicBool,
    last_error: Mutex<Option<String>>,
}

/// Live `libmpv` player instance embedded inside a Win32 child `HWND`.
///
/// Field drop order is intentional: `event_thread` and `ctx` are torn down
/// inside `shutdown()` / `Drop` BEFORE `api` (which owns `libloading::Library`)
/// is dropped as the final field.
pub struct MpvPlayer {
    data_dir: PathBuf,
    app_handle: Option<AppHandle>,
    sub_attached: AtomicBool,
    flags: Arc<SharedPlaybackFlags>,
    event_thread: Mutex<Option<JoinHandle<()>>>,
    ctx: RwLock<Option<RawMpvCtx>>,
    api: Arc<MpvApi>,
}

impl MpvPlayer {
    /// Initializes an embedded libmpv instance targeting `hwnd` (`wid=<hwnd>`).
    pub fn new(
        dll_path: &Path,
        fonts_dir: &Path,
        data_dir: &Path,
        hwnd: isize,
        app_handle: Option<AppHandle>,
    ) -> Result<Self, String> {
        let api = Arc::new(MpvApi::load(dll_path)?);

        // SAFETY: `mpv_create` is a valid resolved symbol in `api`.
        let raw_ptr = unsafe { (api.mpv_create)() };
        if raw_ptr.is_null() {
            return Err("mpv_create returned null".to_string());
        }

        let init_result: Result<(), String> = (|| {
            let wid_str = hwnd.to_string();
            let fonts_dir_str = fonts_dir.to_string_lossy().to_string();

            // SAFETY: `raw_ptr` is a newly created, uninitialized `mpv_handle`.
            unsafe {
                if hwnd != 0 {
                    api.set_option_string(raw_ptr, "wid", &wid_str)?;
                }
                if api.set_option_string(raw_ptr, "vo", "gpu").is_ok() {
                    let _ = api.set_option_string(raw_ptr, "gpu-api", "d3d11");
                } else {
                    tracing::warn!("libmpv rejected vo=gpu; using default video output");
                }
                if api.set_option_string(raw_ptr, "hwdec", "auto-safe").is_err() {
                    tracing::warn!("libmpv rejected hwdec=auto-safe; falling back to hwdec=no");
                    let _ = api.set_option_string(raw_ptr, "hwdec", "no");
                }
                api.set_option_string(raw_ptr, "keep-open", "yes")?;
                api.set_option_string(raw_ptr, "idle", "yes")?;
                api.set_option_string(raw_ptr, "pause", "yes")?;
                api.set_option_string(raw_ptr, "volume", "100")?;
                api.set_option_string(raw_ptr, "mute", "no")?;
                api.set_option_string(raw_ptr, "hr-seek", "yes")?;
                api.set_option_string(raw_ptr, "sub-auto", "no")?;
                api.set_option_string(raw_ptr, "sub-ass", "yes")?;
                api.set_option_string(raw_ptr, "sub-ass-override", "no")?;
                api.set_option_string(raw_ptr, "sub-fonts-dir", &fonts_dir_str)?;
                api.set_option_string(raw_ptr, "audio-display", "no")?;
                api.set_option_string(raw_ptr, "terminal", "no")?;

                if let Err(err) = api.request_log_messages(raw_ptr, "warn") {
                    tracing::debug!("libmpv request_log_messages unavailable: {err}");
                }

                let status = (api.mpv_initialize)(raw_ptr);
                if status < 0 {
                    return Err(format!(
                        "mpv_initialize failed: {}",
                        api.format_error(status)
                    ));
                }
            }
            Ok(())
        })();

        if let Err(err) = init_result {
            // SAFETY: `raw_ptr` is valid and has no event thread yet.
            unsafe { (api.mpv_terminate_destroy)(raw_ptr) };
            return Err(err);
        }

        let flags = Arc::new(SharedPlaybackFlags {
            stop: AtomicBool::new(false),
            loaded: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            last_error: Mutex::new(None),
        });

        let thread_api = Arc::clone(&api);
        let thread_flags = Arc::clone(&flags);
        let thread_app = app_handle.clone();
        let thread_ctx = RawMpvCtx(raw_ptr);

        let join_handle = std::thread::Builder::new()
            .name("subnova-mpv-events".to_string())
            .spawn(move || {
                run_event_loop(thread_api, thread_ctx, thread_flags, thread_app);
            })
            .map_err(|err| {
                // SAFETY: thread failed to spawn, so we own `raw_ptr` exclusively.
                unsafe { (api.mpv_terminate_destroy)(raw_ptr) };
                format!("Failed to spawn mpv event thread: {err}")
            })?;

        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            app_handle,
            sub_attached: AtomicBool::new(false),
            flags,
            event_thread: Mutex::new(Some(join_handle)),
            ctx: RwLock::new(Some(RawMpvCtx(raw_ptr))),
            api,
        })
    }

    fn with_ctx<T>(&self, f: impl FnOnce(&MpvApi, *mut MpvHandle) -> Result<T, String>) -> Result<T, String> {
        if self.flags.stop.load(Ordering::Acquire) {
            return Err("mpv player is shutting down".to_string());
        }
        let guard = self
            .ctx
            .read()
            .map_err(|_| "mpv context lock poisoned".to_string())?;
        let Some(raw) = *guard else {
            return Err("mpv context is closed".to_string());
        };
        f(&self.api, raw.0)
    }

    pub fn emit_state_snapshot(&self) {
        if let Some(app) = self.app_handle.as_ref() {
            let _ = self.with_ctx(|api, ctx| {
                let snapshot = read_state_snapshot(api, ctx, &self.flags);
                let _ = app.emit(MPV_STATE_EVENT_NAME, &snapshot);
                Ok(())
            });
        }
    }

    pub fn load(&self, path: &str) -> Result<(), String> {
        if path.trim().is_empty() {
            return Err("Media path cannot be empty".to_string());
        }
        self.sub_attached.store(false, Ordering::Release);
        self.flags.ended.store(false, Ordering::Release);
        if let Ok(mut g) = self.flags.last_error.lock() {
            *g = None;
        }
        let load_res = self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe {
                if let Err(err) = api.set_property_flag(ctx, "pause", true) {
                    tracing::warn!("Failed to pre-pause libmpv before loadfile: {err}");
                }
                api.command_args(ctx, &["loadfile", path, "replace"])
            }
        });
        if let Err(err) = load_res {
            if let Ok(mut g) = self.flags.last_error.lock() {
                *g = Some(err.clone());
            }
            self.emit_state_snapshot();
            return Err(err);
        }
        self.emit_state_snapshot();
        Ok(())
    }

    pub fn set_playing(&self, playing: bool) -> Result<(), String> {
        let pause = pause_flag_for_playing(playing);
        let res = self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe { api.set_property_flag(ctx, "pause", pause) }
        });
        if let Err(ref err) = res {
            tracing::warn!("Failed to set libmpv pause={pause}: {err}");
        }
        self.emit_state_snapshot();
        res
    }

    pub fn seek(&self, position_ms: f64) -> Result<(), String> {
        if !position_ms.is_finite() {
            return Err("Seek position must be a finite number".to_string());
        }
        let secs = (position_ms.max(0.0)) / 1000.0;
        let secs_str = format!("{secs:.3}");
        self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe { api.command_args(ctx, &["seek", &secs_str, "absolute+exact"]) }
        })?;
        self.emit_state_snapshot();
        Ok(())
    }

    pub fn set_rate(&self, rate: f64) -> Result<(), String> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err("Playback rate must be a positive finite number".to_string());
        }
        let clamped = rate.clamp(0.1, 8.0);
        self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe { api.set_property_f64(ctx, "speed", clamped) }
        })?;
        self.emit_state_snapshot();
        Ok(())
    }

    pub fn set_volume(&self, volume: f64, muted: bool) -> Result<(), String> {
        let normalized = normalize_mpv_volume(volume);
        let res = self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe {
                api.set_property_f64(ctx, "volume", normalized)?;
                api.set_property_flag(ctx, "mute", muted)
            }
        });
        if let Err(ref err) = res {
            tracing::warn!("Failed to set libmpv volume={normalized} mute={muted}: {err}");
        }
        self.emit_state_snapshot();
        res
    }

    pub fn sync_ass(&self, ass_content: &str) -> Result<(), String> {
        if is_empty_ass(ass_content) {
            return self.with_ctx(|api, ctx| {
                // SAFETY: `ctx` is protected by `self.ctx` read lock.
                unsafe { api.set_property_string(ctx, "sub-visibility", "no") }
            });
        }

        let ass_path = ass_preview_path(&self.data_dir);
        if let Some(parent) = ass_path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "Failed to create ASS preview directory {}: {err}",
                    parent.display()
                )
            })?;
        }
        atomic_write_bytes(&ass_path, ass_content.as_bytes()).map_err(|err| {
            format!(
                "Failed to write live ASS preview {}: {err}",
                ass_path.display()
            )
        })?;

        let ass_path_str = ass_path.to_string_lossy().to_string();
        let already_attached = self.sub_attached.load(Ordering::Acquire);

        self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe {
                api.set_property_string(ctx, "sub-visibility", "yes")?;
                if already_attached {
                    if api.command_args(ctx, &["sub-reload"]).is_err() {
                        api.command_args(ctx, &["sub-add", &ass_path_str, "select"])?;
                    }
                } else {
                    api.command_args(ctx, &["sub-add", &ass_path_str, "select"])?;
                    self.sub_attached.store(true, Ordering::Release);
                }
            }
            Ok(())
        })
    }

    pub fn unload(&self) -> Result<(), String> {
        self.sub_attached.store(false, Ordering::Release);
        self.flags.loaded.store(false, Ordering::Release);
        self.flags.ended.store(false, Ordering::Release);
        self.with_ctx(|api, ctx| {
            // SAFETY: `ctx` is protected by `self.ctx` read lock.
            unsafe { api.command_args(ctx, &["stop"]) }
        })?;
        self.emit_state_snapshot();
        Ok(())
    }

    /// Strict teardown order:
    /// 1. Signal stop + `mpv_wakeup`
    /// 2. Join event thread
    /// 3. Call `mpv_terminate_destroy`
    /// 4. Clear handle
    ///
    /// (`Arc<MpvApi>` / `libloading::Library` is dropped LAST when `MpvPlayer` drops.)
    pub fn shutdown(&self) {
        self.flags.stop.store(true, Ordering::Release);

        // Step 1: wake up `mpv_wait_event` if context is still alive.
        if let Ok(guard) = self.ctx.read() {
            if let Some(raw) = *guard {
                // SAFETY: `raw` cannot be destroyed until step 3 below.
                unsafe { (self.api.mpv_wakeup)(raw.0) };
            }
        }

        // Step 2: join event thread so no consumer thread touches `mpv_handle`.
        if let Ok(mut thread_guard) = self.event_thread.lock() {
            if let Some(handle) = thread_guard.take() {
                let _ = handle.join();
            }
        }

        // Step 3 & 4: destroy handle under exclusive lock and clear it.
        if let Ok(mut ctx_guard) = self.ctx.write() {
            if let Some(raw) = ctx_guard.take() {
                // SAFETY: Event thread is joined and exclusive write lock is held.
                unsafe { (self.api.mpv_terminate_destroy)(raw.0) };
            }
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn read_state_snapshot(
    api: &MpvApi,
    ctx: *mut MpvHandle,
    flags: &SharedPlaybackFlags,
) -> MpvStateEvent {
    // SAFETY: Caller guarantees `ctx` is a valid live `mpv_handle`.
    let paused = unsafe { api.get_property_flag(ctx, "pause") }.unwrap_or(true);
    let pos_secs = unsafe { api.get_property_f64(ctx, "time-pos") }.unwrap_or(0.0);
    let dur_secs = unsafe { api.get_property_f64(ctx, "duration") }.unwrap_or(0.0);
    let speed = unsafe { api.get_property_f64(ctx, "speed") }.unwrap_or(1.0);
    let volume = unsafe { api.get_property_f64(ctx, "volume") }.unwrap_or(100.0);
    let muted = unsafe { api.get_property_flag(ctx, "mute") }.unwrap_or(false);
    let width = unsafe { api.get_property_i64(ctx, "width") }.unwrap_or(0);
    let height = unsafe { api.get_property_i64(ctx, "height") }.unwrap_or(0);

    let loaded = flags.loaded.load(Ordering::Acquire);
    let ended = flags.ended.load(Ordering::Acquire);
    let error = flags.last_error.lock().ok().and_then(|g| g.clone());

    MpvStateEvent {
        loaded,
        playing: loaded && !paused && !ended,
        position_ms: (pos_secs.max(0.0)) * 1000.0,
        duration_ms: (dur_secs.max(0.0)) * 1000.0,
        playback_rate: speed,
        volume,
        muted,
        video_width: width.max(0),
        video_height: height.max(0),
        ended,
        error,
    }
}

fn run_event_loop(
    api: Arc<MpvApi>,
    ctx: RawMpvCtx,
    flags: Arc<SharedPlaybackFlags>,
    app_handle: Option<AppHandle>,
) {
    let emit_interval = Duration::from_millis(33);
    let mut last_emit = Instant::now();

    loop {
        if flags.stop.load(Ordering::Acquire) {
            break;
        }

        let loaded_now = flags.loaded.load(Ordering::Acquire);
        let timeout = if loaded_now { 0.033 } else { 0.2 };

        // SAFETY: `ctx.0` remains alive until `shutdown()` joins this thread.
        let event_ptr = unsafe { (api.mpv_wait_event)(ctx.0, timeout) };
        if flags.stop.load(Ordering::Acquire) {
            break;
        }

        let mut emit_now = false;

        if !event_ptr.is_null() {
            // SAFETY: `mpv_wait_event` returns a pointer owned by libmpv until next call.
            let event = unsafe { *event_ptr };
            match event.event_id {
                MPV_EVENT_SHUTDOWN => break,
                MPV_EVENT_FILE_LOADED => {
                    flags.loaded.store(true, Ordering::Release);
                    flags.ended.store(false, Ordering::Release);
                    if let Ok(mut g) = flags.last_error.lock() {
                        *g = None;
                    }
                    emit_now = true;
                }
                MPV_EVENT_END_FILE => {
                    flags.loaded.store(false, Ordering::Release);
                    flags.ended.store(true, Ordering::Release);
                    if event.error < 0 {
                        let msg = api.format_error(event.error);
                        if let Ok(mut g) = flags.last_error.lock() {
                            *g = Some(msg);
                        }
                    }
                    emit_now = true;
                }
                MPV_EVENT_LOG_MESSAGE => {
                    if !event.data.is_null() {
                        // SAFETY: `event.data` points to `mpv_event_log_message` for `MPV_EVENT_LOG_MESSAGE`.
                        let msg = unsafe { *(event.data.cast::<MpvEventLogMessage>()) };
                        let prefix = if msg.prefix.is_null() {
                            ""
                        } else {
                            unsafe { CStr::from_ptr(msg.prefix) }.to_str().unwrap_or("")
                        };
                        let level = if msg.level.is_null() {
                            ""
                        } else {
                            unsafe { CStr::from_ptr(msg.level) }.to_str().unwrap_or("")
                        };
                        let text = if msg.text.is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(msg.text) }
                                .to_string_lossy()
                                .trim_end_matches(&['\r', '\n'][..])
                                .to_string()
                        };
                        tracing::warn!(target: "libmpv", prefix, level, "{text}");
                        if matches!(level, "error" | "fatal") {
                            if let Ok(mut g) = flags.last_error.lock() {
                                *g = Some(if prefix.is_empty() {
                                    text
                                } else {
                                    format!("[{prefix}] {text}")
                                });
                            }
                            emit_now = true;
                        }
                    }
                }
                MPV_EVENT_NONE => {}
                _ => {}
            }
        }

        if let Some(app) = app_handle.as_ref() {
            let should_tick =
                flags.loaded.load(Ordering::Acquire) && last_emit.elapsed() >= emit_interval;
            if emit_now || should_tick {
                let snapshot = read_state_snapshot(&api, ctx.0, &flags);
                if emit_now || snapshot.playing {
                    let _ = app.emit(MPV_STATE_EVENT_NAME, &snapshot);
                    last_emit = Instant::now();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_char;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn pause_flag_inverts_playing() {
        assert!(!pause_flag_for_playing(true));
        assert!(pause_flag_for_playing(false));
    }

    #[test]
    fn normalize_mpv_volume_handles_ratios_percentages_and_invalid() {
        assert_eq!(normalize_mpv_volume(0.0), 0.0);
        assert_eq!(normalize_mpv_volume(0.5), 50.0);
        assert_eq!(normalize_mpv_volume(1.0), 100.0);
        assert_eq!(normalize_mpv_volume(75.0), 75.0);
        assert_eq!(normalize_mpv_volume(150.0), 100.0);
        assert_eq!(normalize_mpv_volume(-5.0), 0.0);
        assert_eq!(normalize_mpv_volume(f64::NAN), 0.0);
    }

    #[test]
    fn mpv_event_log_message_layout_matches_c_abi() {
        let ptr_size = size_of::<*const c_char>();
        assert_eq!(align_of::<MpvEventLogMessage>(), align_of::<*const c_char>());
        assert_eq!(offset_of!(MpvEventLogMessage, prefix), 0);
        assert_eq!(offset_of!(MpvEventLogMessage, level), ptr_size);
        assert_eq!(offset_of!(MpvEventLogMessage, text), ptr_size * 2);
        assert_eq!(size_of::<MpvEventLogMessage>(), ptr_size * 3);
    }
}
