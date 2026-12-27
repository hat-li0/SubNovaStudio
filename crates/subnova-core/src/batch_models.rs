use crate::models::{now_unix_secs, TranslationConfig};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatchFileType {
    #[default]
    Video,
    Subtitle,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatchEpisodeStatus {
    #[default]
    Pending,
    Extracting,
    Translating,
    Muxing,
    Completed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatchJobStatus {
    #[default]
    Idle,
    Running,
    Paused,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatchOutputMode {
    SubtitleOnly,
    SoftMux,
    #[default]
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatchSubFormat {
    #[default]
    Ass,
    Srt,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedTrackInfo {
    pub index: i64,
    pub codec_name: String,
    #[serde(default = "default_und")]
    pub language: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub is_default: bool,
}

fn default_und() -> Option<String> {
    Some("und".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedFileItem {
    pub file_path: String,
    pub filename: String,
    pub file_type: BatchFileType,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub duration_sec: f64,
    #[serde(default)]
    pub matched_sub_path: Option<String>,
    #[serde(default)]
    pub tracks: Vec<ScannedTrackInfo>,
    #[serde(default)]
    pub suggested_stream_index: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchScanResult {
    pub folder_path: String,
    pub folder_name: String,
    #[serde(default)]
    pub items: Vec<ScannedFileItem>,
    #[serde(default)]
    pub total_videos: usize,
    #[serde(default)]
    pub total_subtitles: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct BatchEpisodeQaSummary {
    pub total_warnings: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
    #[serde(default)]
    pub auto_fix_applied: bool,
    #[serde(default)]
    pub auto_fixes_count: usize,
    #[serde(default)]
    pub top_issues: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchEpisode {
    pub id: String,
    pub batch_id: String,
    pub file_path: String,
    pub filename: String,
    #[serde(default)]
    pub file_type: BatchFileType,
    #[serde(default)]
    pub order_index: usize,
    #[serde(default = "default_true")]
    pub selected: bool,
    #[serde(default)]
    pub stream_index: i64,
    #[serde(default = "default_codec")]
    pub codec_name: String,
    #[serde(default)]
    pub matched_sub_path: Option<String>,
    #[serde(default)]
    pub status: BatchEpisodeStatus,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub total_cues: usize,
    #[serde(default)]
    pub completed_cues: usize,
    #[serde(default)]
    pub failed_cues: usize,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub output_path: Option<String>,
    #[serde(default)]
    pub output_sub_path: Option<String>,
    #[serde(default)]
    pub output_video_path: Option<String>,
    #[serde(default)]
    pub custom_output_name: Option<String>,
    #[serde(default)]
    pub qa_summary: Option<BatchEpisodeQaSummary>,
}

fn default_true() -> bool {
    true
}
fn default_codec() -> String {
    "subrip".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchJob {
    pub id: String,
    pub folder_path: String,
    pub name: String,
    #[serde(default)]
    pub status: BatchJobStatus,
    pub config: TranslationConfig,
    #[serde(default)]
    pub output_mode: BatchOutputMode,
    #[serde(default)]
    pub sub_format: BatchSubFormat,
    #[serde(default = "default_true")]
    pub continue_on_error: bool,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default = "default_suffix")]
    pub output_suffix: String,
    #[serde(default)]
    pub glossary_project_id: Option<String>,
    #[serde(default)]
    pub work_id: Option<String>,
    #[serde(default)]
    pub series_bible_id: Option<String>,
    #[serde(default = "default_true")]
    pub preserve_source_style: bool,
    #[serde(default = "default_true")]
    pub bidi_rlm_anchor: bool,
    #[serde(default = "default_true")]
    pub run_qa_gate: bool,
    #[serde(default)]
    pub auto_fix_before_export: bool,
    #[serde(default)]
    pub pause_export_on_errors: bool,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
    #[serde(default)]
    pub current_episode_index: usize,
    #[serde(default)]
    pub total_episodes: usize,
    #[serde(default)]
    pub completed_episodes: usize,
    #[serde(default)]
    pub failed_episodes: usize,
    #[serde(default)]
    pub episodes: Vec<BatchEpisode>,
}

fn default_suffix() -> String {
    ".ara".to_string()
}
