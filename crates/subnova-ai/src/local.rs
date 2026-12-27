use crate::gemma4_profile::{is_gemma4_model, strip_gemma4_thinking};
use crate::json_repairer::is_valid_json_or_structured;
use crate::{AiError, AiResult, LlmChatResult, LlmUsageMetrics, ModelListResult, ProviderModelInfo};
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
const EMBEDDED_503_RETRY_DELAYS_MS: &[u64] = &[500, 1000, 1500];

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
        ProviderId::Embedded => "http://127.0.0.1:8080/v1",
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

pub fn format_reqwest_error_detail(err: &reqwest::Error) -> String {
    let kind = if err.is_timeout() {
        "timeout"
    } else if err.is_connect() {
        "connect"
    } else if err.is_request() {
        "request"
    } else {
        "error"
    };
    let chain = format_error_source_chain(err);
    format!("[{kind}] {chain}")
}

pub fn format_error_source_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = Vec::new();
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = current {
        let s = e.to_string();
        if !s.is_empty() && parts.last().map(|p: &String| p != &s).unwrap_or(true) {
            parts.push(s);
        }
        current = e.source();
    }
    if parts.is_empty() {
        "unknown request error".to_string()
    } else {
        parts.join(": ")
    }
}

pub fn format_connection_error_ar(provider: &ProviderId, endpoint: &str, detail: &str) -> String {
    if *provider == ProviderId::Embedded {
        return format!(
            "تعذّر إكمال الطلب مع المحرك المدمج (Embedded AI) على {endpoint}: {detail}"
        );
    }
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

fn parse_openai_usage(val: &serde_json::Value, elapsed_secs: f64) -> Option<LlmUsageMetrics> {
    let prompt_tokens = val["usage"]["prompt_tokens"]
        .as_u64()
        .or_else(|| val["timings"]["prompt_n"].as_u64());
    let completion_tokens = val["usage"]["completion_tokens"]
        .as_u64()
        .or_else(|| val["timings"]["predicted_n"].as_u64());
    let timings_tps = val["timings"]["predicted_per_second"]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.0);
    let tokens_per_second = timings_tps.or_else(|| {
        completion_tokens.and_then(|n| {
            if n > 0 && elapsed_secs > 0.0 {
                Some(n as f64 / elapsed_secs)
            } else {
                None
            }
        })
    });

    if prompt_tokens.is_some() || completion_tokens.is_some() {
        Some(LlmUsageMetrics {
            prompt_tokens,
            completion_tokens,
            tokens_per_second,
        })
    } else {
        None
    }
}

fn parse_ollama_usage(val: &serde_json::Value) -> Option<LlmUsageMetrics> {
    let prompt_tokens = val["prompt_eval_count"].as_u64();
    let completion_tokens = val["eval_count"].as_u64();
    let tokens_per_second = completion_tokens.and_then(|n| {
        let eval_ns = val["eval_duration"].as_u64()?;
        if n > 0 && eval_ns > 0 {
            let secs = eval_ns as f64 / 1_000_000_000.0;
            let tps = n as f64 / secs;
            if tps.is_finite() && tps > 0.0 {
                Some(tps)
            } else {
                None
            }
        } else {
            None
        }
    });

    if prompt_tokens.is_some() || completion_tokens.is_some() {
        Some(LlmUsageMetrics {
            prompt_tokens,
            completion_tokens,
            tokens_per_second,
        })
    } else {
        None
    }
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
            builder = builder
                .no_proxy()
                .pool_idle_timeout(Duration::from_secs(30))
                .tcp_keepalive(Duration::from_secs(15));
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

    pub async fn reset_circuit(&self) {
        self.circuit.lock().await.record_success();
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
        let mut embedded_503_delays = EMBEDDED_503_RETRY_DELAYS_MS.iter().copied();
        loop {
            match self.apply_auth(self.client.post(url).json(body)).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let code = status.as_u16();
                    if status.is_success() {
                        self.circuit.lock().await.record_success();
                        return Ok(resp);
                    }
                    if self.provider == ProviderId::Embedded && code == 503 {
                        if let Some(delay_ms) = embedded_503_delays.next() {
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                            continue;
                        }
                        // Never trip the circuit breaker on Embedded HTTP 503 (Loading model).
                        return Ok(resp);
                    }
                    // For Embedded AI, let caller inspect HTTP 500 for recoverable grammar/schema/template rejections.
                    if self.provider == ProviderId::Embedded && code == 500 {
                        return Ok(resp);
                    }
                    let is_retryable = code == 429 || status.is_server_error();
                    if is_retryable {
                        if let Some(delay_ms) = retry_delays.next() {
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                            continue;
                        }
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
                        &format_reqwest_error_detail(&e),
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
                    &format_reqwest_error_detail(&e),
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
                    &format_reqwest_error_detail(&e),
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
                    expect_json,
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
        expect_json: bool,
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
            if self.provider == ProviderId::Embedded && expect_json && caps.supports_json_schema {
                let uses_wrapper = system_prompt
                    .map(|s| s.contains("\"translations\""))
                    .unwrap_or(false)
                    || user_prompt.contains("\"translations\"");
                let item_schema = serde_json::json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "integer" },
                        "translation": { "type": "string" }
                    },
                    "required": ["id", "translation"]
                });
                let schema = if uses_wrapper {
                    serde_json::json!({
                        "type": "object",
                        "properties": {
                            "translations": {
                                "type": "array",
                                "items": item_schema
                            }
                        },
                        "required": ["translations"]
                    })
                } else {
                    serde_json::json!({
                        "type": "array",
                        "items": item_schema
                    })
                };
                body.insert(
                    "response_format".to_string(),
                    serde_json::json!({
                        "type": "json_schema",
                        "json_schema": {
                            "name": "subtitle_translations",
                            "strict": true,
                            "schema": schema
                        }
                    }),
                );
            }

            let url = format!("{}/chat/completions", self.v1_base());
            let payload = serde_json::Value::Object(body);
            let started = Instant::now();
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
                let usage = parse_openai_usage(&val, started.elapsed().as_secs_f64());
                return Ok(LlmChatResult {
                    content,
                    finish_reason,
                    usage,
                });
            }

            let err_text = resp.text().await.unwrap_or_default();
            let code = status.as_u16();
            if matches!(code, 400 | 422 | 500) {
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
                if (lower.contains("chat_template_kwargs")
                    || lower.contains("enable_thinking")
                    || lower.contains("jinja")
                    || lower.contains("template"))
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
                if (lower.contains("response_format")
                    || lower.contains("json_schema")
                    || lower.contains("grammar")
                    || lower.contains("schema")
                    || lower.contains("additionalproperties"))
                    && !tried_flags.contains("json_schema")
                {
                    caps_guard.supports_json_schema = false;
                    tried_flags.insert("json_schema");
                    continue;
                }
                if lower.contains("stop") && !tried_flags.contains("stop") {
                    caps_guard.supports_stop_param = false;
                    tried_flags.insert("stop");
                    continue;
                }
            }

            if status.is_server_error() && !(self.provider == ProviderId::Embedded && code == 503) {
                self.circuit.lock().await.record_failure();
            }

            let msg = if self.provider == ProviderId::Embedded {
                let detail = if err_text.trim().is_empty() {
                    "بدون تفاصيل إضافية من الخادم".to_string()
                } else {
                    err_text.trim().to_string()
                };
                format!("خطأ من المحرك المدمج (HTTP {status}): {detail}")
            } else {
                format!("HTTP {status}: {err_text}")
            };
            return Err(AiError::ProviderError(msg));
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
                let usage = parse_ollama_usage(&val);
                return Ok(LlmChatResult {
                    content,
                    finish_reason,
                    usage,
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

            if status.is_server_error() {
                self.circuit.lock().await.record_failure();
            }

            return Err(AiError::ProviderError(format!(
                "Ollama HTTP {status}: {err_text}"
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn embedded_provider_attaches_json_schema_and_falls_back_on_400() {
        let server = MockServer::start().await;
        let mock_ok = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": "[{\"id\":1,\"translation\":\"مرحبا\"}]" },
                    "finish_reason": "stop"
                }]
            })))
            .expect(1)
            .mount_as_scoped(&server)
            .await;

        let adapter = LocalAIAdapter::new(
            ProviderId::Embedded,
            Some(&format!("{}/v1", server.uri())),
            Some("session-key".to_string()),
        )
        .expect("adapter");

        let res = adapter
            .chat(
                "gemma-4-12b-it-q4km",
                Some("Return JSON array"),
                "Translate hello",
                0.2,
                1.05,
                0.9,
                0.05,
                256,
                None,
                None,
                0,
                1,
                true,
            )
            .await
            .expect("chat ok");
        assert!(res.content.contains("مرحبا"));

        let received = server.received_requests().await.expect("requests");
        let body: serde_json::Value = serde_json::from_slice(&received[0].body).expect("json");
        assert_eq!(body["response_format"]["type"], "json_schema");
        assert_eq!(
            body["response_format"]["json_schema"]["schema"]["type"],
            "array"
        );
        drop(mock_ok);

        // Verify HTTP 400 rejecting response_format disables json_schema and retries cleanly
        let _mock_reject = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_string("unsupported parameter: response_format json_schema"),
            )
            .up_to_n_times(1)
            .mount_as_scoped(&server)
            .await;
        let _mock_retry = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": "{\"translations\":[{\"id\":1,\"translation\":\"أهلاً\"}]}" },
                    "finish_reason": "stop"
                }]
            })))
            .expect(1)
            .mount_as_scoped(&server)
            .await;

        let res2 = adapter
            .chat(
                "gemma-4-12b-it-q4km",
                Some("Return {\"translations\": []}"),
                "Translate hi",
                0.2,
                1.05,
                0.9,
                0.05,
                256,
                None,
                None,
                0,
                1,
                true,
            )
            .await
            .expect("retry ok");
        assert!(res2.content.contains("أهلاً"));
        assert!(!adapter.capabilities.lock().await.supports_json_schema);
    }

    #[test]
    fn parses_real_usage_and_timings_and_returns_none_when_absent() {
        let with_usage_and_timings = serde_json::json!({
            "usage": { "prompt_tokens": 120, "completion_tokens": 40 },
            "timings": { "prompt_n": 118, "predicted_n": 39, "predicted_per_second": 48.25 }
        });
        let parsed = parse_openai_usage(&with_usage_and_timings, 2.0).expect("usage");
        assert_eq!(parsed.prompt_tokens, Some(120));
        assert_eq!(parsed.completion_tokens, Some(40));
        assert_eq!(parsed.tokens_per_second, Some(48.25));

        let with_timings_only = serde_json::json!({
            "timings": { "prompt_n": 50, "predicted_n": 25 }
        });
        let parsed_fallback = parse_openai_usage(&with_timings_only, 0.5).expect("fallback usage");
        assert_eq!(parsed_fallback.prompt_tokens, Some(50));
        assert_eq!(parsed_fallback.completion_tokens, Some(25));
        assert_eq!(parsed_fallback.tokens_per_second, Some(50.0));

        let absent = serde_json::json!({
            "choices": [{ "message": { "content": "ok" } }]
        });
        assert!(parse_openai_usage(&absent, 1.0).is_none());

        let ollama = serde_json::json!({
            "prompt_eval_count": 90,
            "eval_count": 30,
            "eval_duration": 1_500_000_000u64
        });
        assert!(parse_ollama_usage(&ollama).is_some());
        let parsed_ollama = parse_ollama_usage(&ollama).expect("ollama usage");
        assert_eq!(parsed_ollama.prompt_tokens, Some(90));
        assert_eq!(parsed_ollama.completion_tokens, Some(30));
        assert_eq!(parsed_ollama.tokens_per_second, Some(20.0));
        assert!(parse_ollama_usage(&absent).is_none());
    }

    #[tokio::test]
    async fn embedded_bearer_auth_sends_authorization_header_and_succeeds() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": "مرحباً" },
                    "finish_reason": "stop"
                }]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let adapter = LocalAIAdapter::new(
            ProviderId::Embedded,
            Some(&format!("{}/v1", server.uri())),
            Some("secret-bearer-token".to_string()),
        )
        .expect("adapter");

        let res = adapter
            .chat(
                "gemma-4-12b-it-q4km",
                None,
                "Say hi",
                0.2,
                1.05,
                0.9,
                0.05,
                64,
                None,
                None,
                0,
                1,
                false,
            )
            .await
            .expect("chat ok");
        assert!(res.content.contains("مرحباً"));

        let received = server.received_requests().await.expect("requests");
        let auth = received[0]
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        assert_eq!(auth, Some("Bearer secret-bearer-token"));
    }

    #[tokio::test]
    async fn embedded_http_500_json_schema_triggers_fallback_without_tripping_circuit() {
        let server = MockServer::start().await;
        let _mock_500 = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(500)
                    .set_body_string("Failed to convert json_schema to grammar"),
            )
            .up_to_n_times(1)
            .mount_as_scoped(&server)
            .await;
        let _mock_ok = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": "[{\"id\":1,\"translation\":\"نجاح\"}]" },
                    "finish_reason": "stop"
                }]
            })))
            .expect(1)
            .mount_as_scoped(&server)
            .await;

        let adapter = LocalAIAdapter::new(
            ProviderId::Embedded,
            Some(&format!("{}/v1", server.uri())),
            Some("token".to_string()),
        )
        .expect("adapter");

        let res = adapter
            .chat(
                "gemma-4-12b-it-q4km",
                Some("Return JSON array"),
                "Translate",
                0.2,
                1.05,
                0.9,
                0.05,
                128,
                None,
                None,
                0,
                1,
                true,
            )
            .await
            .expect("fallback should succeed");
        assert!(res.content.contains("نجاح"));
        assert!(!adapter.capabilities.lock().await.supports_json_schema);
        let circuit = adapter.circuit.lock().await;
        assert_eq!(circuit.consecutive_failures, 0);
        assert!(circuit.opened_at.is_none());
    }

    #[tokio::test]
    async fn embedded_http_503_loading_model_retries_without_tripping_circuit() {
        let server = MockServer::start().await;
        let _mock_503 = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(503).set_body_string("{\"error\":\"Loading model\"}"),
            )
            .up_to_n_times(2)
            .mount_as_scoped(&server)
            .await;
        let _mock_ok = Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": "جاهز" },
                    "finish_reason": "stop"
                }]
            })))
            .expect(1)
            .mount_as_scoped(&server)
            .await;

        let adapter = LocalAIAdapter::new(
            ProviderId::Embedded,
            Some(&format!("{}/v1", server.uri())),
            Some("token".to_string()),
        )
        .expect("adapter");

        let res = adapter
            .chat(
                "qwen3.5-4b-q4km",
                None,
                "ping",
                0.2,
                1.05,
                0.9,
                0.05,
                64,
                None,
                None,
                0,
                1,
                false,
            )
            .await
            .expect("503 retry should succeed");
        assert!(res.content.contains("جاهز"));
        let circuit = adapter.circuit.lock().await;
        assert_eq!(circuit.consecutive_failures, 0);
        assert!(circuit.opened_at.is_none());
    }

    #[tokio::test]
    async fn embedded_unrecoverable_error_surfaces_real_detail_without_external_message() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(500).set_body_string("CUDA kernel launch failure: code 700"),
            )
            .mount(&server)
            .await;

        let adapter = LocalAIAdapter::new(
            ProviderId::Embedded,
            Some(&format!("{}/v1", server.uri())),
            Some("token".to_string()),
        )
        .expect("adapter");

        let err = adapter
            .chat(
                "gemma-4-12b-it-q4km",
                None,
                "fail",
                0.2,
                1.05,
                0.9,
                0.05,
                64,
                None,
                None,
                0,
                1,
                false,
            )
            .await
            .expect_err("should fail");
        let msg = err.to_string();
        assert!(msg.contains("CUDA kernel launch failure: code 700"));
        assert!(!msg.contains("LM Studio"));
        assert!(!msg.contains("Ollama"));

        let conn_msg = format_connection_error_ar(&ProviderId::Embedded, "http://127.0.0.1:8080", "reset");
        assert!(conn_msg.contains("تعذّر إكمال الطلب مع المحرك المدمج"));
        assert!(!conn_msg.contains("LM Studio"));
        assert!(!conn_msg.contains("Ollama"));

        adapter.reset_circuit().await;
        let circuit = adapter.circuit.lock().await;
        assert_eq!(circuit.consecutive_failures, 0);
        assert!(circuit.opened_at.is_none());
    }

    #[test]
    fn format_error_source_chain_preserves_nested_sources() {
        #[derive(Debug)]
        struct LeafError;
        impl std::fmt::Display for LeafError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "connection reset by peer (os error 10054)")
            }
        }
        impl std::error::Error for LeafError {}

        #[derive(Debug)]
        struct MiddleError(LeafError);
        impl std::fmt::Display for MiddleError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "hyper io failure")
            }
        }
        impl std::error::Error for MiddleError {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }

        #[derive(Debug)]
        struct OuterError(MiddleError);
        impl std::fmt::Display for OuterError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "error sending request for url")
            }
        }
        impl std::error::Error for OuterError {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }

        let err = OuterError(MiddleError(LeafError));
        let formatted = format_error_source_chain(&err);
        assert!(formatted.contains("error sending request for url"));
        assert!(formatted.contains("hyper io failure"));
        assert!(formatted.contains("connection reset by peer (os error 10054)"));
    }

    #[tokio::test]
    async fn format_reqwest_error_detail_classifies_connect_error_and_includes_source() {
        let client = Client::builder()
            .connect_timeout(Duration::from_millis(200))
            .build()
            .expect("client");
        let err = client
            .post("http://127.0.0.1:1/v1/chat/completions")
            .send()
            .await
            .expect_err("expected connect error");
        let detail = format_reqwest_error_detail(&err);
        assert!(
            detail.starts_with("[connect] ") || detail.starts_with("[timeout] "),
            "unexpected classification: {detail}"
        );
        assert!(
            detail.contains(':'),
            "expected nested source chain in detail: {detail}"
        );
    }
}
