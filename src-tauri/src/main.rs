#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod commands;
mod local_ai;
mod mpv;

use commands::{
    auto_fix_project_qc, bind_project_series_bible, create_series_bible, delete_character_card,
    delete_series_bible, download_whisper_asset, export_support_bundle, get_hardware_profile,
    get_live_ass_preview, get_season_queue_status, get_session_bootstrap, get_waveform_peaks,
    get_whisper_status, import_series_bible_from_work, list_series_bibles,
    local_ai_cancel_download, local_ai_delete_model, local_ai_get_engine_status,
    local_ai_get_recommendation, local_ai_get_token_telemetry, local_ai_import_model,
    local_ai_list_installed_models, local_ai_pause_download, local_ai_probe_hardware,
    local_ai_reset_token_telemetry, local_ai_resume_download, local_ai_select_model,
    local_ai_setup_engine_and_model, local_ai_start_engine, local_ai_stop_engine,
    mpv_browse_dll, mpv_command_play_pause, mpv_install, mpv_load, mpv_seek, mpv_set_bounds,
    mpv_set_rate, mpv_set_visible, mpv_set_volume, mpv_status, mpv_sync_ass, mpv_unload,
    open_external_url, pick_file, pick_folder, pick_save_file, resolve_startup_subtitle_file,
    reveal_in_explorer, scan_project_qc, set_embedded_backend_pref, take_pending_open_file,
    transcribe_with_whisper, update_cue_timing, update_series_bible, upsert_character_card,
    DesktopServerInfo,
};
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subnova_core::{
    apply_process_priority, generate_session_token, is_rtss_active, load_desktop_prefs, AppConfig,
    EmbeddedAiRuntime,
};
use subnova_db::Database;
use subnova_server::build_router;
use subnova_server::state::AppState;
use tauri::{DragDropEvent, Emitter, Manager, WindowEvent};
use tokio::net::TcpListener;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeDropPayload {
    paths: Vec<String>,
    file_path: String,
    filename: String,
    parent_dir: String,
    dropped_at_ms: u128,
}

fn wait_for_health_ready(port: u16) {
    let addr = format!("127.0.0.1:{port}");
    for _ in 0..50 {
        if let Ok(mut stream) = TcpStream::connect(&addr) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
            let req = "GET /api/ready HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
            if stream.write_all(req.as_bytes()).is_ok() {
                let mut buf = [0u8; 64];
                if let Ok(n) = stream.read(&mut buf) {
                    if n > 0 && String::from_utf8_lossy(&buf[..n]).contains("200") {
                        return;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

const MAX_DISK_LOG_BYTES: u64 = 5 * 1024 * 1024; // 5 MiB

struct RollingFileLog {
    path: PathBuf,
    prev_path: PathBuf,
    current_size: u64,
    file: Option<File>,
}

impl RollingFileLog {
    fn new(log_dir: &Path) -> Self {
        let _ = fs::create_dir_all(log_dir);
        let path = log_dir.join("subnova.log");
        let prev_path = log_dir.join("subnova.log.prev");
        let mut current_size = 0;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        if let Some(ref f) = file {
            current_size = f.metadata().map(|m| m.len()).unwrap_or(0);
        }
        Self {
            path,
            prev_path,
            current_size,
            file,
        }
    }

    fn rotate_if_needed(&mut self, incoming_bytes: u64) {
        if self.current_size.saturating_add(incoming_bytes) <= MAX_DISK_LOG_BYTES {
            return;
        }
        self.file.take();
        let _ = fs::remove_file(&self.prev_path);
        let _ = fs::rename(&self.path, &self.prev_path);
        self.file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)
            .ok();
        self.current_size = 0;
    }

    fn write_line(&mut self, line: &str) {
        let incoming = line.len().saturating_add(1) as u64;
        self.rotate_if_needed(incoming);
        if self.file.is_none() {
            self.file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .ok();
            self.current_size = self
                .file
                .as_ref()
                .and_then(|f| f.metadata().ok())
                .map(|m| m.len())
                .unwrap_or(0);
        }
        if let Some(ref mut f) = self.file {
            if f.write_all(line.as_bytes()).is_ok() && f.write_all(b"\n").is_ok() {
                self.current_size = self.current_size.saturating_add(incoming);
            }
        }
    }
}

static DISK_LOG_SINK: OnceLock<Mutex<RollingFileLog>> = OnceLock::new();

fn init_disk_log(data_dir: &Path) {
    let log_dir = data_dir.join("logs");
    let _ = DISK_LOG_SINK.get_or_init(|| Mutex::new(RollingFileLog::new(&log_dir)));
}

struct TeeLogMakeWriter;

struct TeeLogWriter {
    buf: Vec<u8>,
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TeeLogMakeWriter {
    type Writer = TeeLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TeeLogWriter { buf: Vec::new() }
    }
}

impl Write for TeeLogWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(data);
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        Ok(())
    }
}

impl Drop for TeeLogWriter {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            let line = String::from_utf8_lossy(&self.buf);
            let mut disk_guard = DISK_LOG_SINK
                .get()
                .map(|m| m.lock().unwrap_or_else(|e| e.into_inner()));
            for part in line.lines() {
                subnova_core::diagnostics::push_log_line(part);
                if let Some(ref mut disk) = disk_guard {
                    disk.write_line(part);
                }
            }
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .with_ansi(false)
        .with_writer(TeeLogMakeWriter)
        .init();

    let token = generate_session_token();
    let config = AppConfig::load(Some(token.clone()));
    if let Err(e) = config.ensure_dirs() {
        tracing::error!("Failed to initialize data directories: {e}");
    }
    init_disk_log(&config.data_dir);

    let prefs = load_desktop_prefs(&config.desktop_prefs_path());
    let rtss_detected = is_rtss_active();
    let disable_gpu = prefs.disable_webview_gpu || rtss_detected;
    if disable_gpu {
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disable-gpu");
    }
    if prefs.lower_backend_priority {
        let _ = apply_process_priority(true);
    }

    let db = match Database::open(&config.db_path()) {
        Ok(db) => db,
        Err(e) => {
            tracing::error!("Failed to open SQLite database: {e}");
            std::process::exit(1);
        }
    };

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("Failed to create Tokio runtime: {e}");
            std::process::exit(1);
        }
    };

    let config_for_commands = config.clone();
    let mpv_manager = std::sync::Arc::new(mpv::MpvManager::new(config.data_dir.clone()));
    let setup_mpv = mpv_manager.clone();
    let shutdown_mpv = mpv_manager.clone();
    let exit_mpv = mpv_manager.clone();
    let local_ai = std::sync::Arc::new(local_ai::LocalAiRuntime::new(config.clone()));
    let state = AppState::new(config, db.clone(), Some(disable_gpu), true)
        .with_embedded_ai(local_ai.clone());
    let shutdown_token = state.shutdown_token.clone();
    let shutdown_state = state.clone();
    let shutdown_local_ai = local_ai.clone();
    let setup_local_ai = local_ai.clone();
    let router = build_router(state);

    let (bound_port, listener) = match runtime.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        Ok::<(u16, TcpListener), std::io::Error>((port, listener))
    }) {
        Ok(pair) => pair,
        Err(e) => {
            tracing::error!("Failed to bind ephemeral localhost port: {e}");
            std::process::exit(1);
        }
    };

    let server_shutdown = shutdown_token.clone();
    let server_handle = runtime.spawn(async move {
        if let Err(e) = axum::serve(listener, router)
            .with_graceful_shutdown(server_shutdown.cancelled_owned())
            .await
        {
            tracing::error!("Embedded Axum server error: {e}");
        }
    });

    wait_for_health_ready(bound_port);

    let pending_open_file = resolve_startup_subtitle_file(std::env::args_os().skip(1));

    let server_info = DesktopServerInfo {
        port: bound_port,
        token,
        config: config_for_commands,
        app_state: shutdown_state.clone(),
        local_ai,
        pending_open_file: std::sync::Mutex::new(pending_open_file),
    };

    let window_shutdown = shutdown_token.clone();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .setup(move |app| {
            setup_local_ai.set_event_sink(std::sync::Arc::new(
                local_ai::TauriLocalAiEventSink::new(app.handle().clone()),
            ));
            setup_mpv.set_app_handle(app.handle().clone());
            Ok(())
        });
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    let exit_code = match builder
        .manage(server_info)
        .manage(mpv_manager)
        .invoke_handler(tauri::generate_handler![
            get_session_bootstrap,
            take_pending_open_file,
            open_external_url,
            pick_folder,
            pick_file,
            pick_save_file,
            reveal_in_explorer,
            get_hardware_profile,
            export_support_bundle,
            list_series_bibles,
            create_series_bible,
            update_series_bible,
            delete_series_bible,
            upsert_character_card,
            delete_character_card,
            bind_project_series_bible,
            import_series_bible_from_work,
            scan_project_qc,
            auto_fix_project_qc,
            get_season_queue_status,
            get_waveform_peaks,
            get_live_ass_preview,
            update_cue_timing,
            get_whisper_status,
            download_whisper_asset,
            transcribe_with_whisper,
            local_ai_probe_hardware,
            local_ai_get_recommendation,
            local_ai_setup_engine_and_model,
            local_ai_pause_download,
            local_ai_resume_download,
            local_ai_cancel_download,
            local_ai_get_engine_status,
            local_ai_start_engine,
            local_ai_stop_engine,
            local_ai_list_installed_models,
            local_ai_import_model,
            local_ai_delete_model,
            local_ai_select_model,
            local_ai_get_token_telemetry,
            local_ai_reset_token_telemetry,
            set_embedded_backend_pref,
            mpv_status,
            mpv_install,
            mpv_browse_dll,
            mpv_load,
            mpv_set_bounds,
            mpv_set_visible,
            mpv_command_play_pause,
            mpv_seek,
            mpv_set_rate,
            mpv_set_volume,
            mpv_sync_ass,
            mpv_unload,
        ])
        .on_window_event(move |window, event| match event {
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                let path_strings: Vec<String> = paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                if let Some(first) = paths.first() {
                    let payload = NativeDropPayload {
                        paths: path_strings,
                        file_path: first.to_string_lossy().to_string(),
                        filename: first
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        parent_dir: first
                            .parent()
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        dropped_at_ms: SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or(0),
                    };
                    let _ = window.emit("subnova:native-drop", &payload);
                    if let Ok(detail_json) = serde_json::to_string(&payload) {
                        let safe_json = detail_json
                            .replace('<', "\\u003c")
                            .replace('\u{2028}', "\\u2028")
                            .replace('\u{2029}', "\\u2029");
                        let js = format!(
                            "window.dispatchEvent(new CustomEvent('subnova:native-drop', {{ detail: {safe_json} }}));"
                        );
                        if let Some(wv) = window.get_webview_window(window.label()) {
                            let _ = wv.eval(&js);
                        }
                    }
                }
            }
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
                shutdown_mpv.shutdown();
                window_shutdown.cancel();
            }
            _ => {}
        })
        .run(tauri::generate_context!())
    {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!("Fatal error while running SubNova Studio: {e}");
            1
        }
    };

    exit_mpv.shutdown();
    shutdown_token.cancel();
    runtime.block_on(async {
        let cancel_tasks = async {
            shutdown_local_ai.shutdown().await;
            let cancelled_tasks = shutdown_state.task_registry.cancel_all().await;
            if cancelled_tasks > 0 {
                tracing::info!("Cancelled {cancelled_tasks} registered background tasks");
            }
            if let Ok(jobs) = shutdown_state.batch_runner.list_jobs().await {
                for j in jobs {
                    if matches!(
                        j.status,
                        subnova_core::BatchJobStatus::Running
                            | subnova_core::BatchJobStatus::Paused
                    ) {
                        let _ = shutdown_state.batch_runner.cancel_batch(&j.id).await;
                    }
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(cancel_tasks, server_handle)
        })
        .await;
    });
    if let Err(e) = db.checkpoint_truncate() {
        tracing::warn!("WAL checkpoint on desktop exit failed: {e}");
    }
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}
