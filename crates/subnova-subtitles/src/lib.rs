#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod ass;
pub mod factory;
pub mod formatting;
pub mod karaoke_ass;
pub mod live_preview;
pub mod qa_linter;
pub mod sbv;
pub mod srt;
pub mod sub;
pub mod sync_engine;
pub mod tag_guardian;
pub mod vtt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SubtitleError {
    #[error("Unsupported subtitle format: {0}")]
    UnsupportedFormat(String),
    #[error("Failed to parse subtitle file: {0}")]
    ParseError(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleFormat {
    Ass,
    Srt,
    Vtt,
    Sbv,
    Sub,
}

impl SubtitleFormat {
    pub fn from_ext(ext: &str) -> Option<Self> {
        match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
            "ass" | "ssa" => Some(Self::Ass),
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "sbv" => Some(Self::Sbv),
            "sub" => Some(Self::Sub),
            _ => None,
        }
    }

    pub fn ext(&self) -> &'static str {
        match self {
            Self::Ass => "ass",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Sbv => "sbv",
            Self::Sub => "sub",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportMode {
    #[default]
    Translated,
    Source,
    Bilingual,
}

impl ExportMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "source" | "original" => Self::Source,
            "bilingual" | "dual" => Self::Bilingual,
            _ => Self::Translated,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SerializeOptions {
    pub mode: ExportMode,
    pub font_name: String,
    pub font_size: u32,
    pub preserve_source_style: bool,
    pub raw_ass_header: Option<String>,
    pub bidi_rlm_anchor: bool,
    pub remap_latin_fonts: bool,
    pub fps: f64,
    pub target_lang: Option<String>,
}

impl SerializeOptions {
    pub fn effective_target_lang(&self) -> &str {
        self.target_lang.as_deref().unwrap_or("ar")
    }

    pub fn should_anchor_bidi(&self) -> bool {
        self.bidi_rlm_anchor
            && subnova_core::languages::is_rtl_language(self.effective_target_lang())
    }

    pub fn should_apply_arabic_processing(&self) -> bool {
        subnova_core::languages::is_arabic_language(self.effective_target_lang())
    }
}

impl Default for SerializeOptions {
    fn default() -> Self {
        Self {
            mode: ExportMode::Translated,
            font_name: "Cairo".to_string(),
            font_size: 54,
            preserve_source_style: true,
            raw_ass_header: None,
            bidi_rlm_anchor: true,
            remap_latin_fonts: true,
            fps: 23.976,
            target_lang: None,
        }
    }
}

pub use factory::{decode_subtitle_bytes, detect_format, parse_subtitles, serialize_subtitles, ParsedSubtitles};
