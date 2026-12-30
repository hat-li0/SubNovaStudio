use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum StylePreset {
    FaithfulSource,
    #[default]
    ModernStandardArabic,
    Cinematic,
    AnimeCasual,
    Documentary,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    #[default]
    Ollama,
    Lmstudio,
    Llamacpp,
    Vllm,
    Embedded,
    Openai,
    Gemini,
    Claude,
    Deepseek,
    Groq,
    Openrouter,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TranslationPresetSetting {
    #[default]
    Auto,
    BestQuality,
    Balanced,
    BestPerformance,
    AnimeContext,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum QAMode {
    Strict,
    #[default]
    Standard,
    Fast,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProfileToggle {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrackType {
    Subtitle,
    Audio,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QAWarningType {
    Overlap,
    CpsTooHigh,
    LineTooLong,
    EmptyTarget,
    BrokenTag,
    InvalidTiming,
    LineShift,
    LeakedEnglish,
    ContextBleed,
    GlossaryMismatch,
    ForbiddenTerm,
    GenderMismatch,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QASeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    #[default]
    Idle,
    Running,
    Paused,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CueReviewStatus {
    #[default]
    Draft,
    Reviewed,
    Flagged,
    Locked,
}

impl CueReviewStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Reviewed => "reviewed",
            Self::Flagged => "flagged",
            Self::Locked => "locked",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "reviewed" => Self::Reviewed,
            "flagged" => Self::Flagged,
            "locked" => Self::Locked,
            _ => Self::Draft,
        }
    }

    pub fn is_locked(&self) -> bool {
        matches!(self, Self::Locked)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WordTiming {
    pub word: String,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub probability: Option<f32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum GenderLabel {
    Male,
    Female,
    Plural,
    #[default]
    Unknown,
}

impl GenderLabel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
            Self::Plural => "plural",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "male" => Self::Male,
            "female" => Self::Female,
            "plural" => Self::Plural,
            _ => Self::Unknown,
        }
    }

    pub fn parse_opt(raw: &str) -> Option<Self> {
        if raw.trim().is_empty() {
            None
        } else {
            Some(Self::parse(raw))
        }
    }

    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum LabelSource {
    Heuristic,
    AssName,
    Diarization,
    AiPrepass,
    Manual,
}

impl LabelSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Heuristic => "heuristic",
            Self::AssName => "ass_name",
            Self::Diarization => "diarization",
            Self::AiPrepass => "ai_prepass",
            Self::Manual => "manual",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "heuristic" => Some(Self::Heuristic),
            "ass_name" => Some(Self::AssName),
            "diarization" => Some(Self::Diarization),
            "ai_prepass" => Some(Self::AiPrepass),
            "manual" => Some(Self::Manual),
            _ => None,
        }
    }

    pub fn precedence_rank(&self) -> u8 {
        match self {
            Self::Heuristic => 1,
            Self::Diarization => 2,
            Self::AssName => 3,
            Self::AiPrepass => 4,
            Self::Manual => 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SubtitleCue {
    pub id: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    #[serde(default)]
    pub translated_text: String,
    #[serde(default)]
    pub speaker: Option<String>,
    #[serde(default = "default_style")]
    pub style: Option<String>,
    #[serde(default)]
    pub layer: i64,
    #[serde(default)]
    pub margin_l: i64,
    #[serde(default)]
    pub margin_r: i64,
    #[serde(default)]
    pub margin_v: i64,
    #[serde(default)]
    pub effect: String,
    #[serde(default)]
    pub raw_tags: String,
    #[serde(default)]
    pub review_status: CueReviewStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_timings: Option<Vec<WordTiming>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classified_speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_gender: Option<GenderLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressee_gender: Option<GenderLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_confidence: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_source: Option<LabelSource>,
    #[serde(default)]
    pub manually_edited: bool,
}

fn default_style() -> Option<String> {
    Some("Default".to_string())
}

impl SubtitleCue {
    pub fn normalized(mut self) -> Self {
        self.start_ms = self.start_ms.max(0);
        self.end_ms = self.end_ms.max(self.start_ms);
        self.layer = self.layer.max(0);
        self.margin_l = self.margin_l.max(0);
        self.margin_r = self.margin_r.max(0);
        self.margin_v = self.margin_v.max(0);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaTrack {
    pub index: i64,
    pub track_type: TrackType,
    pub codec_name: String,
    #[serde(default)]
    pub codec_long_name: Option<String>,
    #[serde(default = "default_und")]
    pub language: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub is_forced: bool,
    #[serde(default)]
    pub channels: Option<i64>,
    #[serde(default)]
    pub sample_rate: Option<i64>,
    #[serde(default)]
    pub is_bitmap: bool,
}

fn default_und() -> Option<String> {
    Some("und".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GlossaryEntry {
    pub term: String,
    pub target: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default = "default_term_category")]
    pub category: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub plural_term: Option<String>,
    #[serde(default)]
    pub plural_target: Option<String>,
    #[serde(default)]
    pub speech_style: Option<String>,
    #[serde(default)]
    pub formality: Option<String>,
    #[serde(default)]
    pub address_rules: Option<String>,
    #[serde(default)]
    pub relationships_summary: Option<String>,
    #[serde(default)]
    pub catchphrases: Vec<HashMap<String, String>>,
    #[serde(default)]
    pub forbidden_alternatives: Vec<String>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub keep_original: bool,
    #[serde(default)]
    pub role: Option<String>,
}

fn default_term_category() -> Option<String> {
    Some("term".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QAWarning {
    pub cue_id: i64,
    #[serde(rename = "type")]
    pub warning_type: QAWarningType,
    pub severity: QASeverity,
    pub message: String,
    #[serde(default)]
    pub auto_fixable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationConfig {
    #[serde(default)]
    pub provider: ProviderId,
    #[serde(default)]
    pub endpoint_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_source_lang")]
    pub source_lang: String,
    #[serde(default = "default_target_lang")]
    pub target_lang: String,
    #[serde(default)]
    pub style_preset: StylePreset,
    #[serde(default)]
    pub custom_system_prompt: Option<String>,
    #[serde(default)]
    pub translation_preset: Option<TranslationPresetSetting>,
    #[serde(default)]
    pub qa_mode: QAMode,
    #[serde(default = "default_true")]
    pub glossary_injection: bool,
    #[serde(default = "default_arabic_font")]
    pub arabic_font_name: String,
    #[serde(default)]
    pub force_prev_ctx: bool,
    #[serde(default)]
    pub batch_size_explicit: bool,
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    #[serde(default = "default_temperature")]
    pub temperature: f64,
    #[serde(default = "default_repeat_penalty")]
    pub repeat_penalty: f64,
    #[serde(default = "default_top_p")]
    pub top_p: f64,
    #[serde(default = "default_min_p")]
    pub min_p: f64,
    #[serde(default = "default_prev_ctx")]
    pub context_prev_count: usize,
    #[serde(default = "default_next_ctx")]
    pub context_next_count: usize,
    #[serde(default)]
    pub smooth_pc_mode: Option<bool>,
    #[serde(default)]
    pub gpu_yield_ms: Option<u64>,
    #[serde(default)]
    pub local_num_batch: Option<u32>,
    #[serde(default)]
    pub local_num_ctx: Option<u32>,
    #[serde(default)]
    pub selected_cue_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub custom_instruction: Option<String>,
    #[serde(default)]
    pub skip_signs: bool,
    #[serde(default = "default_true")]
    pub skip_songs: bool,
    #[serde(default = "default_true")]
    pub bidi_rlm_anchor: bool,
    #[serde(default = "default_true")]
    pub use_translation_cache: bool,
    #[serde(default)]
    pub small_model_mode: Option<bool>,
    #[serde(default)]
    pub small_model_batch_size: Option<usize>,
    #[serde(default)]
    pub translategemma_fast_profile: ProfileToggle,
    #[serde(default)]
    pub gemma4_fast_profile: ProfileToggle,
    #[serde(default)]
    pub isolated_retry: bool,
    #[serde(default)]
    pub enable_vlm_context: bool,
    #[serde(default)]
    pub vlm_max_cue_chars: Option<usize>,
    #[serde(default)]
    pub second_pass_review: SecondPassReviewConfig,
    #[serde(default)]
    pub speaker_prepass: SpeakerPrepassConfig,
}

fn default_model() -> String {
    "llama3:latest".to_string()
}
fn default_source_lang() -> String {
    "English".to_string()
}
fn default_target_lang() -> String {
    "Arabic".to_string()
}
fn default_true() -> bool {
    true
}
fn default_arabic_font() -> String {
    "Cairo".to_string()
}
fn default_batch_size() -> usize {
    6
}
fn default_concurrency() -> usize {
    1
}
fn default_temperature() -> f64 {
    0.3
}
fn default_repeat_penalty() -> f64 {
    1.18
}
fn default_top_p() -> f64 {
    0.85
}
fn default_min_p() -> f64 {
    0.05
}
fn default_prev_ctx() -> usize {
    4
}
fn default_next_ctx() -> usize {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TranslationJob {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub status: JobStatus,
    #[serde(default)]
    pub total_cues: usize,
    #[serde(default)]
    pub completed_cues: usize,
    #[serde(default)]
    pub failed_cues: usize,
    #[serde(default)]
    pub translated_cues: usize,
    #[serde(default)]
    pub skipped_cues: usize,
    #[serde(default)]
    pub untranslated_cues: usize,
    #[serde(default)]
    pub untranslated_cue_ids: Vec<i64>,
    #[serde(default)]
    pub current_batch: usize,
    #[serde(default)]
    pub total_batches: usize,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_summary: Option<SecondPassReviewSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepass_summary: Option<SpeakerPrepassSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub work_id: Option<String>,
    #[serde(default)]
    pub series_bible_id: Option<String>,
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default)]
    pub media_filename: Option<String>,
    #[serde(default)]
    pub media_duration_sec: Option<f64>,
    #[serde(default)]
    pub source_dir: Option<String>,
    #[serde(default)]
    pub original_filename: Option<String>,
    #[serde(default)]
    pub raw_ass_header: Option<String>,
    #[serde(default = "default_source_lang")]
    pub source_lang: String,
    #[serde(default = "default_target_lang")]
    pub target_lang: String,
    #[serde(default = "default_style_preset_str")]
    pub style_preset: String,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
    #[serde(default)]
    pub cues: Vec<SubtitleCue>,
    #[serde(default)]
    pub glossary: Vec<GlossaryEntry>,
    #[serde(default)]
    pub speaker_map: HashMap<String, String>,
}

fn default_style_preset_str() -> String {
    "modern_standard_arabic".to_string()
}

impl Project {
    pub fn derive_media_filename(media_path: Option<&str>) -> Option<String> {
        media_path.and_then(|p| {
            Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        })
    }

    pub fn normalize_duration(dur: Option<f64>) -> Option<f64> {
        dur.map(|v| if v.is_finite() && v >= 0.0 { v } else { 0.0 })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub work_id: Option<String>,
    pub media_path: Option<String>,
    pub media_filename: Option<String>,
    pub media_duration_sec: Option<f64>,
    pub source_dir: Option<String>,
    pub original_filename: Option<String>,
    pub source_lang: String,
    pub target_lang: String,
    pub style_preset: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub cue_count: usize,
    pub translated_count: usize,
    #[serde(default)]
    pub cues: Vec<SubtitleCue>,
    #[serde(default)]
    pub glossary: Vec<GlossaryEntry>,
}

// ============================================================================
// Phase 2 Shared Contracts: Delta IPC, Sidecar Diagnostics, Hardware Probe,
// Connection Test Diagnostics, and Support Bundle Report
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CueDeltaPatch {
    pub cue_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translated_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_status: Option<CueReviewStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_classification: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classified_speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_gender: Option<GenderLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressee_gender: Option<GenderLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_confidence: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_source: Option<LabelSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CueDeltaEvent {
    pub project_id: String,
    pub seq: u64,
    pub source: String,
    pub patches: Vec<CueDeltaPatch>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BinarySource {
    Sidecar,
    ManagedAppData,
    SystemPath,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BinaryResolutionInfo {
    pub name: String,
    pub available: bool,
    pub source: BinarySource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256_verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_hint_en: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_hint_ar: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_mb: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecommendedSetupMode {
    LocalGpu,
    CloudByok,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HardwareProfile {
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub gpus: Vec<GpuInfo>,
    pub ollama_reachable: bool,
    pub lmstudio_reachable: bool,
    pub lmstudio_auth_required: bool,
    pub recommended_mode: RecommendedSetupMode,
    pub recommendation_reason_en: String,
    pub recommendation_reason_ar: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionDiagnosticCode {
    Ok,
    InvalidApiKey,
    RateLimitedOrQuota,
    NetworkTimeout,
    LocalServerOffline,
    UnknownError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionTestResult {
    pub connected: bool,
    pub diagnostic_code: ConnectionDiagnosticCode,
    pub message_en: String,
    pub message_ar: String,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub auth_required: bool,
    #[serde(default)]
    pub available_models: Vec<String>,
    #[serde(default)]
    pub model_details: Vec<serde_json::Value>,
    #[serde(default)]
    pub models_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupportBundleReport {
    pub bundle_path: String,
    pub filename: String,
    pub size_bytes: u64,
    pub log_entries_included: usize,
    pub redactions_applied: usize,
    pub created_at_unix: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TagGuardianReport {
    pub original_tag_count: usize,
    pub restored_tag_count: usize,
    pub repaired_tag_count: usize,
    pub missing_tags_repaired: usize,
    pub unclosed_braces_repaired: usize,
    pub is_lossless: bool,
    #[serde(default)]
    pub is_vector_drawing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CharacterCard {
    pub id: String,
    pub bible_id: String,
    pub name: String,
    #[serde(default)]
    pub arabic_name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default = "default_unknown_gender")]
    pub gender: String,
    #[serde(default)]
    pub pronoun_lock: String,
    #[serde(default = "default_casual_register")]
    pub speech_register: String,
    #[serde(default)]
    pub addressing_notes: String,
    #[serde(default)]
    pub relationship_notes: String,
    #[serde(default = "default_true_flag")]
    pub is_locked: bool,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
}

fn default_unknown_gender() -> String {
    "unknown".to_string()
}

fn default_casual_register() -> String {
    "casual".to_string()
}

fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SeriesBible {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub arabic_title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub world_notes: String,
    #[serde(default = "default_casual_register")]
    pub default_formality: String,
    #[serde(default)]
    pub characters: Vec<CharacterCard>,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SeriesTmEntry {
    pub bible_id: String,
    pub source_hash: String,
    pub source_text: String,
    pub translated_text: String,
    #[serde(default)]
    pub episode_id: String,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QcIssueCategory {
    Cps,
    Cpl,
    TimingOverlap,
    NegativeDuration,
    AssTag,
    ArabicRtlBidi,
    ArabicDiacritics,
    LineBalance,
    Glossary,
    GenderMismatch,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QcIssue {
    pub cue_id: i64,
    pub category: QcIssueCategory,
    pub severity: QASeverity,
    pub code: String,
    pub message: String,
    pub auto_fixable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_fix: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct QcAutoFixSummary {
    pub project_id: String,
    pub scanned_cues: usize,
    pub fixed_cues: usize,
    pub total_fixes: usize,
    pub bidi_fixes: usize,
    pub punctuation_fixes: usize,
    pub line_wrap_fixes: usize,
    pub timing_fixes: usize,
    pub tag_repairs: usize,
    pub skipped_locked_cues: usize,
    pub remaining_issues: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonQueueStatus {
    pub job: crate::batch_models::BatchJob,
    #[serde(default)]
    pub series_bible_id: Option<String>,
    #[serde(default)]
    pub tm_entries_propagated: usize,
    #[serde(default)]
    pub active_episode_id: Option<String>,
    #[serde(default)]
    pub progress_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportFromWorkRequest {
    pub work_id: String,
    #[serde(default)]
    pub target_bible_id: Option<String>,
    #[serde(default)]
    pub bind_project_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportFromWorkSummary {
    pub bible: SeriesBible,
    pub created_bible: bool,
    pub characters_imported: usize,
    pub characters_updated: usize,
    pub characters_preserved: usize,
    #[serde(default)]
    pub bound_project_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaveformPeaksRequest {
    pub media_path: String,
    #[serde(default)]
    pub peaks_per_second: Option<u32>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaveformPeaksResponse {
    pub media_path: String,
    pub duration_ms: u64,
    pub sample_rate_hz: u32,
    pub peaks_per_second: u32,
    pub peaks: Vec<u8>,
    pub cached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveAssPreviewResponse {
    pub project_id: String,
    pub format: String,
    pub ass_content: String,
    pub cue_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CueTimingPatchRequest {
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default = "default_true_flag")]
    pub prevent_overlap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperModelInfo {
    pub id: String,
    pub display_name: String,
    pub filename: String,
    pub size_mb: u64,
    pub min_vram_gb: f64,
    pub sha256: String,
    pub download_url: String,
    pub installed: bool,
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperStatusResponse {
    pub binary_installed: bool,
    pub binary_path: Option<String>,
    pub binary_source: Option<String>,
    pub binary_sha256_verified: Option<bool>,
    pub gpu_supported: bool,
    pub gpu_name: Option<String>,
    pub gpu_vram_gb: Option<f64>,
    pub models: Vec<WhisperModelInfo>,
    pub whisper_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperDownloadRequest {
    pub target: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperDownloadResponse {
    pub target: String,
    pub model_id: Option<String>,
    pub installed_path: String,
    pub sha256: String,
    pub bytes_downloaded: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperTranscribeRequest {
    pub project_id: String,
    pub media_path: String,
    pub model_id: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub use_gpu: Option<bool>,
    #[serde(default)]
    pub replace_existing: bool,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub word_timestamps: bool,
    #[serde(default)]
    pub vocal_isolation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperTranscribeResponse {
    pub project_id: String,
    pub cue_count: usize,
    pub used_gpu: bool,
    pub gpu_fallback_to_cpu: bool,
    pub fallback_reason: Option<String>,
    pub duration_ms: u64,
}

fn default_max_snap_ms() -> i64 {
    180
}

fn default_lead_out_ms() -> i64 {
    40
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneDetectRequest {
    pub media_path: String,
    #[serde(default)]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneDetectResponse {
    pub media_path: String,
    pub threshold: f64,
    pub cuts_ms: Vec<i64>,
    pub cached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapToScenesRequest {
    pub project_id: String,
    pub cuts_ms: Vec<i64>,
    #[serde(default = "default_max_snap_ms")]
    pub max_snap_ms: i64,
    #[serde(default)]
    pub lead_in_ms: i64,
    #[serde(default = "default_lead_out_ms")]
    pub lead_out_ms: i64,
    #[serde(default = "default_true_flag")]
    pub respect_locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapToScenesResponse {
    pub status: String,
    pub snapped_cues: usize,
    pub cues: Vec<SubtitleCue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SubnovaPackCounts {
    pub characters: usize,
    pub glossary_entries: usize,
    pub series_tm_entries: usize,
    pub has_work_metadata: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubnovaPackManifest {
    pub schema_version: u32,
    pub app_version: String,
    pub created_at: f64,
    pub sha256: String,
    pub counts: SubnovaPackCounts,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SubnovaPackBundle {
    #[serde(default)]
    pub series_bible: Option<SeriesBible>,
    #[serde(default)]
    pub glossary: Vec<GlossaryEntry>,
    #[serde(default)]
    pub series_tm: Vec<SeriesTmEntry>,
    #[serde(default)]
    pub work_metadata: Option<crate::work_models::WorkArchiveItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SubnovaPackImportSummary {
    pub bible_id: Option<String>,
    pub bible_title: Option<String>,
    pub characters_imported: usize,
    pub glossary_imported: usize,
    pub series_tm_imported: usize,
    pub work_imported: bool,
    pub bound_project_id: Option<String>,
}

fn default_max_offset_ms() -> i64 {
    15_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioAutoSyncRequest {
    pub project_id: String,
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default = "default_max_offset_ms_opt")]
    pub max_offset_ms: Option<i64>,
    #[serde(default = "default_true_flag")]
    pub allow_drift: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub task_id: Option<String>,
}

fn default_max_offset_ms_opt() -> Option<i64> {
    Some(default_max_offset_ms())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioAutoSyncResponse {
    pub offset_ms: i64,
    pub drift_scale: f64,
    pub confidence: f64,
    pub applied: bool,
    pub updated_cues: usize,
    #[serde(default)]
    pub cues: Vec<SubtitleCue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuEncoderCapabilities {
    pub available: Vec<String>,
    pub recommended: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleFetchSearchRequest {
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubtitleFetchCandidate {
    pub file_id: String,
    pub title: String,
    pub language: String,
    pub format: String,
    pub matched_by_hash: bool,
    pub download_count: u64,
    #[serde(default)]
    pub fps: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubtitleFetchSearchResponse {
    #[serde(default)]
    pub movie_hash: Option<String>,
    #[serde(default)]
    pub file_size: Option<u64>,
    pub candidates: Vec<SubtitleFetchCandidate>,
    pub api_key_configured: bool,
    pub offline_fallback: bool,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleFetchDownloadRequest {
    #[serde(default)]
    pub project_id: Option<String>,
    pub file_id: String,
    #[serde(default)]
    pub save_dir: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubtitleFetchDownloadResponse {
    #[serde(default)]
    pub saved_path: Option<String>,
    pub imported_cues: usize,
    #[serde(default)]
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FramePreviewRequest {
    pub media_path: String,
    pub timestamp_ms: i64,
    #[serde(default)]
    pub cue_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VisualFrameAttachment {
    pub cue_id: i64,
    pub timestamp_ms: i64,
    pub mime_type: String,
    pub base64_jpeg: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiarizationRequest {
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default)]
    pub max_speakers: Option<usize>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiarizationClusterSummary {
    pub speaker_tag: String,
    pub cue_count: usize,
    pub total_duration_ms: i64,
    pub sample_cue_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationResponse {
    pub project_id: String,
    pub backend: String,
    pub clusters: Vec<DiarizationClusterSummary>,
    pub assigned_cues: usize,
    #[serde(default)]
    pub cues: Vec<SubtitleCue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerMapUpdateRequest {
    pub speaker_map: HashMap<String, String>,
}

fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ReviewModelOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_num_ctx: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_num_batch: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_yield_ms: Option<u64>,
}

pub const REVIEW_CHUNK_SIZE_MIN: usize = 20;
pub const REVIEW_CHUNK_SIZE_MAX: usize = 30;
pub const REVIEW_CHUNK_SIZE_DEFAULT: usize = 25;

fn default_review_chunk_size() -> usize {
    REVIEW_CHUNK_SIZE_DEFAULT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecondPassReviewConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_review_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub flagged_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_override: Option<ReviewModelOverride>,
}

impl Default for SecondPassReviewConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            chunk_size: REVIEW_CHUNK_SIZE_DEFAULT,
            flagged_only: false,
            model_override: None,
        }
    }
}

impl SecondPassReviewConfig {
    pub fn clamped_chunk_size(&self) -> usize {
        self.chunk_size
            .clamp(REVIEW_CHUNK_SIZE_MIN, REVIEW_CHUNK_SIZE_MAX)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReviewPatchDiff {
    pub cue_id: i64,
    pub source_text: String,
    pub before: String,
    pub after: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SecondPassReviewSummary {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub chunks_total: usize,
    #[serde(default)]
    pub chunks_completed: usize,
    #[serde(default)]
    pub reviewed_cues: usize,
    #[serde(default)]
    pub patched_cues: usize,
    #[serde(default)]
    pub rejected_patches: usize,
    #[serde(default)]
    pub skipped_protected_cues: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub diffs: Vec<ReviewPatchDiff>,
}

pub const PREPASS_CONFIDENCE_THRESHOLD_DEFAULT: f32 = 0.65;

fn default_prepass_confidence_threshold() -> f32 {
    PREPASS_CONFIDENCE_THRESHOLD_DEFAULT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpeakerPrepassConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub overwrite_existing: bool,
    #[serde(default = "default_prepass_confidence_threshold")]
    pub confidence_threshold: f32,
    #[serde(default)]
    pub pause_on_low_confidence: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_size: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_override: Option<SpeakerClassifyModelOverride>,
}

impl Default for SpeakerPrepassConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            overwrite_existing: false,
            confidence_threshold: PREPASS_CONFIDENCE_THRESHOLD_DEFAULT,
            pause_on_low_confidence: false,
            chunk_size: None,
            model_override: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SpeakerPrepassSummary {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub total_chunks: usize,
    #[serde(default)]
    pub eligible_cues: usize,
    #[serde(default)]
    pub classified_cues: usize,
    #[serde(default)]
    pub low_confidence_cues: usize,
    #[serde(default)]
    pub low_confidence_cue_ids: Vec<i64>,
    #[serde(default)]
    pub skipped_manual_cues: usize,
    #[serde(default)]
    pub skipped_protected_cues: usize,
    #[serde(default = "default_prepass_confidence_threshold")]
    pub confidence_threshold: f32,
    #[serde(default)]
    pub paused_for_review: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SpeakerClassifyModelOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_num_ctx: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_num_batch: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_yield_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerClassifyStartRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_size: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_threshold: Option<f32>,
    #[serde(default)]
    pub overwrite_existing: bool,
    #[serde(default)]
    pub overwrite_manual: bool,
    #[serde(default = "default_true_flag")]
    pub skip_songs: bool,
    #[serde(default = "default_true_flag")]
    pub skip_signs: bool,
    #[serde(default)]
    pub skip_reviewed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_ids: Option<Vec<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_override: Option<SpeakerClassifyModelOverride>,
}

impl Default for SpeakerClassifyStartRequest {
    fn default() -> Self {
        Self {
            task_id: None,
            chunk_size: None,
            confidence_threshold: None,
            overwrite_existing: false,
            overwrite_manual: false,
            skip_songs: true,
            skip_signs: true,
            skip_reviewed: false,
            cue_ids: None,
            model_override: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerClassifyStartResponse {
    pub project_id: String,
    pub task_id: String,
    pub status: String,
    pub total_cues: usize,
    pub eligible_cues: usize,
    pub total_chunks: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpeakerClassifyCancelRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerClassifyProgressEvent {
    pub project_id: String,
    pub task_id: String,
    pub status: String,
    pub completed_chunks: usize,
    pub total_chunks: usize,
    pub classified_cues: usize,
    pub eligible_cues: usize,
    pub skipped_locked: usize,
    pub progress: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CueLabelPatchItem {
    pub cue_id: i64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_some"
    )]
    pub classified_speaker: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_some"
    )]
    pub speaker_gender: Option<Option<GenderLabel>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_some"
    )]
    pub addressee: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_some"
    )]
    pub addressee_gender: Option<Option<GenderLabel>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_some"
    )]
    pub label_confidence: Option<Option<f32>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_some"
    )]
    pub label_source: Option<Option<LabelSource>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BulkCueLabelsPatchRequest {
    pub patches: Vec<CueLabelPatchItem>,
    #[serde(default)]
    pub mark_manual: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClearCueLabelsRequest {
    #[serde(default)]
    pub ai_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_ids: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CueLabelUpdateResult {
    pub project_id: String,
    pub updated_count: usize,
    pub skipped_locked_ids: Vec<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_pass_review_config_defaults_off_and_deserializes_legacy_json() {
        let def = SecondPassReviewConfig::default();
        assert!(!def.enabled);
        assert!(!def.flagged_only);
        assert_eq!(def.chunk_size, REVIEW_CHUNK_SIZE_DEFAULT);
        assert!(def.model_override.is_none());

        let legacy: SecondPassReviewConfig =
            serde_json::from_str(r#"{"enabled":true,"chunk_size":22}"#).expect("legacy json");
        assert!(legacy.enabled);
        assert!(!legacy.flagged_only);
        assert_eq!(legacy.chunk_size, 22);

        let flagged: SecondPassReviewConfig =
            serde_json::from_str(r#"{"enabled":true,"flagged_only":true}"#).expect("flagged json");
        assert!(flagged.enabled);
        assert!(flagged.flagged_only);
    }
}
