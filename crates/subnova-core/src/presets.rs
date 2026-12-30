use crate::models::{QAMode, TranslationPresetSetting};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const BATCH_SIZE_MIN: usize = 1;
pub const BATCH_SIZE_MAX: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationPresetSpec {
    pub id: String,
    pub label_en: String,
    pub label_ar: String,
    pub description_en: String,
    pub description_ar: String,
    pub batch_size: Option<usize>,
    pub prev_ctx: Option<usize>,
    pub next_ctx: Option<usize>,
    pub temperature: Option<f64>,
    pub repeat_penalty: Option<f64>,
    pub qa_mode: QAMode,
    pub glossary_injection: bool,
    pub rich_character_context: bool,
    #[serde(default)]
    pub auto_disable_prev_ctx_for_translategemma: bool,
    #[serde(default)]
    pub recommended_speaker_prepass: Option<bool>,
    #[serde(default)]
    pub recommended_second_pass_review: Option<bool>,
    #[serde(default)]
    pub recommended_review_flagged_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationSettings {
    pub translation_preset: TranslationPresetSetting,
    pub batch_size: usize,
}

impl Default for TranslationSettings {
    fn default() -> Self {
        Self {
            translation_preset: TranslationPresetSetting::Balanced,
            batch_size: 5,
        }
    }
}

pub fn all_translation_presets() -> Vec<TranslationPresetSpec> {
    vec![
        TranslationPresetSpec {
            id: "best_quality".to_string(),
            label_en: "Best Quality".to_string(),
            label_ar: "أعلى جودة".to_string(),
            description_en: "Single-cue high-precision translation with strict QA.".to_string(),
            description_ar: "ترجمة سطر بسطر بأعلى دقة مع تدقيق صارم.".to_string(),
            batch_size: Some(1),
            prev_ctx: Some(4),
            next_ctx: Some(2),
            temperature: Some(0.1),
            repeat_penalty: Some(1.06),
            qa_mode: QAMode::Strict,
            glossary_injection: true,
            rich_character_context: false,
            auto_disable_prev_ctx_for_translategemma: false,
            recommended_speaker_prepass: Some(true),
            recommended_second_pass_review: Some(true),
            recommended_review_flagged_only: Some(false),
        },
        TranslationPresetSpec {
            id: "balanced".to_string(),
            label_en: "Balanced".to_string(),
            label_ar: "متوازن".to_string(),
            description_en: "Balanced speed and context accuracy for general subtitles.".to_string(),
            description_ar: "توازن مثالي بين السرعة ودقة السياق.".to_string(),
            batch_size: Some(5),
            prev_ctx: Some(3),
            next_ctx: Some(1),
            temperature: Some(0.15),
            repeat_penalty: Some(1.05),
            qa_mode: QAMode::Standard,
            glossary_injection: true,
            rich_character_context: false,
            auto_disable_prev_ctx_for_translategemma: true,
            recommended_speaker_prepass: None,
            recommended_second_pass_review: None,
            recommended_review_flagged_only: None,
        },
        TranslationPresetSpec {
            id: "best_performance".to_string(),
            label_en: "Best Performance".to_string(),
            label_ar: "أقصى سرعة".to_string(),
            description_en: "Large batches for fast local or cloud throughput.".to_string(),
            description_ar: "دفعات كبيرة لأقصى سرعة ترجمة.".to_string(),
            batch_size: Some(15),
            prev_ctx: Some(0),
            next_ctx: Some(0),
            temperature: Some(0.15),
            repeat_penalty: Some(1.03),
            qa_mode: QAMode::Fast,
            glossary_injection: true,
            rich_character_context: false,
            auto_disable_prev_ctx_for_translategemma: false,
            recommended_speaker_prepass: Some(false),
            recommended_second_pass_review: Some(false),
            recommended_review_flagged_only: Some(false),
        },
        TranslationPresetSpec {
            id: "anime_context".to_string(),
            label_en: "Anime Context".to_string(),
            label_ar: "سياق الأنمي".to_string(),
            description_en: "Rich character voice profiles, sliding context, and strict QA.".to_string(),
            description_ar: "سياق غني للشخصيات والمصطلحات مع تدقيق صارم.".to_string(),
            batch_size: Some(8),
            prev_ctx: Some(4),
            next_ctx: Some(1),
            temperature: Some(0.2),
            repeat_penalty: Some(1.05),
            qa_mode: QAMode::Strict,
            glossary_injection: true,
            rich_character_context: true,
            auto_disable_prev_ctx_for_translategemma: false,
            recommended_speaker_prepass: Some(true),
            recommended_second_pass_review: Some(true),
            recommended_review_flagged_only: Some(true),
        },
        TranslationPresetSpec {
            id: "custom".to_string(),
            label_en: "Custom".to_string(),
            label_ar: "مخصص".to_string(),
            description_en: "User-defined batch size, context window, and sampling.".to_string(),
            description_ar: "إعدادات مخصصة بالكامل من المستخدم.".to_string(),
            batch_size: None,
            prev_ctx: None,
            next_ctx: None,
            temperature: None,
            repeat_penalty: None,
            qa_mode: QAMode::Standard,
            glossary_injection: true,
            rich_character_context: false,
            auto_disable_prev_ctx_for_translategemma: false,
            recommended_speaker_prepass: None,
            recommended_second_pass_review: None,
            recommended_review_flagged_only: None,
        },
    ]
}

pub fn load_translation_settings(path: &Path) -> TranslationSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return TranslationSettings::default();
    };
    let Ok(mut s) = serde_json::from_str::<TranslationSettings>(&raw) else {
        return TranslationSettings::default();
    };
    s.batch_size = s.batch_size.clamp(BATCH_SIZE_MIN, BATCH_SIZE_MAX);
    s
}

pub fn save_translation_settings(path: &Path, settings: &TranslationSettings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    crate::fs_atomic::atomic_write_bytes(path, json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_quality_preset_has_context_window() {
        let presets = all_translation_presets();
        let best = presets.iter().find(|p| p.id == "best_quality");
        assert!(best.is_some(), "best_quality preset should exist");
        if let Some(best) = best {
            assert_eq!(best.batch_size, Some(1));
            assert_eq!(best.prev_ctx, Some(4));
            assert_eq!(best.next_ctx, Some(2));
        }
    }
}
