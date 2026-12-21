use crate::models::now_unix_secs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MediaWorkType {
    #[default]
    Anime,
    Series,
    Movie,
    Game,
    Manga,
    Documentary,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CharacterGender {
    Male,
    Female,
    Neutral,
    #[default]
    Unknown,
}

impl CharacterGender {
    pub fn normalize(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "male" | "m" | "man" | "boy" | "ذكر" | "مذكر" => Self::Male,
            "female" | "f" | "woman" | "girl" | "أنثى" | "مؤنث" => Self::Female,
            "neutral" | "non-binary" | "nonbinary" | "محايد" => Self::Neutral,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CharacterRole {
    Main,
    #[default]
    Supporting,
    Antagonist,
    Minor,
}

impl CharacterRole {
    pub fn normalize(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "main" | "protagonist" | "lead" | "رئيسية" => Self::Main,
            "antagonist" | "villain" | "خصم" => Self::Antagonist,
            "minor" | "background" | "ثانوية" => Self::Minor,
            _ => Self::Supporting,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpeechFormality {
    Formal,
    Royal,
    #[default]
    Casual,
    Slang,
    Archaic,
    Childlike,
    Military,
    Stoic,
    Polite,
}

impl SpeechFormality {
    pub fn normalize(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "formal" => Self::Formal,
            "royal" => Self::Royal,
            "slang" => Self::Slang,
            "archaic" => Self::Archaic,
            "childlike" => Self::Childlike,
            "military" => Self::Military,
            "stoic" => Self::Stoic,
            "polite" => Self::Polite,
            _ => Self::Casual,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EntryOrigin {
    Internet,
    #[default]
    Manual,
    Hybrid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TermCategory {
    #[default]
    Term,
    Location,
    Organization,
    Ability,
    Title,
    Honorific,
    Catchphrase,
    Forbidden,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CharacterRelationship {
    pub target_name: String,
    pub relation: String,
    #[serde(default)]
    pub address_style: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CharacterCatchphrase {
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkCharacter {
    pub id: String,
    pub work_id: String,
    pub source_name: String,
    pub arabic_name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub gender: CharacterGender,
    #[serde(default)]
    pub role: CharacterRole,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub personality: String,
    #[serde(default)]
    pub speech_style: String,
    #[serde(default)]
    pub formality: SpeechFormality,
    #[serde(default)]
    pub address_rules: String,
    #[serde(default)]
    pub relationships: Vec<CharacterRelationship>,
    #[serde(default)]
    pub catchphrases: Vec<CharacterCatchphrase>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub origin: EntryOrigin,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkTerm {
    pub id: String,
    pub work_id: String,
    pub term: String,
    pub target: String,
    #[serde(default)]
    pub plural_term: String,
    #[serde(default)]
    pub plural_target: String,
    #[serde(default)]
    pub category: TermCategory,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub forbidden_alternatives: Vec<String>,
    #[serde(default)]
    pub origin: EntryOrigin,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkSourceRef {
    pub provider: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default = "now_unix_secs")]
    pub fetched_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkArchiveItem {
    pub id: String,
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
    #[serde(default)]
    pub sources: Vec<WorkSourceRef>,
    #[serde(default)]
    pub origin: EntryOrigin,
    #[serde(default)]
    pub characters: Vec<WorkCharacter>,
    #[serde(default)]
    pub terms: Vec<WorkTerm>,
    #[serde(default = "now_unix_secs")]
    pub created_at: f64,
    #[serde(default = "now_unix_secs")]
    pub updated_at: f64,
    #[serde(default)]
    pub last_researched_at: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkSummary {
    pub id: String,
    pub canonical_title: String,
    pub arabic_title: String,
    pub media_type: MediaWorkType,
    pub aliases: Vec<String>,
    pub synopsis: String,
    pub world_rules: String,
    pub default_style_preset: Option<String>,
    pub cover_url: String,
    pub sources: Vec<WorkSourceRef>,
    pub origin: EntryOrigin,
    pub character_count: usize,
    pub unknown_gender_count: usize,
    pub term_count: usize,
    pub created_at: f64,
    pub updated_at: f64,
    pub last_researched_at: Option<f64>,
}
