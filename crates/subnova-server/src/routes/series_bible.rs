use crate::error::ApiError;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use subnova_core::{
    now_unix_secs, CharacterCard, ImportFromWorkRequest, ImportFromWorkSummary, SeriesBible,
};
use subnova_db::series_bible_db::ImportFromWorkError;

#[derive(Debug, Deserialize)]
pub struct CreateSeriesBibleRequest {
    pub title: String,
    #[serde(default)]
    pub arabic_title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub world_notes: String,
    #[serde(default = "default_formality")]
    pub default_formality: String,
    #[serde(default)]
    pub characters: Vec<CharacterCardInput>,
}

fn default_formality() -> String {
    "casual".to_string()
}

fn default_gender() -> String {
    "unknown".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct UpdateSeriesBibleRequest {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub arabic_title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub world_notes: Option<String>,
    #[serde(default)]
    pub default_formality: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CharacterCardInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub arabic_name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default = "default_gender")]
    pub gender: String,
    #[serde(default)]
    pub pronoun_lock: String,
    #[serde(default = "default_formality")]
    pub speech_register: String,
    #[serde(default)]
    pub addressing_notes: String,
    #[serde(default)]
    pub relationship_notes: String,
    #[serde(default = "default_true")]
    pub is_locked: bool,
}

#[derive(Debug, Deserialize)]
pub struct BindProjectSeriesBibleRequest {
    pub project_id: String,
    #[serde(default)]
    pub series_bible_id: Option<String>,
}

pub fn series_bible_router() -> Router<AppState> {
    Router::new()
        .route(
            "/series-bibles",
            get(list_series_bibles).post(create_series_bible),
        )
        .route(
            "/series-bibles/bind-project",
            post(bind_project_series_bible),
        )
        .route(
            "/series-bibles/import-from-work",
            post(import_series_bible_from_work),
        )
        .route(
            "/series-bibles/:bible_id",
            get(get_series_bible)
                .put(update_series_bible)
                .delete(delete_series_bible),
        )
        .route(
            "/series-bibles/:bible_id/characters",
            post(upsert_character_card),
        )
        .route(
            "/series-bibles/:bible_id/characters/:char_id",
            delete(delete_character_card),
        )
}

pub async fn list_series_bibles(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let bibles = state
        .db
        .run_blocking(|db| db.list_series_bibles())
        .await?;
    Ok(Json(serde_json::json!({ "bibles": bibles })))
}

pub async fn create_series_bible(
    State(state): State<AppState>,
    Json(req): Json<CreateSeriesBibleRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let title = req.title.trim().to_string();
    if title.is_empty() {
        return Err(ApiError::bad_request("Series bible title must not be empty"));
    }
    let now = now_unix_secs();
    let bible_id = uuid::Uuid::new_v4().to_string();
    let characters = req
        .characters
        .into_iter()
        .filter(|c| !c.name.trim().is_empty())
        .map(|c| CharacterCard {
            id: c
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            bible_id: bible_id.clone(),
            name: c.name.trim().to_string(),
            arabic_name: c.arabic_name.trim().to_string(),
            aliases: c.aliases,
            gender: c.gender,
            pronoun_lock: c.pronoun_lock,
            speech_register: c.speech_register,
            addressing_notes: c.addressing_notes,
            relationship_notes: c.relationship_notes,
            is_locked: c.is_locked,
            created_at: now,
            updated_at: now,
        })
        .collect();

    let bible = SeriesBible {
        id: bible_id,
        title,
        arabic_title: req.arabic_title.trim().to_string(),
        description: req.description,
        world_notes: req.world_notes,
        default_formality: req.default_formality,
        characters,
        created_at: now,
        updated_at: now,
    };

    let created = state
        .db
        .run_blocking(move |db| db.create_series_bible(&bible))
        .await?;
    Ok(Json(serde_json::json!({ "bible": created })))
}

pub async fn get_series_bible(
    State(state): State<AppState>,
    Path(bible_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let bible = state
        .db
        .run_blocking(move |db| db.get_series_bible(&bible_id))
        .await?
        .ok_or_else(|| ApiError::not_found("Series bible not found"))?;
    Ok(Json(serde_json::json!({ "bible": bible })))
}

pub async fn update_series_bible(
    State(state): State<AppState>,
    Path(bible_id): Path<String>,
    Json(req): Json<UpdateSeriesBibleRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let updated = state
        .db
        .run_blocking(move |db| {
            let Some(mut existing) = db.get_series_bible(&bible_id)? else {
                return Ok(None);
            };
            if let Some(t) = req.title.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                existing.title = t;
            }
            if let Some(v) = req.arabic_title {
                existing.arabic_title = v.trim().to_string();
            }
            if let Some(v) = req.description {
                existing.description = v;
            }
            if let Some(v) = req.world_notes {
                existing.world_notes = v;
            }
            if let Some(v) = req.default_formality {
                existing.default_formality = v;
            }
            db.update_series_bible(&existing)
        })
        .await?
        .ok_or_else(|| ApiError::not_found("Series bible not found"))?;
    Ok(Json(serde_json::json!({ "bible": updated })))
}

pub async fn delete_series_bible(
    State(state): State<AppState>,
    Path(bible_id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let deleted = state
        .db
        .run_blocking(move |db| db.delete_series_bible(&bible_id))
        .await?;
    Ok(Json(serde_json::json!({ "deleted": deleted })))
}

pub async fn upsert_character_card(
    State(state): State<AppState>,
    Path(bible_id): Path<String>,
    Json(req): Json<CharacterCardInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("Character name must not be empty"));
    }
    let bid_check = bible_id.clone();
    let exists = state
        .db
        .run_blocking(move |db| Ok(db.get_series_bible(&bid_check)?.is_some()))
        .await?;
    if !exists {
        return Err(ApiError::not_found("Series bible not found"));
    }
    let now = now_unix_secs();
    let card = CharacterCard {
        id: req
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        bible_id,
        name,
        arabic_name: req.arabic_name.trim().to_string(),
        aliases: req.aliases,
        gender: req.gender,
        pronoun_lock: req.pronoun_lock,
        speech_register: req.speech_register,
        addressing_notes: req.addressing_notes,
        relationship_notes: req.relationship_notes,
        is_locked: req.is_locked,
        created_at: now,
        updated_at: now,
    };
    let saved = state
        .db
        .run_blocking(move |db| db.upsert_character_card(&card))
        .await?;
    Ok(Json(serde_json::json!({ "character": saved })))
}

pub async fn delete_character_card(
    State(state): State<AppState>,
    Path((bible_id, char_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let deleted = state
        .db
        .run_blocking(move |db| db.delete_character_card(&bible_id, &char_id))
        .await?;
    Ok(Json(serde_json::json!({ "deleted": deleted })))
}

pub async fn bind_project_series_bible(
    State(state): State<AppState>,
    Json(req): Json<BindProjectSeriesBibleRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let project_id = req.project_id.trim().to_string();
    if project_id.is_empty() {
        return Err(ApiError::bad_request("project_id must not be empty"));
    }
    let bible_id = req
        .series_bible_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let pid_for_db = project_id.clone();
    let bid_for_db = bible_id.clone();
    let bound = state
        .db
        .run_blocking(move |db| {
            if let Some(ref bid) = bid_for_db {
                if db.get_series_bible(bid)?.is_none() {
                    return Ok(None);
                }
            }
            let ok = db.bind_project_series_bible(&pid_for_db, bid_for_db.as_deref())?;
            Ok(Some(ok))
        })
        .await?;

    match bound {
        None => Err(ApiError::not_found("Series bible not found")),
        Some(false) => Err(ApiError::not_found("Project not found")),
        Some(true) => Ok(Json(serde_json::json!({
            "project_id": project_id,
            "series_bible_id": bible_id,
        }))),
    }
}

pub async fn import_series_bible_from_work(
    State(state): State<AppState>,
    Json(req): Json<ImportFromWorkRequest>,
) -> Result<Json<ImportFromWorkSummary>, ApiError> {
    if req.work_id.trim().is_empty() {
        return Err(ApiError::bad_request("work_id must not be empty"));
    }
    let result = state
        .db
        .run_blocking(move |db| db.import_series_bible_from_work(&req))
        .await?;
    match result {
        Ok(summary) => Ok(Json(summary)),
        Err(ImportFromWorkError::WorkNotFound(_)) => {
            Err(ApiError::not_found("Work archive entry not found"))
        }
        Err(ImportFromWorkError::TargetBibleNotFound(_)) => {
            Err(ApiError::not_found("Target series bible not found"))
        }
    }
}
