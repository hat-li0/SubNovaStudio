//! Win32 child HWND host placed above WebView2 (`HWND_TOP`) without stealing focus.
//!
//! Creation and destruction always execute on Tauri's main UI thread so Win32
//! window affinity rules are never violated from Tokio worker threads.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, WebviewWindow};

#[cfg(windows)]
const HOST_CLASS_NAME: &str = "SubNovaMpvHostWnd";

#[cfg(any(windows, test))]
const CLICK_MOVE_TOLERANCE_PX: i32 = 6;
#[cfg(any(windows, test))]
const POST_RESIZE_GRACE_MS: u64 = 220;

#[cfg(any(windows, test))]
struct ClickGuard {
    pointer_down_pos: Option<(i32, i32)>,
    last_bounds_change: Option<Instant>,
}

#[cfg(any(windows, test))]
impl ClickGuard {
    const fn new() -> Self {
        Self {
            pointer_down_pos: None,
            last_bounds_change: None,
        }
    }

    fn on_bounds_change(&mut self, now: Instant) {
        self.pointer_down_pos = None;
        self.last_bounds_change = Some(now);
    }

    fn cancel(&mut self) {
        self.pointer_down_pos = None;
    }

    fn in_resize_grace(&self, now: Instant) -> bool {
        self.last_bounds_change
            .is_some_and(|ts| now.saturating_duration_since(ts) < Duration::from_millis(POST_RESIZE_GRACE_MS))
    }

    fn on_lbutton_down(&mut self, x: i32, y: i32, now: Instant) {
        if self.in_resize_grace(now) {
            self.pointer_down_pos = None;
        } else {
            self.pointer_down_pos = Some((x, y));
        }
    }

    fn on_lbutton_up(
        &mut self,
        x: i32,
        y: i32,
        client_width: i32,
        client_height: i32,
        now: Instant,
    ) -> bool {
        let Some((dx, dy)) = self.pointer_down_pos.take() else {
            return false;
        };
        if self.in_resize_grace(now) {
            return false;
        }
        if x < 0 || y < 0 || x >= client_width || y >= client_height {
            return false;
        }
        (x - dx).abs() <= CLICK_MOVE_TOLERANCE_PX && (y - dy).abs() <= CLICK_MOVE_TOLERANCE_PX
    }
}

#[derive(Default)]
pub struct MpvHwndHost {
    hwnd: AtomicIsize,
    bounds: Mutex<(i32, i32, i32, i32)>,
    visible: AtomicBool,
}

impl MpvHwndHost {
    /// Creates a hidden Win32 child window parented to `window.hwnd()` on the
    /// main UI thread. On non-Windows targets this returns a safe no-op host.
    pub fn create_on_main_thread(
        window: &WebviewWindow,
        app_handle: Option<AppHandle>,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let parent_raw = window
                .hwnd()
                .map_err(|err| format!("Failed to obtain main window HWND: {err}"))?
                .0 as isize;
            if parent_raw == 0 {
                return Err("Main window HWND is null".to_string());
            }

            let child_raw = if win32::is_current_thread_window_owner(parent_raw) {
                win32::create_child_hwnd(parent_raw)?
            } else {
                let (tx, rx) = std::sync::mpsc::channel::<Result<isize, String>>();
                window
                    .run_on_main_thread(move || {
                        let _ = tx.send(win32::create_child_hwnd(parent_raw));
                    })
                    .map_err(|err| {
                        format!("Failed to dispatch HWND creation to main thread: {err}")
                    })?;

                rx.recv_timeout(std::time::Duration::from_secs(3))
                    .map_err(|err| format!("Timed out creating mpv child HWND: {err}"))??
            };

            win32::set_app_handle(app_handle);

            Ok(Self {
                hwnd: AtomicIsize::new(child_raw),
                bounds: Mutex::new((0, 0, 1, 1)),
                visible: AtomicBool::new(false),
            })
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            let _ = app_handle;
            Ok(Self::default())
        }
    }

    pub fn raw_hwnd(&self) -> isize {
        self.hwnd.load(Ordering::Acquire)
    }

    /// Updates child window bounds and re-asserts `HWND_TOP` so libmpv renders
    /// visibly above WebView2 (`Chrome_WidgetWin_0`) without stealing focus.
    pub fn set_bounds(&self, x: i32, y: i32, width: i32, height: i32) -> Result<(), String> {
        let clamped_w = width.max(1);
        let clamped_h = height.max(1);
        if let Ok(mut guard) = self.bounds.lock() {
            *guard = (x, y, clamped_w, clamped_h);
        }

        #[cfg(windows)]
        {
            let hwnd_raw = self.raw_hwnd();
            if hwnd_raw == 0 {
                return Ok(());
            }
            win32::notify_bounds_change();
            let is_visible = self.visible.load(Ordering::Acquire);
            win32::apply_bounds_top(hwnd_raw, x, y, clamped_w, clamped_h, is_visible)?;
        }
        Ok(())
    }

    /// Shows or hides the child window. Showing always re-asserts `HWND_TOP`
    /// with clamped dimensions (`>= 1`).
    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        self.visible.store(visible, Ordering::Release);

        #[cfg(windows)]
        {
            let hwnd_raw = self.raw_hwnd();
            if hwnd_raw == 0 {
                return Ok(());
            }
            if visible {
                let (x, y, w, h) = self.bounds.lock().map(|g| *g).unwrap_or((0, 0, 1, 1));
                win32::apply_bounds_top(hwnd_raw, x, y, w.max(1), h.max(1), true)?;
            } else {
                win32::cancel_click();
                win32::hide_window(hwnd_raw);
            }
        }
        Ok(())
    }

    /// Destroys the child HWND on Tauri's main UI thread with a safe timeout.
    pub fn destroy_on_main_thread(&self, app_handle: Option<&AppHandle>) {
        let raw = self.hwnd.swap(0, Ordering::AcqRel);
        if raw == 0 {
            return;
        }
        self.visible.store(false, Ordering::Release);

        #[cfg(windows)]
        {
            win32::cancel_click();
            win32::set_app_handle(None);
            if win32::is_current_thread_window_owner(raw) {
                win32::destroy_child_hwnd(raw);
                return;
            }

            if let Some(app) = app_handle {
                if let Some(window) = app.get_webview_window("main") {
                    let (tx, rx) = std::sync::mpsc::channel::<()>();
                    let dispatched = window.run_on_main_thread(move || {
                        win32::destroy_child_hwnd(raw);
                        let _ = tx.send(());
                    });
                    if dispatched.is_ok() {
                        let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
                    }
                    return;
                }
            }

            tracing::debug!(
                "Skipping cross-thread DestroyWindow for mpv HWND {raw} because main window is unavailable"
            );
        }
        #[cfg(not(windows))]
        {
            let _ = app_handle;
        }
    }
}

impl Drop for MpvHwndHost {
    fn drop(&mut self) {
        let raw = self.hwnd.swap(0, Ordering::AcqRel);
        if raw == 0 {
            return;
        }
        #[cfg(windows)]
        {
            win32::cancel_click();
            win32::set_app_handle(None);
            if win32::is_current_thread_window_owner(raw) {
                win32::destroy_child_hwnd(raw);
            }
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::{ClickGuard, HOST_CLASS_NAME};
    use std::ffi::c_void;
    use std::sync::{Mutex, Once};
    use std::time::Instant;
    use tauri::{AppHandle, Emitter};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowThreadProcessId,
        RegisterClassW, SetWindowPos, ShowWindow, HWND_TOP, MA_NOACTIVATE, SWP_NOACTIVATE,
        SWP_NOOWNERZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE,
        WM_CANCELMODE, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
        WM_SIZE, WM_WINDOWPOSCHANGED, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    };

    static REGISTER_CLASS_ONCE: Once = Once::new();
    static MPV_APP_HANDLE: Mutex<Option<AppHandle>> = Mutex::new(None);
    static CLICK_GUARD: Mutex<ClickGuard> = Mutex::new(ClickGuard::new());

    pub fn set_app_handle(app_handle: Option<AppHandle>) {
        if let Ok(mut guard) = MPV_APP_HANDLE.lock() {
            *guard = app_handle;
        }
    }

    pub fn notify_bounds_change() {
        if let Ok(mut guard) = CLICK_GUARD.lock() {
            guard.on_bounds_change(Instant::now());
        }
    }

    pub fn cancel_click() {
        if let Ok(mut guard) = CLICK_GUARD.lock() {
            guard.cancel();
        }
    }

    fn lparam_point(lparam: LPARAM) -> (i32, i32) {
        let bits = lparam.0 as u32;
        let x = (bits & 0xFFFF) as u16 as i16 as i32;
        let y = ((bits >> 16) & 0xFFFF) as u16 as i16 as i32;
        (x, y)
    }

    fn to_wide_null(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn mpv_host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_point(lparam);
                if let Ok(mut guard) = CLICK_GUARD.lock() {
                    guard.on_lbutton_down(x, y, Instant::now());
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lparam);
                let mut rect = RECT::default();
                let (cw, ch) = if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                    (rect.right - rect.left, rect.bottom - rect.top)
                } else {
                    (0, 0)
                };
                let should_emit = CLICK_GUARD
                    .lock()
                    .ok()
                    .is_some_and(|mut guard| guard.on_lbutton_up(x, y, cw, ch, Instant::now()));
                if should_emit {
                    let app = MPV_APP_HANDLE.lock().ok().and_then(|guard| guard.clone());
                    if let Some(app) = app {
                        let _ = app.emit("mpv://video-click", ());
                    }
                }
                LRESULT(0)
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                cancel_click();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SIZE | WM_WINDOWPOSCHANGED => {
                notify_bounds_change();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn ensure_class_registered(hinstance: HINSTANCE) {
        REGISTER_CLASS_ONCE.call_once(|| {
            let class_name = to_wide_null(HOST_CLASS_NAME);
            // SAFETY: `GetStockObject(BLACK_BRUSH)` returns a permanent stock brush handle.
            let background = unsafe { HBRUSH(GetStockObject(BLACK_BRUSH).0) };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(mpv_host_wnd_proc),
                hInstance: hinstance,
                hbrBackground: background,
                lpszClassName: PCWSTR::from_raw(class_name.as_ptr()),
                ..Default::default()
            };
            // SAFETY: `wc` points to a valid NUL-terminated UTF-16 class name and valid WndProc.
            let _atom = unsafe { RegisterClassW(&wc) };
        });
    }

    pub fn is_current_thread_window_owner(hwnd_raw: isize) -> bool {
        if hwnd_raw == 0 {
            return false;
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: Querying thread ownership on a window handle does not mutate state.
        let owner_tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
        let current_tid = unsafe { GetCurrentThreadId() };
        owner_tid != 0 && owner_tid == current_tid
    }

    pub fn create_child_hwnd(parent_raw: isize) -> Result<isize, String> {
        let hmodule = unsafe { GetModuleHandleW(None) }
            .map_err(|err| format!("GetModuleHandleW failed: {err}"))?;
        let hinstance: HINSTANCE = hmodule.into();

        ensure_class_registered(hinstance);

        let class_name = to_wide_null(HOST_CLASS_NAME);
        let style = WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN;
        let parent = HWND(parent_raw as *mut c_void);

        // SAFETY: Registered class name, valid parent HWND, initially hidden (no WS_VISIBLE).
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR::from_raw(class_name.as_ptr()),
                PCWSTR::null(),
                style,
                0,
                0,
                1,
                1,
                parent,
                None,
                hinstance,
                None,
            )
        }
        .map_err(|err| format!("CreateWindowExW for mpv host failed: {err}"))?;

        if hwnd.0.is_null() {
            return Err("CreateWindowExW returned a null HWND".to_string());
        }

        // SAFETY: Re-assert z-order above WebView2 without stealing focus.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOP,
                0,
                0,
                1,
                1,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };

        Ok(hwnd.0 as isize)
    }

    pub fn apply_bounds_top(
        hwnd_raw: isize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        show: bool,
    ) -> Result<(), String> {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if show {
            flags |= SWP_SHOWWINDOW;
        }

        // SAFETY: `hwnd` is our owned child window; `HWND_TOP` keeps it visible above WebView2.
        unsafe { SetWindowPos(hwnd, HWND_TOP, x, y, width.max(1), height.max(1), flags) }
            .map_err(|err| format!("SetWindowPos(HWND_TOP) failed: {err}"))?;

        if show {
            // SAFETY: Non-activating show ensures WebView2 keeps keyboard focus.
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        Ok(())
    }

    pub fn hide_window(hwnd_raw: isize) {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: Hiding a valid child window handle.
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }

    pub fn destroy_child_hwnd(hwnd_raw: isize) {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: Called on the window's owning thread.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orphan_mouse_up_never_triggers_click() {
        let mut guard = ClickGuard::new();
        let now = Instant::now();
        assert!(!guard.on_lbutton_up(100, 100, 800, 450, now));
    }

    #[test]
    fn matched_down_up_within_tolerance_triggers_once() {
        let mut guard = ClickGuard::new();
        let t0 = Instant::now();
        guard.on_lbutton_down(120, 80, t0);
        assert!(guard.on_lbutton_up(126, 74, 800, 450, t0 + Duration::from_millis(40)));
        assert!(!guard.on_lbutton_up(126, 74, 800, 450, t0 + Duration::from_millis(50)));
    }

    #[test]
    fn post_resize_grace_and_bounds_change_block_clicks() {
        let mut guard = ClickGuard::new();
        let t0 = Instant::now();
        guard.on_lbutton_down(100, 100, t0);
        guard.on_bounds_change(t0 + Duration::from_millis(10));
        assert!(!guard.on_lbutton_up(100, 100, 800, 450, t0 + Duration::from_millis(20)));

        guard.on_lbutton_down(100, 100, t0 + Duration::from_millis(100));
        assert!(!guard.on_lbutton_up(100, 100, 800, 450, t0 + Duration::from_millis(150)));

        let t_after = t0 + Duration::from_millis(POST_RESIZE_GRACE_MS + 50);
        guard.on_lbutton_down(100, 100, t_after);
        assert!(guard.on_lbutton_up(102, 101, 800, 450, t_after + Duration::from_millis(20)));
    }

    #[test]
    fn drag_past_tolerance_or_outside_client_rect_does_not_click() {
        let mut guard = ClickGuard::new();
        let t0 = Instant::now();
        guard.on_lbutton_down(100, 100, t0);
        assert!(!guard.on_lbutton_up(107, 100, 800, 450, t0 + Duration::from_millis(20)));

        guard.on_lbutton_down(2, 2, t0);
        assert!(!guard.on_lbutton_up(-1, 2, 800, 450, t0 + Duration::from_millis(20)));
    }
}
