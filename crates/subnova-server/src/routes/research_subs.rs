use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use std::path::Path;
use subnova_core::{
    atomic_write_bytes, is_internal_project_dir, now_unix_secs, sanitize_upload_filename,
    SubtitleFetchDownloadRequest, SubtitleFetchDownloadResponse, SubtitleFetchSearchRequest,
    SubtitleFetchSearchResponse,
};
use subnova_research::subtitle_fetcher::{OpenSubtitlesClient, SubtitleFetchError};
use subnova_subtitles::{decode_subtitle_bytes, parse_subtitles};

fn map_fetch_error(err: SubtitleFetchError) -> ApiError {
    match err {
        SubtitleFetchError::InvalidInput(msg) => ApiError::bad_request(msg),
        SubtitleFetchError::BlockedUrl(msg) => {
            ApiError::forbidden_detail("BLOCKED_SUBTITLE_URL", None, None, msg)
        }
        SubtitleFetchError::RateLimited => ApiError::Simple {
            status: StatusCode::TOO_MANY_REQUESTS,
            message: "OpenSubtitles API rate limit reached; try again shortly.".to_string(),
        },
        SubtitleFetchError::RequestFailed(msg) => ApiError::bad_gateway(msg),
        SubtitleFetchError::Io(io_err) => ApiError::from(io_err),
    }
}

pub async fn search_subtitles(
    State(state): State<AppState>,
    Json(req): Json<SubtitleFetchSearchRequest>,
) -> Result<Json<SubtitleFetchSearchResponse>, ApiError> {
    let client = OpenSubtitlesClient::new();
    let response = client
        .search_subtitles(&req, Some(&state.vault))
        .await
        .map_err(map_fetch_error)?;
    Ok(Json(response))
}

pub async fn download_subtitle(
    State(state): State<AppState>,
    Json(req): Json<SubtitleFetchDownloadRequest>,
) -> Result<Json<SubtitleFetchDownloadResponse>, ApiError> {
    let client = OpenSubtitlesClient::new();
    let (bytes, api_filename) = client
        .download_subtitle_bytes(&req.file_id, req.api_key.as_deref(), Some(&state.vault))
        .await
        .map_err(map_fetch_error)?;

    let raw_name = req
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&api_filename);
    let mut safe_filename = sanitize_upload_filename(raw_name);
    let detected_ext = match Path::new(&safe_filename)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
    {
        Some(ext) => {
            let lower = ext.to_ascii_lowercase();
            if !matches!(lower.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sub") {
                return Err(ApiError::bad_request("Unsupported subtitle file extension"));
            }
            lower
        }
        None => {
            safe_filename = format!("{}.srt", safe_filename.trim_end_matches('.'));
            "srt".to_string()
        }
    };

    let mut saved_path = None;
    if let Some(save_dir_raw) = req.save_dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if save_dir_raw.starts_with("\\\\") || save_dir_raw.starts_with("//") {
            return Err(ApiError::bad_request("UNC network paths are not allowed"));
        }
        let save_dir = Path::new(save_dir_raw);
        if is_internal_project_dir(
            save_dir,
            &state.config.base_dir,
            &state.config.data_dir,
            &state.config.media_dir(),
        ) {
            return Err(ApiError::forbidden_detail(
                "INTERNAL_DIR_BLOCKED",
                Some(save_dir_raw.to_string()),
                Some(safe_filename),
                "Cannot save fetched subtitle inside an internal application directory.",
            ));
        }
        std::fs::create_dir_all(save_dir)?;
        let target = save_dir.join(&safe_filename);
        atomic_write_bytes(&target, &bytes)?;
        saved_path = Some(target.to_string_lossy().to_string());
    }

    let mut imported_cues = 0usize;
    let mut format = detected_ext;

    if let Some(project_id) = req
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let decoded = decode_subtitle_bytes(&bytes);
        let parsed = parse_subtitles(Some(&safe_filename), &decoded)
            .map_err(|e| ApiError::unprocessable(format!("Failed to parse subtitle: {e}")))?;

        let pid = project_id.to_string();
        let mut project = state
            .db
            .run_blocking(move |db| db.get_project(&pid))
            .await?
            .ok_or_else(|| ApiError::not_found("Project not found"))?;

        let snap_pid = project.id.clone();
        state
            .db
            .run_blocking(move |db| {
                db.create_project_snapshot(
                    &snap_pid,
                    "Before fetched subtitle import",
                    "subtitle_fetch",
                    "",
                )
            })
            .await?;

        imported_cues = parsed.cues.len();
        format = parsed.format.ext().to_string();
        project.cues = parsed.cues;
        if parsed.raw_ass_header.is_some() {
            project.raw_ass_header = parsed.raw_ass_header;
        }
        project.updated_at = now_unix_secs();

        state
            .db
            .run_blocking(move |db| db.save_project(&project))
            .await?;
    }

    Ok(Json(SubtitleFetchDownloadResponse {
        saved_path,
        imported_cues,
        format,
    }))
}
