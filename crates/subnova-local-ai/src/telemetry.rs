use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use subnova_core::TokenTelemetrySnapshot;

pub const MEASURED_SPEEDS_FILENAME: &str = "measured_speeds.json";

pub fn load_measured_speeds(path: &Path) -> HashMap<String, f64> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(parsed) = serde_json::from_str::<HashMap<String, f64>>(&raw) else {
        return HashMap::new();
    };
    parsed
        .into_iter()
        .filter(|(k, v)| !k.trim().is_empty() && v.is_finite() && *v > 0.0)
        .collect()
}

pub fn persist_measured_speed(
    path: &Path,
    model_id: &str,
    tok_s: f64,
) -> crate::LocalAiResult<()> {
    if model_id.trim().is_empty() || !tok_s.is_finite() || tok_s <= 0.0 {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut speeds = load_measured_speeds(path);
    speeds.insert(model_id.to_string(), tok_s);
    let json = serde_json::to_string_pretty(&speeds)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(MEASURED_SPEEDS_FILENAME);
    let tmp_path = path.with_file_name(format!("{file_name}.tmp"));
    std::fs::write(&tmp_path, json)?;
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct TokenTelemetryTracker {
    inner: Arc<Mutex<TokenTelemetrySnapshot>>,
}

impl TokenTelemetryTracker {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(TokenTelemetrySnapshot::default())),
        }
    }

    pub fn record_usage(
        &self,
        model: &str,
        prompt_tokens: Option<u64>,
        completion_tokens: Option<u64>,
        tokens_per_second: Option<f64>,
    ) -> TokenTelemetrySnapshot {
        let mut snap = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !model.trim().is_empty() {
            snap.active_model = Some(model.to_string());
        }

        if prompt_tokens.is_some() || completion_tokens.is_some() {
            let prompt = prompt_tokens.unwrap_or(0);
            let completion = completion_tokens.unwrap_or(0);
            snap.last_prompt_tokens = prompt;
            snap.last_completion_tokens = completion;
            snap.session_prompt_tokens = snap.session_prompt_tokens.saturating_add(prompt);
            snap.session_completion_tokens =
                snap.session_completion_tokens.saturating_add(completion);
            snap.is_actual_usage = true;
        }

        if let Some(tps) = tokens_per_second {
            if tps.is_finite() && tps > 0.0 {
                snap.tokens_per_second = tps;
            }
        }

        snap.clone()
    }

    pub fn set_generating(
        &self,
        model: Option<&str>,
        is_generating: bool,
    ) -> TokenTelemetrySnapshot {
        let mut snap = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            snap.active_model = Some(m.to_string());
        }
        snap.is_generating = is_generating;
        snap.clone()
    }

    pub fn snapshot(&self) -> TokenTelemetrySnapshot {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn reset(&self) -> TokenTelemetrySnapshot {
        let mut snap = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        *snap = TokenTelemetrySnapshot::default();
        snap.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_actual_usage_totals_speed_generating_and_reset() {
        let tracker = TokenTelemetryTracker::new();

        let initial = tracker.snapshot();
        assert!(!initial.is_actual_usage);
        assert!(!initial.is_generating);
        assert_eq!(initial.session_prompt_tokens, 0);
        assert_eq!(initial.session_completion_tokens, 0);

        // Non-actual call must NOT fabricate counts or flip is_actual_usage.
        let non_actual = tracker.record_usage("gemma-4", None, None, Some(f64::NAN));
        assert!(!non_actual.is_actual_usage);
        assert_eq!(non_actual.session_prompt_tokens, 0);
        assert_eq!(non_actual.session_completion_tokens, 0);
        assert_eq!(non_actual.tokens_per_second, 0.0);
        assert_eq!(non_actual.active_model.as_deref(), Some("gemma-4"));

        let gen = tracker.set_generating(Some("gemma-4"), true);
        assert!(gen.is_generating);
        assert_eq!(gen.active_model.as_deref(), Some("gemma-4"));

        let first = tracker.record_usage("gemma-4", Some(120), Some(45), Some(38.5));
        assert!(first.is_actual_usage);
        assert_eq!(first.last_prompt_tokens, 120);
        assert_eq!(first.last_completion_tokens, 45);
        assert_eq!(first.session_prompt_tokens, 120);
        assert_eq!(first.session_completion_tokens, 45);
        assert!((first.tokens_per_second - 38.5).abs() < f64::EPSILON);

        let second = tracker.record_usage("gemma-4", Some(80), Some(60), Some(42.0));
        assert_eq!(second.last_prompt_tokens, 80);
        assert_eq!(second.last_completion_tokens, 60);
        assert_eq!(second.session_prompt_tokens, 200);
        assert_eq!(second.session_completion_tokens, 105);
        assert!((second.tokens_per_second - 42.0).abs() < f64::EPSILON);

        // Invalid tok/s values are ignored while preserving previous valid value.
        let keep_tps = tracker.record_usage("gemma-4", Some(10), Some(5), Some(-1.0));
        assert!((keep_tps.tokens_per_second - 42.0).abs() < f64::EPSILON);
        assert_eq!(keep_tps.session_prompt_tokens, 210);
        assert_eq!(keep_tps.session_completion_tokens, 110);

        let stopped = tracker.set_generating(None, false);
        assert!(!stopped.is_generating);
        assert_eq!(stopped.active_model.as_deref(), Some("gemma-4"));

        let reset = tracker.reset();
        assert_eq!(reset, TokenTelemetrySnapshot::default());
    }

    #[test]
    fn measured_speeds_round_trip_and_invalid_values_ignored() {
        let dir = std::env::temp_dir().join(format!(
            "subnova-measured-speeds-{}",
            uuid::Uuid::new_v4()
        ));
        let path = dir.join(MEASURED_SPEEDS_FILENAME);

        assert!(load_measured_speeds(&path).is_empty());

        persist_measured_speed(&path, "gemma-4-12b-it-q4km", f64::NAN).expect("ignore nan");
        persist_measured_speed(&path, "gemma-4-12b-it-q4km", 0.0).expect("ignore zero");
        persist_measured_speed(&path, "gemma-4-12b-it-q4km", -5.0).expect("ignore negative");
        assert!(load_measured_speeds(&path).is_empty());

        persist_measured_speed(&path, "gemma-4-12b-it-q4km", 33.7).expect("save first");
        persist_measured_speed(&path, "qwen3.5-4b-q4km", 61.2).expect("save second");

        let loaded = load_measured_speeds(&path);
        assert_eq!(loaded.get("gemma-4-12b-it-q4km").copied(), Some(33.7));
        assert_eq!(loaded.get("qwen3.5-4b-q4km").copied(), Some(61.2));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
