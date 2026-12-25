use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::path::Path;

use libloading::Library;

// Verified libmpv `client.h` format constants.
#[allow(dead_code)]
pub const MPV_FORMAT_NONE: c_int = 0;
#[allow(dead_code)]
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

// Verified libmpv `client.h` event constants.
pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_LOG_MESSAGE: c_int = 2;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;

/// Opaque libmpv client handle (`mpv_handle`).
#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

/// C-ABI `mpv_event` struct from `mpv/client.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

/// C-ABI `mpv_event_log_message` struct from `mpv/client.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
}

pub type MpvCreateFn = unsafe extern "C" fn() -> *mut MpvHandle;
pub type MpvInitializeFn = unsafe extern "C" fn(ctx: *mut MpvHandle) -> c_int;
pub type MpvTerminateDestroyFn = unsafe extern "C" fn(ctx: *mut MpvHandle);
pub type MpvSetOptionStringFn =
    unsafe extern "C" fn(ctx: *mut MpvHandle, name: *const c_char, data: *const c_char) -> c_int;
pub type MpvSetPropertyFn = unsafe extern "C" fn(
    ctx: *mut MpvHandle,
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
) -> c_int;
pub type MpvSetPropertyStringFn =
    unsafe extern "C" fn(ctx: *mut MpvHandle, name: *const c_char, data: *const c_char) -> c_int;
pub type MpvGetPropertyFn = unsafe extern "C" fn(
    ctx: *mut MpvHandle,
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
) -> c_int;
pub type MpvCommandFn =
    unsafe extern "C" fn(ctx: *mut MpvHandle, args: *const *const c_char) -> c_int;
pub type MpvWaitEventFn =
    unsafe extern "C" fn(ctx: *mut MpvHandle, timeout: c_double) -> *mut MpvEvent;
pub type MpvWakeupFn = unsafe extern "C" fn(ctx: *mut MpvHandle);
pub type MpvErrorStringFn = unsafe extern "C" fn(error: c_int) -> *const c_char;
pub type MpvRequestLogMessagesFn =
    unsafe extern "C" fn(ctx: *mut MpvHandle, min_level: *const c_char) -> c_int;

/// Dynamically loaded `libmpv-2.dll` symbol table.
///
/// `_library` is intentionally declared as the LAST field so Rust's deterministic
/// field drop order guarantees the shared library cannot be unloaded before any
/// sibling fields are dropped.
pub struct MpvApi {
    pub mpv_create: MpvCreateFn,
    pub mpv_initialize: MpvInitializeFn,
    pub mpv_terminate_destroy: MpvTerminateDestroyFn,
    pub mpv_set_option_string: MpvSetOptionStringFn,
    pub mpv_set_property: MpvSetPropertyFn,
    pub mpv_set_property_string: MpvSetPropertyStringFn,
    pub mpv_get_property: MpvGetPropertyFn,
    pub mpv_command: MpvCommandFn,
    pub mpv_wait_event: MpvWaitEventFn,
    pub mpv_wakeup: MpvWakeupFn,
    mpv_error_string: Option<MpvErrorStringFn>,
    mpv_request_log_messages: Option<MpvRequestLogMessagesFn>,
    _library: Library,
}

unsafe fn load_symbol<T: Copy>(library: &Library, symbol: &'static [u8]) -> Result<T, String> {
    let symbol_name = String::from_utf8_lossy(symbol)
        .trim_end_matches('\0')
        .to_string();
    // SAFETY: Caller supplies the exact C function pointer signature matching
    // `mpv/client.h` and keeps `library` alive inside `MpvApi`.
    let loaded = unsafe { library.get::<T>(symbol) }
        .map_err(|err| format!("Missing libmpv symbol `{symbol_name}`: {err}"))?;
    Ok(*loaded)
}

pub(crate) fn build_command_cstrings(args: &[&str]) -> Result<Vec<CString>, String> {
    if args.is_empty() {
        return Err("mpv command requires at least one argument".to_string());
    }
    let mut out = Vec::with_capacity(args.len());
    for (idx, arg) in args.iter().enumerate() {
        let cstr = CString::new(*arg)
            .map_err(|err| format!("mpv command argument #{idx} contains interior NUL: {err}"))?;
        out.push(cstr);
    }
    Ok(out)
}

fn to_cstring(label: &str, value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|err| format!("Invalid {label} (interior NUL byte): {err}"))
}

impl MpvApi {
    /// Dynamically loads `libmpv-2.dll` from `dll_path` and resolves required
    /// `client.h` function pointers for `wid`-embedded playback.
    pub fn load(dll_path: &Path) -> Result<Self, String> {
        if !dll_path.is_file() {
            return Err(format!(
                "libmpv library file does not exist: {}",
                dll_path.display()
            ));
        }

        // SAFETY: Loading a user-selected or verified `libmpv-2.dll` via OS loader.
        let library = unsafe { Library::new(dll_path) }
            .map_err(|err| format!("Failed to load {}: {err}", dll_path.display()))?;

        // SAFETY: Every symbol signature below is verified against `mpv/client.h`
        // (libmpv ABI v2), and `library` is stored last in `Self`.
        unsafe {
            let mpv_create = load_symbol::<MpvCreateFn>(&library, b"mpv_create\0")?;
            let mpv_initialize = load_symbol::<MpvInitializeFn>(&library, b"mpv_initialize\0")?;
            let mpv_terminate_destroy =
                load_symbol::<MpvTerminateDestroyFn>(&library, b"mpv_terminate_destroy\0")?;
            let mpv_set_option_string =
                load_symbol::<MpvSetOptionStringFn>(&library, b"mpv_set_option_string\0")?;
            let mpv_set_property =
                load_symbol::<MpvSetPropertyFn>(&library, b"mpv_set_property\0")?;
            let mpv_set_property_string =
                load_symbol::<MpvSetPropertyStringFn>(&library, b"mpv_set_property_string\0")?;
            let mpv_get_property =
                load_symbol::<MpvGetPropertyFn>(&library, b"mpv_get_property\0")?;
            let mpv_command = load_symbol::<MpvCommandFn>(&library, b"mpv_command\0")?;
            let mpv_wait_event = load_symbol::<MpvWaitEventFn>(&library, b"mpv_wait_event\0")?;
            let mpv_wakeup = load_symbol::<MpvWakeupFn>(&library, b"mpv_wakeup\0")?;
            let mpv_error_string =
                load_symbol::<MpvErrorStringFn>(&library, b"mpv_error_string\0").ok();
            let mpv_request_log_messages =
                load_symbol::<MpvRequestLogMessagesFn>(&library, b"mpv_request_log_messages\0")
                    .ok();

            Ok(Self {
                mpv_create,
                mpv_initialize,
                mpv_terminate_destroy,
                mpv_set_option_string,
                mpv_set_property,
                mpv_set_property_string,
                mpv_get_property,
                mpv_command,
                mpv_wait_event,
                mpv_wakeup,
                mpv_error_string,
                mpv_request_log_messages,
                _library: library,
            })
        }
    }

    pub fn format_error(&self, code: c_int) -> String {
        if let Some(error_str_fn) = self.mpv_error_string {
            // SAFETY: `mpv_error_string` returns a static NUL-terminated ASCII string.
            let ptr = unsafe { error_str_fn(code) };
            if !ptr.is_null() {
                let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
                return format!("{text} (code {code})");
            }
        }
        format!("mpv error code {code}")
    }

    fn check_status(&self, op: &str, code: c_int) -> Result<(), String> {
        if code >= 0 {
            Ok(())
        } else {
            Err(format!("{op} failed: {}", self.format_error(code)))
        }
    }

    /// Requests libmpv log messages at or above `min_level` via `MPV_EVENT_LOG_MESSAGE`.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn request_log_messages(
        &self,
        ctx: *mut MpvHandle,
        min_level: &str,
    ) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let Some(request_fn) = self.mpv_request_log_messages else {
            return Err("mpv_request_log_messages symbol is unavailable".to_string());
        };
        let c_level = to_cstring("log level", min_level)?;
        // SAFETY: `ctx` is non-null and `c_level` is a valid NUL-terminated string.
        let status = unsafe { request_fn(ctx, c_level.as_ptr()) };
        self.check_status(&format!("mpv_request_log_messages({min_level})"), status)
    }

    /// Executes a structured mpv command using `mpv_command` with a NULL-terminated
    /// array of NUL-terminated UTF-8 strings (safe for Arabic and space paths).
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` created by this `MpvApi` (or null).
    pub unsafe fn command_args(&self, ctx: *mut MpvHandle, args: &[&str]) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_args = build_command_cstrings(args)?;
        let mut ptrs: Vec<*const c_char> = Vec::with_capacity(c_args.len() + 1);
        for arg in &c_args {
            ptrs.push(arg.as_ptr());
        }
        ptrs.push(std::ptr::null());

        // SAFETY: `ctx` is non-null, `c_args` outlives the call, and `ptrs` is NULL-terminated.
        let status = unsafe { (self.mpv_command)(ctx, ptrs.as_ptr()) };
        self.check_status(&format!("mpv_command({})", args[0]), status)
    }

    /// Sets a libmpv string option before `mpv_initialize`.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn set_option_string(
        &self,
        ctx: *mut MpvHandle,
        name: &str,
        value: &str,
    ) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("option name", name)?;
        let c_value = to_cstring("option value", value)?;
        // SAFETY: `ctx` is non-null and both pointers are valid NUL-terminated strings.
        let status = unsafe { (self.mpv_set_option_string)(ctx, c_name.as_ptr(), c_value.as_ptr()) };
        self.check_status(&format!("mpv_set_option_string({name})"), status)
    }

    /// Sets a libmpv property as a UTF-8 string.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn set_property_string(
        &self,
        ctx: *mut MpvHandle,
        name: &str,
        value: &str,
    ) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("property name", name)?;
        let c_value = to_cstring("property value", value)?;
        // SAFETY: `ctx` is non-null and both pointers are valid NUL-terminated strings.
        let status =
            unsafe { (self.mpv_set_property_string)(ctx, c_name.as_ptr(), c_value.as_ptr()) };
        self.check_status(&format!("mpv_set_property_string({name})"), status)
    }

    /// Sets a boolean (`MPV_FORMAT_FLAG`) libmpv property.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn set_property_flag(
        &self,
        ctx: *mut MpvHandle,
        name: &str,
        value: bool,
    ) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("property name", name)?;
        let mut flag: c_int = i32::from(value);
        // SAFETY: `MPV_FORMAT_FLAG` expects a valid pointer to `c_int` (0 or 1).
        let status = unsafe {
            (self.mpv_set_property)(
                ctx,
                c_name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut flag as *mut c_int).cast::<c_void>(),
            )
        };
        self.check_status(&format!("mpv_set_property_flag({name})"), status)
    }

    /// Sets a 64-bit integer (`MPV_FORMAT_INT64`) libmpv property.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    #[allow(dead_code)]
    pub unsafe fn set_property_i64(
        &self,
        ctx: *mut MpvHandle,
        name: &str,
        value: i64,
    ) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("property name", name)?;
        let mut val: i64 = value;
        // SAFETY: `MPV_FORMAT_INT64` expects a valid pointer to `i64`.
        let status = unsafe {
            (self.mpv_set_property)(
                ctx,
                c_name.as_ptr(),
                MPV_FORMAT_INT64,
                (&mut val as *mut i64).cast::<c_void>(),
            )
        };
        self.check_status(&format!("mpv_set_property_i64({name})"), status)
    }

    /// Sets a finite floating-point (`MPV_FORMAT_DOUBLE`) libmpv property.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn set_property_f64(
        &self,
        ctx: *mut MpvHandle,
        name: &str,
        value: f64,
    ) -> Result<(), String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        if !value.is_finite() {
            return Err(format!("Property `{name}` requires a finite double value"));
        }
        let c_name = to_cstring("property name", name)?;
        let mut val: c_double = value;
        // SAFETY: `MPV_FORMAT_DOUBLE` expects a valid pointer to `c_double`.
        let status = unsafe {
            (self.mpv_set_property)(
                ctx,
                c_name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut val as *mut c_double).cast::<c_void>(),
            )
        };
        self.check_status(&format!("mpv_set_property_f64({name})"), status)
    }

    /// Reads a floating-point (`MPV_FORMAT_DOUBLE`) libmpv property.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn get_property_f64(&self, ctx: *mut MpvHandle, name: &str) -> Result<f64, String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("property name", name)?;
        let mut val: c_double = 0.0;
        // SAFETY: `MPV_FORMAT_DOUBLE` writes into a valid `c_double` pointer.
        let status = unsafe {
            (self.mpv_get_property)(
                ctx,
                c_name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut val as *mut c_double).cast::<c_void>(),
            )
        };
        self.check_status(&format!("mpv_get_property_f64({name})"), status)?;
        Ok(val)
    }

    /// Reads a boolean (`MPV_FORMAT_FLAG`) libmpv property.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn get_property_flag(
        &self,
        ctx: *mut MpvHandle,
        name: &str,
    ) -> Result<bool, String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("property name", name)?;
        let mut flag: c_int = 0;
        // SAFETY: `MPV_FORMAT_FLAG` writes into a valid `c_int` pointer.
        let status = unsafe {
            (self.mpv_get_property)(
                ctx,
                c_name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut flag as *mut c_int).cast::<c_void>(),
            )
        };
        self.check_status(&format!("mpv_get_property_flag({name})"), status)?;
        Ok(flag != 0)
    }

    /// Reads a 64-bit integer (`MPV_FORMAT_INT64`) libmpv property.
    ///
    /// # Safety
    /// `ctx` must be a valid live `mpv_handle` (or null).
    pub unsafe fn get_property_i64(&self, ctx: *mut MpvHandle, name: &str) -> Result<i64, String> {
        if ctx.is_null() {
            return Err("mpv context is null".to_string());
        }
        let c_name = to_cstring("property name", name)?;
        let mut val: i64 = 0;
        // SAFETY: `MPV_FORMAT_INT64` writes into a valid `i64` pointer.
        let status = unsafe {
            (self.mpv_get_property)(
                ctx,
                c_name.as_ptr(),
                MPV_FORMAT_INT64,
                (&mut val as *mut i64).cast::<c_void>(),
            )
        };
        self.check_status(&format!("mpv_get_property_i64({name})"), status)?;
        Ok(val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn mpv_api_is_send_and_sync() {
        assert_send_sync::<MpvApi>();
    }

    #[test]
    fn mpv_event_layout_matches_c_abi() {
        assert_eq!(
            align_of::<MpvEvent>(),
            align_of::<u64>().max(align_of::<*mut c_void>())
        );
        assert_eq!(offset_of!(MpvEvent, event_id), 0);
        assert_eq!(offset_of!(MpvEvent, error), size_of::<c_int>());
        assert_eq!(offset_of!(MpvEvent, reply_userdata), 8);
        assert_eq!(offset_of!(MpvEvent, data), 16);
        assert_eq!(size_of::<MpvEvent>(), 16 + size_of::<*mut c_void>());
    }

    #[test]
    fn build_command_cstrings_preserves_arabic_spaces_and_brackets() {
        let path = r"C:\مسلسلات\[SubNova] الحلقة 01 (1080p).ass";
        let built = build_command_cstrings(&["sub-add", path, "select"]).unwrap();
        assert_eq!(built.len(), 3);
        assert_eq!(built[0].to_str().unwrap(), "sub-add");
        assert_eq!(built[1].to_str().unwrap(), path);
        assert_eq!(built[2].to_str().unwrap(), "select");

        assert!(build_command_cstrings(&[]).is_err());
        assert!(build_command_cstrings(&["loadfile", "bad\0path"]).is_err());
    }

    #[test]
    fn load_missing_dll_returns_clean_error() {
        let missing = Path::new("Z:/nonexistent_subnova_dir/libmpv-2.dll");
        let err = MpvApi::load(missing).err().unwrap();
        assert!(err.contains("does not exist"));
    }
}
