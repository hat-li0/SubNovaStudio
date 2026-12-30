use crate::error::ApiError;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Multipart, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use subnova_core::languages::{
    canonical_lang_id_opt, detect_language_from_samples, is_arabic_language, is_auto_language,
    is_rtl_language, resolve_language, resolve_non_self_target_lang,
};
use subnova_core::{
    build_muxed_video_filename, get_clean_stem, is_allowed_media_extension,
    is_allowed_upload_extension, is_dir_writable, is_internal_project_dir, now_unix_secs,
    resolve_destination_info, resolve_unique_output_path, sanitize_upload_filename, GlossaryEntry,
    MediaWorkType, TranslationConfig,
};
use subnova_media::extractor::{extract_subtitle_track, extract_waveform_audio};
use subnova_media::font_subsetter::prepare_font_attachments;
use subnova_media::muxer::{hard_burn_with_encoder, probe_gpu_encoders, soft_mux_with_fonts};
use subnova_media::MediaError;
use subnova_subtitles::{
    decode_subtitle_bytes, parse_subtitles, serialize_subtitles, ExportMode, SerializeOptions,
    SubtitleFormat,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024 * 1024; // 10 GiB

#[derive(Debug, Deserialize)]
pub struct StreamQuery {
    pub path: Option<String>,
    pub file_path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CancelTaskRequest {
    pub task_id: String,
}

#[derive(Debug, Deserialize)]
pub struct CancelMuxRequest {
    pub project_id: String,
}

#[derive(Debug, Deserialize)]
pub struct InspectMediaRequest {
    pub media_path: String,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ExtractTrackRequest {
    pub project_id: String,
    pub media_path: String,
    pub stream_index: i64,
    #[serde(default = "default_subrip")]
    pub codec_name: String,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
}

fn default_subrip() -> String {
    "subrip".to_string()
}

#[derive(Debug, Deserialize)]
pub struct ExtractWaveformRequest {
    pub media_path: String,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MuxVideoRequest {
    pub project_id: String,
    pub video_path: String,
    #[serde(default = "default_soft")]
    pub mux_type: String,
    #[serde(default = "default_mkv")]
    pub target_format: String,
    #[serde(default = "default_ara")]
    pub language: String,
    #[serde(default = "default_track_title")]
    pub track_title: String,
    #[serde(default)]
    pub destination_dir: Option<String>,
    #[serde(default)]
    pub custom_filename: Option<String>,
    #[serde(default)]
    pub exact_output_path: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default = "default_mux_font")]
    pub font_name: String,
    #[serde(default = "default_mux_font_size")]
    pub font_size: u32,
    #[serde(default = "default_true")]
    pub preserve_source_style: bool,
    #[serde(default)]
    pub gpu_encoder: Option<String>,
    #[serde(default)]
    pub embed_subset_fonts: bool,
    #[serde(default)]
    pub bidi_rlm_anchor: Option<bool>,
}

fn default_mux_font() -> String {
    "Cairo".to_string()
}
fn default_mux_font_size() -> u32 {
    54
}
fn default_true() -> bool {
    true
}

fn default_soft() -> String {
    "soft".to_string()
}
fn default_mkv() -> String {
    "mkv".to_string()
}
fn default_ara() -> String {
    "ara".to_string()
}
fn default_track_title() -> String {
    "SubNova Arabic".to_string()
}

#[derive(Debug, Deserialize)]
pub struct BrowseFolderRequest {
    #[serde(default)]
    pub initial_dir: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveFileDialogRequest {
    #[serde(default)]
    pub initial_dir: Option<String>,
    #[serde(default = "default_save_filename")]
    pub default_filename: String,
    #[serde(default = "default_save_ext")]
    pub default_ext: String,
}

fn default_save_filename() -> String {
    "subtitles.ara.ass".to_string()
}
fn default_save_ext() -> String {
    ".ass".to_string()
}

#[derive(Debug, Deserialize)]
pub struct OpenInExplorerRequest {
    pub target_path: String,
}

#[derive(Debug, Deserialize)]
pub struct MediaRecognizeRequest {
    pub filename: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub dialogue_lines: Option<Vec<String>>,
    #[serde(default)]
    pub config: Option<TranslationConfig>,
    #[serde(default)]
    pub task_id: Option<String>,
}

fn map_media_error(err: MediaError) -> ApiError {
    match err {
        MediaError::Cancelled => ApiError::cancelled("Task cancelled"),
        MediaError::BitmapSubtitleUnsupported(c) => {
            ApiError::bad_request(format!("Bitmap subtitle codec is not supported: {c}"))
        }
        MediaError::InvalidInput(m) => ApiError::bad_request(m),
        MediaError::BinaryNotFound(b) => {
            ApiError::internal(format!("Required binary not found on PATH: {b}"))
        }
        MediaError::Timeout(s) => ApiError::internal(format!("Media operation timed out ({s}s)")),
        MediaError::ProcessFailed(m) | MediaError::ParseError(m) => ApiError::internal(m),
        MediaError::Io(e) => ApiError::internal(e.to_string()),
    }
}

fn content_type_for_media(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mkv") => "video/x-matroska",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("avi") => "video/x-msvideo",
        Some("ts") => "video/mp2t",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("m4a") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("flac") => "audio/flac",
        _ => "application/octet-stream",
    }
}

fn parse_byte_range(range_header: &str, file_size: u64) -> Option<(u64, u64)> {
    let spec = range_header.trim().strip_prefix("bytes=")?;
    let first_range = spec.split(',').next()?.trim();
    let (start_str, end_str) = first_range.split_once('-')?;

    if file_size == 0 {
        return None;
    }

    if start_str.is_empty() {
        let suffix_len: u64 = end_str.trim().parse().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let start = file_size.saturating_sub(suffix_len);
        return Some((start, file_size - 1));
    }

    let start: u64 = start_str.trim().parse().ok()?;
    if start >= file_size {
        return None;
    }

    let end: u64 = if end_str.trim().is_empty() {
        file_size - 1
    } else {
        let parsed_end: u64 = end_str.trim().parse().ok()?;
        parsed_end.min(file_size - 1)
    };

    if end < start {
        return None;
    }

    Some((start, end))
}

pub async fn stream_media(
    State(state): State<AppState>,
    Query(query): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let raw_path = query
        .path
        .or(query.file_path)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad_request("Missing 'path' or 'file_path' query parameter"))?;

    let candidate = PathBuf::from(&raw_path);
    let resolved = if candidate.is_file() {
        candidate
    } else {
        state.config.media_dir().join(&raw_path)
    };

    if !is_allowed_media_extension(&resolved) {
        return Err(ApiError::forbidden_detail(
            "unsupported_media_extension",
            None,
            None,
            "Unsupported or disallowed media file extension",
        ));
    }

    if !resolved.is_file() {
        return Err(ApiError::not_found("Media file not found"));
    }

    let meta = tokio::fs::metadata(&resolved).await?;
    let file_size = meta.len();
    let mime = content_type_for_media(&resolved);

    if let Some(range_val) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        let Some((start, end)) = parse_byte_range(range_val, file_size) else {
            let mut resp = Response::new(Body::empty());
            *resp.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            if let Ok(cr) = HeaderValue::from_str(&format!("bytes */{file_size}")) {
                resp.headers_mut().insert(header::CONTENT_RANGE, cr);
            }
            return Ok(resp);
        };

        let len = end - start + 1;
        let mut file = tokio::fs::File::open(&resolved).await?;
        file.seek(SeekFrom::Start(start)).await?;
        let limited = file.take(len);
        let stream = ReaderStream::new(limited);

        let mut resp = Response::new(Body::from_stream(stream));
        *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
        resp.headers_mut()
            .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        resp.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        if let Ok(cl) = HeaderValue::from_str(&len.to_string()) {
            resp.headers_mut().insert(header::CONTENT_LENGTH, cl);
        }
        if let Ok(cr) = HeaderValue::from_str(&format!("bytes {start}-{end}/{file_size}")) {
            resp.headers_mut().insert(header::CONTENT_RANGE, cr);
        }
        return Ok(resp);
    }

    let file = tokio::fs::File::open(&resolved).await?;
    let stream = ReaderStream::new(file);
    let mut resp = Response::new(Body::from_stream(stream));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut()
        .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(cl) = HeaderValue::from_str(&file_size.to_string()) {
        resp.headers_mut().insert(header::CONTENT_LENGTH, cl);
    }
    Ok(resp)
}

pub async fn upload_video(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, ApiError> {
    let media_dir = state.config.media_dir();
    tokio::fs::create_dir_all(&media_dir).await?;

    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("Invalid multipart payload: {e}")))?
    {
        if field.name() != Some("file") {
            continue;
        }

        let original_filename = field
            .file_name()
            .map(sanitize_upload_filename)
            .unwrap_or_else(|| "video.mp4".to_string());

        if !is_allowed_upload_extension(&original_filename) {
            return Err(ApiError::bad_request(format!(
                "Disallowed upload extension for file: {original_filename}"
            )));
        }

        let stored_filename = format!("{}_{}", uuid::Uuid::new_v4(), original_filename);
        let dest_path = media_dir.join(&stored_filename);
        if !dest_path.starts_with(&media_dir) {
            return Err(ApiError::bad_request("Invalid upload destination path"));
        }

        let mut out_file = tokio::fs::File::create(&dest_path).await?;
        let mut total_bytes: u64 = 0;

        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|e| ApiError::bad_request(format!("Failed reading upload stream: {e}")))?
        {
            total_bytes += chunk.len() as u64;
            if total_bytes > MAX_UPLOAD_BYTES {
                drop(out_file);
                let _ = tokio::fs::remove_file(&dest_path).await;
                return Err(ApiError::payload_too_large("Uploaded video exceeds 10 GiB limit"));
            }
            out_file.write_all(&chunk).await?;
        }
        out_file.flush().await?;

        return Ok(Json(serde_json::json!({
            "media_path": dest_path.to_string_lossy(),
            "filename": stored_filename,
            "original_filename": original_filename,
            "size_bytes": total_bytes,
        })));
    }

    Err(ApiError::bad_request("Missing 'file' field"))
}

pub async fn cancel_task(
    State(state): State<AppState>,
    Json(req): Json<CancelTaskRequest>,
) -> Json<serde_json::Value> {
    let cancelled = state.task_registry.cancel(&req.task_id).await;
    Json(serde_json::json!({
        "status": if cancelled { "cancelling" } else { "not_running" },
        "task_id": req.task_id,
    }))
}

pub async fn cancel_mux(
    State(state): State<AppState>,
    Json(req): Json<CancelMuxRequest>,
) -> Json<serde_json::Value> {
    let key = format!("mux:{}", req.project_id);
    let cancelled = state.task_registry.cancel(&key).await;
    Json(serde_json::json!({
        "status": if cancelled { "cancelling" } else { "not_running" },
        "project_id": req.project_id,
    }))
}

pub async fn inspect_media(
    State(state): State<AppState>,
    Json(req): Json<InspectMediaRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let token = if let Some(ref tid) = req.task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let res = state
        .ffprobe
        .inspect(Path::new(req.media_path.trim()), token)
        .await;

    if let Some(ref tid) = req.task_id {
        state.task_registry.remove(tid).await;
    }

    let info = res.map_err(map_media_error)?;
    if let Some(err) = info.error {
        return Err(ApiError::internal(err));
    }

    Ok(Json(serde_json::json!({
        "media_path": info.media_path,
        "duration": info.duration,
        "format_name": info.format_name,
        "tracks": info.tracks,
    })))
}

pub async fn extract_track(
    State(state): State<AppState>,
    Json(req): Json<ExtractTrackRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let project_id = req.project_id.clone();
    let mut proj = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let token = if let Some(ref tid) = req.task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let tmp_dir = state.config.media_dir().join("tmp_extract");
    let res = extract_subtitle_track(
        Path::new(req.media_path.trim()),
        req.stream_index,
        &req.codec_name,
        &tmp_dir,
        token,
        |pct| {
            if let Some(ref tid) = req.task_id {
                state.ws_manager.broadcast(
                    "task_progress",
                    &serde_json::json!({
                        "task_id": tid,
                        "kind": "extract_track",
                        "status": "running",
                        "stage": "extracting",
                        "percent": pct,
                        "project_id": req.project_id,
                        "cancellable": true,
                    }),
                );
            }
        },
    )
    .await;

    if let Some(ref tid) = req.task_id {
        state.task_registry.remove(tid).await;
    }

    let extracted_path = res.map_err(map_media_error)?;
    let bytes = tokio::fs::read(&extracted_path).await?;
    let _ = tokio::fs::remove_file(&extracted_path).await;

    let content = decode_subtitle_bytes(&bytes);
    let fname = extracted_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string());
    let parsed = parse_subtitles(fname.as_deref(), &content)
        .map_err(|e| ApiError::internal(format!("Failed to parse extracted subtitle: {e}")))?;

    let cues_count = parsed.cues.len();
    proj.cues = parsed.cues;
    proj.raw_ass_header = parsed.raw_ass_header;

    let mut detected_id = detect_language_from_samples(proj.cues.iter().map(|c| c.text.as_str()));
    if detected_id.is_none() {
        detected_id = req
            .language
            .as_deref()
            .and_then(resolve_language)
            .map(|s| s.id);
    }
    if detected_id.is_none() {
        if let Ok(inspect) = state.ffprobe.inspect(Path::new(req.media_path.trim()), None).await {
            detected_id = inspect
                .tracks
                .iter()
                .find(|t| t.index == req.stream_index)
                .and_then(|t| t.language.as_deref())
                .and_then(resolve_language)
                .map(|s| s.id);
        }
    }

    let mut detected_source_lang = None;
    let mut auto_adjusted_target_lang = None;
    if let Some(det_id) = detected_id {
        if let Some(spec) = resolve_language(det_id) {
            detected_source_lang = Some(spec.english_name.to_string());
            let should_update = is_auto_language(&proj.source_lang)
                || (canonical_lang_id_opt(&proj.source_lang) == Some("en") && det_id != "en");
            if should_update {
                proj.source_lang = spec.english_name.to_string();
            }
        }
    }
    if let Some(new_target) = resolve_non_self_target_lang(&proj.source_lang, &proj.target_lang) {
        proj.target_lang = new_target.to_string();
        auto_adjusted_target_lang = Some(new_target.to_string());
    }

    proj.updated_at = now_unix_secs();
    let proj_to_save = proj.clone();
    state
        .db
        .run_blocking(move |db| db.save_project(&proj_to_save))
        .await?;

    Ok(Json(serde_json::json!({
        "status": "extracted",
        "cues_count": cues_count,
        "stream_index": req.stream_index,
        "detected_source_lang": detected_source_lang,
        "auto_adjusted_target_lang": auto_adjusted_target_lang,
        "project": proj,
    })))
}

pub async fn extract_waveform(
    State(state): State<AppState>,
    Json(req): Json<ExtractWaveformRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let token = if let Some(ref tid) = req.task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let res = extract_waveform_audio(
        &state.ffprobe,
        Path::new(req.media_path.trim()),
        &state.config.media_dir(),
        token,
        |pct| {
            if let Some(ref tid) = req.task_id {
                state.ws_manager.broadcast(
                    "task_progress",
                    &serde_json::json!({
                        "task_id": tid,
                        "kind": "extract_waveform",
                        "status": "running",
                        "stage": "extracting",
                        "percent": pct,
                        "cancellable": true,
                    }),
                );
            }
        },
    )
    .await;

    if let Some(ref tid) = req.task_id {
        state.task_registry.remove(tid).await;
    }

    let wav = res.map_err(map_media_error)?;
    Ok(Json(serde_json::json!({
        "audio_path": wav.audio_path.to_string_lossy(),
        "filename": wav.filename,
        "cached": wav.cached,
    })))
}

pub async fn mux_video(
    State(state): State<AppState>,
    Json(req): Json<MuxVideoRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let project_id = req.project_id.clone();
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let video_path = PathBuf::from(req.video_path.trim());
    if !video_path.is_file() {
        return Err(ApiError::bad_request("Video file not found"));
    }

    let target_format = match req.target_format.trim().to_ascii_lowercase().as_str() {
        "mp4" => "mp4",
        _ => "mkv",
    };

    let base_name = proj
        .original_filename
        .as_deref()
        .or(proj.media_filename.as_deref())
        .unwrap_or(&proj.name);
    let suggested_filename = build_muxed_video_filename(base_name, target_format);
    let media_dir = state.config.media_dir();

    let final_output_path: PathBuf = if let Some(exact) = req
        .exact_output_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let ep = PathBuf::from(exact);
        let parent = ep
            .parent()
            .ok_or_else(|| ApiError::bad_request("Invalid exact_output_path"))?;
        if !parent.is_dir() || !is_dir_writable(parent) {
            return Err(ApiError::forbidden_detail(
                "permission_denied",
                Some(parent.to_string_lossy().to_string()),
                Some(suggested_filename),
                "Selected output directory is not writable",
            ));
        }
        ep
    } else {
        let dest_dir: PathBuf = if let Some(explicit_dir) = req
            .destination_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let d = PathBuf::from(explicit_dir);
            if is_internal_project_dir(&d, &state.config.base_dir, &state.config.data_dir, &media_dir) {
                return Err(ApiError::forbidden_detail(
                    "permission_denied",
                    Some(d.to_string_lossy().to_string()),
                    Some(suggested_filename),
                    "Cannot save muxed video inside internal application directory",
                ));
            }
            if !d.is_dir() || !is_dir_writable(&d) {
                return Err(ApiError::forbidden_detail(
                    "permission_denied",
                    Some(d.to_string_lossy().to_string()),
                    Some(suggested_filename),
                    "Destination directory is not writable",
                ));
            }
            d
        } else {
            let info = resolve_destination_info(
                proj.source_dir.as_deref(),
                Some(&req.video_path),
                &state.config.base_dir,
                &state.config.data_dir,
                &media_dir,
            );
            if info.needs_folder_selection || info.resolved_dir.is_empty() {
                if !info.resolved_dir.is_empty() && !info.writable {
                    return Err(ApiError::forbidden_detail(
                        "permission_denied",
                        Some(info.resolved_dir),
                        Some(suggested_filename),
                        "Destination folder is not writable; please choose a save location",
                    ));
                }
                return Err(ApiError::conflict_detail(
                    "destination_required",
                    None,
                    Some(suggested_filename),
                    "No external destination folder available; please choose a save location",
                ));
            }
            PathBuf::from(info.resolved_dir)
        };

        let target_filename = match req
            .custom_filename
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(custom) => {
                if custom.contains('.') {
                    sanitize_upload_filename(custom)
                } else {
                    format!("{}.{}", get_clean_stem(custom), target_format)
                }
            }
            None => suggested_filename,
        };

        resolve_unique_output_path(&dest_dir, &target_filename, std::slice::from_ref(&video_path))
    };

    let is_arabic_target = is_arabic_language(&proj.target_lang);
    let is_rtl_target = is_rtl_language(&proj.target_lang);
    let sub_fmt = if req.mux_type.eq_ignore_ascii_case("hard") || target_format == "mkv" {
        SubtitleFormat::Ass
    } else {
        SubtitleFormat::Srt
    };
    let sub_text = serialize_subtitles(
        sub_fmt,
        &proj.cues,
        &SerializeOptions {
            mode: ExportMode::Translated,
            font_name: req.font_name.clone(),
            font_size: req.font_size,
            preserve_source_style: req.preserve_source_style,
            raw_ass_header: proj.raw_ass_header.clone(),
            bidi_rlm_anchor: req.bidi_rlm_anchor.unwrap_or(true) && is_rtl_target,
            remap_latin_fonts: is_arabic_target,
            fps: 23.976,
            target_lang: Some(proj.target_lang.clone()),
        },
    );

    let tmp_sub_dir = media_dir.join("tmp_mux");
    tokio::fs::create_dir_all(&tmp_sub_dir).await?;
    let tmp_sub_path = tmp_sub_dir.join(format!("mux_{}.{}", uuid::Uuid::new_v4(), sub_fmt.ext()));
    tokio::fs::write(&tmp_sub_path, sub_text.as_bytes()).await?;

    let duration_sec = state
        .ffprobe
        .inspect(&video_path, None)
        .await
        .map(|r| r.duration)
        .unwrap_or(0.0);

    let mux_key = format!("mux:{}", req.project_id);
    let mux_token = state.task_registry.register(&mux_key).await;
    let task_token = if let Some(ref tid) = req.task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let combined = tokio_util::sync::CancellationToken::new();
    let comb_a = combined.clone();
    let mux_t_watch = mux_token.clone();
    let watch_a = tokio::spawn(async move {
        mux_t_watch.cancelled().await;
        comb_a.cancel();
    });
    let watch_b = task_token.map(|tt| {
        let comb_b = combined.clone();
        tokio::spawn(async move {
            tt.cancelled().await;
            comb_b.cancel();
        })
    });

    let ws_mgr = state.ws_manager.clone();
    let pid = req.project_id.clone();

    let mut encoder_used: Option<String> = None;
    let mut embedded_fonts: usize = 0;

    let mux_res = if req.mux_type.eq_ignore_ascii_case("hard") {
        let res = hard_burn_with_encoder(
            &video_path,
            &tmp_sub_path,
            &final_output_path,
            "medium",
            20,
            req.gpu_encoder.as_deref(),
            duration_sec,
            Some(combined),
            |pct| {
                ws_mgr.broadcast(
                    "mux_progress",
                    &serde_json::json!({
                        "project_id": pid,
                        "percent": pct,
                        "message": format!("Hard-burning subtitles ({pct}%)"),
                        "status": "running",
                    }),
                );
            },
        )
        .await;
        res.map(|(path, enc)| {
            encoder_used = Some(enc);
            path
        })
    } else {
        let (prepared_fonts, _font_guard) = if target_format == "mkv" && req.embed_subset_fonts {
            let extra_dirs = vec![
                state.config.base_dir.join("frontend").join("public").join("fonts"),
                state.config.frontend_dist_dir.join("fonts"),
                state.config.data_dir.join("fonts"),
            ];
            let sub_text_owned = sub_text.clone();
            let tmp_dir_owned = tmp_sub_dir.clone();
            tokio::task::spawn_blocking(move || {
                prepare_font_attachments(&sub_text_owned, &extra_dirs, &tmp_dir_owned)
            })
            .await
            .unwrap_or_else(|_| (Vec::new(), subnova_media::font_subsetter::FontTempGuard::default()))
        } else {
            (
                Vec::new(),
                subnova_media::font_subsetter::FontTempGuard::default(),
            )
        };

        let font_refs: Vec<(&Path, &str, &str)> = prepared_fonts
            .iter()
            .map(|f| (f.temp_path.as_path(), f.mime_type.as_str(), f.filename.as_str()))
            .collect();
        embedded_fonts = font_refs.len();

        let (effective_mux_lang, effective_track_title) =
            if let Some(spec) = resolve_language(&proj.target_lang) {
                let lang = if req.language.trim().is_empty()
                    || (req.language.eq_ignore_ascii_case("ara") && spec.id != "ar")
                {
                    spec.iso639_2.to_string()
                } else {
                    req.language.clone()
                };
                let title = if req.track_title.trim().is_empty()
                    || (req.track_title == "SubNova Arabic" && spec.id != "ar")
                {
                    format!("SubNova {}", spec.english_name)
                } else {
                    req.track_title.clone()
                };
                (lang, title)
            } else {
                (req.language.clone(), req.track_title.clone())
            };

        soft_mux_with_fonts(
            &video_path,
            &tmp_sub_path,
            &final_output_path,
            target_format,
            &effective_mux_lang,
            &effective_track_title,
            &font_refs,
            duration_sec,
            Some(combined),
            |pct| {
                ws_mgr.broadcast(
                    "mux_progress",
                    &serde_json::json!({
                        "project_id": pid,
                        "percent": pct,
                        "message": format!("Muxing subtitles ({pct}%)"),
                        "status": "running",
                    }),
                );
            },
        )
        .await
    };

    watch_a.abort();
    if let Some(wb) = watch_b {
        wb.abort();
    }
    let _ = tokio::fs::remove_file(&tmp_sub_path).await;
    state.task_registry.remove(&mux_key).await;
    if let Some(ref tid) = req.task_id {
        state.task_registry.remove(tid).await;
    }

    let out_path = match mux_res {
        Ok(p) => p,
        Err(MediaError::Cancelled) => {
            return Err(ApiError::Simple {
                status: StatusCode::from_u16(499).unwrap_or(StatusCode::BAD_REQUEST),
                message: "mux_cancelled".to_string(),
            });
        }
        Err(e) => return Err(map_media_error(e)),
    };

    let filename = out_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let directory = out_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let mut payload = serde_json::json!({
        "status": "success",
        "output_path": out_path.to_string_lossy(),
        "filename": filename,
        "directory": directory,
        "source_dir": proj.source_dir,
        "embedded_fonts": embedded_fonts,
    });
    if let Some(enc) = encoder_used {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("encoder_used".to_string(), serde_json::Value::String(enc));
        }
    }
    Ok(Json(payload))
}

pub async fn browse_folder(
    Json(req): Json<BrowseFolderRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let initial = req.initial_dir;
    let picked = tokio::task::spawn_blocking(move || {
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = initial.as_deref().filter(|s| !s.trim().is_empty()) {
            dlg = dlg.set_directory(Path::new(dir));
        }
        dlg.pick_folder()
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;

    Ok(Json(serde_json::json!({
        "folder_path": picked.map(|p| p.to_string_lossy().to_string()),
    })))
}

pub async fn browse_file() -> Result<Json<serde_json::Value>, ApiError> {
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .add_filter(
                "Media & Subtitles",
                &[
                    "mkv", "mp4", "webm", "mov", "avi", "ts", "srt", "ass", "ssa", "vtt", "sub",
                    "sbv",
                ],
            )
            .pick_file()
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;

    Ok(Json(match picked {
        Some(pb) => serde_json::json!({
            "file_path": pb.to_string_lossy(),
            "filename": pb.file_name().map(|n| n.to_string_lossy().to_string()),
            "parent_dir": pb.parent().map(|p| p.to_string_lossy().to_string()),
        }),
        None => serde_json::json!({
            "file_path": null,
            "filename": null,
            "parent_dir": null,
        }),
    }))
}

pub async fn save_file_dialog(
    Json(req): Json<SaveFileDialogRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ext_clean = req.default_ext.trim().trim_start_matches('.').to_string();
    let initial_dir = req.initial_dir;
    let default_filename = req.default_filename;

    let picked = tokio::task::spawn_blocking(move || {
        let mut dlg = rfd::FileDialog::new().set_file_name(&default_filename);
        if !ext_clean.is_empty() {
            dlg = dlg.add_filter("Subtitle / Video", &[ext_clean.as_str()]);
        }
        if let Some(dir) = initial_dir.as_deref().filter(|s| !s.trim().is_empty()) {
            dlg = dlg.set_directory(Path::new(dir));
        }
        dlg.save_file()
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;

    Ok(Json(match picked {
        Some(pb) => serde_json::json!({
            "file_path": pb.to_string_lossy(),
            "filename": pb.file_name().map(|n| n.to_string_lossy().to_string()),
            "parent_dir": pb.parent().map(|p| p.to_string_lossy().to_string()),
        }),
        None => serde_json::json!({
            "file_path": null,
            "filename": null,
            "parent_dir": null,
        }),
    }))
}

pub async fn open_in_explorer(
    Json(req): Json<OpenInExplorerRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let target = req.target_path.trim().to_string();
    if target.is_empty() {
        return Err(ApiError::bad_request("target_path cannot be empty"));
    }
    if target.starts_with("\\\\") || target.starts_with("//") {
        return Err(ApiError::bad_request("UNC network paths are not allowed"));
    }
    let target_for_spawn = target.clone();
    tokio::task::spawn_blocking(move || -> Result<(), ApiError> {
        let raw_pb = PathBuf::from(&target_for_spawn);
        if !raw_pb.exists() {
            return Err(ApiError::not_found("Target path does not exist"));
        }
        let pb = std::fs::canonicalize(&raw_pb).unwrap_or(raw_pb);

        #[cfg(target_os = "windows")]
        {
            let display_str = pb.to_string_lossy();
            let clean_win = display_str.strip_prefix(r"\\?\").unwrap_or(&display_str);
            let mut cmd = std::process::Command::new("explorer.exe");
            if pb.is_file() {
                cmd.arg(format!("/select,{clean_win}"));
            } else {
                cmd.arg(clean_win);
            }
            cmd.spawn()?;
        }

        #[cfg(not(target_os = "windows"))]
        {
            let open_target = if pb.is_file() {
                pb.parent().unwrap_or(Path::new(".")).to_path_buf()
            } else {
                pb
            };
            #[cfg(target_os = "macos")]
            std::process::Command::new("open").arg(open_target).spawn()?;
            #[cfg(all(unix, not(target_os = "macos")))]
            std::process::Command::new("xdg-open")
                .arg(open_target)
                .spawn()?;
        }

        Ok(())
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))??;

    Ok(Json(serde_json::json!({
        "success": true,
        "target_path": target,
    })))
}

pub async fn recognize_media(
    State(state): State<AppState>,
    Json(req): Json<MediaRecognizeRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let task_id = req
        .task_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let token = if let Some(ref tid) = task_id {
        Some(state.task_registry.register(tid).await)
    } else {
        None
    };

    let cleaned = subnova_research::recognizer::clean_media_title(&req.filename);
    let query = if cleaned.is_empty() {
        req.filename.trim().to_string()
    } else {
        cleaned.clone()
    };

    let query_clone = query.clone();
    let (work, source_label) = match state
        .db
        .run_blocking(move |db| db.match_work_item_by_title(&query_clone))
        .await?
    {
        Some(existing) => (existing, "archive".to_string()),
        None => {
            let resolved_cfg = crate::routes::works::resolve_active_research_config(
                req.config.as_ref(),
                state.probe_local_ai,
            )
            .await;
            let use_llm = resolved_cfg.is_some();
            let endpoints = subnova_research::sources::ResearchEndpoints::default();
            let research_fut = subnova_research::research_service::research_work(
                &query,
                MediaWorkType::Anime,
                &[],
                req.dialogue_lines.as_deref().unwrap_or(&[]),
                use_llm,
                resolved_cfg.as_ref(),
                &state.vault,
                &endpoints,
            );
            let researched = match token {
                Some(ref tok) => {
                    tokio::select! {
                        _ = tok.cancelled() => {
                            if let Some(ref tid) = task_id {
                                state.task_registry.remove(tid).await;
                            }
                            return Err(ApiError::cancelled("Recognition cancelled"));
                        }
                        res = research_fut => res,
                    }
                }
                None => research_fut.await,
            };
            let researched_to_save = researched.clone();
            state
                .db
                .run_blocking(move |db| db.save_work(&researched_to_save))
                .await?;
            (researched, "research".to_string())
        }
    };

    if let Some(ref tid) = task_id {
        state.task_registry.remove(tid).await;
    }

    let characters_json: Vec<serde_json::Value> = work
        .characters
        .iter()
        .map(|c| {
            serde_json::json!({
                "source_name": c.source_name,
                "arabic_name": c.arabic_name,
                "gender": format!("{:?}", c.gender).to_ascii_lowercase(),
                "role_note": c.speech_style,
            })
        })
        .collect();

    let glossary_terms_json: Vec<serde_json::Value> = work
        .terms
        .iter()
        .map(|t| {
            serde_json::json!({
                "source_term": t.term,
                "target_term": t.target,
                "gender": t.gender,
            })
        })
        .collect();

    let mut saved_count = 0usize;
    if let Some(ref pid) = req.project_id {
        let mut entries: Vec<GlossaryEntry> = Vec::new();
        for c in &work.characters {
            if !c.source_name.trim().is_empty() && !c.arabic_name.trim().is_empty() {
                entries.push(GlossaryEntry {
                    term: c.source_name.clone(),
                    target: c.arabic_name.clone(),
                    gender: Some(format!("{:?}", c.gender).to_ascii_lowercase()),
                    category: Some("character".to_string()),
                    ..Default::default()
                });
            }
        }
        for t in &work.terms {
            if !t.term.trim().is_empty() && !t.target.trim().is_empty() {
                entries.push(GlossaryEntry {
                    term: t.term.clone(),
                    target: t.target.clone(),
                    gender: t.gender.clone(),
                    category: Some(format!("{:?}", t.category).to_ascii_lowercase()),
                    ..Default::default()
                });
            }
        }
        let work_id_clone = work.id.clone();
        let pid_clone = pid.clone();
        saved_count = state
            .db
            .run_blocking(move |db| {
                let _ = db.link_project_to_work(&work_id_clone, &pid_clone);
                if entries.is_empty() {
                    Ok(0)
                } else {
                    db.upsert_glossary_entries(&pid_clone, &entries)
                }
            })
            .await?;
    }

    Ok(Json(serde_json::json!({
        "status": "success",
        "work_title": work.canonical_title,
        "cleaned_filename_title": cleaned,
        "characters": characters_json,
        "glossary_terms": glossary_terms_json,
        "saved_count": saved_count,
        "source": source_label,
    })))
}

pub async fn get_gpu_encoders(
    State(_state): State<AppState>,
) -> Result<Json<subnova_core::GpuEncoderCapabilities>, ApiError> {
    Ok(Json(probe_gpu_encoders().await))
}

pub async fn preview_video_frame(
    State(_state): State<AppState>,
    Json(req): Json<subnova_core::FramePreviewRequest>,
) -> Result<Json<subnova_core::VisualFrameAttachment>, ApiError> {
    let trimmed = req.media_path.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("media_path must not be empty"));
    }
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err(ApiError::bad_request("UNC network paths are not allowed"));
    }
    let path = std::path::Path::new(trimmed);
    if !is_allowed_media_extension(path) {
        return Err(ApiError::bad_request("Unsupported media file extension"));
    }
    let canonical = std::fs::canonicalize(path)
        .map_err(|_| ApiError::bad_request("Video file not found"))?;
    if !canonical.is_file() {
        return Err(ApiError::bad_request("Video file not found"));
    }
    let ts = req.timestamp_ms.max(0);
    let cue_id = req.cue_id.unwrap_or(0);
    let frame =
        subnova_media::frame_extract::extract_frame_jpeg_base64(&canonical, ts, cue_id, None)
            .await
            .map_err(map_media_error)?;
    Ok(Json(frame))
}

#[cfg(test)]
mod tests {
    use super::MuxVideoRequest;

    #[test]
    fn mux_video_request_deserializes_bidi_rlm_anchor() {
        let base_default = serde_json::json!({
            "project_id": "p1",
            "video_path": "video.mkv"
        });
        let req_default: MuxVideoRequest =
            serde_json::from_value(base_default).expect("deserialize default");
        assert_eq!(req_default.bidi_rlm_anchor, None);
        assert!(req_default.bidi_rlm_anchor.unwrap_or(true));

        let with_false = serde_json::json!({
            "project_id": "p1",
            "video_path": "video.mkv",
            "bidi_rlm_anchor": false
        });
        let req_false: MuxVideoRequest =
            serde_json::from_value(with_false).expect("deserialize false");
        assert_eq!(req_false.bidi_rlm_anchor, Some(false));
        assert!(!req_false.bidi_rlm_anchor.unwrap_or(true));

        let with_true = serde_json::json!({
            "project_id": "p1",
            "video_path": "video.mkv",
            "bidi_rlm_anchor": true
        });
        let req_true: MuxVideoRequest =
            serde_json::from_value(with_true).expect("deserialize true");
        assert_eq!(req_true.bidi_rlm_anchor, Some(true));
        assert!(req_true.bidi_rlm_anchor.unwrap_or(true));
    }
}
