use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub app_name: String,
    pub app_version: String,
    pub base_dir: PathBuf,
    pub data_dir: PathBuf,
    pub session_token: Option<String>,
    pub frontend_dist_dir: PathBuf,
}

impl AppConfig {
    pub fn load(session_token: Option<String>) -> Self {
        let _ = dotenvy::dotenv();

        let base_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let data_dir = resolve_data_dir(&base_dir);
        let frontend_dist_dir = std::env::var("SUBNOVA_FRONTEND_DIST")
            .map(PathBuf::from)
            .unwrap_or_else(|_| base_dir.join("frontend").join("dist"));

        Self {
            app_name: "SubNova Studio".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            base_dir,
            data_dir,
            session_token,
            frontend_dist_dir,
        }
    }

    pub fn with_data_dir(data_dir: PathBuf, session_token: Option<String>) -> Self {
        let base_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let frontend_dist_dir = std::env::var("SUBNOVA_FRONTEND_DIST")
            .map(PathBuf::from)
            .unwrap_or_else(|_| base_dir.join("frontend").join("dist"));

        Self {
            app_name: "SubNova Studio".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            base_dir,
            data_dir,
            session_token,
            frontend_dist_dir,
        }
    }

    pub fn for_test(dir: &Path, session_token: Option<String>) -> Self {
        let base_dir = dir.join("base");
        let data_dir = dir.join("data");
        let frontend_dist_dir = dir.join("dist");
        Self {
            app_name: "SubNova Studio".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            base_dir,
            data_dir,
            session_token,
            frontend_dist_dir,
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("subnova.sqlite3")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join("media")
    }

    pub fn projects_dir(&self) -> PathBuf {
        self.data_dir.join("projects")
    }

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join("provider_keys.vault")
    }

    pub fn desktop_prefs_path(&self) -> PathBuf {
        self.data_dir.join("desktop_prefs.json")
    }

    pub fn translation_settings_path(&self) -> PathBuf {
        self.data_dir.join("translation_settings.json")
    }

    pub fn waveforms_dir(&self) -> PathBuf {
        self.data_dir.join("waveforms")
    }

    pub fn scenes_dir(&self) -> PathBuf {
        self.data_dir.join("scenes")
    }

    pub fn whisper_dir(&self) -> PathBuf {
        self.data_dir.join("whisper")
    }

    pub fn whisper_bin_dir(&self) -> PathBuf {
        self.whisper_dir().join("bin")
    }

    pub fn whisper_models_dir(&self) -> PathBuf {
        self.whisper_dir().join("models")
    }

    pub fn whisper_tmp_dir(&self) -> PathBuf {
        self.whisper_dir().join("tmp")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    pub fn vocal_isolation_models_dir(&self) -> PathBuf {
        self.models_dir().join("vocal_isolation")
    }

    pub fn diarization_models_dir(&self) -> PathBuf {
        self.models_dir().join("diarization")
    }

    pub fn local_ai_dir(&self) -> PathBuf {
        self.data_dir.join("local_ai")
    }

    pub fn local_ai_bin_dir(&self) -> PathBuf {
        self.local_ai_dir().join("bin")
    }

    pub fn local_ai_models_dir(&self) -> PathBuf {
        self.local_ai_dir().join("models")
    }

    pub fn local_ai_tmp_dir(&self) -> PathBuf {
        self.local_ai_dir().join("tmp")
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        fs::create_dir_all(self.backups_dir())?;
        fs::create_dir_all(self.media_dir())?;
        fs::create_dir_all(self.projects_dir())?;
        Ok(())
    }
}

fn is_dir_writable_probe(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".write_probe_{}", uuid::Uuid::new_v4()));
    if fs::write(&probe, b"ok").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn os_user_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join("SubNovaStudio").join("data"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share/subnova/data"))
    }
}

fn resolve_data_dir(base_dir: &Path) -> PathBuf {
    if let Ok(env_dir) = std::env::var("SUBNOVA_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|parent| parent.to_path_buf()));
    let portable_mode = exe_dir
        .as_ref()
        .map(|d| d.join("portable.mode").exists())
        .unwrap_or(false);
    let is_packaged = std::env::var("SUBNOVA_PACKAGED")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !portable_mode {
        if let Some(dir) = os_user_data_dir() {
            if is_packaged && is_dir_writable_probe(&dir) {
                return dir;
            }
        }
    }

    // Keep workspace-local `./data` for dev runs (`cargo run` / repo root with Cargo.toml)
    // or explicit portable mode; installed binaries always target OS user app data dirs.
    let is_dev_checkout = base_dir.join("Cargo.toml").exists();
    if portable_mode || is_dev_checkout {
        let local_data = base_dir.join("data");
        if is_dir_writable_probe(&local_data) {
            return local_data;
        }
    }

    if let Some(dir) = os_user_data_dir() {
        if is_dir_writable_probe(&dir) {
            return dir;
        }
    }

    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
        let candidate = PathBuf::from(local_appdata).join("SubNovaStudio").join("data");
        if is_dir_writable_probe(&candidate) {
            return candidate;
        }
    }

    std::env::temp_dir().join("SubNovaStudio").join("data")
}
