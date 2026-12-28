use serde::Serialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

pub const APPROVED_EXTERNAL_URLS: &[&str] = &[
    "https://ko-fi.com/hatli0",
    "https://creators.sa/hat-li",
    "https://github.com/hat-li0/SubNovaStudio",
    "https://github.com/hat-li0/SubNovaStudio/releases",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingOpenFile {
    pub file_path: String,
    pub filename: String,
    pub parent_dir: String,
}

pub fn is_approved_external_url(url: &str) -> bool {
    APPROVED_EXTERNAL_URLS.contains(&url)
}

pub fn strip_windows_extended_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

pub fn resolve_startup_subtitle_file<I, S>(args: I) -> Option<PendingOpenFile>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    for arg in args {
        let os_arg: OsString = arg.into();
        if os_arg.to_string_lossy().starts_with('-') {
            continue;
        }
        let path = PathBuf::from(os_arg);
        let is_supported = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("srt") || ext.eq_ignore_ascii_case("ass"))
            .unwrap_or(false);
        if !is_supported || !path.is_file() {
            continue;
        }
        let normalized = std::fs::canonicalize(&path).unwrap_or(path);
        let raw_str = normalized.to_string_lossy();
        let file_path = strip_windows_extended_prefix(&raw_str);
        let clean_path = Path::new(&file_path);
        let filename = clean_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let parent_dir = clean_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        return Some(PendingOpenFile {
            file_path,
            filename,
            parent_dir,
        });
    }
    None
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionBootstrap {
    pub port: u16,
    pub token: String,
    pub base_url: String,
    pub ws_url: String,
    pub is_desktop: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PickedFileResult {
    pub file_path: Option<String>,
    pub filename: Option<String>,
    pub parent_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PickedFolderResult {
    pub folder_path: Option<String>,
}

pub struct DesktopServerInfo {
    pub port: u16,
    pub token: String,
    pub config: subnova_core::AppConfig,
    pub app_state: subnova_server::state::AppState,
    pub local_ai: std::sync::Arc<crate::local_ai::LocalAiRuntime>,
    pub pending_open_file: Mutex<Option<PendingOpenFile>>,
}

#[tauri::command]
pub fn take_pending_open_file(state: State<'_, DesktopServerInfo>) -> Option<PendingOpenFile> {
    state.pending_open_file.lock().ok().and_then(|mut g| g.take())
}

#[tauri::command]
pub fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !is_approved_external_url(&url) {
        return Err("URL is not on the approved external link allowlist".to_string());
    }
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| format!("Failed to open external URL: {e}"))
}

#[tauri::command]
pub fn get_session_bootstrap(state: State<'_, DesktopServerInfo>) -> SessionBootstrap {
    SessionBootstrap {
        port: state.port,
        token: state.token.clone(),
        base_url: format!("http://127.0.0.1:{}", state.port),
        ws_url: format!("ws://127.0.0.1:{}/ws?token={}", state.port, state.token),
        is_desktop: true,
    }
}

#[tauri::command]
pub async fn pick_folder(
    app: tauri::AppHandle,
    initial_dir: Option<String>,
) -> Result<PickedFolderResult, String> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app.dialog().file();
        if let Some(dir) = initial_dir.as_deref().filter(|s| !s.trim().is_empty()) {
            builder = builder.set_directory(PathBuf::from(dir));
        }
        builder.blocking_pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(PickedFolderResult {
        folder_path: picked.map(|p| p.to_string()),
    })
}

#[tauri::command]
pub async fn pick_file(app: tauri::AppHandle) -> Result<PickedFileResult, String> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .add_filter(
                "Media & Subtitles",
                &[
                    "mkv", "mp4", "webm", "mov", "avi", "ts", "srt", "ass", "ssa", "vtt", "sub",
                    "sbv",
                ],
            )
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;

    Ok(match picked {
        Some(fp) => {
            let path_str = fp.to_string();
            let pb = PathBuf::from(&path_str);
            PickedFileResult {
                filename: pb.file_name().map(|n| n.to_string_lossy().to_string()),
                parent_dir: pb.parent().map(|p| p.to_string_lossy().to_string()),
                file_path: Some(path_str),
            }
        }
        None => PickedFileResult {
            file_path: None,
            filename: None,
            parent_dir: None,
        },
    })
}

#[tauri::command]
pub async fn pick_save_file(
    app: tauri::AppHandle,
    initial_dir: Option<String>,
    default_filename: Option<String>,
) -> Result<PickedFileResult, String> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app.dialog().file();
        if let Some(dir) = initial_dir.as_deref().filter(|s| !s.trim().is_empty()) {
            builder = builder.set_directory(PathBuf::from(dir));
        }
        if let Some(name) = default_filename.as_deref().filter(|s| !s.trim().is_empty()) {
            builder = builder.set_file_name(name);
        }
        builder.blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match picked {
        Some(fp) => {
            let path_str = fp.to_string();
            let pb = PathBuf::from(&path_str);
            PickedFileResult {
                filename: pb.file_name().map(|n| n.to_string_lossy().to_string()),
                parent_dir: pb.parent().map(|p| p.to_string_lossy().to_string()),
                file_path: Some(path_str),
            }
        }
        None => PickedFileResult {
            file_path: None,
            filename: None,
            parent_dir: None,
        },
    })
}

#[tauri::command]
pub async fn reveal_in_explorer(
    app: tauri::AppHandle,
    target_path: String,
) -> Result<bool, String> {
    let trimmed = target_path.trim().to_string();
    if trimmed.is_empty() || trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err("Invalid target_path".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let pb = PathBuf::from(&trimmed);
        if !pb.exists() {
            return Err("Target path does not exist".to_string());
        }
        let canonical = std::fs::canonicalize(&pb).unwrap_or(pb);
        app.opener()
            .reveal_item_in_dir(canonical)
            .map_err(|e| e.to_string())?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_hardware_profile() -> Result<subnova_core::HardwareProfile, String> {
    tauri::async_runtime::spawn_blocking(|| {
        subnova_core::diagnostics::probe_hardware_profile(false, false, false)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn export_support_bundle(
    state: State<'_, DesktopServerInfo>,
) -> Result<subnova_core::SupportBundleReport, String> {
    let config = state.config.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let vault = subnova_core::SecretVault::new(config.vault_path());
        let known_secrets: Vec<String> = vault
            .load_all()
            .map(|map| map.into_values().filter(|v| !v.trim().is_empty()).collect())
            .unwrap_or_default();
        let hardware = subnova_core::diagnostics::probe_hardware_profile(false, false, false);
        subnova_core::diagnostics::export_support_bundle_zip(&config, &hardware, &known_secrets)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn api_err(err: subnova_server::error::ApiError) -> String {
    match err {
        subnova_server::error::ApiError::Simple { message, .. } => message,
        other => format!("{other:?}"),
    }
}

#[tauri::command]
pub async fn list_series_bibles(
    state: State<'_, DesktopServerInfo>,
) -> Result<serde_json::Value, String> {
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::list_series_bibles(axum::extract::State(app_state))
        .await
        .map(|axum::Json(v)| v)
        .map_err(api_err)
}

#[tauri::command]
pub async fn create_series_bible(
    state: State<'_, DesktopServerInfo>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let req: subnova_server::routes::series_bible::CreateSeriesBibleRequest =
        serde_json::from_value(payload).map_err(|e| e.to_string())?;
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::create_series_bible(
        axum::extract::State(app_state),
        axum::Json(req),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn update_series_bible(
    state: State<'_, DesktopServerInfo>,
    bible_id: String,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let req: subnova_server::routes::series_bible::UpdateSeriesBibleRequest =
        serde_json::from_value(payload).map_err(|e| e.to_string())?;
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::update_series_bible(
        axum::extract::State(app_state),
        axum::extract::Path(bible_id),
        axum::Json(req),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn delete_series_bible(
    state: State<'_, DesktopServerInfo>,
    bible_id: String,
) -> Result<serde_json::Value, String> {
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::delete_series_bible(
        axum::extract::State(app_state),
        axum::extract::Path(bible_id),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn upsert_character_card(
    state: State<'_, DesktopServerInfo>,
    bible_id: String,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let req: subnova_server::routes::series_bible::CharacterCardInput =
        serde_json::from_value(payload).map_err(|e| e.to_string())?;
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::upsert_character_card(
        axum::extract::State(app_state),
        axum::extract::Path(bible_id),
        axum::Json(req),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn delete_character_card(
    state: State<'_, DesktopServerInfo>,
    bible_id: String,
    char_id: String,
) -> Result<serde_json::Value, String> {
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::delete_character_card(
        axum::extract::State(app_state),
        axum::extract::Path((bible_id, char_id)),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn bind_project_series_bible(
    state: State<'_, DesktopServerInfo>,
    project_id: String,
    series_bible_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let req = subnova_server::routes::series_bible::BindProjectSeriesBibleRequest {
        project_id,
        series_bible_id,
    };
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::bind_project_series_bible(
        axum::extract::State(app_state),
        axum::Json(req),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn scan_project_qc(
    state: State<'_, DesktopServerInfo>,
    project_id: String,
    cps_limit: Option<f64>,
    cpl_limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    let query = subnova_server::routes::qa_sync::LintQuery {
        cps_limit: cps_limit.unwrap_or(20.0),
        cpl_limit: cpl_limit.unwrap_or(42),
        check_diacritics: false,
    };
    let app_state = state.app_state.clone();
    subnova_server::routes::qa_sync::scan_qc_project(
        axum::extract::State(app_state),
        axum::extract::Path(project_id),
        axum::extract::Query(query),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn auto_fix_project_qc(
    state: State<'_, DesktopServerInfo>,
    project_id: String,
) -> Result<serde_json::Value, String> {
    let app_state = state.app_state.clone();
    subnova_server::routes::qa_sync::auto_fix_project(
        axum::extract::State(app_state),
        axum::extract::Path(project_id),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn get_season_queue_status(
    state: State<'_, DesktopServerInfo>,
    batch_id: String,
) -> Result<serde_json::Value, String> {
    let app_state = state.app_state.clone();
    subnova_server::routes::batch::get_season_queue_status(
        axum::extract::State(app_state),
        axum::extract::Path(batch_id),
    )
    .await
    .and_then(|axum::Json(v)| {
        serde_json::to_value(v).map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
    })
    .map_err(api_err)
}

#[tauri::command]
pub async fn import_series_bible_from_work(
    state: State<'_, DesktopServerInfo>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let req: subnova_core::ImportFromWorkRequest =
        serde_json::from_value(payload).map_err(|e| e.to_string())?;
    let app_state = state.app_state.clone();
    subnova_server::routes::series_bible::import_series_bible_from_work(
        axum::extract::State(app_state),
        axum::Json(req),
    )
    .await
    .and_then(|axum::Json(v)| {
        serde_json::to_value(v).map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
    })
    .map_err(api_err)
}

#[tauri::command]
pub async fn get_waveform_peaks(
    state: State<'_, DesktopServerInfo>,
    media_path: String,
    peaks_per_second: Option<u32>,
    task_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let query = subnova_server::routes::phase4_media::WaveformQuery {
        media_path,
        peaks_per_second,
        task_id,
    };
    let app_state = state.app_state.clone();
    subnova_server::routes::phase4_media::get_waveform_peaks(
        axum::extract::State(app_state),
        axum::extract::Query(query),
    )
    .await
    .and_then(|axum::Json(v)| {
        serde_json::to_value(v).map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
    })
    .map_err(api_err)
}

#[tauri::command]
pub async fn get_live_ass_preview(
    state: State<'_, DesktopServerInfo>,
    project_id: String,
    mode: Option<String>,
    font_name: Option<String>,
    font_size: Option<u32>,
) -> Result<serde_json::Value, String> {
    let query = subnova_server::routes::phase4_media::PreviewAssQuery {
        mode,
        font_name,
        font_size,
    };
    let app_state = state.app_state.clone();
    subnova_server::routes::phase4_media::get_live_ass_preview(
        axum::extract::State(app_state),
        axum::extract::Path(project_id),
        axum::extract::Query(query),
    )
    .await
    .and_then(|axum::Json(v)| {
        serde_json::to_value(v).map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
    })
    .map_err(api_err)
}

#[tauri::command]
pub async fn update_cue_timing(
    state: State<'_, DesktopServerInfo>,
    project_id: String,
    cue_id: i64,
    start_ms: i64,
    end_ms: i64,
    prevent_overlap: Option<bool>,
) -> Result<serde_json::Value, String> {
    let req = subnova_core::CueTimingPatchRequest {
        start_ms,
        end_ms,
        prevent_overlap: prevent_overlap.unwrap_or(true),
    };
    let app_state = state.app_state.clone();
    subnova_server::routes::phase4_media::patch_cue_timing(
        axum::extract::State(app_state),
        axum::extract::Path((project_id, cue_id)),
        axum::Json(req),
    )
    .await
    .map(|axum::Json(v)| v)
    .map_err(api_err)
}

#[tauri::command]
pub async fn get_whisper_status(
    state: State<'_, DesktopServerInfo>,
) -> Result<serde_json::Value, String> {
    let app_state = state.app_state.clone();
    subnova_server::routes::phase4_media::get_whisper_status(axum::extract::State(app_state))
        .await
        .and_then(|axum::Json(v)| {
            serde_json::to_value(v)
                .map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
        })
        .map_err(api_err)
}

#[tauri::command]
pub async fn download_whisper_asset(
    state: State<'_, DesktopServerInfo>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let req: subnova_core::WhisperDownloadRequest =
        serde_json::from_value(payload).map_err(|e| e.to_string())?;
    let app_state = state.app_state.clone();
    subnova_server::routes::phase4_media::download_whisper_asset(
        axum::extract::State(app_state),
        axum::Json(req),
    )
    .await
    .and_then(|axum::Json(v)| {
        serde_json::to_value(v).map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
    })
    .map_err(api_err)
}

#[tauri::command]
pub async fn transcribe_with_whisper(
    state: State<'_, DesktopServerInfo>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let req: subnova_core::WhisperTranscribeRequest =
        serde_json::from_value(payload).map_err(|e| e.to_string())?;
    let app_state = state.app_state.clone();
    subnova_server::routes::phase4_media::transcribe_with_whisper(
        axum::extract::State(app_state),
        axum::Json(req),
    )
    .await
    .and_then(|axum::Json(v)| {
        serde_json::to_value(v).map_err(|e| subnova_server::error::ApiError::internal(e.to_string()))
    })
    .map_err(api_err)
}

#[tauri::command]
pub async fn local_ai_probe_hardware(
    state: State<'_, DesktopServerInfo>,
) -> Result<crate::local_ai::HardwareCapabilities, String> {
    Ok(state.local_ai.probe_hardware().await)
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_get_recommendation(
    state: State<'_, DesktopServerInfo>,
    selectedModelId: Option<String>,
) -> Result<crate::local_ai::ModelRecommendation, String> {
    state
        .local_ai
        .get_recommendation(selectedModelId)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_setup_engine_and_model(
    state: State<'_, DesktopServerInfo>,
    modelId: String,
    preferCuda: Option<bool>,
    backend: Option<crate::local_ai::BackendKind>,
    ngl: Option<i32>,
) -> Result<crate::local_ai::EngineStatusEvent, String> {
    state
        .local_ai
        .setup_engine_and_model(modelId, preferCuda.unwrap_or(false), backend, ngl)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_pause_download(
    state: State<'_, DesktopServerInfo>,
    taskId: Option<String>,
) -> Result<(), String> {
    let _ = taskId;
    state.local_ai.pause_download().await;
    Ok(())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_resume_download(
    state: State<'_, DesktopServerInfo>,
    taskId: Option<String>,
) -> Result<(), String> {
    let _ = taskId;
    state.local_ai.resume_download().await;
    Ok(())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_cancel_download(
    state: State<'_, DesktopServerInfo>,
    taskId: Option<String>,
) -> Result<(), String> {
    let _ = taskId;
    state.local_ai.cancel_download().await;
    Ok(())
}

#[tauri::command]
pub async fn local_ai_get_engine_status(
    state: State<'_, DesktopServerInfo>,
) -> Result<crate::local_ai::EngineStatusEvent, String> {
    Ok(state.local_ai.get_engine_status())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_start_engine(
    state: State<'_, DesktopServerInfo>,
    modelId: Option<String>,
    preferCuda: Option<bool>,
    backend: Option<crate::local_ai::BackendKind>,
    ngl: Option<i32>,
) -> Result<crate::local_ai::EngineStatusEvent, String> {
    state
        .local_ai
        .start_engine(modelId, preferCuda.unwrap_or(false), backend, ngl)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn local_ai_stop_engine(
    state: State<'_, DesktopServerInfo>,
) -> Result<crate::local_ai::EngineStatusEvent, String> {
    Ok(state.local_ai.stop_engine().await)
}

#[tauri::command]
pub async fn local_ai_list_installed_models(
    state: State<'_, DesktopServerInfo>,
) -> Result<Vec<crate::local_ai::InstalledModelEntry>, String> {
    state
        .local_ai
        .list_installed_models()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_import_model(
    app: tauri::AppHandle,
    state: State<'_, DesktopServerInfo>,
    filePath: Option<String>,
) -> Result<Option<crate::local_ai::InstalledModelEntry>, String> {
    let resolved_path = match filePath.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let picked = tauri::async_runtime::spawn_blocking(move || {
                app.dialog()
                    .file()
                    .add_filter("GGUF Models", &["gguf"])
                    .blocking_pick_file()
            })
            .await
            .map_err(|e| e.to_string())?;
            match picked {
                Some(fp) => PathBuf::from(fp.to_string()),
                None => return Ok(None),
            }
        }
    };

    let entry = state
        .local_ai
        .import_model(resolved_path)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(entry))
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_delete_model(
    state: State<'_, DesktopServerInfo>,
    modelId: String,
) -> Result<String, String> {
    state
        .local_ai
        .delete_model(modelId)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn local_ai_select_model(
    state: State<'_, DesktopServerInfo>,
    modelId: String,
) -> Result<crate::local_ai::EngineStatusEvent, String> {
    state
        .local_ai
        .select_model(modelId)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn local_ai_get_token_telemetry(
    state: State<'_, DesktopServerInfo>,
) -> Result<subnova_core::TokenTelemetrySnapshot, String> {
    Ok(state.local_ai.get_token_telemetry())
}

#[tauri::command]
pub async fn local_ai_reset_token_telemetry(
    state: State<'_, DesktopServerInfo>,
) -> Result<subnova_core::TokenTelemetrySnapshot, String> {
    Ok(state.local_ai.reset_token_telemetry())
}

#[tauri::command]
pub async fn set_embedded_backend_pref(
    state: State<'_, DesktopServerInfo>,
    pref: String,
) -> Result<crate::local_ai::EngineStatusEvent, String> {
    Ok(state.local_ai.set_backend_preference(&pref).await)
}

#[tauri::command]
pub fn mpv_status(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
) -> crate::mpv::MpvStatusPayload {
    mpv.status()
}

#[tauri::command]
pub async fn mpv_install(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
) -> Result<crate::mpv::MpvStatusPayload, String> {
    mpv.inner().install().await
}

#[tauri::command]
pub async fn mpv_browse_dll(
    app: tauri::AppHandle,
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
) -> Result<crate::mpv::MpvStatusPayload, String> {
    let selected = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Select libmpv-2.dll")
            .add_filter("DLL Library", &["dll"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| format!("File dialog task failed: {e}"))?;

    let Some(file_path) = selected else {
        return Ok(mpv.status());
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Invalid selected DLL path: {e}"))?;
    mpv.install_from_dll_path(&path)
}

#[tauri::command]
pub fn mpv_load(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    path: String,
) -> Result<(), String> {
    mpv.load(&path)
}

#[tauri::command]
pub fn mpv_set_bounds(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    mpv.set_bounds(x, y, width, height)
}

#[tauri::command]
pub fn mpv_set_visible(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    visible: bool,
) -> Result<(), String> {
    mpv.set_visible(visible)
}

#[tauri::command]
pub fn mpv_command_play_pause(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    playing: bool,
) -> Result<(), String> {
    mpv.set_playing(playing)
}

#[tauri::command]
pub fn mpv_seek(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    position_ms: f64,
) -> Result<(), String> {
    mpv.seek(position_ms)
}

#[tauri::command]
pub fn mpv_set_rate(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    rate: f64,
) -> Result<(), String> {
    mpv.set_rate(rate)
}

#[tauri::command]
pub fn mpv_set_volume(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    volume: f64,
    muted: bool,
) -> Result<(), String> {
    mpv.set_volume(volume, muted)
}

#[tauri::command]
pub fn mpv_sync_ass(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
    ass_content: String,
) -> Result<(), String> {
    mpv.sync_ass(&ass_content)
}

#[tauri::command]
pub fn mpv_unload(
    mpv: State<'_, std::sync::Arc<crate::mpv::MpvManager>>,
) -> Result<(), String> {
    mpv.unload()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestTempDir {
        path: PathBuf,
    }

    impl TestTempDir {
        fn new(label: &str) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "subnova_cmd_test_{label}_{}_{stamp}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self { path: dir }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn accepts_srt_and_ass_case_insensitive() {
        let temp = TestTempDir::new("ext");
        for name in ["ep1.srt", "ep2.SRT", "ep3.ass", "ep4.Ass"] {
            let file_path = temp.path().join(name);
            fs::write(&file_path, "1\n00:00:00,000 --> 00:00:01,000\nHello\n")
                .expect("write subtitle file");
            let resolved = resolve_startup_subtitle_file([file_path.as_os_str()])
                .unwrap_or_else(|| panic!("expected {name} to be accepted"));
            assert_eq!(resolved.filename, name);
            assert!(!resolved.file_path.starts_with(r"\\?\"));
            assert!(!resolved.parent_dir.is_empty());
        }
    }

    #[test]
    fn skips_flags_and_rejects_unsupported_or_missing_paths() {
        let temp = TestTempDir::new("reject");
        let txt = temp.path().join("notes.txt");
        let mkv = temp.path().join("video.mkv");
        let missing = temp.path().join("missing.srt");
        fs::write(&txt, "text").expect("write txt");
        fs::write(&mkv, "video").expect("write mkv");

        assert!(resolve_startup_subtitle_file(["--dev", "-v", "--flag=1"]).is_none());
        assert!(resolve_startup_subtitle_file([txt.as_os_str()]).is_none());
        assert!(resolve_startup_subtitle_file([mkv.as_os_str()]).is_none());
        assert!(resolve_startup_subtitle_file([missing.as_os_str()]).is_none());

        let valid = temp.path().join("valid.srt");
        fs::write(&valid, "sub").expect("write valid srt");
        let args = vec![
            OsString::from("--dev"),
            txt.into_os_string(),
            valid.clone().into_os_string(),
        ];
        let resolved = resolve_startup_subtitle_file(args).expect("should pick valid.srt");
        assert_eq!(resolved.filename, "valid.srt");
    }

    #[test]
    fn handles_arabic_unicode_and_emoji_filenames() {
        let temp = TestTempDir::new("unicode");
        let subdir = temp.path().join("أنمي_الحلقة_١_日本語_🎬");
        fs::create_dir_all(&subdir).expect("create unicode subdir");
        let name = "ترجمة_عربية_テスト_✨.ass";
        let file_path = subdir.join(name);
        fs::write(&file_path, "[Script Info]\nTitle: Test\n").expect("write unicode ass");

        let resolved =
            resolve_startup_subtitle_file([file_path.as_os_str()]).expect("resolve unicode file");
        assert_eq!(resolved.filename, name);
        assert!(resolved.file_path.ends_with(name));
        assert!(resolved.parent_dir.contains("أنمي_الحلقة_١_日本語_🎬"));
        assert!(!resolved.file_path.starts_with(r"\\?\"));
    }

    #[test]
    fn strips_windows_extended_length_prefix() {
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\C:\Users\Test\ep1.srt"),
            r"C:\Users\Test\ep1.srt"
        );
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\UNC\server\share\ep1.ass"),
            r"\\server\share\ep1.ass"
        );
        assert_eq!(
            strip_windows_extended_prefix(r"C:\Users\Test\ep1.srt"),
            r"C:\Users\Test\ep1.srt"
        );
    }

    #[test]
    fn url_allowlist_requires_exact_match() {
        for url in [
            "https://ko-fi.com/hatli0",
            "https://creators.sa/hat-li",
            "https://github.com/hat-li0/SubNovaStudio",
            "https://github.com/hat-li0/SubNovaStudio/releases",
        ] {
            assert!(is_approved_external_url(url), "expected {url} to be allowed");
        }

        for bad in [
            "https://ko-fi.com/hatli0/extra",
            "https://ko-fi.com/hatli0?ref=evil",
            "https://ko-fi.com/hatli0/",
            "http://ko-fi.com/hatli0",
            "https://github.com/hat-li0/SubNovaStudio/releases/tag/v1",
            "https://github.com/hat-li0/SubNovaStudio-evil",
            "javascript:alert(1)",
            "file:///C:/Windows",
            "",
        ] {
            assert!(
                !is_approved_external_url(bad),
                "expected {bad} to be rejected"
            );
        }
    }
}
