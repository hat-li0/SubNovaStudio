use crate::gemma4_profile::{is_gemma4_model, strip_gemma4_thinking};
use crate::json_repairer::is_valid_json_or_structured;
use crate::{AiError, AiResult, LlmChatResult, ModelListResult, ProviderModelInfo};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use subnova_core::{validate_endpoint_url, ProviderId};
use tokio::sync::Mutex;

const CIRCUIT_FAILURE_THRESHOLD: u32 = 5;
const CIRCUIT_COOLDOWN: Duration = Duration::from_secs(15);
const TRANSIENT_RETRY_DELAYS_MS: &[u64] = &[300, 900];

#[derive(Debug, Default)]
struct CircuitState {
    consecutive_failures: u32,
    opened_at: Option<Instant>,
}

impl CircuitState {
    fn check_allow(&mut self) -> Result<(), Duration> {
        if let Some(opened_at) = self.opened_at {
            let elapsed = opened_at.elapsed();
            if elapsed >= CIRCUIT_COOLDOWN {
                Ok(())
            } else {
                Err(CIRCUIT_COOLDOWN - elapsed)
            }
        } else {
            Ok(())
        }
    }

    fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.opened_at = None;
    }

    fn record_failure(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= CIRCUIT_FAILURE_THRESHOLD {
            self.opened_at = Some(Instant::now());
        }
    }
}

pub fn is_qwen3_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    lower.contains("qwen3") || lower.contains("qwen-3")
}

pub const STOP_SEQUENCES: &[&str] = &[
    "<|im_start|>",
    "<|im_end|>",
    "<end_of_turn>",
    "<|eot_id|>",
    "<|file_separator|>",
];

#[derive(Debug, Clone)]
pub struct LearnedCapabilities {
    pub supports_think_param: bool,
    pub supports_extended_sampling: bool,
    pub supports_thinking_kwargs: bool,
    pub supports_chat_template_kwargs: bool,
    pub supports_reasoning_effort: bool,
    pub supports_stop_param: bool,
    pub supports_num_batch_param: bool,
    pub supports_json_schema: bool,
}

impl Default for LearnedCapabilities {
    fn default() -> Self {
        Self {
            supports_think_param: true,
            supports_extended_sampling: true,
            supports_thinking_kwargs: true,
            supports_chat_template_kwargs: true,
            supports_reasoning_effort: true,
            supports_stop_param: true,
            supports_num_batch_param: true,
            supports_json_schema: true,
        }
    }
}

#[derive(Clone)]
pub struct LocalAIAdapter {
    pub provider: ProviderId,
    pub base_url: String,
    pub api_key: Option<String>,
    pub client: Client,
    pub capabilities: Arc<Mutex<LearnedCapabilities>>,
    circuit: Arc<Mutex<CircuitState>>,
}

pub fn default_local_endpoint(provider: &ProviderId) -> &'static str {
    match provider {
        ProviderId::Ollama => "http://127.0.0.1:11434",
        ProviderId::Lmstudio => "http://127.0.0.1:1234/v1",
        ProviderId::Llamacpp => "http://127.0.0.1:8080/v1",
        ProviderId::Vllm => "http://127.0.0.1:8000/v1",
        _ => "http://127.0.0.1:11434",
    }
}

pub fn rewrite_localhost_to_loopback(raw: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(raw.trim()) {
        if parsed.host_str().map(|h| h.eq_ignore_ascii_case("localhost")).unwrap_or(false) {
            let _ = parsed.set_host(Some("127.0.0.1"));
        }
        parsed.to_string().trim_end_matches('/').to_string()
    } else {
        raw.trim().trim_end_matches('/').to_string()
    }
}

pub fn format_connection_error_ar(provider: &ProviderId, endpoint: &str, detail: &str) -> String {
    let label = match provider {
        ProviderId::Ollama => "Ollama",
        ProviderId::Lmstudio => "LM Studio",
        ProviderId::Llamacpp => "llama.cpp",
        ProviderId::Vllm => "vLLM",
        _ => "الخادم المحلي",
    };
    format!(
        "تعذر الاتصال بخادم {label} المحلي ({endpoint}). تأكد من تشغيل البرنامج وتفعيل الخادم المحلي. ({detail})"
    )
}

pub fn has_repetition_loop(text: &str) -> bool {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| l.len() >= 10)
        .collect();
    if lines.len() >= 6 {
        let mut counts = std::collections::HashMap::new();
        for l in &lines {
            let c = counts.entry(*l).or_insert(0usize);
            *c += 1;
            if *c >= 4 {
                return true;
            }
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() >= 20 {
        let mut streak = 1usize;
        for i in 1..words.len() {
            if words[i] == words[i - 1] && words[i].len() >= 3 {
                streak += 1;
                if streak >= 6 {
                    return true;
                }
            } else {
                streak = 1;
            }
        }
    }
    false
}

fn is_context_overflow_msg(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("context length")
        || lower.contains("maximum context")
        || lower.contains("too many tokens")
        || lower.contains("n_ctx")
        || lower.contains("exceeds the available context")
}

fn is_multimodal_unsupported_msg(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    let mentions_media = lower.contains("image")
        || lower.contains("multimodal")
        || lower.contains("vision")
        || lower.contains("mmproj");
    let mentions_rejection = lower.contains("not support")
        || lower.contains("unsupported")
        || lower.contains("does not support")
        || lower.contains("unknown field")
        || lower.contains("invalid")
        || lower.contains("expected string")
        || lower.contains("missing")
        || lower.contains("unable to");
    (mentions_media && mentions_rejection)
        || (lower.contains("content") && lower.contains("expected string"))
}

impl LocalAIAdapter {
    pub fn new(
        provider: ProviderId,
        endpoint_url: Option<&str>,
        api_key: Option<String>,
    ) -> AiResult<Self> {
        let raw = endpoint_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_local_endpoint(&provider));
        let normalized = rewrite_localhost_to_loopback(raw);
        let validated =
            validate_endpoint_url(&normalized).map_err(|e| AiError::InvalidEndpoint(e.to_string()))?;

        let is_loopback = validated
            .host_str()
            .map(|h| matches!(h.trim_matches(['[', ']']), "127.0.0.1" | "::1" | "localhost"))
            .unwrap_or(false);

        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(180));
        if is_loopback {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| AiError::ProviderError(e.to_string()))?;

        Ok(Self {
            provider,
            base_url: normalized,
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            client,
            capabilities: Arc::new(Mutex::new(LearnedCapabilities::default())),
            circuit: Arc::new(Mutex::new(CircuitState::default())),
        })
    }

    async fn post_json_with_resilience(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> AiResult<reqwest::Response> {
        if let Err(remaining) = self.circuit.lock().await.check_allow() {
            return Err(AiError::ConnectionFailed(format_connection_error_ar(
                &self.provider,
                &self.base_url,
                &format!(
                    "Circuit breaker open; retrying in {}s",
                    remaining.as_secs().max(1)
                ),
            )));
        }

        let mut retry_delays = TRANSIENT_RETRY_DELAYS_MS.iter().copied();
        loop {
            match self.apply_auth(self.client.post(url).json(body)).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let code = status.as_u16();
                    let is_retryable = code == 429 || status.is_server_error();
                    if is_retryable {
                        if let Some(delay_ms) = retry_delays.next() {
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                            continue;
                        }
                    }
                    if status.is_success() {
                        self.circuit.lock().await.record_success();
                    } else if status.is_server_error() {
                        self.circuit.lock().await.record_failure();
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    if let Some(delay_ms) = retry_delays.next() {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        continue;
                    }
                    self.circuit.lock().await.record_failure();
                    return Err(AiError::ConnectionFailed(format_connection_error_ar(
                        &self.provider,
                        &self.base_url,
                        &e.to_string(),
                    )));
                }
            }
        }
    }

    fn root_base(&self) -> &str {
        self.base_url
            .trim_end_matches('/')
            .strip_suffix("/v1")
            .unwrap_or(self.base_url.trim_end_matches('/'))
    }

    fn v1_base(&self) -> String {
        let root = self.root_base();
        format!("{root}/v1")
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(ref key) = self.api_key {
            req.bearer_auth(key)
        } else {
            req
        }
    }

    pub async fn list_models_detailed(&self) -> AiResult<ModelListResult> {
        let provider_name = format!("{:?}", self.provider).to_ascii_lowercase();

        if self.provider == ProviderId::Ollama {
            let url = format!("{}/api/tags", self.root_base());
            let resp = self.apply_auth(self.client.get(&url)).send().await.map_err(|e| {
                AiError::ConnectionFailed(format_connection_error_ar(
                    &self.provider,
                    &self.base_url,
                    &e.to_string(),
                ))
            })?;
            if !resp.status().is_success() {
                return Err(AiError::ProviderError(format!(
                    "Ollama /api/tags returned HTTP {}",
                    resp.status()
                )));
            }
            #[derive(Deserialize)]
            struct OllamaTags {
                #[serde(default)]
                models: Vec<OllamaTagItem>,
            }
            #[derive(Deserialize)]
            struct OllamaTagItem {
                name: String,
            }
            let parsed: OllamaTags = resp
                .json()
                .await
                .map_err(|e| AiError::ProviderError(e.to_string()))?;
            let models: Vec<String> = parsed.models.iter().map(|m| m.name.clone()).collect();
            let details: Vec<ProviderModelInfo> = models
                .iter()
                .map(|id| ProviderModelInfo {
                    id: id.clone(),
                    loaded: Some(true),
                    ..Default::default()
                })
                .collect();
            return Ok(ModelListResult {
                provider: provider_name,
                models,
                model_details: details,
                error: None,
                auth_required: None,
            });
        }

        if self.provider == ProviderId::Lmstudio {
            let v0_url = format!("{}/api/v0/models", self.root_base());
            if let Ok(resp) = self.apply_auth(self.client.get(&v0_url)).send().await {
                if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                    return Err(AiError::AuthRequired(
                        "LM Studio requires API authentication token".to_string(),
                    ));
                }
                if resp.status().is_success() {
                    #[derive(Deserialize)]
                    struct LmV0Resp {
                        #[serde(default)]
                        data: Vec<LmV0Model>,
                    }
                    #[derive(Deserialize)]
                    struct LmV0Model {
                        id: String,
                        state: Option<String>,
                        #[serde(rename = "type")]
                        model_type: Option<String>,
                        quantization: Option<String>,
                        max_context_length: Option<u32>,
                    }
                    if let Ok(parsed) = resp.json::<LmV0Resp>().await {
                        if !parsed.data.is_empty() {
                            let details: Vec<ProviderModelInfo> = parsed
                                .data
                                .into_iter()
                                .map(|m| {
                                    let loaded = m
                                        .state
                                        .as_deref()
                                        .map(|s| s.eq_ignore_ascii_case("loaded"));
                                    ProviderModelInfo {
                                        id: m.id,
                                        state: m.state,
                                        loaded,
                                        model_type: m.model_type,
                                        quantization: m.quantization,
                                        max_context_length: m.max_context_length,
                                    }
                                })
                                .collect();
                            let models: Vec<String> =
                                details.iter().map(|d| d.id.clone()).collect();
                            return Ok(ModelListResult {
                                provider: provider_name,
                                models,
                                model_details: details,
                                error: None,
                                auth_required: Some(false),
                            });
                        }
                    }
                }
            }
        }

        // OpenAI-compatible /v1/models fallback
        let v1_url = format!("{}/models", self.v1_base());
        let resp = self
            .apply_auth(self.client.get(&v1_url))
            .send()
            .await
            .map_err(|e| {
                AiError::ConnectionFailed(format_connection_error_ar(
                    &self.provider,
                    &self.base_url,
                    &e.to_string(),
                ))
            })?;

        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            return Err(AiError::AuthRequired(
                "Local provider requires API authentication".to_string(),
            ));
        }
        if !resp.status().is_success() {
            return Err(AiError::ProviderError(format!(
                "/v1/models returned HTTP {}",
                resp.status()
            )));
        }

        #[derive(Deserialize)]
        struct V1ModelsResp {
            #[serde(default)]
            data: Vec<V1Model>,
        }
        #[derive(Deserialize)]
        struct V1Model {
            id: String,
        }
        let parsed: V1ModelsResp = resp
            .json()
            .await
            .map_err(|e| AiError::ProviderError(e.to_string()))?;
        let models: Vec<String> = parsed.data.iter().map(|m| m.id.clone()).collect();
        let details = models
            .iter()
            .map(|id| ProviderModelInfo {
                id: id.clone(),
                ..Default::default()
            })
            .collect();

        Ok(ModelListResult {
            provider: provider_name,
            models,
            model_details: details,
            error: None,
            auth_required: Some(false),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn chat(
        &self,
        model: &str,
        system_prompt: Option<&str>,
        user_prompt: &str,
        temperature: f64,
        repeat_penalty: f64,
        top_p: f64,
        min_p: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        gpu_yield_ms: u64,
        expected_count: usize,
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        self.chat_inner(
            model,
            system_prompt,
            user_prompt,
            temperature,
            repeat_penalty,
            top_p,
            min_p,
            max_tokens,
            num_batch,
            num_ctx,
            gpu_yield_ms,
            expected_count,
            expect_json,
            &[],
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn chat_with_images(
        &self,
        model: &str,
        system_prompt: Option<&str>,
        user_prompt: &str,
        temperature: f64,
        repeat_penalty: f64,
        top_p: f64,
        min_p: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        gpu_yield_ms: u64,
        expected_count: usize,
        expect_json: bool,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        // KV Cache Invariant: empty images delegates directly to text-only chat
        if images_base64.is_empty() {
            return self
                .chat(
                    model,
                    system_prompt,
                    user_prompt,
                    temperature,
                    repeat_penalty,
                    top_p,
                    min_p,
                    max_tokens,
                    num_batch,
                    num_ctx,
                    gpu_yield_ms,
                    expected_count,
                    expect_json,
                )
                .await;
        }
        self.chat_inner(
            model,
            system_prompt,
            user_prompt,
            temperature,
            repeat_penalty,
            top_p,
            min_p,
            max_tokens,
            num_batch,
            num_ctx,
            gpu_yield_ms,
            expected_count,
            expect_json,
            images_base64,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn chat_inner(
        &self,
        model: &str,
        system_prompt: Option<&str>,
        user_prompt: &str,
        temperature: f64,
        repeat_penalty: f64,
        top_p: f64,
        min_p: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        gpu_yield_ms: u64,
        expected_count: usize,
        expect_json: bool,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        let mut current_max_tokens = max_tokens;
        let mut current_repeat_penalty = repeat_penalty;

        for attempt in 0..3 {
            let res = self
                .chat_once_with_capability_fallback(
                    model,
                    system_prompt,
                    user_prompt,
                    temperature,
                    current_repeat_penalty,
                    top_p,
                    min_p,
                    current_max_tokens,
                    num_batch,
                    num_ctx,
                    false,
                    images_base64,
                )
                .await?;

            if gpu_yield_ms > 0 {
                tokio::time::sleep(Duration::from_millis(gpu_yield_ms)).await;
            }

            if attempt < 2 && has_repetition_loop(&res.content) {
                current_repeat_penalty = (current_repeat_penalty + 0.12).min(1.6);
                continue;
            }

            if attempt == 0 && res.finish_reason.as_deref() == Some("length") {
                let is_g4 = is_gemma4_model(model);
                if is_g4 {
                    let (cleaned, truncated_thought) = strip_gemma4_thinking(&res.content);
                    if truncated_thought || cleaned.is_empty() {
                        current_max_tokens = (current_max_tokens * 2).min(8192);
                        continue;
                    }
                } else if expect_json && !is_valid_json_or_structured(&res.content, expected_count)
                {
                    current_max_tokens = (current_max_tokens * 2).min(8192);
                    continue;
                }
            }

            return Ok(res);
        }

        unreachable!("loop returns on attempt <= 2")
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn chat_fast_json(
        &self,
        model: &str,
        system_prompt: Option<&str>,
        user_prompt: &str,
        temperature: f64,
        repeat_penalty: f64,
        top_p: f64,
        min_p: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
    ) -> AiResult<LlmChatResult> {
        self.chat_once_with_capability_fallback(
            model,
            system_prompt,
            user_prompt,
            temperature,
            repeat_penalty,
            top_p,
            min_p,
            max_tokens,
            num_batch,
            num_ctx,
            true,
            &[],
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn chat_once_with_capability_fallback(
        &self,
        model: &str,
        system_prompt: Option<&str>,
        user_prompt: &str,
        temperature: f64,
        repeat_penalty: f64,
        top_p: f64,
        min_p: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        force_no_think: bool,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        if self.provider == ProviderId::Ollama {
            return self
                .chat_ollama(
                    model,
                    system_prompt,
                    user_prompt,
                    temperature,
                    repeat_penalty,
                    top_p,
                    min_p,
                    max_tokens,
                    num_batch,
                    num_ctx,
                    force_no_think,
                    images_base64,
                )
                .await;
        }

        let mut tried_flags: HashSet<&'static str> = HashSet::new();
        let mut active_images = images_base64;
        loop {
            let caps = self.capabilities.lock().await.clone();
            let mut messages = Vec::new();
            if let Some(sys) = system_prompt.filter(|s| !s.trim().is_empty()) {
                messages.push(serde_json::json!({ "role": "system", "content": sys }));
            }
            if active_images.is_empty() {
                messages.push(serde_json::json!({ "role": "user", "content": user_prompt }));
            } else {
                let mut content_parts = Vec::with_capacity(1 + active_images.len());
                content_parts.push(serde_json::json!({ "type": "text", "text": user_prompt }));
                for b64 in active_images {
                    content_parts.push(serde_json::json!({
                        "type": "image_url",
                        "image_url": { "url": format!("data:image/jpeg;base64,{b64}") }
                    }));
                }
                messages.push(serde_json::json!({ "role": "user", "content": content_parts }));
            }

            let mut body = serde_json::Map::new();
            body.insert("model".to_string(), serde_json::json!(model));
            body.insert("messages".to_string(), serde_json::json!(messages));
            body.insert("temperature".to_string(), serde_json::json!(temperature));
            body.insert("max_tokens".to_string(), serde_json::json!(max_tokens));
            body.insert("stream".to_string(), serde_json::json!(false));

            if caps.supports_stop_param {
                body.insert("stop".to_string(), serde_json::json!(STOP_SEQUENCES));
            }
            if caps.supports_extended_sampling {
                body.insert("top_p".to_string(), serde_json::json!(top_p));
                body.insert("min_p".to_string(), serde_json::json!(min_p));
                body.insert(
                    "repeat_penalty".to_string(),
                    serde_json::json!(repeat_penalty),
                );
            }
            let is_qwen3 = is_qwen3_model(model);
            let no_think = force_no_think || is_gemma4_model(model) || is_qwen3;
            if no_think && caps.supports_reasoning_effort {
                body.insert("reasoning_effort".to_string(), serde_json::json!("none"));
            }
            if no_think && is_qwen3 && caps.supports_chat_template_kwargs {
                body.insert(
                    "chat_template_kwargs".to_string(),
                    serde_json::json!({ "enable_thinking": false }),
                );
            }

            let url = format!("{}/chat/completions", self.v1_base());
            let payload = serde_json::Value::Object(body);
            let resp = self.post_json_with_resilience(&url, &payload).await?;

            let status = resp.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(AiError::AuthRequired(
                    "Local provider returned 401/403".to_string(),
                ));
            }
            if status.is_success() {
                let val: serde_json::Value = resp
                    .json()
                    .await
                    .map_err(|e| AiError::ProviderError(e.to_string()))?;
                let content = val["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let finish_reason = val["choices"][0]["finish_reason"]
                    .as_str()
                    .map(str::to_string);
                return Ok(LlmChatResult {
                    content,
                    finish_reason,
                });
            }

            let err_text = resp.text().await.unwrap_or_default();
            if status.as_u16() == 400 {
                if is_context_overflow_msg(&err_text) {
                    return Err(AiError::ContextOverflow(err_text));
                }
                if !active_images.is_empty() && is_multimodal_unsupported_msg(&err_text) {
                    tracing::warn!(
                        provider = ?self.provider,
                        model,
                        "Local server rejected multimodal payload; falling back to text-only chat"
                    );
                    active_images = &[];
                    continue;
                }
                let lower = err_text.to_ascii_lowercase();
                let mut caps_guard = self.capabilities.lock().await;
                if (lower.contains("chat_template_kwargs") || lower.contains("enable_thinking"))
                    && !tried_flags.contains("chat_template_kwargs")
                {
                    caps_guard.supports_chat_template_kwargs = false;
                    tried_flags.insert("chat_template_kwargs");
                    continue;
                }
                if lower.contains("reasoning_effort") && !tried_flags.contains("reasoning_effort") {
                    caps_guard.supports_reasoning_effort = false;
                    tried_flags.insert("reasoning_effort");
                    continue;
                }
                if (lower.contains("min_p") || lower.contains("repeat_penalty"))
                    && !tried_flags.contains("extended_sampling")
                {
                    caps_guard.supports_extended_sampling = false;
                    tried_flags.insert("extended_sampling");
                    continue;
                }
                if lower.contains("stop") && !tried_flags.contains("stop") {
                    caps_guard.supports_stop_param = false;
                    tried_flags.insert("stop");
                    continue;
                }
            }

            return Err(AiError::ProviderError(format!(
                "HTTP {status}: {err_text}"
            )));
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn chat_ollama(
        &self,
        model: &str,
        system_prompt: Option<&str>,
        user_prompt: &str,
        temperature: f64,
        repeat_penalty: f64,
        top_p: f64,
        min_p: f64,
        max_tokens: u32,
        num_batch: Option<u32>,
        num_ctx: Option<u32>,
        force_no_think: bool,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        let mut tried_think = false;
        let mut tried_batch = false;
        let mut active_images = images_base64;

        loop {
            let caps = self.capabilities.lock().await.clone();
            let mut messages = Vec::new();
            if let Some(sys) = system_prompt.filter(|s| !s.trim().is_empty()) {
                messages.push(serde_json::json!({ "role": "system", "content": sys }));
            }
            if active_images.is_empty() {
                messages.push(serde_json::json!({ "role": "user", "content": user_prompt }));
            } else {
                messages.push(serde_json::json!({
                    "role": "user",
                    "content": user_prompt,
                    "images": active_images,
                }));
            }

            let mut options = serde_json::Map::new();
            options.insert("temperature".to_string(), serde_json::json!(temperature));
            options.insert("num_predict".to_string(), serde_json::json!(max_tokens));
            options.insert(
                "repeat_penalty".to_string(),
                serde_json::json!(repeat_penalty),
            );
            options.insert("top_p".to_string(), serde_json::json!(top_p));
            options.insert("min_p".to_string(), serde_json::json!(min_p));
            options.insert("stop".to_string(), serde_json::json!(STOP_SEQUENCES));
            if caps.supports_num_batch_param {
                if let Some(nb) = num_batch {
                    options.insert("num_batch".to_string(), serde_json::json!(nb));
                }
            }
            if let Some(nc) = num_ctx {
                options.insert("num_ctx".to_string(), serde_json::json!(nc));
            }

            let mut body = serde_json::Map::new();
            body.insert("model".to_string(), serde_json::json!(model));
            body.insert("messages".to_string(), serde_json::json!(messages));
            body.insert("stream".to_string(), serde_json::json!(false));
            body.insert("options".to_string(), serde_json::Value::Object(options));
            if (force_no_think || is_gemma4_model(model) || is_qwen3_model(model))
                && caps.supports_think_param
            {
                body.insert("think".to_string(), serde_json::json!(false));
            }

            let url = format!("{}/api/chat", self.root_base());
            let payload = serde_json::Value::Object(body);
            let resp = self.post_json_with_resilience(&url, &payload).await?;

            let status = resp.status();
            if status.is_success() {
                let val: serde_json::Value = resp
                    .json()
                    .await
                    .map_err(|e| AiError::ProviderError(e.to_string()))?;
                let content = val["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let finish_reason = val["done_reason"].as_str().map(str::to_string);
                return Ok(LlmChatResult {
                    content,
                    finish_reason,
                });
            }

            let err_text = resp.text().await.unwrap_or_default();
            if status.as_u16() == 400 {
                if is_context_overflow_msg(&err_text) {
                    return Err(AiError::ContextOverflow(err_text));
                }
                if !active_images.is_empty() && is_multimodal_unsupported_msg(&err_text) {
                    tracing::warn!(
                        model,
                        "Ollama rejected multimodal payload; falling back to text-only chat"
                    );
                    active_images = &[];
                    continue;
                }
                let lower = err_text.to_ascii_lowercase();
                let mut caps_guard = self.capabilities.lock().await;
                if lower.contains("think") && !tried_think {
                    caps_guard.supports_think_param = false;
                    tried_think = true;
                    continue;
                }
                if lower.contains("num_batch") && !tried_batch {
                    caps_guard.supports_num_batch_param = false;
                    tried_batch = true;
                    continue;
                }
            }

            return Err(AiError::ProviderError(format!(
                "Ollama HTTP {status}: {err_text}"
            )));
        }
    }
}
