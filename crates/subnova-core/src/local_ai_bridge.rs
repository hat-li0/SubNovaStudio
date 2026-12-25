use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmbeddedEndpoint {
    pub base_url: String,
    pub api_key: String,
    pub model_id: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EmbeddedEngineState {
    #[default]
    Idle,
    Loading,
    Ready,
    AutoRecovered,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct EmbeddedEngineStatus {
    pub state: EmbeddedEngineState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_ar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_en: Option<String>,
}

/// RAII lease held while local Whisper runs on the GPU.
/// When dropped, invokes the optional release hook (e.g. clearing busy state
/// or signaling that the embedded llama-server may reload on next request).
pub struct WhisperGpuLease {
    on_release: Option<Box<dyn FnOnce() + Send>>,
}

impl WhisperGpuLease {
    pub fn new(on_release: Option<Box<dyn FnOnce() + Send>>) -> Self {
        Self { on_release }
    }

    pub fn noop() -> Self {
        Self { on_release: None }
    }
}

impl Drop for WhisperGpuLease {
    fn drop(&mut self) {
        if let Some(f) = self.on_release.take() {
            f();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TokenTelemetrySnapshot {
    pub last_completion_tokens: u64,
    pub last_prompt_tokens: u64,
    pub session_completion_tokens: u64,
    pub session_prompt_tokens: u64,
    pub tokens_per_second: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_model: Option<String>,
    pub is_generating: bool,
    pub is_actual_usage: bool,
}

/// RAII guard that marks `is_generating = true` on creation and guarantees
/// resetting it to `false` on drop (even across errors or cancellations).
pub struct GeneratingGuard {
    runtime: Option<std::sync::Arc<dyn EmbeddedAiRuntime>>,
}

impl GeneratingGuard {
    pub fn start(runtime: Option<std::sync::Arc<dyn EmbeddedAiRuntime>>, model: &str) -> Self {
        if let Some(ref rt) = runtime {
            rt.set_generating(Some(model), true);
        }
        Self { runtime }
    }
}

impl Drop for GeneratingGuard {
    fn drop(&mut self) {
        if let Some(ref rt) = self.runtime {
            rt.set_generating(None, false);
        }
    }
}

/// Leaf-crate bridge allowing `subnova-ai` and `subnova-server` to coordinate
/// with the embedded `llama-server` sidecar managed inside `src-tauri` without
/// introducing circular crate dependencies.
pub trait EmbeddedAiRuntime: Send + Sync {
    fn ensure_running<'a>(
        &'a self,
        model_id: Option<String>,
    ) -> Pin<Box<dyn Future<Output = Result<EmbeddedEndpoint, String>> + Send + 'a>>;

    fn acquire_whisper_gpu_lease<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<WhisperGpuLease, String>> + Send + 'a>>;

    fn status_snapshot<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = EmbeddedEngineStatus> + Send + 'a>>;

    fn shutdown<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn record_token_usage(
        &self,
        _model: &str,
        _prompt_tokens: Option<u64>,
        _completion_tokens: Option<u64>,
        _tokens_per_second: Option<f64>,
    ) {
    }

    fn set_generating(&self, _model: Option<&str>, _is_generating: bool) {}

    fn get_token_telemetry(&self) -> TokenTelemetrySnapshot {
        TokenTelemetrySnapshot::default()
    }

    fn reset_token_telemetry(&self) -> TokenTelemetrySnapshot {
        TokenTelemetrySnapshot::default()
    }

    fn list_installed_model_ids(&self) -> Vec<String> {
        Vec::new()
    }
}
