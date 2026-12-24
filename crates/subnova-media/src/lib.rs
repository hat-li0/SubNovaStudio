#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod audio_sync;
pub mod binary;
pub mod diarization;
pub mod extractor;
pub mod ffprobe;
pub mod folder_scanner;
pub mod font_subsetter;
pub mod frame_extract;
pub mod muxer;
pub mod process;
pub mod scene_detect;
pub mod waveform_peaks;
pub mod whisper;
pub mod whisper_catalog;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("Media binary not found: {0}")]
    BinaryNotFound(String),
    #[error("Bitmap subtitle codec is not supported for text extraction: {0}")]
    BitmapSubtitleUnsupported(String),
    #[error("Invalid media input: {0}")]
    InvalidInput(String),
    #[error("Media task was cancelled")]
    Cancelled,
    #[error("Media process timed out after {0}s")]
    Timeout(u64),
    #[error("Media process failed: {0}")]
    ProcessFailed(String),
    #[error("Failed to parse media metadata: {0}")]
    ParseError(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type MediaResult<T> = Result<T, MediaError>;
