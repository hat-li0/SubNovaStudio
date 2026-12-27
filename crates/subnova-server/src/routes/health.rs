use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use subnova_core::{
    apply_process_priority, load_desktop_prefs, save_desktop_prefs, BinarySource,
    DesktopPerformancePrefs, HardwareProfile, RecommendedSetupMode, SupportBundleReport,
};
use tokio::sync::RwLock;

const BINARY_CACHE_TTL_OK: Duration = Duration::from_secs(5 * 60);
const BINARY_CACHE_TTL_MISSING: Duration = Duration::from_secs(15);
const LOCAL_AI_CACHE_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize)]
pub struct BinaryHealth {
    pub available: bool,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<BinarySource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_hint_en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_hint_ar: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalAiHealth {
    pub ollama_running: bool,
    pub lmstudio_running: bool,
    pub lmstudio_auth_required: bool,
    pub active_endpoint: Option<String>,
    pub embedded_running: bool,
    pub embedded_state: String,
}

#[derive(Debug, Serialize)]
pub struct ReadyResponse {
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: String,
    pub app_name: String,
    pub app_version: String,
    pub ffmpeg: BinaryHealth,
    pub ffprobe: BinaryHealth,
    pub local_ai: LocalAiHealth,
}

#[derive(Debug, Deserialize)]
pub struct DesktopPrefsUpdate {
    pub disable_webview_gpu: Option<bool>,
    pub lower_backend_priority: Option<bool>,
}

type BinaryCacheEntry = (Instant, BinaryHealth, BinaryHealth);

fn binary_health_cache() -> &'static RwLock<Option<BinaryCacheEntry>> {
    static CACHE: OnceLock<RwLock<Option<BinaryCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(None))
}

fn local_ai_http_client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_millis(450))
                .no_proxy()
                .build()
                .ok()
        })
        .as_ref()
}

fn local_ai_cache() -> &'static RwLock<Option<(Instant, LocalAiHealth)>> {
    static CACHE: OnceLock<RwLock<Option<(Instant, LocalAiHealth)>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(None))
}

async fn probe_binary_version(bin: &str, data_dir: &Path) -> BinaryHealth {
    let info = subnova_media::binary::probe_binary_detailed(bin, Some(data_dir)).await;
    BinaryHealth {
        available: info.available,
        version: info.version,
        source: Some(info.source),
        resolved_path: info.resolved_path,
        diagnostic_code: info.diagnostic_code,
        action_hint_en: info.action_hint_en,
        action_hint_ar: info.action_hint_ar,
    }
}

async fn get_cached_binary_health(data_dir: &Path) -> (BinaryHealth, BinaryHealth) {
    let cache = binary_health_cache();
    {
        let guard = cache.read().await;
        if let Some((ts, ref ffmpeg, ref ffprobe)) = *guard {
            let ttl = if ffmpeg.available && ffprobe.available {
                BINARY_CACHE_TTL_OK
            } else {
                BINARY_CACHE_TTL_MISSING
            };
            if ts.elapsed() < ttl {
                return (ffmpeg.clone(), ffprobe.clone());
            }
        }
    }

    let (ffmpeg, ffprobe) = tokio::join!(
        probe_binary_version("ffmpeg", data_dir),
        probe_binary_version("ffprobe", data_dir)
    );
    let mut guard = cache.write().await;
    *guard = Some((Instant::now(), ffmpeg.clone(), ffprobe.clone()));
    (ffmpeg, ffprobe)
}

async fn probe_local_ai() -> LocalAiHealth {
    let cache = local_ai_cache();
    {
        let guard = cache.read().await;
        if let Some((ts, ref health)) = *guard {
            if ts.elapsed() < LOCAL_AI_CACHE_TTL {
                return health.clone();
            }
        }
    }

    let Some(client) = local_ai_http_client() else {
        return LocalAiHealth {
            ollama_running: false,
            lmstudio_running: false,
            lmstudio_auth_required: false,
            active_endpoint: None,
            embedded_running: false,
            embedded_state: "idle".to_string(),
        };
    };

    let ollama_fut = client.get("http://127.0.0.1:11434/api/tags").send();
    let lmstudio_fut = client.get("http://127.0.0.1:1234/v1/models").send();
    let (ollama_res, lm_res) = tokio::join!(ollama_fut, lmstudio_fut);

    let ollama_running = matches!(ollama_res, Ok(ref r) if r.status().is_success());
    let (lmstudio_running, lmstudio_auth_required) = match lm_res {
        Ok(r) if r.status().is_success() => (true, false),
        Ok(r) if r.status().as_u16() == 401 || r.status().as_u16() == 403 => (true, true),
        _ => (false, false),
    };

    let active_endpoint = if ollama_running {
        Some("http://127.0.0.1:11434".to_string())
    } else if lmstudio_running {
        Some("http://127.0.0.1:1234/v1".to_string())
    } else {
        None
    };

    let result = LocalAiHealth {
        ollama_running,
        lmstudio_running,
        lmstudio_auth_required,
        active_endpoint,
        embedded_running: false,
        embedded_state: "idle".to_string(),
    };
    let mut guard = cache.write().await;
    *guard = Some((Instant::now(), result.clone()));
    result
}

pub async fn get_ready() -> Json<ReadyResponse> {
    Json(ReadyResponse { status: "ready" })
}

pub async fn get_health(State(state): State<AppState>) -> Json<HealthResponse> {
    let (ffmpeg, ffprobe) = get_cached_binary_health(&state.config.data_dir).await;
    let mut local_ai = if state.probe_local_ai {
        probe_local_ai().await
    } else {
        LocalAiHealth {
            ollama_running: false,
            lmstudio_running: false,
            lmstudio_auth_required: false,
            active_endpoint: None,
            embedded_running: false,
            embedded_state: "idle".to_string(),
        }
    };

    if let Some(ref rt) = state.embedded_ai {
        let snap = rt.status_snapshot().await;
        let is_generating = rt.get_token_telemetry().is_generating;
        local_ai.embedded_running = matches!(
            snap.state,
            subnova_core::EmbeddedEngineState::Ready
                | subnova_core::EmbeddedEngineState::AutoRecovered
        ) || is_generating;
        local_ai.embedded_state = match snap.state {
            subnova_core::EmbeddedEngineState::Idle => "idle",
            subnova_core::EmbeddedEngineState::Loading => "loading",
            subnova_core::EmbeddedEngineState::Ready if is_generating => "generating",
            subnova_core::EmbeddedEngineState::Ready => "ready",
            subnova_core::EmbeddedEngineState::AutoRecovered if is_generating => "generating",
            subnova_core::EmbeddedEngineState::AutoRecovered => "auto_recovered",
            subnova_core::EmbeddedEngineState::Stopped => "stopped",
            subnova_core::EmbeddedEngineState::Error => "error",
        }
        .to_string();
    }

    Json(HealthResponse {
        status: "healthy".to_string(),
        app_name: state.config.app_name.clone(),
        app_version: state.config.app_version.clone(),
        ffmpeg,
        ffprobe,
        local_ai,
    })
}

pub async fn get_hardware_profile(State(state): State<AppState>) -> Json<HardwareProfile> {
    let local_ai = if state.probe_local_ai {
        tokio::time::timeout(Duration::from_millis(1_500), probe_local_ai())
            .await
            .unwrap_or(LocalAiHealth {
                ollama_running: false,
                lmstudio_running: false,
                lmstudio_auth_required: false,
                active_endpoint: None,
                embedded_running: false,
                embedded_state: "idle".to_string(),
            })
    } else {
        LocalAiHealth {
            ollama_running: false,
            lmstudio_running: false,
            lmstudio_auth_required: false,
            active_endpoint: None,
            embedded_running: false,
            embedded_state: "idle".to_string(),
        }
    };

    let profile = tokio::task::spawn_blocking(move || {
        subnova_core::diagnostics::probe_hardware_profile(
            local_ai.ollama_running,
            local_ai.lmstudio_running,
            local_ai.lmstudio_auth_required,
        )
    })
    .await
    .unwrap_or_else(|_| HardwareProfile {
        total_ram_mb: 0,
        available_ram_mb: 0,
        gpus: Vec::new(),
        ollama_reachable: local_ai.ollama_running,
        lmstudio_reachable: local_ai.lmstudio_running,
        lmstudio_auth_required: local_ai.lmstudio_auth_required,
        recommended_mode: RecommendedSetupMode::CloudByok,
        recommendation_reason_en: "Hardware probe unavailable; defaulting to cloud API keys."
            .to_string(),
        recommendation_reason_ar:
            "تعذر فحص العتاد؛ يُوصى باستخدام مفاتيح واجهات السحابة كخيار افتراضي.".to_string(),
    });

    Json(profile)
}

pub async fn export_support_bundle(
    State(state): State<AppState>,
) -> Result<Json<SupportBundleReport>, ApiError> {
    let local_ai = if state.probe_local_ai {
        tokio::time::timeout(Duration::from_millis(1_500), probe_local_ai())
            .await
            .unwrap_or(LocalAiHealth {
                ollama_running: false,
                lmstudio_running: false,
                lmstudio_auth_required: false,
                active_endpoint: None,
                embedded_running: false,
                embedded_state: "idle".to_string(),
            })
    } else {
        LocalAiHealth {
            ollama_running: false,
            lmstudio_running: false,
            lmstudio_auth_required: false,
            active_endpoint: None,
            embedded_running: false,
            embedded_state: "idle".to_string(),
        }
    };

    // Collect secret values strictly in memory for scrubbing; never serialize them.
    let known_secrets: Vec<String> = state
        .vault
        .load_all()
        .map(|map| map.into_values().filter(|v| !v.trim().is_empty()).collect())
        .unwrap_or_default();

    let config = state.config.clone();
    let report = tokio::task::spawn_blocking(move || {
        let hardware = subnova_core::diagnostics::probe_hardware_profile(
            local_ai.ollama_running,
            local_ai.lmstudio_running,
            local_ai.lmstudio_auth_required,
        );
        subnova_core::diagnostics::export_support_bundle_zip(&config, &hardware, &known_secrets)
    })
    .await
    .map_err(|e| ApiError::internal(format!("Support bundle task failed: {e}")))?
    .map_err(|e| ApiError::internal(format!("Failed to export support bundle: {e}")))?;

    Ok(Json(report))
}

pub async fn get_desktop_prefs(
    State(state): State<AppState>,
) -> Json<DesktopPerformancePrefs> {
    let mut prefs = load_desktop_prefs(&state.config.desktop_prefs_path());
    prefs.active_webview_gpu_disabled = state.active_webview_gpu_disabled;
    prefs.restart_required = state
        .active_webview_gpu_disabled
        .map(|active| active != prefs.disable_webview_gpu)
        .unwrap_or(false);
    Json(prefs)
}

pub async fn update_desktop_prefs(
    State(state): State<AppState>,
    Json(payload): Json<DesktopPrefsUpdate>,
) -> Result<Json<DesktopPerformancePrefs>, ApiError> {
    let prefs_path = state.config.desktop_prefs_path();
    let mut prefs = load_desktop_prefs(&prefs_path);

    if let Some(gpu) = payload.disable_webview_gpu {
        prefs.disable_webview_gpu = gpu;
    }
    if let Some(prio) = payload.lower_backend_priority {
        prefs.lower_backend_priority = prio;
        apply_process_priority(prio);
    }

    save_desktop_prefs(&prefs_path, &prefs)?;
    prefs.active_webview_gpu_disabled = state.active_webview_gpu_disabled;
    prefs.restart_required = state
        .active_webview_gpu_disabled
        .map(|active| active != prefs.disable_webview_gpu)
        .unwrap_or(false);

    Ok(Json(prefs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::AppConfig;
    use subnova_db::Database;

    #[tokio::test]
    async fn get_ready_returns_ready_immediately() {
        let start = Instant::now();
        let resp = get_ready().await;
        let elapsed = start.elapsed();
        assert_eq!(resp.status, "ready");
        assert!(
            elapsed < Duration::from_millis(5),
            "expected get_ready() to complete in < 5ms, took {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn repeated_get_health_after_warmup_is_fast() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open(&dir.path().join("test.db")).expect("open db");
        let config = AppConfig::load(None);
        let state = AppState::new(config, db, None, true);

        // Warm-up call populates both binary and local AI caches.
        let _ = get_health(State(state.clone())).await;

        let start = Instant::now();
        for _ in 0..5 {
            let resp = get_health(State(state.clone())).await;
            assert_eq!(resp.status, "healthy");
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(50),
            "expected cached health calls to complete in < 50ms, took {elapsed:?}"
        );
    }
}
