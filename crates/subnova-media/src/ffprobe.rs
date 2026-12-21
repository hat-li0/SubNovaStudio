use crate::binary::{find_binary, is_bitmap_codec};
use crate::process::{apply_no_window, kill_process_tree, ProcessJobGuard};
use crate::{MediaError, MediaResult};
use lru::LruCache;
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use subnova_core::{MediaTrack, TrackType};
use tokio_util::sync::CancellationToken;

pub type CacheKey = (PathBuf, u128, u64);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FfprobeResult {
    pub media_path: String,
    pub duration: f64,
    pub format_name: String,
    pub tracks: Vec<MediaTrack>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawFfprobeOutput {
    #[serde(default)]
    format: Option<RawFormat>,
    #[serde(default)]
    streams: Vec<RawStream>,
}

#[derive(Debug, Deserialize)]
struct RawFormat {
    #[serde(default)]
    duration: Option<String>,
    #[serde(default)]
    format_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawStream {
    index: Option<i64>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    codec_long_name: Option<String>,
    channels: Option<i64>,
    sample_rate: Option<String>,
    #[serde(default)]
    disposition: Option<RawDisposition>,
    #[serde(default)]
    tags: Option<std::collections::HashMap<String, String>>,
}

#[derive(Debug, Deserialize)]
struct RawDisposition {
    #[serde(default)]
    default: i64,
    #[serde(default)]
    forced: i64,
}

#[derive(Clone)]
pub struct FfprobeInspector {
    cache: Arc<Mutex<LruCache<CacheKey, FfprobeResult>>>,
}

impl Default for FfprobeInspector {
    fn default() -> Self {
        Self::new()
    }
}

impl FfprobeInspector {
    pub fn new() -> Self {
        let cap = NonZeroUsize::MIN.saturating_add(63);
        Self {
            cache: Arc::new(Mutex::new(LruCache::new(cap))),
        }
    }

    pub fn build_ffprobe_args(media_path: &Path) -> Vec<String> {
        vec![
            "-v".to_string(),
            "error".to_string(),
            "-probesize".to_string(),
            "5000000".to_string(),
            "-analyzeduration".to_string(),
            "2000000".to_string(),
            "-print_format".to_string(),
            "json".to_string(),
            "-show_entries".to_string(),
            "format=duration,format_name:stream=index,codec_type,codec_name,codec_long_name,channels,sample_rate:stream_disposition=default,forced:stream_tags".to_string(),
            "-i".to_string(),
            media_path.to_string_lossy().to_string(),
        ]
    }

    pub fn parse_ffprobe_json(media_path: &str, raw_json: &str) -> FfprobeResult {
        let parsed: RawFfprobeOutput = match serde_json::from_str(raw_json) {
            Ok(v) => v,
            Err(e) => {
                return FfprobeResult {
                    media_path: media_path.to_string(),
                    duration: 0.0,
                    format_name: String::new(),
                    tracks: Vec::new(),
                    error: Some(format!("Invalid ffprobe JSON: {e}")),
                };
            }
        };

        let duration = parsed
            .format
            .as_ref()
            .and_then(|f| f.duration.as_deref())
            .and_then(|d| d.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);

        let format_name = parsed
            .format
            .as_ref()
            .and_then(|f| f.format_name.clone())
            .unwrap_or_default();

        let mut tracks = Vec::new();
        for s in parsed.streams {
            let Some(index) = s.index else {
                continue;
            };
            let track_type = match s.codec_type.as_deref() {
                Some("subtitle") => TrackType::Subtitle,
                Some("audio") => TrackType::Audio,
                Some("video") => TrackType::Video,
                _ => continue,
            };
            let codec_name = s.codec_name.unwrap_or_else(|| "unknown".to_string());
            let is_bitmap = track_type == TrackType::Subtitle && is_bitmap_codec(&codec_name);

            let language = s
                .tags
                .as_ref()
                .and_then(|t| {
                    t.get("language")
                        .or_else(|| t.get("LANGUAGE"))
                        .cloned()
                })
                .or_else(|| Some("und".to_string()));
            let title = s
                .tags
                .as_ref()
                .and_then(|t| t.get("title").or_else(|| t.get("TITLE")).cloned())
                .or_else(|| Some(String::new()));

            let sample_rate = s
                .sample_rate
                .as_deref()
                .and_then(|sr| sr.parse::<i64>().ok());

            tracks.push(MediaTrack {
                index,
                track_type,
                codec_name,
                codec_long_name: s.codec_long_name.or_else(|| Some(String::new())),
                language,
                title,
                is_default: s.disposition.as_ref().map(|d| d.default != 0).unwrap_or(false),
                is_forced: s.disposition.as_ref().map(|d| d.forced != 0).unwrap_or(false),
                channels: s.channels,
                sample_rate,
                is_bitmap,
            });
        }

        FfprobeResult {
            media_path: media_path.to_string(),
            duration,
            format_name,
            tracks,
            error: None,
        }
    }

    async fn cache_key(media_path: &Path) -> Option<CacheKey> {
        let resolved = tokio::fs::canonicalize(media_path)
            .await
            .unwrap_or_else(|_| media_path.to_path_buf());
        let meta = tokio::fs::metadata(media_path).await.ok()?;
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Some((resolved, mtime_ns, meta.len()))
    }

    pub async fn inspect(
        &self,
        media_path: &Path,
        cancel: Option<CancellationToken>,
    ) -> MediaResult<FfprobeResult> {
        if cancel.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
            return Err(MediaError::Cancelled);
        }
        let is_file = tokio::fs::metadata(media_path)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false);
        if !is_file {
            return Err(MediaError::InvalidInput(format!(
                "Media file not found: {}",
                media_path.display()
            )));
        }

        let key = Self::cache_key(media_path).await;
        if let Some(ref k) = key {
            if let Ok(mut guard) = self.cache.lock() {
                if let Some(cached) = guard.get(k) {
                    return Ok(cached.clone());
                }
            }
        }

        let ffprobe_bin = find_binary("ffprobe");
        let args = Self::build_ffprobe_args(media_path);
        let mut cmd = tokio::process::Command::new(&ffprobe_bin);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        apply_no_window(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                MediaError::BinaryNotFound("ffprobe".to_string())
            } else {
                MediaError::Io(e)
            }
        })?;
        let _job_guard = ProcessJobGuard::attach(&child);

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let read_fut = async {
            use tokio::io::AsyncReadExt;
            let read_out = async {
                let mut buf = Vec::new();
                if let Some(mut so) = stdout_pipe {
                    let _ = so.read_to_end(&mut buf).await;
                }
                buf
            };
            let read_err = async {
                let mut buf = Vec::new();
                if let Some(mut se) = stderr_pipe {
                    let _ = se.read_to_end(&mut buf).await;
                }
                buf
            };
            let (out_bytes, err_bytes) = tokio::join!(read_out, read_err);
            let status = child.wait().await;
            (status, out_bytes, err_bytes)
        };

        let (status, out_bytes, err_bytes) = tokio::select! {
            _ = async {
                if let Some(ref tok) = cancel {
                    tok.cancelled().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                kill_process_tree(&mut child).await;
                return Err(MediaError::Cancelled);
            }
            res = tokio::time::timeout(Duration::from_secs(20), read_fut) => {
                match res {
                    Ok(v) => v,
                    Err(_) => {
                        kill_process_tree(&mut child).await;
                        return Err(MediaError::Timeout(20));
                    }
                }
            }
        };

        let status = status.map_err(MediaError::Io)?;
        if !status.success() {
            let err_text = String::from_utf8_lossy(&err_bytes).trim().to_string();
            return Err(MediaError::ProcessFailed(if err_text.is_empty() {
                format!("ffprobe exited with status {status}")
            } else {
                err_text
            }));
        }

        let raw_json = String::from_utf8_lossy(&out_bytes);
        let result = Self::parse_ffprobe_json(&media_path.to_string_lossy(), &raw_json);
        if result.error.is_none() {
            if let Some(k) = key {
                if let Ok(mut guard) = self.cache.lock() {
                    guard.put(k, result.clone());
                }
            }
        }
        Ok(result)
    }
}
