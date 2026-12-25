use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::Json;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Instant;
use subnova_ai::cloud::{resolve_api_key, CloudOpenAIAdapter};
use subnova_ai::local::LocalAIAdapter;
use subnova_ai::prompt_builder::is_local_provider;
use subnova_ai::{AiError, ModelListResult};
use subnova_core::{
    all_translation_presets, load_translation_settings, save_translation_settings,
    ConnectionDiagnosticCode, ConnectionTestResult, ProviderId, TranslationConfig, TranslationJob,
    TranslationPresetSetting, BATCH_SIZE_MAX, BATCH_SIZE_MIN,
};

#[derive(Debug, Deserialize)]
pub struct StartTranslationRequest {
    pub project_id: String,
    pub config: TranslationConfig,
}

#[derive(Debug, Deserialize)]
pub struct JobActionRequest {
    pub job_id: String,
}

#[derive(Debug, Deserialize)]
pub struct EstimateRequest {
    pub project_id: String,
    pub config: TranslationConfig,
}

#[derive(Debug, Deserialize)]
pub struct AlternativesRequest {
    pub project_id: String,
    pub cue_id: i64,
    #[serde(default)]
    pub config: Option<TranslationConfig>,
}

pub async fn generate_cue_alternatives(
    State(state): State<AppState>,
    Json(req): Json<AlternativesRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = req.project_id.clone();
    let project = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    if !project.cues.iter().any(|c| c.id == req.cue_id) {
        return Err(ApiError::not_found("Cue not found"));
    }
    let cfg: TranslationConfig = match req.config {
        Some(c) => c,
        None => serde_json::from_str("{}").map_err(|e| ApiError::internal(e.to_string()))?,
    };
    let result = state
        .translation_queue
        .generate_cue_alternatives(project, cfg, req.cue_id)
        .await
        .map_err(|e| ApiError::bad_gateway(e.to_string()))?;
    Ok(Json(serde_json::to_value(result).map_err(|e| ApiError::internal(e.to_string()))?))
}

#[derive(Debug, Deserialize)]
pub struct ModelsRequest {
    #[serde(default = "default_ollama")]
    pub provider: String,
    #[serde(default)]
    pub endpoint_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

fn default_ollama() -> String {
    "ollama".to_string()
}

#[derive(Debug, Deserialize)]
pub struct SaveProviderKeyRequest {
    pub provider: String,
    pub api_key: String,
}

#[derive(Debug, Deserialize)]
pub struct TranslationSettingsUpdate {
    #[serde(default)]
    pub translation_preset: Option<TranslationPresetSetting>,
    #[serde(default)]
    pub batch_size: Option<i64>,
}

fn parse_provider_id(raw: &str) -> Result<ProviderId, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "ollama" => Ok(ProviderId::Ollama),
        "lmstudio" => Ok(ProviderId::Lmstudio),
        "llamacpp" => Ok(ProviderId::Llamacpp),
        "vllm" => Ok(ProviderId::Vllm),
        "embedded" => Ok(ProviderId::Embedded),
        "openai" => Ok(ProviderId::Openai),
        "gemini" => Ok(ProviderId::Gemini),
        "claude" => Ok(ProviderId::Claude),
        "deepseek" => Ok(ProviderId::Deepseek),
        "groq" => Ok(ProviderId::Groq),
        "openrouter" => Ok(ProviderId::Openrouter),
        other => Err(ApiError::bad_request(format!("Unknown provider: {other}"))),
    }
}

fn bearer_from_headers(headers: &HeaderMap) -> Option<String> {
    let val = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    val.strip_prefix("Bearer ")
        .or_else(|| val.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub async fn start_translation(
    State(state): State<AppState>,
    Json(req): Json<StartTranslationRequest>,
) -> Result<Json<TranslationJob>, ApiError> {
    let project_id = req.project_id.clone();
    let project = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let ws_mgr = state.ws_manager.clone();
    let broadcast_fn = Arc::new(move |event: &str, data: serde_json::Value| {
        ws_mgr.broadcast(event, &data);
    });

    let job = state
        .translation_queue
        .start_job(project, req.config, broadcast_fn)
        .await;
    Ok(Json(job))
}

pub async fn pause_translation(
    State(state): State<AppState>,
    Json(req): Json<JobActionRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !state.translation_queue.pause_job(&req.job_id).await {
        return Err(ApiError::not_found("Translation job not found"));
    }
    Ok(Json(serde_json::json!({
        "status": "paused",
        "job_id": req.job_id,
    })))
}

pub async fn resume_translation(
    State(state): State<AppState>,
    Json(req): Json<JobActionRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !state.translation_queue.resume_job(&req.job_id).await {
        return Err(ApiError::not_found("Translation job not found"));
    }
    Ok(Json(serde_json::json!({
        "status": "resumed",
        "job_id": req.job_id,
    })))
}

pub async fn cancel_translation(
    State(state): State<AppState>,
    Json(req): Json<JobActionRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !state.translation_queue.cancel_job(&req.job_id).await {
        return Err(ApiError::not_found("Translation job not found"));
    }
    Ok(Json(serde_json::json!({
        "status": "cancelled",
        "job_id": req.job_id,
    })))
}

pub async fn estimate_tokens_cost(
    State(state): State<AppState>,
    Json(req): Json<EstimateRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let project_id = req.project_id.clone();
    let project = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(
        state
            .translation_queue
            .estimate_tokens_cost(&project, &req.config),
    ))
}

async fn fetch_models_internal(
    state: &AppState,
    provider_raw: &str,
    endpoint_url: Option<&str>,
    api_key: Option<String>,
) -> Result<ModelListResult, ApiError> {
    let provider = parse_provider_id(provider_raw)?;
    let key = resolve_api_key(&provider, api_key.as_deref(), &state.vault);

    if provider == ProviderId::Embedded {
        let Some(rt) = state.embedded_ai.as_ref() else {
            return Ok(ModelListResult {
                provider: "embedded".to_string(),
                models: Vec::new(),
                model_details: Vec::new(),
                error: Some("Embedded AI runtime is not available".to_string()),
                auth_required: Some(false),
            });
        };
        let status = rt.status_snapshot().await;
        let mut models = rt.list_installed_model_ids();
        if let Some(active) = status.active_model_id.clone() {
            if !models.contains(&active) {
                models.insert(0, active);
            }
        }
        return Ok(ModelListResult {
            provider: "embedded".to_string(),
            models,
            model_details: Vec::new(),
            error: None,
            auth_required: Some(false),
        });
    }

    if is_local_provider(&provider) {
        let adapter = LocalAIAdapter::new(provider, endpoint_url, key).map_err(|e| match e {
            AiError::InvalidEndpoint(m) => ApiError::bad_request(m),
            other => ApiError::internal(other.to_string()),
        })?;
        return match adapter.list_models_detailed().await {
            Ok(res) => Ok(res),
            Err(AiError::AuthRequired(msg)) => Ok(ModelListResult {
                provider: provider_raw.to_string(),
                models: Vec::new(),
                model_details: Vec::new(),
                error: Some(msg),
                auth_required: Some(true),
            }),
            Err(e) => Ok(ModelListResult {
                provider: provider_raw.to_string(),
                models: Vec::new(),
                model_details: Vec::new(),
                error: Some(e.to_string()),
                auth_required: Some(false),
            }),
        };
    }

    if provider == ProviderId::Claude {
        return Ok(ModelListResult {
            provider: "claude".to_string(),
            models: vec![
                "claude-sonnet-4-20250514".to_string(),
                "claude-3-5-sonnet-20241022".to_string(),
                "claude-3-5-haiku-20241022".to_string(),
            ],
            model_details: Vec::new(),
            error: None,
            auth_required: None,
        });
    }

    if provider == ProviderId::Gemini {
        return Ok(ModelListResult {
            provider: "gemini".to_string(),
            models: vec![
                "gemini-2.5-flash".to_string(),
                "gemini-2.5-pro".to_string(),
                "gemini-2.0-flash".to_string(),
            ],
            model_details: Vec::new(),
            error: None,
            auth_required: None,
        });
    }

    let adapter = match CloudOpenAIAdapter::new(provider, endpoint_url, key) {
        Ok(a) => a,
        Err(AiError::InvalidEndpoint(m)) => return Err(ApiError::bad_request(m)),
        Err(e) => {
            return Ok(ModelListResult {
                provider: provider_raw.to_string(),
                models: Vec::new(),
                model_details: Vec::new(),
                error: Some(e.to_string()),
                auth_required: Some(true),
            });
        }
    };

    match adapter.list_models().await {
        Ok(res) => Ok(res),
        Err(e) => Ok(ModelListResult {
            provider: provider_raw.to_string(),
            models: Vec::new(),
            model_details: Vec::new(),
            error: Some(e.to_string()),
            auth_required: None,
        }),
    }
}

pub async fn post_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ModelsRequest>,
) -> Result<Json<ModelListResult>, ApiError> {
    let key = req.api_key.or_else(|| bearer_from_headers(&headers));
    let res =
        fetch_models_internal(&state, &req.provider, req.endpoint_url.as_deref(), key).await?;
    Ok(Json(res))
}

pub async fn get_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(req): Query<ModelsRequest>,
) -> Result<Json<ModelListResult>, ApiError> {
    let key = req.api_key.or_else(|| bearer_from_headers(&headers));
    let res =
        fetch_models_internal(&state, &req.provider, req.endpoint_url.as_deref(), key).await?;
    Ok(Json(res))
}

pub fn classify_connection_error(
    provider: &str,
    err: Option<&str>,
    auth_required: bool,
) -> (ConnectionDiagnosticCode, String, String) {
    if err.is_none() && !auth_required {
        return (
            ConnectionDiagnosticCode::Ok,
            format!("Connected to {provider} successfully."),
            format!("تم الاتصال بمزوّد {provider} بنجاح."),
        );
    }

    let raw = err.unwrap_or_default().trim();
    let lower = raw.to_ascii_lowercase();
    let is_local = matches!(
        provider.trim().to_ascii_lowercase().as_str(),
        "" | "ollama" | "lmstudio" | "llamacpp" | "vllm" | "embedded"
    );

    if auth_required
        || lower.contains("401")
        || lower.contains("403")
        || lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("invalid api key")
        || lower.contains("invalid_api_key")
        || lower.contains("incorrect api key")
        || lower.contains("missing api key")
        || lower.contains("api key is required")
        || lower.contains("authentication")
    {
        return (
            ConnectionDiagnosticCode::InvalidApiKey,
            "Authentication failed: check your API key or bearer token.".to_string(),
            "فشل التحقق: تأكد من صحة مفتاح الواجهة أو رمز المصادقة.".to_string(),
        );
    }

    if lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("too many requests")
        || lower.contains("quota")
        || lower.contains("insufficient_quota")
        || lower.contains("billing")
    {
        return (
            ConnectionDiagnosticCode::RateLimitedOrQuota,
            "Rate limit or quota exceeded. Wait a moment or check your billing plan.".to_string(),
            "تم تجاوز حد الطلبات أو الرصيد. انتظر قليلاً أو راجع باقة الحساب.".to_string(),
        );
    }

    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("deadline") {
        return (
            ConnectionDiagnosticCode::NetworkTimeout,
            "Connection timed out while waiting for the provider to respond.".to_string(),
            "انتهت مهلة الاتصال أثناء انتظار استجابة المزوّد.".to_string(),
        );
    }

    if lower.contains("connection refused")
        || lower.contains("failed to connect")
        || lower.contains("os error 10061")
        || lower.contains("connect error")
        || lower.contains("not reachable")
        || (is_local && !lower.is_empty())
    {
        if is_local {
            return (
                ConnectionDiagnosticCode::LocalServerOffline,
                format!("Local AI server ({provider}) appears offline. Start it and try again."),
                format!(
                    "يبدو أن خادم الذكاء الاصطناعي المحلي ({provider}) غير مشغّل. شغّله ثم أعد المحاولة."
                ),
            );
        }
        return (
            ConnectionDiagnosticCode::NetworkTimeout,
            "Could not reach the remote provider endpoint. Check your network and URL.".to_string(),
            "تعذر الوصول إلى خادم المزوّد البعيد. تحقق من الاتصال والعنوان.".to_string(),
        );
    }

    (
        ConnectionDiagnosticCode::UnknownError,
        if raw.is_empty() {
            "Connection failed due to an unknown error.".to_string()
        } else {
            format!("Connection failed: {raw}")
        },
        "فشل الاتصال بسبب خطأ غير معروف.".to_string(),
    )
}

pub async fn test_connection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ModelsRequest>,
) -> Result<Json<ConnectionTestResult>, ApiError> {
    let started = Instant::now();
    let key = req.api_key.or_else(|| bearer_from_headers(&headers));
    let res =
        fetch_models_internal(&state, &req.provider, req.endpoint_url.as_deref(), key).await?;
    let latency_ms = started.elapsed().as_millis() as u64;

    let connected = res.error.is_none();
    let auth_required = res.auth_required.unwrap_or(false);
    let (diagnostic_code, message_en, message_ar) =
        classify_connection_error(&req.provider, res.error.as_deref(), auth_required);
    let model_details: Vec<serde_json::Value> = res
        .model_details
        .into_iter()
        .filter_map(|d| serde_json::to_value(d).ok())
        .collect();
    let count = res.models.len();

    Ok(Json(ConnectionTestResult {
        connected,
        diagnostic_code,
        message_en,
        message_ar,
        latency_ms,
        error: res.error,
        auth_required,
        available_models: res.models,
        model_details,
        models_count: count,
    }))
}

pub async fn get_provider_keys(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    let keys = state
        .vault
        .get_masked_status()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(serde_json::json!({ "keys": keys })))
}

pub async fn save_provider_key(
    State(state): State<AppState>,
    Json(req): Json<SaveProviderKeyRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .vault
        .set(&req.provider, &req.api_key)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let keys = state
        .vault
        .get_masked_status()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(serde_json::json!({
        "success": true,
        "keys": keys,
    })))
}

pub async fn delete_provider_key(
    State(state): State<AppState>,
    Path(provider): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    state
        .vault
        .delete(&provider)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let keys = state
        .vault
        .get_masked_status()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(serde_json::json!({
        "success": true,
        "keys": keys,
    })))
}

pub async fn get_presets() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "presets": all_translation_presets(),
        "batch_size_bounds": {
            "min": BATCH_SIZE_MIN,
            "max": BATCH_SIZE_MAX,
        },
        "default_preset": "balanced",
    }))
}

pub async fn get_translation_settings(State(state): State<AppState>) -> Json<serde_json::Value> {
    let settings = load_translation_settings(&state.config.translation_settings_path());
    Json(serde_json::json!({
        "translation_preset": settings.translation_preset,
        "batch_size": settings.batch_size,
        "presets": all_translation_presets(),
        "batch_size_bounds": {
            "min": BATCH_SIZE_MIN,
            "max": BATCH_SIZE_MAX,
        },
    }))
}

pub async fn update_translation_settings(
    State(state): State<AppState>,
    Json(req): Json<TranslationSettingsUpdate>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let path = state.config.translation_settings_path();
    let mut settings = load_translation_settings(&path);

    if let Some(preset) = req.translation_preset {
        settings.translation_preset = preset;
    }
    if let Some(bs) = req.batch_size {
        if bs < BATCH_SIZE_MIN as i64 || bs > BATCH_SIZE_MAX as i64 {
            return Err(ApiError::unprocessable(format!(
                "batch_size must be between {BATCH_SIZE_MIN} and {BATCH_SIZE_MAX}"
            )));
        }
        settings.batch_size = bs as usize;
    }

    save_translation_settings(&path, &settings)?;
    Ok(Json(serde_json::json!({
        "translation_preset": settings.translation_preset,
        "batch_size": settings.batch_size,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_connection_error_covers_all_codes() {
        let (code, _, _) = classify_connection_error("openai", None, false);
        assert_eq!(code, ConnectionDiagnosticCode::Ok);

        let (code, _, _) = classify_connection_error("openai", Some("401 Unauthorized"), false);
        assert_eq!(code, ConnectionDiagnosticCode::InvalidApiKey);

        let (code, _, _) = classify_connection_error("lmstudio", Some("auth needed"), true);
        assert_eq!(code, ConnectionDiagnosticCode::InvalidApiKey);

        let (code, _, _) = classify_connection_error("groq", Some("HTTP 429 rate_limit"), false);
        assert_eq!(code, ConnectionDiagnosticCode::RateLimitedOrQuota);

        let (code, _, _) = classify_connection_error("deepseek", Some("request timed out"), false);
        assert_eq!(code, ConnectionDiagnosticCode::NetworkTimeout);

        let (code, _, _) =
            classify_connection_error("ollama", Some("error sending request: connection refused"), false);
        assert_eq!(code, ConnectionDiagnosticCode::LocalServerOffline);

        let (code, _, _) = classify_connection_error("openai", Some("unexpected boom"), false);
        assert_eq!(code, ConnectionDiagnosticCode::UnknownError);
    }
}
