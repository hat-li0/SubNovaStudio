#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod batch_runner;
pub mod cloud;
pub mod continuity;
pub mod gemma4_profile;
pub mod gender_resolver;
pub mod glossary_normalizer;
pub mod json_repairer;
pub mod local;
pub mod prompt_builder;
pub mod review_pass;
pub mod session_cache;
pub mod speaker_classifier;
pub mod translategemma_profile;
pub mod translation_queue;
pub mod verifier;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AiError {
    #[error("{0}")]
    ConnectionFailed(String),
    #[error("Authentication required: {0}")]
    AuthRequired(String),
    #[error("Rate limited (429): {0}")]
    RateLimited(String),
    #[error("Content blocked by safety filter: {0}")]
    SafetyBlocked(String),
    #[error("Context length overflow: {0}")]
    ContextOverflow(String),
    #[error("Invalid endpoint URL: {0}")]
    InvalidEndpoint(String),
    #[error("Provider error: {0}")]
    ProviderError(String),
    #[error("Translation job cancelled")]
    Cancelled,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database error: {0}")]
    Db(#[from] subnova_db::DbError),
}

pub type AiResult<T> = Result<T, AiError>;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderModelInfo {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loaded: Option<bool>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub model_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantization: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_context_length: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelListResult {
    pub provider: String,
    pub models: Vec<String>,
    pub model_details: Vec<ProviderModelInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_required: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmUsageMetrics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_second: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct LlmChatResult {
    pub content: String,
    pub finish_reason: Option<String>,
    pub usage: Option<LlmUsageMetrics>,
}
