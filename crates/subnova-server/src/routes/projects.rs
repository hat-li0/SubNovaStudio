use crate::error::ApiError;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Json;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path as StdPath, PathBuf};
use subnova_core::languages::{
    canonical_lang_id_opt, detect_language_from_samples, is_arabic_language, is_auto_language,
    is_rtl_language, resolve_language, resolve_non_self_target_lang,
};
use subnova_core::{
    build_subtitle_filename, get_clean_stem, is_dir_writable, is_internal_project_dir,
    now_unix_secs, resolve_destination_info, resolve_unique_output_path, sanitize_upload_filename,
    CueDeltaPatch, CueReviewStatus, Project, ProjectSummary, SubtitleCue,
};

fn detect_and_apply_project_languages(
    proj: &mut Project,
    fallback_lang: Option<&str>,
) -> (Option<String>, Option<String>) {
    let detected_id = detect_language_from_samples(proj.cues.iter().map(|c| c.text.as_str()))
        .or_else(|| fallback_lang.and_then(resolve_language).map(|s| s.id));

    let mut detected_source_lang = None;
    let mut auto_adjusted_target_lang = None;

    if let Some(det_id) = detected_id {
        if let Some(spec) = resolve_language(det_id) {
            detected_source_lang = Some(spec.english_name.to_string());
            let should_update_source = is_auto_language(&proj.source_lang)
                || (canonical_lang_id_opt(&proj.source_lang) == Some("en") && det_id != "en");
            if should_update_source {
                proj.source_lang = spec.english_name.to_string();
            }
        }
    }

    if let Some(new_target) = resolve_non_self_target_lang(&proj.source_lang, &proj.target_lang) {
        proj.target_lang = new_target.to_string();
        auto_adjusted_target_lang = Some(new_target.to_string());
    }

    (detected_source_lang, auto_adjusted_target_lang)
}
use subnova_db::projects_db::CueUpdate;
use subnova_subtitles::{
    decode_subtitle_bytes, parse_subtitles, serialize_subtitles, ExportMode, SerializeOptions,
    SubtitleFormat,
};

const MAX_SUBTITLE_IMPORT_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct ProjectCreateRequest {
    pub name: String,
    #[serde(default = "default_en")]
    pub source_lang: String,
    #[serde(default = "default_ar")]
    pub target_lang: String,
    #[serde(default = "default_style")]
    pub style_preset: String,
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default)]
    pub original_filename: Option<String>,
    #[serde(default)]
    pub source_dir: Option<String>,
    #[serde(default)]
    pub ingest_mode: Option<String>,
}

fn default_en() -> String {
    "English".to_string()
}
fn default_ar() -> String {
    "Arabic".to_string()
}
fn default_style() -> String {
    "modern_standard_arabic".to_string()
}

fn deserialize_optional_nullable_string<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct CueUpdateRequest {
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub text: Option<String>,
    pub translated_text: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable_string")]
    pub speaker: Option<Option<String>>,
    pub review_status: Option<CueReviewStatus>,
}

#[derive(Debug, Deserialize)]
pub struct ImportLocalFileRequest {
    pub file_path: String,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveSubtitleDiskRequest {
    #[serde(default = "default_ass")]
    pub format: String,
    #[serde(default = "default_translated")]
    pub mode: String,
    #[serde(default)]
    pub destination_dir: Option<String>,
    #[serde(default)]
    pub custom_filename: Option<String>,
    #[serde(default)]
    pub exact_output_path: Option<String>,
    #[serde(default = "default_font")]
    pub font_name: String,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    #[serde(default = "default_true")]
    pub preserve_source_style: bool,
    #[serde(default = "default_true")]
    pub bidi_rlm_anchor: bool,
}

fn default_ass() -> String {
    "ass".to_string()
}
fn default_translated() -> String {
    "translated".to_string()
}
fn default_font() -> String {
    "Cairo".to_string()
}
fn default_font_size() -> u32 {
    54
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    #[serde(default = "default_ass")]
    pub format: String,
    #[serde(default = "default_translated")]
    pub mode: String,
    #[serde(default = "default_font")]
    pub font_name: String,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    #[serde(default = "default_true")]
    pub preserve_source_style: bool,
    #[serde(default = "default_true")]
    pub bidi_rlm_anchor: bool,
}

#[derive(Debug, Serialize)]
pub struct SaveDestinationResponse {
    pub project_id: String,
    pub resolved_dir: String,
    pub source_dir: Option<String>,
    pub is_source_dir: bool,
    pub is_fallback: bool,
    pub writable: bool,
    pub needs_folder_selection: bool,
}

pub async fn list_projects(State(state): State<AppState>) -> Result<Json<Vec<ProjectSummary>>, ApiError> {
    let items = state.db.run_blocking(|db| db.list_projects()).await?;
    Ok(Json(items))
}

pub async fn create_project(
    State(state): State<AppState>,
    Json(req): Json<ProjectCreateRequest>,
) -> Result<Json<Project>, ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("Project name cannot be empty"));
    }
    let _ = req.ingest_mode.as_deref();

    let raw_title = req
        .original_filename
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(name);
    let cleaned_title = subnova_research::recognizer::clean_media_title(raw_title);
    let raw_title_owned = raw_title.to_string();
    let work_id = state
        .db
        .run_blocking(move |db| match db.match_work_by_title(&cleaned_title)? {
            Some(id) => Ok(Some(id)),
            None => db.match_work_by_title(&raw_title_owned),
        })
        .await?;

    let now = now_unix_secs();
    let media_filename = Project::derive_media_filename(req.media_path.as_deref());
    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_string(),
        work_id,
        series_bible_id: None,
        media_path: req.media_path,
        media_filename,
        media_duration_sec: None,
        source_dir: req.source_dir,
        original_filename: req.original_filename,
        raw_ass_header: None,
        source_lang: req.source_lang,
        target_lang: req.target_lang,
        style_preset: req.style_preset,
        created_at: now,
        updated_at: now,
        cues: Vec::new(),
        glossary: Vec::new(),
        speaker_map: Default::default(),
    };

    let created = state
        .db
        .run_blocking(move |db| db.create_project(&project))
        .await?;
    Ok(Json(created))
}

pub async fn get_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Project>, ApiError> {
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(proj))
}

pub async fn update_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(mut project): Json<Project>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if project.id != project_id {
        return Err(ApiError::bad_request("Project ID mismatch"));
    }
    project.updated_at = now_unix_secs();
    project.media_filename = Project::derive_media_filename(project.media_path.as_deref());
    project.media_duration_sec = Project::normalize_duration(project.media_duration_sec);
    state
        .db
        .run_blocking(move |db| db.save_project(&project))
        .await?;
    Ok(Json(serde_json::json!({
        "status": "saved",
        "project_id": project_id,
    })))
}

pub async fn delete_project(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid_for_get = project_id.clone();
    let existing = state
        .db
        .run_blocking(move |db| db.get_project(&pid_for_get))
        .await?;
    if let Some(proj) = existing {
        if let Some(media_path_str) = proj.media_path {
            let media_dir = state.config.media_dir();
            let mp = StdPath::new(&media_path_str);
            if mp.exists() {
                if let (Ok(canon_mp), Ok(canon_media)) =
                    (fs::canonicalize(mp), fs::canonicalize(&media_dir))
                {
                    if canon_mp.starts_with(&canon_media) {
                        let _ = fs::remove_file(&canon_mp);
                    }
                }
            }
        }
    }

    let pid_for_del = project_id.clone();
    let deleted = state
        .db
        .run_blocking(move |db| db.delete_project(&pid_for_del))
        .await?;
    if !deleted {
        return Err(ApiError::not_found("Project not found"));
    }
    state.session_cache.clear_session(&project_id).await;

    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn update_cue(
    State(state): State<AppState>,
    Path((project_id, cue_id)): Path<(String, i64)>,
    Json(req): Json<CueUpdateRequest>,
) -> Result<Json<SubtitleCue>, ApiError> {
    let project_id_for_ws = project_id.clone();
    let delta_patch = CueDeltaPatch {
        cue_id,
        start_ms: req.start_ms,
        end_ms: req.end_ms,
        text: req.text.clone(),
        translated_text: req.translated_text.clone(),
        speaker: req.speaker.clone().flatten(),
        review_status: req.review_status,
        ..Default::default()
    };
    let patch = CueUpdate {
        start_ms: req.start_ms,
        end_ms: req.end_ms,
        text: req.text,
        manually_edited: req.translated_text.as_ref().map(|_| true),
        translated_text: req.translated_text,
        speaker: req.speaker,
        review_status: req.review_status,
    };
    let updated = state
        .db
        .run_blocking(move |db| db.update_cue(&project_id, cue_id, patch))
        .await?
        .ok_or_else(|| ApiError::not_found("Cue not found"))?;
    state
        .ws_manager
        .broadcast_cue_delta(&project_id_for_ws, "edit", vec![delta_patch]);
    Ok(Json(updated))
}

pub async fn import_subtitles_multipart(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let mut proj = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let mut file_bytes: Option<Vec<u8>> = None;
    let mut filename: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::bad_request(format!("Invalid multipart payload: {e}")))?
    {
        if field.name() == Some("file") {
            filename = field.file_name().map(sanitize_upload_filename);
            let bytes = field.bytes().await.map_err(|e| {
                ApiError::bad_request(format!("Failed reading uploaded file: {e}"))
            })?;
            if bytes.len() > MAX_SUBTITLE_IMPORT_BYTES {
                return Err(ApiError::payload_too_large(
                    "Subtitle file exceeds 20 MB limit",
                ));
            }
            file_bytes = Some(bytes.to_vec());
            break;
        }
    }

    let raw_bytes = file_bytes.ok_or_else(|| ApiError::bad_request("Missing 'file' field"))?;
    let content = decode_subtitle_bytes(&raw_bytes);
    let parsed = parse_subtitles(filename.as_deref(), &content)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    let cues_imported = parsed.cues.len();
    proj.cues = parsed.cues;
    proj.raw_ass_header = parsed.raw_ass_header;
    if let Some(ref fname) = filename {
        proj.original_filename = Some(fname.clone());
    }
    let (detected_source_lang, auto_adjusted_target_lang) =
        detect_and_apply_project_languages(&mut proj, None);
    proj.updated_at = now_unix_secs();
    let proj_to_save = proj.clone();
    state
        .db
        .run_blocking(move |db| db.save_project(&proj_to_save))
        .await?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "cues_imported": cues_imported,
        "filename": filename.unwrap_or_else(|| "subtitles.srt".to_string()),
        "detected_source_lang": detected_source_lang,
        "auto_adjusted_target_lang": auto_adjusted_target_lang,
        "project": proj,
    })))
}

pub async fn import_local_subtitle_file(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<ImportLocalFileRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = req.task_id.as_deref();
    let pid = project_id.clone();
    let mut proj = state
        .db
        .run_blocking(move |db| db.get_project(&pid))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let path = StdPath::new(req.file_path.trim());
    if !path.is_file() {
        return Err(ApiError::bad_request("Subtitle file not found"));
    }

    let meta = fs::metadata(path)?;
    if meta.len() as usize > MAX_SUBTITLE_IMPORT_BYTES {
        return Err(ApiError::payload_too_large(
            "Subtitle file exceeds 20 MB limit",
        ));
    }

    let raw_bytes = fs::read(path)?;
    let content = decode_subtitle_bytes(&raw_bytes);
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "subtitles.srt".to_string());
    let source_dir = path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let parsed = parse_subtitles(Some(&filename), &content)
        .map_err(|e| ApiError::bad_request(e.to_string()))?;

    let cues_imported = parsed.cues.len();
    proj.cues = parsed.cues;
    proj.raw_ass_header = parsed.raw_ass_header;
    proj.original_filename = Some(filename.clone());
    if !source_dir.is_empty() {
        proj.source_dir = Some(source_dir.clone());
    }
    let (detected_source_lang, auto_adjusted_target_lang) =
        detect_and_apply_project_languages(&mut proj, None);
    proj.updated_at = now_unix_secs();
    let proj_to_save = proj.clone();
    state
        .db
        .run_blocking(move |db| db.save_project(&proj_to_save))
        .await?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "cues_imported": cues_imported,
        "filename": filename,
        "source_dir": source_dir,
        "detected_source_lang": detected_source_lang,
        "auto_adjusted_target_lang": auto_adjusted_target_lang,
        "project": proj,
    })))
}

pub async fn get_save_destination(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<SaveDestinationResponse>, ApiError> {
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let info = resolve_destination_info(
        proj.source_dir.as_deref(),
        proj.media_path.as_deref(),
        &state.config.base_dir,
        &state.config.data_dir,
        &state.config.media_dir(),
    );

    Ok(Json(SaveDestinationResponse {
        project_id: proj.id,
        resolved_dir: info.resolved_dir,
        source_dir: info.source_dir,
        is_source_dir: info.is_source_dir,
        is_fallback: info.is_fallback,
        writable: info.writable,
        needs_folder_selection: info.needs_folder_selection,
    }))
}

pub async fn save_subtitle_to_disk(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<SaveSubtitleDiskRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let fmt = SubtitleFormat::from_ext(&req.format).ok_or_else(|| {
        ApiError::bad_request(format!("Unsupported subtitle format: {}", req.format))
    })?;

    let base_name = proj
        .original_filename
        .as_deref()
        .or(proj.media_filename.as_deref())
        .unwrap_or(&proj.name);
    let suggested_filename = build_subtitle_filename(base_name, fmt.ext());

    let is_arabic_target = is_arabic_language(&proj.target_lang);
    let is_rtl_target = is_rtl_language(&proj.target_lang);
    let serialized = serialize_subtitles(
        fmt,
        &proj.cues,
        &SerializeOptions {
            mode: ExportMode::parse(&req.mode),
            font_name: req.font_name,
            font_size: req.font_size,
            preserve_source_style: req.preserve_source_style,
            raw_ass_header: proj.raw_ass_header.clone(),
            bidi_rlm_anchor: req.bidi_rlm_anchor && is_rtl_target,
            remap_latin_fonts: is_arabic_target,
            fps: 23.976,
            target_lang: Some(proj.target_lang.clone()),
        },
    );

    let media_dir = state.config.media_dir();

    if let Some(exact) = req
        .exact_output_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let exact_path = PathBuf::from(exact);
        let ext = exact_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sbv" | "sub") {
            return Err(ApiError::bad_request(
                "exact_output_path must use a valid subtitle extension (.srt, .ass, .ssa, .vtt, .sbv, .sub)",
            ));
        }
        let parent = exact_path
            .parent()
            .ok_or_else(|| ApiError::bad_request("Invalid exact_output_path"))?;
        if is_internal_project_dir(parent, &state.config.base_dir, &state.config.data_dir, &media_dir) {
            return Err(ApiError::bad_request(
                "Cannot save subtitle directly inside internal application data directory",
            ));
        }

        if !parent.is_dir() || !is_dir_writable(parent) {
            return Err(ApiError::forbidden_detail(
                "permission_denied",
                Some(parent.to_string_lossy().to_string()),
                Some(suggested_filename),
                "Selected output directory is not writable",
            ));
        }

        let write_path = exact_path.clone();
        let write_bytes = serialized.into_bytes();
        tokio::task::spawn_blocking(move || {
            subnova_core::fs_atomic::atomic_write_bytes(&write_path, &write_bytes)
        })
        .await
        .map_err(|e| ApiError::internal(format!("Save task join error: {e}")))??;

        if proj.source_dir.as_deref().unwrap_or("").trim().is_empty()
            && !is_internal_project_dir(parent, &state.config.base_dir, &state.config.data_dir, &media_dir)
        {
            let pid_clone = proj.id.clone();
            let parent_str = parent.to_string_lossy().to_string();
            let _ = state
                .db
                .run_blocking(move |db| db.update_project_source_dir(&pid_clone, &parent_str))
                .await;
        }

        let filename = exact_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| suggested_filename.clone());

        return Ok(Json(serde_json::json!({
            "status": "success",
            "saved_path": exact_path.to_string_lossy(),
            "filename": filename,
            "directory": parent.to_string_lossy(),
            "source_dir": proj.source_dir,
            "cues_count": proj.cues.len(),
        })));
    }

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
                "Cannot save user exports inside internal application directory",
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
            proj.media_path.as_deref(),
            &state.config.base_dir,
            &state.config.data_dir,
            &media_dir,
        );
        if info.needs_folder_selection || info.resolved_dir.is_empty() {
            let code = if !info.resolved_dir.is_empty() && !info.writable {
                "permission_denied"
            } else {
                "destination_required"
            };
            if code == "permission_denied" {
                return Err(ApiError::forbidden_detail(
                    code,
                    Some(info.resolved_dir),
                    Some(suggested_filename),
                    "Destination folder is not writable; please choose a save location",
                ));
            }
            return Err(ApiError::conflict_detail(
                code,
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
                format!("{}.{}", get_clean_stem(custom), fmt.ext())
            }
        }
        None => suggested_filename,
    };

    let mut protected = Vec::new();
    if let (Some(src_dir), Some(orig_name)) = (proj.source_dir.as_deref(), proj.original_filename.as_deref()) {
        protected.push(PathBuf::from(src_dir).join(orig_name));
    }

    let final_path = resolve_unique_output_path(&dest_dir, &target_filename, &protected);
    let write_path = final_path.clone();
    let write_bytes = serialized.into_bytes();
    tokio::task::spawn_blocking(move || {
        subnova_core::fs_atomic::atomic_write_bytes(&write_path, &write_bytes)
    })
    .await
    .map_err(|e| ApiError::internal(format!("Save task join error: {e}")))??;

    let final_filename = final_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or(target_filename);

    Ok(Json(serde_json::json!({
        "status": "success",
        "saved_path": final_path.to_string_lossy(),
        "filename": final_filename,
        "directory": dest_dir.to_string_lossy(),
        "source_dir": proj.source_dir,
        "cues_count": proj.cues.len(),
    })))
}

pub async fn export_subtitle_download(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let proj = state
        .db
        .run_blocking(move |db| db.get_project(&project_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let fmt = SubtitleFormat::from_ext(&query.format).ok_or_else(|| {
        ApiError::bad_request(format!("Unsupported subtitle format: {}", query.format))
    })?;

    let is_arabic_target = is_arabic_language(&proj.target_lang);
    let is_rtl_target = is_rtl_language(&proj.target_lang);
    let serialized = serialize_subtitles(
        fmt,
        &proj.cues,
        &SerializeOptions {
            mode: ExportMode::parse(&query.mode),
            font_name: query.font_name,
            font_size: query.font_size,
            preserve_source_style: query.preserve_source_style,
            raw_ass_header: proj.raw_ass_header.clone(),
            bidi_rlm_anchor: query.bidi_rlm_anchor && is_rtl_target,
            remap_latin_fonts: is_arabic_target,
            fps: 23.976,
            target_lang: Some(proj.target_lang.clone()),
        },
    );

    let base_name = proj
        .original_filename
        .as_deref()
        .or(proj.media_filename.as_deref())
        .unwrap_or(&proj.name);
    let filename = build_subtitle_filename(base_name, fmt.ext());
    let ascii_fallback: String = filename
        .chars()
        .map(|c| if c.is_ascii() && c != '"' { c } else { '_' })
        .collect();
    let encoded_utf8 = utf8_percent_encode(&filename, NON_ALPHANUMERIC).to_string();
    let content_disposition = format!(
        "attachment; filename=\"{ascii_fallback}\"; filename*=UTF-8''{encoded_utf8}"
    );

    let mut resp = Response::new(Body::from(serialized.into_bytes()));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if let Ok(cd_val) = HeaderValue::from_str(&content_disposition) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd_val);
    }
    Ok(resp)
}

#[derive(Debug, Deserialize)]
pub struct CreateSnapshotRequest {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub trigger_type: Option<String>,
    #[serde(default)]
    pub model_info: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RestoreSnapshotRequest {
    #[serde(default)]
    pub cue_ids: Option<Vec<i64>>,
}

pub async fn list_project_snapshots(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let snapshots = state
        .db
        .run_blocking(move |db| db.list_project_snapshots(&pid))
        .await?;
    Ok(Json(serde_json::json!({ "snapshots": snapshots })))
}

pub async fn create_project_snapshot(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(req): Json<CreateSnapshotRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let label = req.label.unwrap_or_else(|| "Manual snapshot".to_string());
    let trigger = req.trigger_type.unwrap_or_else(|| "manual".to_string());
    let model_info = req.model_info.unwrap_or_default();
    let snap = state
        .db
        .run_blocking(move |db| db.create_project_snapshot(&project_id, &label, &trigger, &model_info))
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(Json(serde_json::json!({ "snapshot": snap })))
}

pub async fn get_project_snapshot(
    State(state): State<AppState>,
    Path((project_id, snapshot_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let snap = state
        .db
        .run_blocking(move |db| db.get_project_snapshot(&project_id, &snapshot_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Snapshot not found"))?;
    Ok(Json(serde_json::to_value(snap).map_err(|e| ApiError::internal(e.to_string()))?))
}

pub async fn delete_project_snapshot(
    State(state): State<AppState>,
    Path((project_id, snapshot_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let deleted = state
        .db
        .run_blocking(move |db| db.delete_project_snapshot(&project_id, &snapshot_id))
        .await?;
    if !deleted {
        return Err(ApiError::not_found("Snapshot not found"));
    }
    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn restore_project_snapshot(
    State(state): State<AppState>,
    Path((project_id, snapshot_id)): Path<(String, String)>,
    Json(req): Json<RestoreSnapshotRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    let cue_ids = req.cue_ids;
    let res = state
        .db
        .run_blocking(move |db| {
            db.restore_project_snapshot(&pid, &snapshot_id, cue_ids.as_deref())
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Snapshot not found"))?;
    let reload_pid = project_id.clone();
    let cues = state
        .db
        .run_blocking(move |db| Ok(db.get_project(&reload_pid)?.map(|p| p.cues).unwrap_or_default()))
        .await?;
    Ok(Json(serde_json::json!({
        "status": "restored",
        "restored_count": res.restored_count,
        "skipped_locked_ids": res.skipped_locked_ids,
        "cues": cues,
    })))
}

#[cfg(test)]
mod tests {
    use super::CueUpdateRequest;

    #[test]
    fn cue_update_request_deserializes_explicit_null_speaker() {
        let omitted: CueUpdateRequest = serde_json::from_str(r#"{"text":"hi"}"#).unwrap();
        assert_eq!(omitted.speaker, None);

        let cleared: CueUpdateRequest = serde_json::from_str(r#"{"speaker":null}"#).unwrap();
        assert_eq!(cleared.speaker, Some(None));

        let set: CueUpdateRequest = serde_json::from_str(r#"{"speaker":"Alice"}"#).unwrap();
        assert_eq!(set.speaker, Some(Some("Alice".to_string())));
    }

    #[test]
    fn export_requests_default_bidi_rlm_anchor_to_true_and_respect_override() {
        use super::{ExportQuery, SaveSubtitleDiskRequest};
        use subnova_core::SubtitleCue;
        use subnova_subtitles::{serialize_subtitles, SerializeOptions, SubtitleFormat};

        let disk_default: SaveSubtitleDiskRequest = serde_json::from_str("{}").unwrap();
        assert!(disk_default.bidi_rlm_anchor);
        let disk_true: SaveSubtitleDiskRequest =
            serde_json::from_str(r#"{"bidi_rlm_anchor":true}"#).unwrap();
        assert!(disk_true.bidi_rlm_anchor);
        let disk_false: SaveSubtitleDiskRequest =
            serde_json::from_str(r#"{"bidi_rlm_anchor":false}"#).unwrap();
        assert!(!disk_false.bidi_rlm_anchor);

        let query_default: ExportQuery = serde_json::from_str("{}").unwrap();
        assert!(query_default.bidi_rlm_anchor);
        let query_true: ExportQuery =
            serde_json::from_str(r#"{"bidi_rlm_anchor":true}"#).unwrap();
        assert!(query_true.bidi_rlm_anchor);
        let query_false: ExportQuery =
            serde_json::from_str(r#"{"bidi_rlm_anchor":false}"#).unwrap();
        assert!(!query_false.bidi_rlm_anchor);

        let cue = SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 2000,
            text: "Hello!".to_string(),
            translated_text: r"{\an8}مرحبا!".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        };
        let ass = serialize_subtitles(SubtitleFormat::Ass, &[cue], &SerializeOptions::default());
        let dialogue = ass
            .lines()
            .find(|l| l.starts_with("Dialogue:"))
            .expect("expected dialogue line");
        assert!(
            dialogue.contains("{\\an8}\u{200F}مرحبا!\u{200F}"),
            "expected RLM anchor in serialized ASS: {dialogue}"
        );
    }

    #[tokio::test]
    async fn save_and_export_routes_preserve_rlm_anchor_and_clean_tatweel_by_default() {
        use super::{export_subtitle_download, save_subtitle_to_disk, ExportQuery, SaveSubtitleDiskRequest};
        use crate::state::AppState;
        use axum::extract::{Path, Query, State};
        use axum::Json;
        use http_body_util::BodyExt;
        use subnova_core::{AppConfig, Project, SubtitleCue};
        use subnova_db::Database;

        let tmp = tempfile::tempdir().unwrap();
        let config = AppConfig::for_test(tmp.path(), None);
        std::fs::create_dir_all(&config.data_dir).unwrap();
        let out_dir = tmp.path().join("exports");
        std::fs::create_dir_all(&out_dir).unwrap();

        let db = Database::open(&config.db_path()).unwrap();
        let project = Project {
            id: "proj-rlm-test".to_string(),
            name: "RLM Test".to_string(),
            work_id: None,
            series_bible_id: None,
            media_path: None,
            media_filename: None,
            media_duration_sec: None,
            source_dir: Some(out_dir.to_string_lossy().to_string()),
            original_filename: Some("episode.ass".to_string()),
            raw_ass_header: None,
            source_lang: "English".to_string(),
            target_lang: "Arabic".to_string(),
            style_preset: "modern_standard_arabic".to_string(),
            created_at: 0.0,
            updated_at: 0.0,
            cues: vec![
                SubtitleCue {
                    id: 1,
                    start_ms: 0,
                    end_ms: 2000,
                    text: "Hello Mikasa!".to_string(),
                    translated_text: r"{\an8}مرحبا ميـكاسا!\Nكيف حالك؟".to_string(),
                    style: Some("Default".to_string()),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 2,
                    start_ms: 2000,
                    end_ms: 4000,
                    text: "Opening lyric".to_string(),
                    translated_text: "Opening lyric".to_string(),
                    style: Some("OP_Rom".to_string()),
                    ..Default::default()
                },
                SubtitleCue {
                    id: 3,
                    start_ms: 4000,
                    end_ms: 6000,
                    text: r"{\p1}m 0 0 l 100 0 100 100{\p0}".to_string(),
                    translated_text: r"{\p1}m 0 0 l 100 0 100 100{\p0}".to_string(),
                    style: Some("Default".to_string()),
                    ..Default::default()
                },
            ],
            glossary: Vec::new(),
            speaker_map: Default::default(),
        };
        let pid = project.id.clone();
        db.run_blocking(move |d| d.create_project(&project))
            .await
            .unwrap();

        let state = AppState::new(config, db, None, false);

        let disk_req: SaveSubtitleDiskRequest =
            serde_json::from_value(serde_json::json!({
                "destination_dir": out_dir.to_string_lossy(),
                "custom_filename": "saved_out.ass"
            }))
            .unwrap();
        let disk_resp = save_subtitle_to_disk(State(state.clone()), Path(pid.clone()), Json(disk_req))
            .await
            .unwrap()
            .0;
        let saved_path = disk_resp["saved_path"].as_str().unwrap();
        let saved_ass = std::fs::read_to_string(saved_path).unwrap();

        let query: ExportQuery = serde_json::from_str("{}").unwrap();
        let dl_resp = export_subtitle_download(State(state), Path(pid), Query(query))
            .await
            .unwrap();
        let dl_bytes = dl_resp.into_body().collect().await.unwrap().to_bytes();
        let dl_ass = String::from_utf8(dl_bytes.to_vec()).unwrap();

        assert_eq!(saved_ass, dl_ass);

        let dialogues: Vec<&str> = saved_ass
            .lines()
            .filter(|l| l.starts_with("Dialogue:"))
            .collect();
        assert_eq!(dialogues.len(), 3);

        // Dialogue cue has RLM anchors on both lines and tatweel stripped from ميـكاسا -> ميكاسا
        assert!(
            dialogues[0].contains("{\\an8}\u{200F}مرحبا ميكاسا!\u{200F}\\N\u{200F}كيف حالك؟\u{200F}"),
            "expected RLM-anchored multiline dialogue with cleaned tatweel, got: {}",
            dialogues[0]
        );
        // OP_Rom cue must not gain RLM
        assert!(
            !dialogues[1].contains('\u{200F}'),
            "expected OP_Rom cue not to contain RLM: {}",
            dialogues[1]
        );
        // Vector drawing cue must not gain RLM
        assert!(
            !dialogues[2].contains('\u{200F}'),
            "expected vector drawing cue not to contain RLM: {}",
            dialogues[2]
        );
    }
}
