#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod catalog;
pub mod downloader;
pub mod engine;
pub mod gpu_coordinator;
pub mod hardware;
pub mod installer;
pub mod job_object;
pub mod model_manager;
pub mod telemetry;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use subnova_core::{
    AppConfig, EmbeddedAiRuntime, EmbeddedEndpoint, EmbeddedEngineState, EmbeddedEngineStatus,
    TokenTelemetrySnapshot, WhisperGpuLease,
};
use thiserror::Error;
use tokio::sync::Mutex as AsyncMutex;

pub const EVENT_DOWNLOAD_PROGRESS: &str = "local_ai:download_progress";
pub const EVENT_ENGINE_STATUS: &str = "local_ai:engine_status";
pub const EVENT_ENGINE_NOTICE: &str = "local_ai:engine_notice";
pub const EVENT_TOKEN_TELEMETRY: &str = "local-ai:token-telemetry";

/// Framework-agnostic event sink so `LocalAiRuntime` stays decoupled from
/// the Tauri frontend bridge in `subnova-studio`.
pub trait LocalAiEventSink: Send + Sync {
    fn on_download_progress(&self, event: DownloadProgressEvent);
    fn on_engine_status(&self, event: EngineStatusEvent);
    fn on_engine_notice(&self, event: EngineStatusEvent);
    fn on_token_telemetry(&self, snapshot: TokenTelemetrySnapshot);
}

#[derive(Debug, Default)]
pub struct NoopEventSink;

impl LocalAiEventSink for NoopEventSink {
    fn on_download_progress(&self, _event: DownloadProgressEvent) {}
    fn on_engine_status(&self, _event: EngineStatusEvent) {}
    fn on_engine_notice(&self, _event: EngineStatusEvent) {}
    fn on_token_telemetry(&self, _snapshot: TokenTelemetrySnapshot) {}
}

#[derive(Debug, Error)]
#[allow(dead_code)]
pub enum LocalAiError {
    #[error("Hardware probe error: {0}")]
    Hardware(String),
    #[error("Catalog error: {0}")]
    Catalog(String),
    #[error("Insufficient disk space: required {required_bytes} bytes, available {available_bytes} bytes")]
    InsufficientDiskSpace {
        required_bytes: u64,
        available_bytes: u64,
    },
    #[error("Download error: {0}")]
    Download(String),
    #[error("Download cancelled")]
    Cancelled,
    #[error("Download paused")]
    Paused,
    #[error("Checksum mismatch for {filename}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        filename: String,
        expected: String,
        actual: String,
    },
    #[error("Archive installation error: {0}")]
    Install(String),
    #[error("Engine process error: {0}")]
    Engine(String),
    #[error("GPU self-test failed: {0}")]
    GpuSelfTestFailed(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type LocalAiResult<T> = Result<T, LocalAiError>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub vendor: GpuVendor,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_vram_mb: u64,
    pub shared_system_mb: u64,
    pub is_discrete: bool,
    pub is_software: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    #[default]
    Vulkan,
    Cuda,
    CpuAvx2,
    CpuNoAvx,
}

impl BackendKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Vulkan => "vulkan",
            Self::Cuda => "cuda",
            Self::CpuAvx2 => "cpu_avx2",
            Self::CpuNoAvx => "cpu_no_avx",
        }
    }

    pub fn is_gpu(&self) -> bool {
        matches!(self, Self::Vulkan | Self::Cuda)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HardwareCapabilities {
    pub gpus: Vec<GpuAdapterInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_gpu: Option<GpuAdapterInfo>,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub free_disk_mb: u64,
    pub cpu_cores: usize,
    pub has_avx2: bool,
    pub usable_memory_mb: u64,
    pub recommended_backend: BackendKind,
    pub cuda_available: bool,
    pub is_hybrid_laptop: bool,
    pub is_cpu_only: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelTier {
    #[default]
    Tier0CloudRecommended,
    Tier1Compact,
    Tier2Balanced,
    Tier3Pro,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum QualityBadge {
    #[default]
    Weak,
    Medium,
    BalancedPro,
    TopLocal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveSpec {
    pub filename: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EngineReleaseSpec {
    pub backend: BackendKind,
    pub tag: String,
    pub archives: Vec<ArchiveSpec>,
    pub exe_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CatalogModel {
    pub id: String,
    pub display_name: String,
    pub repo_id: String,
    pub filename: String,
    pub url: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub tier: ModelTier,
    #[serde(default)]
    pub is_primary_for_tier: bool,
    pub min_usable_mb: u64,
    pub total_layers: u32,
    #[serde(default)]
    pub active_weight_gb: f64,
    pub estimated_tok_s_hint: String,
    #[serde(default)]
    pub speed_tier_ar: String,
    #[serde(default)]
    pub speed_tier_en: String,
    #[serde(default)]
    pub estimated_tok_s_min: u32,
    #[serde(default)]
    pub estimated_tok_s_max: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_tok_s: Option<f64>,
    #[serde(default)]
    pub is_speed_measured: bool,
    pub quality_badge: QualityBadge,
    pub quality_label_ar: String,
    #[serde(default)]
    pub quality_label_en: String,
    pub verdict_ar: String,
    #[serde(default)]
    pub verdict_en: String,
    pub upgrade_hint_ar: String,
    #[serde(default)]
    pub upgrade_hint_en: String,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelsCatalog {
    pub version: String,
    pub engines: Vec<EngineReleaseSpec>,
    pub models: Vec<CatalogModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelRecommendation {
    pub tier: ModelTier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_model: Option<CatalogModel>,
    pub all_models: Vec<CatalogModel>,
    pub quality_badge: QualityBadge,
    pub quality_label_ar: String,
    #[serde(default)]
    pub quality_label_en: String,
    pub verdict_ar: String,
    #[serde(default)]
    pub verdict_en: String,
    pub upgrade_hint_ar: String,
    #[serde(default)]
    pub upgrade_hint_en: String,
    pub recommend_cloud_fallback: bool,
    pub suggested_ngl: i32,
    pub is_hybrid_override: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_warning_ar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_warning_en: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    #[default]
    Catalog,
    Imported,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledModelEntry {
    pub id: String,
    pub display_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub source: ModelSource,
    pub is_active: bool,
    pub file_exists: bool,
    pub compatibility_hint_ar: String,
    #[serde(default)]
    pub compatibility_hint_en: String,
    pub estimated_hybrid_ngl: i32,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DownloadPhase {
    #[default]
    Pending,
    Downloading,
    Verifying,
    Extracting,
    SelfTesting,
    Completed,
    Paused,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DownloadProgressEvent {
    pub task_id: String,
    pub item_id: String,
    pub item_label_ar: String,
    pub phase: DownloadPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub speed_mb_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EngineLifecycleState {
    #[default]
    Idle,
    Loading,
    Ready,
    AutoRecovered,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct EngineStatusEvent {
    pub state: EngineLifecycleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ngl: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_ar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_en: Option<String>,
}

fn map_lifecycle_state(state: EngineLifecycleState) -> EmbeddedEngineState {
    match state {
        EngineLifecycleState::Idle => EmbeddedEngineState::Idle,
        EngineLifecycleState::Loading => EmbeddedEngineState::Loading,
        EngineLifecycleState::Ready => EmbeddedEngineState::Ready,
        EngineLifecycleState::AutoRecovered => EmbeddedEngineState::AutoRecovered,
        EngineLifecycleState::Stopped => EmbeddedEngineState::Stopped,
        EngineLifecycleState::Error => EmbeddedEngineState::Error,
    }
}

fn find_engine_release(
    catalog: &ModelsCatalog,
    backend: BackendKind,
) -> LocalAiResult<EngineReleaseSpec> {
    let lookup_backend = match backend {
        BackendKind::CpuNoAvx => BackendKind::CpuAvx2,
        other => other,
    };
    catalog
        .engines
        .iter()
        .find(|e| e.backend == lookup_backend)
        .cloned()
        .ok_or_else(|| {
            LocalAiError::Catalog(format!(
                "No engine release entry for backend '{}'",
                backend.as_str()
            ))
        })
}

fn find_exe_in_dir(dir: &PathBuf, exe_name: &str) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(exe_name))
                .unwrap_or(false)
        {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find_exe_in_dir(&path, exe_name) {
                return Some(found);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
struct ActiveLaunchPrefs {
    model_id: Option<String>,
    prefer_cuda: bool,
    backend: Option<BackendKind>,
    ngl_override: Option<i32>,
}

struct DownloadControllerGuard {
    slot: Arc<AsyncMutex<Option<downloader::DownloadController>>>,
}

impl DownloadControllerGuard {
    async fn acquire(
        slot: &Arc<AsyncMutex<Option<downloader::DownloadController>>>,
        controller: downloader::DownloadController,
    ) -> Self {
        let mut guard = slot.lock().await;
        *guard = Some(controller);
        Self {
            slot: Arc::clone(slot),
        }
    }
}

impl Drop for DownloadControllerGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.slot.try_lock() {
            *guard = None;
        } else {
            let slot = Arc::clone(&self.slot);
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let mut guard = slot.lock().await;
                    *guard = None;
                });
            }
        }
    }
}

type EventSinkSlot = Arc<Mutex<Option<Arc<dyn LocalAiEventSink>>>>;

/// Orchestrates hardware probing, catalog selection, on-demand downloads,
/// `llama-server` lifecycle management, and Whisper VRAM coordination.
pub struct LocalAiRuntime {
    config: AppConfig,
    http_client: reqwest::Client,
    engine: Arc<engine::LlamaServerManager>,
    gpu_coordinator: Arc<gpu_coordinator::GpuResourceManager>,
    telemetry: telemetry::TokenTelemetryTracker,
    download_controller: Arc<AsyncMutex<Option<downloader::DownloadController>>>,
    lifecycle_lock: Arc<AsyncMutex<()>>,
    cached_hardware: Arc<AsyncMutex<Option<HardwareCapabilities>>>,
    active_launch_cfg: Arc<AsyncMutex<Option<engine::EngineLaunchConfig>>>,
    active_prefs: Arc<AsyncMutex<ActiveLaunchPrefs>>,
    event_sink: EventSinkSlot,
}

impl LocalAiRuntime {
    pub fn new(config: AppConfig) -> Self {
        let http_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            config,
            http_client,
            engine: Arc::new(engine::LlamaServerManager::new()),
            gpu_coordinator: Arc::new(gpu_coordinator::GpuResourceManager::new(0)),
            telemetry: telemetry::TokenTelemetryTracker::new(),
            download_controller: Arc::new(AsyncMutex::new(None)),
            lifecycle_lock: Arc::new(AsyncMutex::new(())),
            cached_hardware: Arc::new(AsyncMutex::new(None)),
            active_launch_cfg: Arc::new(AsyncMutex::new(None)),
            active_prefs: Arc::new(AsyncMutex::new(ActiveLaunchPrefs::default())),
            event_sink: Arc::new(Mutex::new(None)),
        }
    }

    fn registry_path(&self) -> PathBuf {
        self.config
            .local_ai_dir()
            .join(model_manager::IMPORTED_REGISTRY_FILENAME)
    }

    pub fn set_event_sink(&self, sink: Arc<dyn LocalAiEventSink>) {
        let mut guard = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(sink);
    }

    fn current_sink(&self) -> Option<Arc<dyn LocalAiEventSink>> {
        self.event_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn emit_engine_status(&self, evt: EngineStatusEvent) {
        if let Some(sink) = self.current_sink() {
            sink.on_engine_status(evt);
        }
    }

    fn emit_token_telemetry(&self, snap: TokenTelemetrySnapshot) {
        if let Some(sink) = self.current_sink() {
            sink.on_token_telemetry(snap);
        }
    }

    fn make_download_progress_callback(
        &self,
    ) -> impl Fn(DownloadProgressEvent) + Send + Sync + 'static {
        let sink_slot = Arc::clone(&self.event_sink);
        move |evt: DownloadProgressEvent| {
            let sink = sink_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(sink) = sink {
                sink.on_download_progress(evt);
            }
        }
    }

    fn make_engine_callback(&self) -> engine::EngineEventCallback {
        let sink_slot = Arc::clone(&self.event_sink);
        Arc::new(move |evt: EngineStatusEvent| {
            let sink = sink_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(sink) = sink {
                let has_notice = evt.notice_ar.is_some() || evt.notice_en.is_some();
                sink.on_engine_status(evt.clone());
                if has_notice {
                    sink.on_engine_notice(evt);
                }
            }
        })
    }

    pub async fn probe_hardware(&self) -> HardwareCapabilities {
        let disk_path = self.config.local_ai_dir();
        let hw = tokio::task::spawn_blocking(move || hardware::probe_hardware(&disk_path))
            .await
            .unwrap_or_else(|_| {
                hardware::build_hardware_capabilities(Vec::new(), 0, 0, 0, 1, false)
            });
        self.gpu_coordinator.set_usable_vram_mb(hw.usable_memory_mb);
        let mut cached = self.cached_hardware.lock().await;
        *cached = Some(hw.clone());
        hw
    }

    async fn get_or_probe_hardware(&self) -> HardwareCapabilities {
        let cached = self.cached_hardware.lock().await.clone();
        match cached {
            Some(hw) => hw,
            None => self.probe_hardware().await,
        }
    }

    fn measured_speeds_path(&self) -> PathBuf {
        self.config
            .local_ai_dir()
            .join(telemetry::MEASURED_SPEEDS_FILENAME)
    }

    pub async fn get_recommendation(
        &self,
        selected_model_id: Option<String>,
    ) -> LocalAiResult<ModelRecommendation> {
        let hw = self.get_or_probe_hardware().await;
        let cat = catalog::load_bundled_catalog()?;
        let speeds = telemetry::load_measured_speeds(&self.measured_speeds_path());
        Ok(catalog::recommend_for_hardware_with_speeds(
            &hw,
            &cat,
            selected_model_id.as_deref(),
            &speeds,
        ))
    }

    fn resolve_backend(
        hw: &HardwareCapabilities,
        prefer_cuda: bool,
        backend_override: Option<BackendKind>,
    ) -> BackendKind {
        if let Some(b) = backend_override {
            return b;
        }
        if prefer_cuda && hw.cuda_available {
            return BackendKind::Cuda;
        }
        hw.recommended_backend
    }

    pub async fn setup_engine_and_model(
        &self,
        model_id: String,
        prefer_cuda: bool,
        backend_override: Option<BackendKind>,
        ngl_override: Option<i32>,
    ) -> LocalAiResult<EngineStatusEvent> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        let hw = self.get_or_probe_hardware().await;
        let cat = catalog::load_bundled_catalog()?;
        let model = cat
            .models
            .iter()
            .find(|m| m.id == model_id)
            .cloned()
            .ok_or_else(|| LocalAiError::Catalog(format!("Unknown model id: {model_id}")))?;

        let mut active_backend = Self::resolve_backend(&hw, prefer_cuda, backend_override);
        let release = find_engine_release(&cat, active_backend)?;

        let controller = downloader::DownloadController::new();
        let _ctrl_guard =
            DownloadControllerGuard::acquire(&self.download_controller, controller.clone()).await;

        let task_id = format!("setup-{}", uuid::Uuid::new_v4());
        let bin_dir = self.config.local_ai_bin_dir().join(active_backend.as_str());
        let tmp_dir = self.config.local_ai_tmp_dir();
        let models_dir = self.config.local_ai_models_dir();
        std::fs::create_dir_all(&bin_dir)?;
        std::fs::create_dir_all(&tmp_dir)?;
        std::fs::create_dir_all(&models_dir)?;

        let setup_res: LocalAiResult<PathBuf> = async {
            let mut exe_path = match find_exe_in_dir(&bin_dir, &release.exe_name) {
                Some(p) => p,
                None => {
                    installer::install_engine_release(
                        &self.http_client,
                        &task_id,
                        &release,
                        &bin_dir,
                        &tmp_dir,
                        &controller,
                        false,
                        self.make_download_progress_callback(),
                    )
                    .await?
                }
            };

            let test_outcome = installer::self_test_engine(&exe_path, active_backend).await?;
            match test_outcome {
                installer::SelfTestOutcome::Passed => {}
                installer::SelfTestOutcome::GpuFailedCpuModeWorked { reason } => {
                    tracing::warn!("GPU self-test failed, using CPU mode on same binary: {reason}");
                    active_backend = if hw.has_avx2 {
                        BackendKind::CpuAvx2
                    } else {
                        BackendKind::CpuNoAvx
                    };
                }
                installer::SelfTestOutcome::NeedsCpuBinaryFallback { reason } => {
                    tracing::warn!("GPU self-test failed, installing CPU fallback binary: {reason}");
                    active_backend = if hw.has_avx2 {
                        BackendKind::CpuAvx2
                    } else {
                        BackendKind::CpuNoAvx
                    };
                    let cpu_release = find_engine_release(&cat, active_backend)?;
                    let cpu_bin_dir = self
                        .config
                        .local_ai_bin_dir()
                        .join(active_backend.as_str());
                    std::fs::create_dir_all(&cpu_bin_dir)?;
                    exe_path = installer::install_engine_release(
                        &self.http_client,
                        &task_id,
                        &cpu_release,
                        &cpu_bin_dir,
                        &tmp_dir,
                        &controller,
                        false,
                        self.make_download_progress_callback(),
                    )
                    .await?;
                }
            }

            let model_path = models_dir.join(&model.filename);
            if !model_path.is_file() {
                downloader::download_file_resumable(
                    &self.http_client,
                    &task_id,
                    &model.id,
                    &model.display_name,
                    &model.url,
                    &model_path,
                    model.size_bytes,
                    &model.sha256,
                    &controller,
                    false,
                    self.make_download_progress_callback(),
                )
                .await?;
            }

            let (calc_ngl, _) = catalog::calculate_ngl(&hw, &model);
            let final_ngl = if active_backend.is_gpu() {
                ngl_override.unwrap_or(calc_ngl)
            } else {
                0
            };

            let launch_cfg = engine::EngineLaunchConfig {
                exe_path: exe_path.clone(),
                model_path,
                model_id: model.id.clone(),
                backend: active_backend,
                ngl: final_ngl,
                ctx_size: engine::DEFAULT_CTX_SIZE,
                extra_args: model.extra_args.clone(),
                idle_timeout: engine::DEFAULT_IDLE_TIMEOUT,
            };

            {
                let mut cfg_guard = self.active_launch_cfg.lock().await;
                *cfg_guard = Some(launch_cfg.clone());
            }
            {
                let mut prefs = self.active_prefs.lock().await;
                *prefs = ActiveLaunchPrefs {
                    model_id: Some(model.id.clone()),
                    prefer_cuda,
                    backend: Some(active_backend),
                    ngl_override,
                };
            }

            let cb = self.make_engine_callback();
            let _ = self.engine.start(launch_cfg, cb).await?;
            Ok(exe_path)
        }
        .await;

        setup_res?;
        Ok(self.engine.status_snapshot())
    }

    pub async fn pause_download(&self) {
        if let Some(ctrl) = self.download_controller.lock().await.as_ref() {
            ctrl.pause();
        }
    }

    pub async fn resume_download(&self) {
        if let Some(ctrl) = self.download_controller.lock().await.as_ref() {
            ctrl.resume();
        }
    }

    pub async fn cancel_download(&self) {
        if let Some(ctrl) = self.download_controller.lock().await.as_ref() {
            ctrl.cancel();
        }
    }

    pub fn get_engine_status(&self) -> EngineStatusEvent {
        self.engine.status_snapshot()
    }

    pub async fn start_engine(
        &self,
        model_id: Option<String>,
        prefer_cuda: bool,
        backend_override: Option<BackendKind>,
        ngl_override: Option<i32>,
    ) -> LocalAiResult<EngineStatusEvent> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        self.start_engine_locked(model_id, prefer_cuda, backend_override, ngl_override)
            .await
    }

    async fn start_engine_locked(
        &self,
        model_id: Option<String>,
        prefer_cuda: bool,
        backend_override: Option<BackendKind>,
        ngl_override: Option<i32>,
    ) -> LocalAiResult<EngineStatusEvent> {
        let hw = self.get_or_probe_hardware().await;
        let cat = catalog::load_bundled_catalog()?;
        let models_dir = self.config.local_ai_models_dir();
        let registry_path = self.registry_path();

        let target_id = if let Some(mid) = model_id {
            mid
        } else if let Some(prev) = self.active_launch_cfg.lock().await.clone() {
            prev.model_id
        } else {
            let rec = catalog::recommend_for_hardware(&hw, &cat, None);
            rec.recommended_model.map(|m| m.id).ok_or_else(|| {
                LocalAiError::Catalog("No local model recommended for this hardware".to_string())
            })?
        };

        let (model_path, resolved_id, calc_ngl, extra_args) =
            model_manager::resolve_launch_model(&models_dir, &registry_path, &hw, &cat, &target_id)?;

        let mut backend = Self::resolve_backend(&hw, prefer_cuda, backend_override);
        let release = find_engine_release(&cat, backend)?;
        let bin_dir = self.config.local_ai_bin_dir().join(backend.as_str());
        let exe_path = match find_exe_in_dir(&bin_dir, &release.exe_name) {
            Some(p) => p,
            None => {
                let tmp_dir = self.config.local_ai_tmp_dir();
                std::fs::create_dir_all(&bin_dir)?;
                std::fs::create_dir_all(&tmp_dir)?;
                let controller = downloader::DownloadController::new();
                let _ctrl_guard =
                    DownloadControllerGuard::acquire(&self.download_controller, controller.clone())
                        .await;
                let task_id = format!("engine-{}", uuid::Uuid::new_v4());
                let mut candidate_exe = installer::install_engine_release(
                    &self.http_client,
                    &task_id,
                    &release,
                    &bin_dir,
                    &tmp_dir,
                    &controller,
                    false,
                    self.make_download_progress_callback(),
                )
                .await?;
                match installer::self_test_engine(&candidate_exe, backend).await? {
                    installer::SelfTestOutcome::Passed => {}
                    installer::SelfTestOutcome::GpuFailedCpuModeWorked { reason } => {
                        tracing::warn!("GPU self-test failed on start_engine; using CPU mode: {reason}");
                        backend = if hw.has_avx2 {
                            BackendKind::CpuAvx2
                        } else {
                            BackendKind::CpuNoAvx
                        };
                    }
                    installer::SelfTestOutcome::NeedsCpuBinaryFallback { reason } => {
                        tracing::warn!("GPU self-test failed on start_engine; installing CPU fallback: {reason}");
                        backend = if hw.has_avx2 {
                            BackendKind::CpuAvx2
                        } else {
                            BackendKind::CpuNoAvx
                        };
                        let cpu_release = find_engine_release(&cat, backend)?;
                        let cpu_bin_dir = self.config.local_ai_bin_dir().join(backend.as_str());
                        std::fs::create_dir_all(&cpu_bin_dir)?;
                        candidate_exe = installer::install_engine_release(
                            &self.http_client,
                            &task_id,
                            &cpu_release,
                            &cpu_bin_dir,
                            &tmp_dir,
                            &controller,
                            false,
                            self.make_download_progress_callback(),
                        )
                        .await?;
                    }
                }
                candidate_exe
            }
        };

        let final_ngl = if backend.is_gpu() {
            ngl_override.unwrap_or(calc_ngl)
        } else {
            0
        };

        let launch_cfg = engine::EngineLaunchConfig {
            exe_path,
            model_path,
            model_id: resolved_id.clone(),
            backend,
            ngl: final_ngl,
            ctx_size: engine::DEFAULT_CTX_SIZE,
            extra_args,
            idle_timeout: engine::DEFAULT_IDLE_TIMEOUT,
        };

        {
            let mut cfg_guard = self.active_launch_cfg.lock().await;
            *cfg_guard = Some(launch_cfg.clone());
        }
        {
            let mut prefs = self.active_prefs.lock().await;
            *prefs = ActiveLaunchPrefs {
                model_id: Some(resolved_id),
                prefer_cuda,
                backend: Some(backend),
                ngl_override,
            };
        }

        let cb = self.make_engine_callback();
        let _ = self.engine.start(launch_cfg, cb).await?;
        Ok(self.engine.status_snapshot())
    }

    pub async fn stop_engine(&self) -> EngineStatusEvent {
        self.engine.stop().await;
        let status = self.engine.status_snapshot();
        self.emit_engine_status(status.clone());
        status
    }

    pub async fn list_installed_models(&self) -> LocalAiResult<Vec<InstalledModelEntry>> {
        let hw = self.get_or_probe_hardware().await;
        let cat = catalog::load_bundled_catalog()?;
        let active_id = self.engine.active_connection().await.map(|(_, _, id)| id);
        let models_dir = self.config.local_ai_models_dir();
        let registry_path = self.registry_path();
        Ok(model_manager::list_installed_models(
            &models_dir,
            &registry_path,
            &hw,
            &cat,
            active_id.as_deref(),
        ))
    }

    pub async fn import_model(&self, file_path: PathBuf) -> LocalAiResult<InstalledModelEntry> {
        let hw = self.get_or_probe_hardware().await;
        let registry_path = self.registry_path();
        tokio::task::spawn_blocking(move || {
            model_manager::import_local_model(&registry_path, &file_path, &hw)
        })
        .await
        .map_err(|e| LocalAiError::Install(format!("فشل استيراد النموذج: {e}")))?
    }

    pub async fn delete_model(&self, model_id: String) -> LocalAiResult<String> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        let cat = catalog::load_bundled_catalog()?;
        if let Some((_, _, active_id)) = self.engine.active_connection().await {
            if active_id == model_id {
                self.engine.stop().await;
                let status = self.engine.status_snapshot();
                self.emit_engine_status(status);
            }
        }
        let models_dir = self.config.local_ai_models_dir();
        let registry_path = self.registry_path();
        model_manager::delete_model_entry(&models_dir, &registry_path, &cat, &model_id, None)
    }

    pub async fn select_model(&self, model_id: String) -> LocalAiResult<EngineStatusEvent> {
        let _lifecycle = self.lifecycle_lock.lock().await;
        let prefs = self.active_prefs.lock().await.clone();
        self.start_engine_locked(Some(model_id), prefs.prefer_cuda, prefs.backend, None)
            .await
    }

    pub fn get_token_telemetry(&self) -> TokenTelemetrySnapshot {
        self.telemetry.snapshot()
    }

    pub fn reset_token_telemetry(&self) -> TokenTelemetrySnapshot {
        let snap = self.telemetry.reset();
        self.emit_token_telemetry(snap.clone());
        snap
    }
}

impl EmbeddedAiRuntime for LocalAiRuntime {
    fn ensure_running<'a>(
        &'a self,
        model_id: Option<String>,
    ) -> Pin<Box<dyn Future<Output = Result<EmbeddedEndpoint, String>> + Send + 'a>> {
        Box::pin(async move {
            if self.gpu_coordinator.is_whisper_active() {
                return Err(
                    "Whisper is currently using the GPU. Wait for transcription to finish."
                        .to_string(),
                );
            }

            let reload_needed = self.gpu_coordinator.consume_reload_needed();
            if !reload_needed {
                if let Some((port, api_key, active_model)) = self.engine.active_connection().await {
                    let matches_model = model_id
                        .as_deref()
                        .map(|m| m.is_empty() || m == active_model)
                        .unwrap_or(true);
                    if matches_model {
                        self.engine.touch_activity();
                        return Ok(EmbeddedEndpoint {
                            base_url: format!("http://127.0.0.1:{port}/v1"),
                            api_key,
                            model_id: active_model,
                        });
                    }
                } else {
                    self.engine.wait_for_start_in_flight().await;
                    if let Some((port, api_key, active_model)) = self.engine.active_connection().await {
                        let matches_model = model_id
                            .as_deref()
                            .map(|m| m.is_empty() || m == active_model)
                            .unwrap_or(true);
                        if matches_model {
                            self.engine.touch_activity();
                            return Ok(EmbeddedEndpoint {
                                base_url: format!("http://127.0.0.1:{port}/v1"),
                                api_key,
                                model_id: active_model,
                            });
                        }
                    }
                }
            }

            let prefs = self.active_prefs.lock().await.clone();
            let target_model = model_id.or(prefs.model_id);
            self.start_engine(target_model, prefs.prefer_cuda, prefs.backend, prefs.ngl_override)
                .await
                .map_err(|e| e.to_string())?;

            let (port, api_key, active_model) = self
                .engine
                .active_connection()
                .await
                .ok_or_else(|| "Embedded engine started but no active endpoint found".to_string())?;
            Ok(EmbeddedEndpoint {
                base_url: format!("http://127.0.0.1:{port}/v1"),
                api_key,
                model_id: active_model,
            })
        })
    }

    fn acquire_whisper_gpu_lease<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Result<WhisperGpuLease, String>> + Send + 'a>> {
        Box::pin(async move {
            let engine = Arc::clone(&self.engine);
            let guard = self
                .gpu_coordinator
                .begin_whisper_session(|| async move {
                    engine.stop().await;
                    Ok(())
                })
                .await
                .map_err(|e| e.to_string())?;
            Ok(WhisperGpuLease::new(Some(Box::new(move || {
                drop(guard);
            }))))
        })
    }

    fn status_snapshot<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = EmbeddedEngineStatus> + Send + 'a>> {
        Box::pin(async move {
            let snap = self.engine.status_snapshot();
            EmbeddedEngineStatus {
                state: map_lifecycle_state(snap.state),
                active_model_id: snap.model_id,
                backend: snap.backend.map(|b| b.as_str().to_string()),
                port: snap.port,
                notice_ar: snap.notice_ar,
                notice_en: snap.notice_en,
            }
        })
    }

    fn shutdown<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            self.cancel_download().await;
            self.engine.stop().await;
        })
    }

    fn record_token_usage(
        &self,
        model: &str,
        prompt_tokens: Option<u64>,
        completion_tokens: Option<u64>,
        tokens_per_second: Option<f64>,
    ) {
        self.engine.touch_activity();
        let snap = self
            .telemetry
            .record_usage(model, prompt_tokens, completion_tokens, tokens_per_second);
        if let Some(tps) = tokens_per_second {
            if tps.is_finite() && tps > 0.0 {
                let _ = telemetry::persist_measured_speed(&self.measured_speeds_path(), model, tps);
            }
        }
        self.emit_token_telemetry(snap);
    }

    fn set_generating(&self, model: Option<&str>, is_generating: bool) {
        if is_generating {
            self.engine.begin_generation();
        } else {
            self.engine.end_generation();
        }
        let still_generating = self.engine.active_generation_count() > 0;
        let snap = self.telemetry.set_generating(model, still_generating);
        self.emit_token_telemetry(snap);
    }

    fn get_token_telemetry(&self) -> TokenTelemetrySnapshot {
        self.telemetry.snapshot()
    }

    fn reset_token_telemetry(&self) -> TokenTelemetrySnapshot {
        LocalAiRuntime::reset_token_telemetry(self)
    }

    fn list_installed_model_ids(&self) -> Vec<String> {
        let Ok(cat) = catalog::load_bundled_catalog() else {
            return Vec::new();
        };
        let hw = hardware::build_hardware_capabilities(Vec::new(), 0, 0, 0, 1, false);
        model_manager::list_installed_models(
            &self.config.local_ai_models_dir(),
            &self.registry_path(),
            &hw,
            &cat,
            None,
        )
        .into_iter()
        .filter(|m| m.file_exists)
        .map(|m| m.id)
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockEventSink {
        telemetry: Mutex<Vec<TokenTelemetrySnapshot>>,
        statuses: Mutex<Vec<EngineStatusEvent>>,
    }

    impl LocalAiEventSink for MockEventSink {
        fn on_download_progress(&self, _event: DownloadProgressEvent) {}
        fn on_engine_status(&self, event: EngineStatusEvent) {
            self.statuses.lock().unwrap().push(event);
        }
        fn on_engine_notice(&self, _event: EngineStatusEvent) {}
        fn on_token_telemetry(&self, snapshot: TokenTelemetrySnapshot) {
            self.telemetry.lock().unwrap().push(snapshot);
        }
    }

    #[tokio::test]
    async fn download_controller_guard_sets_and_clears_slot() {
        let slot: Arc<AsyncMutex<Option<downloader::DownloadController>>> =
            Arc::new(AsyncMutex::new(None));
        {
            let controller = downloader::DownloadController::new();
            let _guard = DownloadControllerGuard::acquire(&slot, controller).await;
            assert!(slot.lock().await.is_some());
        }
        assert!(slot.lock().await.is_none());
    }

    #[test]
    fn event_sink_receives_telemetry_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = AppConfig::for_test(dir.path(), None);
        let rt = LocalAiRuntime::new(cfg);
        let sink = Arc::new(MockEventSink {
            telemetry: Mutex::new(Vec::new()),
            statuses: Mutex::new(Vec::new()),
        });
        rt.set_event_sink(sink.clone());

        rt.record_token_usage("test-model", Some(10), Some(20), Some(42.5));
        let reset_snap = rt.reset_token_telemetry();
        assert_eq!(reset_snap.session_completion_tokens, 0);

        let recorded = sink.telemetry.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].session_completion_tokens, 20);
        assert_eq!(recorded[0].session_prompt_tokens, 10);
        assert_eq!(recorded[1].session_completion_tokens, 0);
    }

    #[test]
    fn overlapping_set_generating_leases_stay_active_until_last_release() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = AppConfig::for_test(dir.path(), None);
        let rt = LocalAiRuntime::new(cfg);

        rt.set_generating(Some("test-model"), true);
        rt.set_generating(Some("test-model"), true);
        assert_eq!(rt.engine.active_generation_count(), 2);
        assert!(rt.get_token_telemetry().is_generating);

        rt.set_generating(Some("test-model"), false);
        assert_eq!(rt.engine.active_generation_count(), 1);
        assert!(rt.get_token_telemetry().is_generating);

        rt.set_generating(Some("test-model"), false);
        assert_eq!(rt.engine.active_generation_count(), 0);
        assert!(!rt.get_token_telemetry().is_generating);
    }
}
