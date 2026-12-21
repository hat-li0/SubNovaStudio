use crate::error::ApiError;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use std::time::Duration;
use subnova_ai::local::LocalAIAdapter;
use subnova_core::{
    now_unix_secs, CharacterCatchphrase, CharacterGender, CharacterRelationship, CharacterRole,
    EntryOrigin, MediaWorkType, ProviderId, SpeechFormality, TranslationConfig, WorkArchiveItem,
    WorkCharacter, WorkTerm,
};
use subnova_db::works_db::{export_work_csv_bom, str_to_term_category, WorkUpdatePatch};
use subnova_research::recognizer::generate_forbidden_transliterations;
use subnova_research::research_service::research_work;
use subnova_research::sources::ResearchEndpoints;

#[derive(Debug, Deserialize)]
pub struct ListWorksQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub media_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateWorkRequest {
    pub canonical_title: String,
    #[serde(default)]
    pub arabic_title: String,
    #[serde(default)]
    pub media_type: MediaWorkType,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub synopsis: String,
    #[serde(default)]
    pub world_rules: String,
    #[serde(default)]
    pub default_style_preset: Option<String>,
    #[serde(default)]
    pub cover_url: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateWorkRequest {
    pub canonical_title: Option<String>,
    pub arabic_title: Option<String>,
    pub media_type: Option<MediaWorkType>,
    pub aliases: Option<Vec<String>>,
    pub synopsis: Option<String>,
    pub world_rules: Option<String>,
    pub default_style_preset: Option<Option<String>>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MatchWorkRequest {
    pub filename_or_title: String,
}

#[derive(Debug, Deserialize)]
pub struct DeepResearchRequest {
    pub query: String,
    #[serde(default)]
    pub media_type: MediaWorkType,
    #[serde(default)]
    pub work_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default = "default_preview")]
    pub mode: String,
    #[serde(default)]
    pub config: Option<TranslationConfig>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub custom_urls: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub use_llm: bool,
}

fn default_preview() -> String {
    "preview".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct CharacterInputRequest {
    pub source_name: String,
    pub arabic_name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default = "default_unknown")]
    pub gender: String,
    #[serde(default = "default_supporting")]
    pub role: String,
    #[serde(default)]
    pub is_pinned: Option<bool>,
    #[serde(default)]
    pub personality: String,
    #[serde(default)]
    pub speech_style: String,
    #[serde(default = "default_casual")]
    pub formality: String,
    #[serde(default)]
    pub address_rules: String,
    #[serde(default)]
    pub relationships: Vec<CharacterRelationship>,
    #[serde(default)]
    pub catchphrases: Vec<CharacterCatchphrase>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub is_locked: Option<bool>,
}

fn default_unknown() -> String {
    "unknown".to_string()
}
fn default_supporting() -> String {
    "supporting".to_string()
}
fn default_casual() -> String {
    "casual".to_string()
}

#[derive(Debug, Deserialize)]
pub struct TermInputRequest {
    pub term: String,
    pub target: String,
    #[serde(default)]
    pub plural_term: String,
    #[serde(default)]
    pub plural_target: String,
    #[serde(default = "default_term_cat")]
    pub category: String,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub forbidden_alternatives: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_forbidden: bool,
    #[serde(default)]
    pub is_locked: Option<bool>,
}

fn default_term_cat() -> String {
    "term".to_string()
}

#[derive(Debug, Deserialize)]
pub struct ImportWorksRequest {
    pub payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct ExportWorkQuery {
    #[serde(default = "default_json")]
    pub format: String,
}

fn default_json() -> String {
    "json".to_string()
}

pub async fn list_works(
    State(state): State<AppState>,
    Query(query): Query<ListWorksQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let q = query.q;
    let mt = query.media_type;
    let works = state
        .db
        .run_blocking(move |db| db.list_works(q.as_deref(), mt.as_deref()))
        .await?;
    let total = works.len();
    Ok(Json(serde_json::json!({
        "works": works,
        "total": total,
    })))
}

pub async fn create_work(
    State(state): State<AppState>,
    Json(req): Json<CreateWorkRequest>,
) -> Result<Json<WorkArchiveItem>, ApiError> {
    let title = req.canonical_title.trim();
    if title.is_empty() {
        return Err(ApiError::bad_request("canonical_title cannot be empty"));
    }
    let now = now_unix_secs();
    let item = WorkArchiveItem {
        id: uuid::Uuid::new_v4().to_string(),
        canonical_title: title.to_string(),
        arabic_title: req.arabic_title.trim().to_string(),
        media_type: req.media_type,
        aliases: req.aliases,
        synopsis: req.synopsis,
        world_rules: req.world_rules,
        default_style_preset: req.default_style_preset,
        cover_url: req.cover_url,
        sources: Vec::new(),
        origin: EntryOrigin::Manual,
        characters: Vec::new(),
        terms: Vec::new(),
        created_at: now,
        updated_at: now,
        last_researched_at: None,
    };
    let item_to_save = item.clone();
    state
        .db
        .run_blocking(move |db| db.save_work(&item_to_save))
        .await?;
    Ok(Json(item))
}

pub async fn get_work(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
) -> Result<Json<WorkArchiveItem>, ApiError> {
    let work = state
        .db
        .run_blocking(move |db| db.get_work(&work_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;
    Ok(Json(work))
}

pub async fn update_work(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Json(req): Json<UpdateWorkRequest>,
) -> Result<Json<WorkArchiveItem>, ApiError> {
    let patch = WorkUpdatePatch {
        canonical_title: req.canonical_title,
        arabic_title: req.arabic_title,
        media_type: req.media_type,
        aliases: req.aliases,
        synopsis: req.synopsis,
        world_rules: req.world_rules,
        default_style_preset: req.default_style_preset,
        cover_url: req.cover_url,
    };
    let updated = state
        .db
        .run_blocking(move |db| db.update_work(&work_id, patch))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;
    Ok(Json(updated))
}

pub async fn delete_work(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let wid = work_id.clone();
    let deleted = state
        .db
        .run_blocking(move |db| db.delete_work(&wid))
        .await?;
    if !deleted {
        return Err(ApiError::not_found("Work not found"));
    }
    Ok(Json(serde_json::json!({
        "success": true,
        "work_id": work_id,
    })))
}

pub async fn match_work(
    State(state): State<AppState>,
    Json(req): Json<MatchWorkRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let cleaned = subnova_research::recognizer::clean_media_title(&req.filename_or_title);
    let candidate = if cleaned.is_empty() {
        req.filename_or_title.clone()
    } else {
        cleaned
    };
    let raw_title = req.filename_or_title;
    let work = state
        .db
        .run_blocking(move |db| match db.match_work_item_by_title(&candidate)? {
            Some(w) => Ok(Some(w)),
            None => db.match_work_item_by_title(&raw_title),
        })
        .await?;
    Ok(Json(serde_json::json!({
        "matched": work.is_some(),
        "work": work,
    })))
}

fn is_embedding_model_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.contains("embed") || lower.contains("bge-") || lower.contains("nomic")
}

pub(crate) async fn resolve_active_research_config(
    explicit: Option<&TranslationConfig>,
    probe_local_ai: bool,
) -> Option<TranslationConfig> {
    if let Some(cfg) = explicit {
        if !cfg.model.trim().is_empty() {
            return Some(cfg.clone());
        }
    }
    if !probe_local_ai {
        return None;
    }

    let lm_fut = async {
        let adapter = LocalAIAdapter::new(
            ProviderId::Lmstudio,
            Some("http://127.0.0.1:1234/v1"),
            None,
        )
        .ok()?;
        let res = tokio::time::timeout(
            Duration::from_millis(1500),
            adapter.list_models_detailed(),
        )
        .await
        .ok()?
        .ok()?;
        if res.error.is_some() {
            return None;
        }
        let loaded = res
            .model_details
            .iter()
            .find(|m| {
                m.loaded == Some(true)
                    && m.model_type.as_deref() != Some("embeddings")
                    && !is_embedding_model_id(&m.id)
            })
            .map(|m| m.id.clone());
        let first = res
            .models
            .into_iter()
            .find(|id| !is_embedding_model_id(id));
        loaded.or(first).map(|model| (ProviderId::Lmstudio, "http://127.0.0.1:1234/v1", model))
    };

    let ollama_fut = async {
        let adapter =
            LocalAIAdapter::new(ProviderId::Ollama, Some("http://127.0.0.1:11434"), None).ok()?;
        let res = tokio::time::timeout(
            Duration::from_millis(1500),
            adapter.list_models_detailed(),
        )
        .await
        .ok()?
        .ok()?;
        if res.error.is_some() {
            return None;
        }
        let first = res
            .models
            .into_iter()
            .find(|id| !is_embedding_model_id(id));
        first.map(|model| (ProviderId::Ollama, "http://127.0.0.1:11434", model))
    };

    let (lm_res, ollama_res) = tokio::join!(lm_fut, ollama_fut);
    let (provider, endpoint, model) = lm_res.or(ollama_res)?;
    serde_json::from_value(serde_json::json!({
        "provider": provider,
        "endpoint_url": endpoint,
        "model": model,
    }))
    .ok()
}

pub async fn research_work_endpoint(
    State(state): State<AppState>,
    Json(req): Json<DeepResearchRequest>,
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

    let dialogue_lines: Vec<String> = if let Some(ref pid) = req.project_id {
        let pid_clone = pid.clone();
        state
            .db
            .run_blocking(move |db| db.get_project(&pid_clone))
            .await?
            .map(|p| p.cues.into_iter().take(30).map(|c| c.text).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let resolved_cfg = if req.use_llm {
        resolve_active_research_config(req.config.as_ref(), state.probe_local_ai).await
    } else {
        None
    };

    let custom_urls = req.custom_urls.unwrap_or_default();
    let endpoints = ResearchEndpoints::default();
    let research_fut = research_work(
        &req.query,
        req.media_type,
        &custom_urls,
        &dialogue_lines,
        req.use_llm,
        resolved_cfg.as_ref(),
        &state.vault,
        &endpoints,
    );

    let researched = match token {
        Some(tok) => {
            tokio::select! {
                _ = tok.cancelled() => {
                    if let Some(ref tid) = task_id {
                        state.task_registry.remove(tid).await;
                    }
                    return Err(ApiError::cancelled("Research cancelled"));
                }
                res = research_fut => res,
            }
        }
        None => research_fut.await,
    };

    if let Some(ref tid) = task_id {
        state.task_registry.remove(tid).await;
    }

    let mode = req.mode.trim().to_ascii_lowercase();
    match mode.as_str() {
        "save" => {
            let researched_to_save = researched.clone();
            let pid_opt = req.project_id.clone();
            state
                .db
                .run_blocking(move |db| {
                    db.save_work(&researched_to_save)?;
                    if let Some(ref pid) = pid_opt {
                        let _ = db.link_project_to_work(&researched_to_save.id, pid);
                    }
                    Ok(())
                })
                .await?;
            Ok(Json(serde_json::json!({
                "status": "success",
                "mode": "save",
                "work": researched,
                "merge_summary": null,
            })))
        }
        "merge" => {
            let wid = req
                .work_id
                .clone()
                .ok_or_else(|| ApiError::bad_request("work_id required for merge mode"))?;
            let (merged, summary) = state
                .db
                .run_blocking(move |db| db.merge_research_into_work(&wid, &researched))
                .await?
                .ok_or_else(|| ApiError::not_found("Target work not found"))?;
            Ok(Json(serde_json::json!({
                "status": "success",
                "mode": "merge",
                "work": merged,
                "merge_summary": summary,
            })))
        }
        _ => Ok(Json(serde_json::json!({
            "status": "success",
            "mode": "preview",
            "work": researched,
            "merge_summary": null,
        }))),
    }
}

pub async fn merge_work_endpoint(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Json(incoming): Json<WorkArchiveItem>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (merged, summary) = state
        .db
        .run_blocking(move |db| db.merge_research_into_work(&work_id, &incoming))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;
    Ok(Json(serde_json::json!({
        "status": "success",
        "work": merged,
        "merge_summary": summary,
    })))
}

pub async fn add_work_character(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Json(req): Json<CharacterInputRequest>,
) -> Result<Json<WorkCharacter>, ApiError> {
    let src = req.source_name.trim();
    if src.is_empty() {
        return Err(ApiError::bad_request("source_name cannot be empty"));
    }
    let now = now_unix_secs();
    let ch = WorkCharacter {
        id: uuid::Uuid::new_v4().to_string(),
        work_id: work_id.clone(),
        source_name: src.to_string(),
        arabic_name: req.arabic_name.trim().to_string(),
        aliases: req.aliases,
        gender: CharacterGender::normalize(&req.gender),
        role: CharacterRole::normalize(&req.role),
        is_pinned: req.is_pinned.unwrap_or(false),
        personality: req.personality,
        speech_style: req.speech_style,
        formality: SpeechFormality::normalize(&req.formality),
        address_rules: req.address_rules,
        relationships: req.relationships,
        catchphrases: req.catchphrases,
        notes: req.notes,
        origin: EntryOrigin::Manual,
        is_locked: req.is_locked.unwrap_or(false),
        created_at: now,
        updated_at: now,
    };
    let ch_to_save = ch.clone();
    let found = state
        .db
        .run_blocking(move |db| {
            if db.get_work(&work_id)?.is_none() {
                return Ok(false);
            }
            db.upsert_work_character(&ch_to_save)?;
            Ok(true)
        })
        .await?;
    if !found {
        return Err(ApiError::not_found("Work not found"));
    }
    Ok(Json(ch))
}

pub async fn update_work_character(
    State(state): State<AppState>,
    Path((work_id, char_id)): Path<(String, String)>,
    Json(req): Json<CharacterInputRequest>,
) -> Result<Json<WorkCharacter>, ApiError> {
    let wid = work_id.clone();
    let work = state
        .db
        .run_blocking(move |db| db.get_work(&wid))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;
    let existing = work
        .characters
        .into_iter()
        .find(|c| c.id == char_id)
        .ok_or_else(|| ApiError::not_found("Character not found"))?;

    let now = now_unix_secs();
    let updated = WorkCharacter {
        id: char_id,
        work_id,
        source_name: req.source_name.trim().to_string(),
        arabic_name: req.arabic_name.trim().to_string(),
        aliases: req.aliases,
        gender: CharacterGender::normalize(&req.gender),
        role: CharacterRole::normalize(&req.role),
        is_pinned: req.is_pinned.unwrap_or(existing.is_pinned),
        personality: req.personality,
        speech_style: req.speech_style,
        formality: SpeechFormality::normalize(&req.formality),
        address_rules: req.address_rules,
        relationships: req.relationships,
        catchphrases: req.catchphrases,
        notes: req.notes,
        origin: existing.origin,
        is_locked: req.is_locked.unwrap_or(existing.is_locked),
        created_at: existing.created_at,
        updated_at: now,
    };
    let updated_to_save = updated.clone();
    state
        .db
        .run_blocking(move |db| db.upsert_work_character(&updated_to_save))
        .await?;
    Ok(Json(updated))
}

pub async fn delete_work_character(
    State(state): State<AppState>,
    Path((work_id, char_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ok = state
        .db
        .run_blocking(move |db| db.delete_work_character(&work_id, &char_id))
        .await?;
    if !ok {
        return Err(ApiError::not_found("Character not found"));
    }
    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn add_work_term(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Json(req): Json<TermInputRequest>,
) -> Result<Json<WorkTerm>, ApiError> {
    let term = req.term.trim();
    let target = req.target.trim();
    if term.is_empty() || target.is_empty() {
        return Err(ApiError::bad_request("term and target cannot be empty"));
    }

    let mut forbidden = req.forbidden_alternatives;
    if req.auto_forbidden {
        for f in generate_forbidden_transliterations(term, target, &req.plural_term) {
            if !forbidden.contains(&f) {
                forbidden.push(f);
            }
        }
    }

    let now = now_unix_secs();
    let item = WorkTerm {
        id: uuid::Uuid::new_v4().to_string(),
        work_id: work_id.clone(),
        term: term.to_string(),
        target: target.to_string(),
        plural_term: req.plural_term,
        plural_target: req.plural_target,
        category: str_to_term_category(&req.category),
        gender: req.gender,
        notes: req.notes,
        forbidden_alternatives: forbidden,
        origin: EntryOrigin::Manual,
        is_locked: req.is_locked.unwrap_or(false),
        created_at: now,
        updated_at: now,
    };
    let item_to_save = item.clone();
    let found = state
        .db
        .run_blocking(move |db| {
            if db.get_work(&work_id)?.is_none() {
                return Ok(false);
            }
            db.upsert_work_term(&item_to_save)?;
            Ok(true)
        })
        .await?;
    if !found {
        return Err(ApiError::not_found("Work not found"));
    }
    Ok(Json(item))
}

pub async fn update_work_term(
    State(state): State<AppState>,
    Path((work_id, term_id)): Path<(String, String)>,
    Json(req): Json<TermInputRequest>,
) -> Result<Json<WorkTerm>, ApiError> {
    let wid = work_id.clone();
    let work = state
        .db
        .run_blocking(move |db| db.get_work(&wid))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;
    let existing = work
        .terms
        .into_iter()
        .find(|t| t.id == term_id)
        .ok_or_else(|| ApiError::not_found("Term not found"))?;

    let term = req.term.trim();
    let target = req.target.trim();
    let mut forbidden = req.forbidden_alternatives;
    if req.auto_forbidden {
        for f in generate_forbidden_transliterations(term, target, &req.plural_term) {
            if !forbidden.contains(&f) {
                forbidden.push(f);
            }
        }
    }

    let now = now_unix_secs();
    let updated = WorkTerm {
        id: term_id,
        work_id,
        term: term.to_string(),
        target: target.to_string(),
        plural_term: req.plural_term,
        plural_target: req.plural_target,
        category: str_to_term_category(&req.category),
        gender: req.gender,
        notes: req.notes,
        forbidden_alternatives: forbidden,
        origin: existing.origin,
        is_locked: req.is_locked.unwrap_or(existing.is_locked),
        created_at: existing.created_at,
        updated_at: now,
    };
    let updated_to_save = updated.clone();
    state
        .db
        .run_blocking(move |db| db.upsert_work_term(&updated_to_save))
        .await?;
    Ok(Json(updated))
}

pub async fn delete_work_term(
    State(state): State<AppState>,
    Path((work_id, term_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let ok = state
        .db
        .run_blocking(move |db| db.delete_work_term(&work_id, &term_id))
        .await?;
    if !ok {
        return Err(ApiError::not_found("Term not found"));
    }
    Ok(Json(serde_json::json!({ "success": true })))
}

pub async fn link_project_to_work(
    State(state): State<AppState>,
    Path((work_id, project_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let wid = work_id.clone();
    let pid = project_id.clone();
    let res = state
        .db
        .run_blocking(move |db| {
            let Some(work) = db.get_work(&wid)? else {
                return Ok(Err("Work not found"));
            };
            if !db.link_project_to_work(&wid, &pid)? {
                return Ok(Err("Project not found"));
            }
            Ok(Ok(work))
        })
        .await?;
    let work = res.map_err(ApiError::not_found)?;
    Ok(Json(serde_json::json!({
        "status": "linked",
        "work_id": work_id,
        "project_id": project_id,
        "work": work,
    })))
}

pub async fn unlink_project_from_work(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pid = project_id.clone();
    if !state
        .db
        .run_blocking(move |db| db.unlink_project_from_work(&pid))
        .await?
    {
        return Err(ApiError::not_found("Project not found"));
    }
    Ok(Json(serde_json::json!({
        "status": "unlinked",
        "project_id": project_id,
    })))
}

pub async fn import_works_json(
    State(state): State<AppState>,
    Json(req): Json<ImportWorksRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let items: Vec<WorkArchiveItem> = if req.payload.is_array() {
        serde_json::from_value(req.payload)
            .map_err(|e| ApiError::bad_request(format!("Invalid works array: {e}")))?
    } else if let Some(arr) = req.payload.get("works").and_then(|v| v.as_array()) {
        serde_json::from_value(serde_json::Value::Array(arr.clone()))
            .map_err(|e| ApiError::bad_request(format!("Invalid works list: {e}")))?
    } else {
        let single: WorkArchiveItem = serde_json::from_value(req.payload)
            .map_err(|e| ApiError::bad_request(format!("Invalid work payload: {e}")))?;
        vec![single]
    };

    let saved = state
        .db
        .run_blocking(move |db| {
            let mut saved = Vec::with_capacity(items.len());
            for mut w in items {
                if w.id.trim().is_empty() {
                    w.id = uuid::Uuid::new_v4().to_string();
                }
                db.save_work(&w)?;
                saved.push(w);
            }
            Ok(saved)
        })
        .await?;

    Ok(Json(serde_json::json!({
        "status": "success",
        "imported_count": saved.len(),
        "works": saved,
    })))
}

pub async fn export_work(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Query(query): Query<ExportWorkQuery>,
) -> Result<Response, ApiError> {
    let work = state
        .db
        .run_blocking(move |db| db.get_work(&work_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;

    if query.format.eq_ignore_ascii_case("csv") {
        let csv_bytes = export_work_csv_bom(&work);
        let mut resp = Response::new(Body::from(csv_bytes));
        *resp.status_mut() = StatusCode::OK;
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        );
        resp.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=\"work_glossary.csv\""),
        );
        return Ok(resp);
    }

    let json_bytes =
        serde_json::to_vec_pretty(&work).map_err(|e| ApiError::internal(e.to_string()))?;
    let mut resp = Response::new(Body::from(json_bytes));
    *resp.status_mut() = StatusCode::OK;
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"work_archive.json\""),
    );
    Ok(resp)
}

#[derive(Debug, Deserialize)]
pub struct WorkTmQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default = "default_true")]
    pub approved_only: bool,
    #[serde(default = "default_tm_limit")]
    pub limit: usize,
}

fn default_tm_limit() -> usize {
    50
}

#[derive(Debug, Deserialize)]
pub struct WorkHarvestQuery {
    #[serde(default)]
    pub approved_only: bool,
    #[serde(default = "default_min_occ")]
    pub min_occurrences: usize,
}

fn default_min_occ() -> usize {
    2
}

#[derive(Debug, Deserialize)]
pub struct PromoteTermInput {
    pub term: String,
    pub target: String,
    #[serde(default = "default_term_cat")]
    pub category: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub is_locked: bool,
}

#[derive(Debug, Deserialize)]
pub struct PromoteTermsRequest {
    pub terms: Vec<PromoteTermInput>,
}

pub async fn search_work_tm(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Query(query): Query<WorkTmQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let check_id = work_id.clone();
    state
        .db
        .run_blocking(move |db| db.get_work(&check_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;
    let wid = work_id.clone();
    let q = query.q;
    let approved_only = query.approved_only;
    let limit = query.limit;
    let hits = state
        .db
        .run_blocking(move |db| db.search_work_translation_memory(&wid, &q, approved_only, limit))
        .await?;
    let total = hits.len();
    Ok(Json(serde_json::json!({
        "work_id": work_id,
        "hits": hits,
        "total": total,
    })))
}

pub async fn harvest_work_glossary(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Query(query): Query<WorkHarvestQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let load_id = work_id.clone();
    let work = state
        .db
        .run_blocking(move |db| db.get_work(&load_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;

    let wid = work_id.clone();
    let approved_only = query.approved_only;
    let (episodes_scanned, raw_pairs) = state
        .db
        .run_blocking(move |db| db.load_work_cue_pairs(&wid, approved_only))
        .await?;

    let compiled = subnova_core::compile_work_context(&work, &[]);
    let mut tracker = subnova_ai::continuity::EpisodeContinuityTracker::new(&compiled.glossary);
    let clean_pairs: Vec<(String, String)> = raw_pairs
        .iter()
        .map(|(src, tr)| {
            let (cs, _) = subnova_subtitles::formatting::extract_clean_dialogue(src);
            let (ct, _) = subnova_subtitles::formatting::extract_clean_dialogue(tr);
            (cs, ct)
        })
        .filter(|(cs, ct)| !cs.trim().is_empty() && !ct.trim().is_empty())
        .collect();
    let cues_scanned = clean_pairs.len();
    tracker.observe_batch(&clean_pairs);
    let candidates = tracker.harvest_candidates(query.min_occurrences);

    Ok(Json(serde_json::json!({
        "work_id": work_id,
        "episodes_scanned": episodes_scanned,
        "cues_scanned": cues_scanned,
        "candidates": candidates,
    })))
}

pub async fn promote_harvested_terms(
    State(state): State<AppState>,
    Path(work_id): Path<String>,
    Json(req): Json<PromoteTermsRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let check_id = work_id.clone();
    state
        .db
        .run_blocking(move |db| db.get_work(&check_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Work not found"))?;

    let now = now_unix_secs();
    let work_terms: Vec<WorkTerm> = req
        .terms
        .into_iter()
        .map(|t| WorkTerm {
            id: uuid::Uuid::new_v4().to_string(),
            work_id: work_id.clone(),
            term: t.term,
            target: t.target,
            plural_term: String::new(),
            plural_target: String::new(),
            category: str_to_term_category(&t.category),
            gender: None,
            notes: t.notes,
            forbidden_alternatives: Vec::new(),
            origin: EntryOrigin::Manual,
            is_locked: t.is_locked,
            created_at: now,
            updated_at: now,
        })
        .collect();

    let wid = work_id.clone();
    let (added, skipped_duplicates) = state
        .db
        .run_blocking(move |db| db.promote_work_terms(&wid, &work_terms))
        .await?;
    let reload_id = work_id.clone();
    let work = state
        .db
        .run_blocking(move |db| db.get_work(&reload_id))
        .await?;

    Ok(Json(serde_json::json!({
        "added": added,
        "skipped_duplicates": skipped_duplicates,
        "work": work,
    })))
}
