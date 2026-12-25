use crate::ws::WsManager;
use subnova_ai::batch_runner::BatchRunnerManager;
use subnova_ai::session_cache::SessionTranslationCache;
use subnova_ai::translation_queue::TranslationQueueManager;
use subnova_core::{AppConfig, SecretVault, TaskRegistry};
use subnova_db::Database;
use subnova_media::ffprobe::FfprobeInspector;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: Database,
    pub vault: SecretVault,
    pub task_registry: TaskRegistry,
    pub ws_manager: WsManager,
    pub ffprobe: FfprobeInspector,
    pub session_cache: SessionTranslationCache,
    pub translation_queue: TranslationQueueManager,
    pub batch_runner: BatchRunnerManager,
    pub active_webview_gpu_disabled: Option<bool>,
    pub probe_local_ai: bool,
    pub embedded_ai: Option<std::sync::Arc<dyn subnova_core::EmbeddedAiRuntime>>,
    pub shutdown_token: CancellationToken,
}

impl AppState {
    pub fn new(
        config: AppConfig,
        db: Database,
        active_webview_gpu_disabled: Option<bool>,
        probe_local_ai: bool,
    ) -> Self {
        let vault = SecretVault::new(config.vault_path());
        let session_cache = SessionTranslationCache::new(db.clone());
        let translation_queue = TranslationQueueManager::new(
            db.clone(),
            config.clone(),
            vault.clone(),
            session_cache.clone(),
        );
        let batch_runner = BatchRunnerManager::new(db.clone(), config.clone(), vault.clone());
        Self {
            config,
            db,
            vault,
            task_registry: TaskRegistry::new(),
            ws_manager: WsManager::new(),
            ffprobe: FfprobeInspector::new(),
            session_cache,
            translation_queue,
            batch_runner,
            active_webview_gpu_disabled,
            probe_local_ai,
            embedded_ai: None,
            shutdown_token: CancellationToken::new(),
        }
    }

    pub fn with_embedded_ai(
        mut self,
        embedded_ai: std::sync::Arc<dyn subnova_core::EmbeddedAiRuntime>,
    ) -> Self {
        self.translation_queue = self.translation_queue.with_embedded_ai(embedded_ai.clone());
        self.batch_runner = self.batch_runner.with_embedded_ai(embedded_ai.clone());
        self.embedded_ai = Some(embedded_ai);
        self
    }
}
