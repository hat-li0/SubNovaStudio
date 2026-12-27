use crate::{AiError, AiResult, LlmChatResult, ModelListResult, ProviderModelInfo};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use subnova_core::{validate_endpoint_url, ProviderId, SecretVault};

pub fn default_cloud_endpoint(provider: &ProviderId) -> &'static str {
    match provider {
        ProviderId::Openai => "https://api.openai.com/v1",
        ProviderId::Deepseek => "https://api.deepseek.com",
        ProviderId::Groq => "https://api.groq.com/openai/v1",
        ProviderId::Openrouter => "https://openrouter.ai/api/v1",
        ProviderId::Claude => "https://api.anthropic.com/v1",
        ProviderId::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        _ => "https://api.openai.com/v1",
    }
}

pub fn env_key_name(provider: &ProviderId) -> &'static str {
    match provider {
        ProviderId::Openai => "OPENAI_API_KEY",
        ProviderId::Deepseek => "DEEPSEEK_API_KEY",
        ProviderId::Groq => "GROQ_API_KEY",
        ProviderId::Openrouter => "OPENROUTER_API_KEY",
        ProviderId::Claude => "ANTHROPIC_API_KEY",
        ProviderId::Gemini => "GEMINI_API_KEY",
        _ => "OPENAI_API_KEY",
    }
}

pub fn resolve_api_key(
    provider: &ProviderId,
    request_key: Option<&str>,
    vault: &SecretVault,
) -> Option<String> {
    if let Some(k) = request_key.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(k.to_string());
    }
    let prov_str = format!("{provider:?}").to_ascii_lowercase();
    if let Ok(Some(vk)) = vault.get(&prov_str) {
        if !vk.trim().is_empty() {
            return Some(vk);
        }
    }
    if let Ok(ek) = std::env::var(env_key_name(provider)) {
        if !ek.trim().is_empty() {
            return Some(ek.trim().to_string());
        }
    }
    None
}

const MAX_TRANSIENT_ATTEMPTS: usize = 3;
const MAX_RETRY_AFTER_SECS: u64 = 10;

fn retry_backoff_delay(attempt: usize, retry_after_header: Option<&reqwest::header::HeaderValue>) -> Duration {
    if let Some(secs) = retry_after_header
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        return Duration::from_secs(secs.min(MAX_RETRY_AFTER_SECS));
    }
    let exp_secs = 1u64 << attempt.min(2); // 1s, 2s, 4s
    Duration::from_secs(exp_secs)
}

fn build_cloud_client() -> AiResult<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| AiError::ProviderError(e.to_string()))
}

#[derive(Clone)]
pub struct CloudOpenAIAdapter {
    pub provider: ProviderId,
    pub base_url: String,
    pub api_key: String,
    pub client: Client,
}

impl CloudOpenAIAdapter {
    pub fn new(
        provider: ProviderId,
        endpoint_url: Option<&str>,
        api_key: Option<String>,
    ) -> AiResult<Self> {
        let key = api_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AiError::AuthRequired(format!("Missing API key for provider {:?}", provider))
            })?;
        let raw = endpoint_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_cloud_endpoint(&provider));
        validate_endpoint_url(raw).map_err(|e| AiError::InvalidEndpoint(e.to_string()))?;

        Ok(Self {
            provider,
            base_url: raw.trim_end_matches('/').to_string(),
            api_key: key,
            client: build_cloud_client()?,
        })
    }

    pub async fn chat(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
    ) -> AiResult<LlmChatResult> {
        self.chat_with_options(model, system_prompt, user_prompt, temperature, true)
            .await
    }

    pub async fn chat_with_options(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        self.chat_with_user_content(
            model,
            system_prompt,
            serde_json::json!(user_prompt),
            temperature,
            expect_json,
        )
        .await
    }

    pub async fn chat_with_images(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        self.chat_with_images_with_options(
            model,
            system_prompt,
            user_prompt,
            temperature,
            images_base64,
            true,
        )
        .await
    }

    pub async fn chat_with_images_with_options(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        images_base64: &[String],
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        if images_base64.is_empty() {
            return self
                .chat_with_options(model, system_prompt, user_prompt, temperature, expect_json)
                .await;
        }
        let mut content_parts = Vec::with_capacity(1 + images_base64.len());
        content_parts.push(serde_json::json!({ "type": "text", "text": user_prompt }));
        for b64 in images_base64 {
            content_parts.push(serde_json::json!({
                "type": "image_url",
                "image_url": { "url": format!("data:image/jpeg;base64,{b64}") }
            }));
        }
        self.chat_with_user_content(
            model,
            system_prompt,
            serde_json::Value::Array(content_parts),
            temperature,
            expect_json,
        )
        .await
    }

    async fn chat_with_user_content(
        &self,
        model: &str,
        system_prompt: &str,
        user_content: serde_json::Value,
        temperature: f64,
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        let sys_prompt = if expect_json {
            format!(
                "{system_prompt}\n\nOUTPUT CONTRACT: You MUST return a valid JSON object with a 'translations' key: {{\"translations\": [{{\"id\": 1, \"translation\": \"...\"}}]}}"
            )
        } else {
            system_prompt.to_string()
        };
        let url = format!("{}/chat/completions", self.base_url);
        let mut body = serde_json::json!({
            "model": model,
            "messages": [
                { "role": "system", "content": sys_prompt },
                { "role": "user", "content": user_content },
            ],
            "temperature": temperature,
        });
        if expect_json {
            body["response_format"] = serde_json::json!({ "type": "json_object" });
        }

        let mut last_err = None;
        let mut resp_opt = None;
        for attempt in 0..MAX_TRANSIENT_ATTEMPTS {
            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
                .send()
                .await
                .map_err(|e| AiError::ConnectionFailed(e.to_string()))?;

            let status = resp.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(AiError::AuthRequired("Invalid API key".to_string()));
            }
            if status.as_u16() == 429 || status.is_server_error() {
                let delay = retry_backoff_delay(attempt, resp.headers().get(reqwest::header::RETRY_AFTER));
                let err_text = resp.text().await.unwrap_or_default();
                last_err = Some(if status.as_u16() == 429 {
                    AiError::RateLimited("Cloud API rate limit exceeded".to_string())
                } else {
                    AiError::ProviderError(format!("HTTP {status}: {err_text}"))
                });
                if attempt + 1 < MAX_TRANSIENT_ATTEMPTS {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                break;
            }
            if !status.is_success() {
                let err_text = resp.text().await.unwrap_or_default();
                return Err(AiError::ProviderError(format!("HTTP {status}: {err_text}")));
            }
            resp_opt = Some(resp);
            break;
        }
        let resp = match resp_opt {
            Some(r) => r,
            None => {
                return Err(last_err
                    .unwrap_or_else(|| AiError::ProviderError("Request failed".to_string())));
            }
        };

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
        Ok(LlmChatResult {
            content,
            finish_reason,
            usage: None,
        })
    }

    pub async fn list_models(&self) -> AiResult<ModelListResult> {
        let url = format!("{}/models", self.base_url);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| AiError::ConnectionFailed(e.to_string()))?;

        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            return Err(AiError::AuthRequired("Invalid API key".to_string()));
        }
        if !resp.status().is_success() {
            return Err(AiError::ProviderError(format!(
                "Models endpoint returned HTTP {}",
                resp.status()
            )));
        }

        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            data: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            id: String,
        }
        let parsed: Resp = resp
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
            provider: format!("{:?}", self.provider).to_ascii_lowercase(),
            models,
            model_details: details,
            error: None,
            auth_required: None,
        })
    }
}

#[derive(Clone)]
pub struct ClaudeAdapter {
    pub base_url: String,
    pub api_key: String,
    pub client: Client,
}

impl ClaudeAdapter {
    pub fn new(endpoint_url: Option<&str>, api_key: Option<String>) -> AiResult<Self> {
        let key = api_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AiError::AuthRequired("Missing API key for Claude".to_string()))?;
        let raw = endpoint_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_cloud_endpoint(&ProviderId::Claude));
        validate_endpoint_url(raw).map_err(|e| AiError::InvalidEndpoint(e.to_string()))?;

        Ok(Self {
            base_url: raw.trim_end_matches('/').to_string(),
            api_key: key,
            client: build_cloud_client()?,
        })
    }

    pub async fn chat(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
    ) -> AiResult<LlmChatResult> {
        self.chat_with_user_content(model, system_prompt, serde_json::json!(user_prompt), temperature)
            .await
    }

    pub async fn chat_with_images(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        if images_base64.is_empty() {
            return self.chat(model, system_prompt, user_prompt, temperature).await;
        }
        let mut blocks = Vec::with_capacity(1 + images_base64.len());
        for b64 in images_base64 {
            blocks.push(serde_json::json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/jpeg",
                    "data": b64,
                }
            }));
        }
        blocks.push(serde_json::json!({ "type": "text", "text": user_prompt }));
        self.chat_with_user_content(model, system_prompt, serde_json::Value::Array(blocks), temperature)
            .await
    }

    async fn chat_with_user_content(
        &self,
        model: &str,
        system_prompt: &str,
        user_content: serde_json::Value,
        temperature: f64,
    ) -> AiResult<LlmChatResult> {
        let url = format!("{}/messages", self.base_url);
        let clamped_temp = temperature.clamp(0.0, 1.0);
        let body = serde_json::json!({
            "model": model,
            "max_tokens": 4096,
            "temperature": clamped_temp,
            "system": system_prompt,
            "messages": [
                { "role": "user", "content": user_content }
            ],
        });

        let mut last_err = None;
        let mut resp_opt = None;
        for attempt in 0..MAX_TRANSIENT_ATTEMPTS {
            let resp = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()
                .await
                .map_err(|e| AiError::ConnectionFailed(e.to_string()))?;

            let status = resp.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(AiError::AuthRequired("Invalid Anthropic API key".to_string()));
            }
            if status.as_u16() == 429 || status.is_server_error() {
                let delay = retry_backoff_delay(attempt, resp.headers().get(reqwest::header::RETRY_AFTER));
                let err_text = resp.text().await.unwrap_or_default();
                last_err = Some(if status.as_u16() == 429 {
                    AiError::RateLimited("Claude API rate limit exceeded".to_string())
                } else {
                    AiError::ProviderError(format!("HTTP {status}: {err_text}"))
                });
                if attempt + 1 < MAX_TRANSIENT_ATTEMPTS {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                break;
            }
            if !status.is_success() {
                let err_text = resp.text().await.unwrap_or_default();
                return Err(AiError::ProviderError(format!("HTTP {status}: {err_text}")));
            }
            resp_opt = Some(resp);
            break;
        }
        let resp = match resp_opt {
            Some(r) => r,
            None => {
                return Err(last_err
                    .unwrap_or_else(|| AiError::ProviderError("Request failed".to_string())));
            }
        };

        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| AiError::ProviderError(e.to_string()))?;
        let content = val["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let finish_reason = val["stop_reason"].as_str().map(str::to_string);
        Ok(LlmChatResult {
            content,
            finish_reason,
            usage: None,
        })
    }
}

#[derive(Clone)]
pub struct GeminiAdapter {
    pub base_url: String,
    pub api_key: String,
    pub client: Client,
}

impl GeminiAdapter {
    pub fn new(endpoint_url: Option<&str>, api_key: Option<String>) -> AiResult<Self> {
        let key = api_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AiError::AuthRequired("Missing API key for Gemini".to_string()))?;
        let raw = endpoint_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_cloud_endpoint(&ProviderId::Gemini));
        validate_endpoint_url(raw).map_err(|e| AiError::InvalidEndpoint(e.to_string()))?;

        Ok(Self {
            base_url: raw.trim_end_matches('/').to_string(),
            api_key: key,
            client: build_cloud_client()?,
        })
    }

    pub async fn chat(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
    ) -> AiResult<LlmChatResult> {
        self.chat_with_options(model, system_prompt, user_prompt, temperature, true)
            .await
    }

    pub async fn chat_with_options(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        self.chat_with_parts(
            model,
            system_prompt,
            vec![serde_json::json!({ "text": user_prompt })],
            temperature,
            expect_json,
        )
        .await
    }

    pub async fn chat_with_images(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        images_base64: &[String],
    ) -> AiResult<LlmChatResult> {
        self.chat_with_images_with_options(
            model,
            system_prompt,
            user_prompt,
            temperature,
            images_base64,
            true,
        )
        .await
    }

    pub async fn chat_with_images_with_options(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f64,
        images_base64: &[String],
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        if images_base64.is_empty() {
            return self
                .chat_with_options(model, system_prompt, user_prompt, temperature, expect_json)
                .await;
        }
        let mut parts = Vec::with_capacity(1 + images_base64.len());
        parts.push(serde_json::json!({ "text": user_prompt }));
        for b64 in images_base64 {
            parts.push(serde_json::json!({
                "inlineData": {
                    "mimeType": "image/jpeg",
                    "data": b64,
                }
            }));
        }
        self.chat_with_parts(model, system_prompt, parts, temperature, expect_json)
            .await
    }

    async fn chat_with_parts(
        &self,
        model: &str,
        system_prompt: &str,
        parts: Vec<serde_json::Value>,
        temperature: f64,
        expect_json: bool,
    ) -> AiResult<LlmChatResult> {
        let url = format!(
            "{}/models/{}:generateContent?key={}",
            self.base_url, model, self.api_key
        );
        let mut generation_config = serde_json::json!({
            "temperature": temperature,
        });
        if expect_json {
            generation_config["responseMimeType"] = serde_json::json!("application/json");
        }
        let body = serde_json::json!({
            "systemInstruction": {
                "parts": [{ "text": system_prompt }]
            },
            "contents": [{
                "role": "user",
                "parts": parts
            }],
            "safetySettings": [
                { "category": "HARM_CATEGORY_HARASSMENT", "threshold": "BLOCK_NONE" },
                { "category": "HARM_CATEGORY_HATE_SPEECH", "threshold": "BLOCK_NONE" },
                { "category": "HARM_CATEGORY_SEXUALLY_EXPLICIT", "threshold": "BLOCK_NONE" },
                { "category": "HARM_CATEGORY_DANGEROUS_CONTENT", "threshold": "BLOCK_NONE" }
            ],
            "generationConfig": generation_config
        });

        let mut last_err = None;
        let mut resp_opt = None;
        for attempt in 0..MAX_TRANSIENT_ATTEMPTS {
            let resp = self
                .client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| AiError::ConnectionFailed(e.to_string()))?;

            let status = resp.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Err(AiError::AuthRequired("Invalid Gemini API key".to_string()));
            }
            if status.as_u16() == 429 || status.is_server_error() {
                let delay = retry_backoff_delay(attempt, resp.headers().get(reqwest::header::RETRY_AFTER));
                let err_text = resp.text().await.unwrap_or_default();
                last_err = Some(if status.as_u16() == 429 {
                    AiError::RateLimited("Gemini API rate limit (429)".to_string())
                } else {
                    AiError::ProviderError(format!("HTTP {status}: {err_text}"))
                });
                if attempt + 1 < MAX_TRANSIENT_ATTEMPTS {
                    tokio::time::sleep(delay).await;
                    continue;
                }
                break;
            }
            if !status.is_success() {
                let err_text = resp.text().await.unwrap_or_default();
                return Err(AiError::ProviderError(format!("HTTP {status}: {err_text}")));
            }
            resp_opt = Some(resp);
            break;
        }
        let resp = match resp_opt {
            Some(r) => r,
            None => {
                return Err(last_err
                    .unwrap_or_else(|| AiError::ProviderError("Request failed".to_string())));
            }
        };

        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| AiError::ProviderError(e.to_string()))?;

        if let Some(block_reason) = val["promptFeedback"]["blockReason"].as_str() {
            return Err(AiError::SafetyBlocked(format!(
                "Gemini blocked prompt: {block_reason}"
            )));
        }

        let candidate = &val["candidates"][0];
        let finish_reason = candidate["finishReason"].as_str().map(str::to_string);
        if finish_reason.as_deref() == Some("SAFETY") {
            return Err(AiError::SafetyBlocked(
                "Gemini response blocked by SAFETY filter".to_string(),
            ));
        }

        let content = candidate["content"]["parts"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string();

        Ok(LlmChatResult {
            content,
            finish_reason,
            usage: None,
        })
    }
}
