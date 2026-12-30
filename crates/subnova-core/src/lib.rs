#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod batch_models;
pub mod config;
pub mod desktop_prefs;
pub mod diagnostics;
pub mod fs_atomic;
pub mod languages;
pub mod local_ai_bridge;
pub mod models;
pub mod pack;
pub mod path_utils;
pub mod presets;
pub mod security;
pub mod task_registry;
pub mod work_context_compiler;
pub mod work_models;

pub use batch_models::*;
pub use config::AppConfig;
pub use desktop_prefs::{
    apply_process_priority, is_rtss_active, load_desktop_prefs, save_desktop_prefs,
    DesktopPerformancePrefs,
};
pub use fs_atomic::{atomic_replace_file, atomic_write_bytes};
pub use languages::*;
pub use local_ai_bridge::*;
pub use models::*;
pub use pack::*;
pub use path_utils::*;
pub use presets::*;
pub use security::*;
pub use task_registry::TaskRegistry;
pub use work_context_compiler::{compile_work_context, CompiledWorkContext};
pub use work_models::*;

/// Compiles a static regex once into `slot` without panicking.
///
/// Every caller must cover its helper with a unit test asserting `.is_some()`.
pub fn static_regex(
    slot: &'static std::sync::OnceLock<Option<regex::Regex>>,
    pattern: &str,
) -> Option<&'static regex::Regex> {
    slot.get_or_init(|| match regex::Regex::new(pattern) {
        Ok(re) => Some(re),
        Err(err) => {
            tracing::error!("Failed to compile static regex '{pattern}': {err}");
            None
        }
    })
    .as_ref()
}
