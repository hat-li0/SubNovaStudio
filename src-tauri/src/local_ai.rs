pub use subnova_local_ai::*;

use subnova_core::TokenTelemetrySnapshot;
use tauri::Emitter;

/// Bridges framework-agnostic `subnova_local_ai` events to Tauri's IPC emitter.
pub struct TauriLocalAiEventSink {
    app_handle: tauri::AppHandle,
}

impl TauriLocalAiEventSink {
    pub fn new(app_handle: tauri::AppHandle) -> Self {
        Self { app_handle }
    }
}

impl LocalAiEventSink for TauriLocalAiEventSink {
    fn on_download_progress(&self, event: DownloadProgressEvent) {
        let _ = self.app_handle.emit(EVENT_DOWNLOAD_PROGRESS, &event);
    }

    fn on_engine_status(&self, event: EngineStatusEvent) {
        let _ = self.app_handle.emit(EVENT_ENGINE_STATUS, &event);
    }

    fn on_engine_notice(&self, event: EngineStatusEvent) {
        let _ = self.app_handle.emit(EVENT_ENGINE_NOTICE, &event);
    }

    fn on_token_telemetry(&self, snapshot: TokenTelemetrySnapshot) {
        let _ = self.app_handle.emit(EVENT_TOKEN_TELEMETRY, &snapshot);
    }
}
