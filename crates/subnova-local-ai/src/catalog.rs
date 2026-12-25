use std::collections::HashMap;
use std::time::Duration;

use super::{
    BackendKind, CatalogModel, HardwareCapabilities, LocalAiResult, ModelRecommendation, ModelTier,
    ModelsCatalog, QualityBadge,
};

const BUNDLED_CATALOG_JSON: &str = include_str!("models_catalog.json");
#[allow(dead_code)]
const REMOTE_CATALOG_TIMEOUT_SECS: u64 = 5;

pub fn load_bundled_catalog() -> LocalAiResult<ModelsCatalog> {
    let catalog: ModelsCatalog = serde_json::from_str(BUNDLED_CATALOG_JSON)?;
    Ok(catalog)
}

#[allow(dead_code)]
pub async fn fetch_catalog_with_fallback(remote_url: Option<&str>) -> ModelsCatalog {
    if let Some(url) = remote_url.filter(|u| !u.trim().is_empty()) {
        if let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(REMOTE_CATALOG_TIMEOUT_SECS))
            .build()
        {
            if let Ok(resp) = client.get(url).send().await {
                if resp.status().is_success() {
                    if let Ok(remote_catalog) = resp.json::<ModelsCatalog>().await {
                        if !remote_catalog.engines.is_empty() && !remote_catalog.models.is_empty() {
                            return remote_catalog;
                        }
                    }
                }
            }
        }
    }

    load_bundled_catalog().unwrap_or(ModelsCatalog {
        version: "0".to_string(),
        engines: Vec::new(),
        models: Vec::new(),
    })
}

pub fn classify_tier(hw: &HardwareCapabilities) -> ModelTier {
    if hw.usable_memory_mb < 3200 || (hw.is_cpu_only && hw.total_ram_mb <= 8192) {
        ModelTier::Tier0CloudRecommended
    } else if hw.usable_memory_mb < 6200 {
        ModelTier::Tier1Compact
    } else if hw.usable_memory_mb < 14500 {
        ModelTier::Tier2Balanced
    } else {
        ModelTier::Tier3Pro
    }
}

pub const RUNTIME_VRAM_OVERHEAD_GB: f64 = 1.8;

pub fn calculate_ngl(hw: &HardwareCapabilities, model: &CatalogModel) -> (i32, bool) {
    if hw.is_cpu_only || !hw.recommended_backend.is_gpu() {
        return (0, false);
    }

    let model_size_gb = (model.size_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
    let usable_vram_gb = (hw.usable_memory_mb as f64) / 1024.0;

    // Require model weights + 1.8 GB runtime overhead (KV cache + Vulkan/CUDA compute buffers)
    // before claiming full-GPU offload.
    if model_size_gb + RUNTIME_VRAM_OVERHEAD_GB <= usable_vram_gb {
        return (99, false);
    }

    let layer_count = model.total_layers.max(3);
    let max_partial = layer_count.saturating_sub(2).max(1) as i32;
    let available_for_weights_gb = (usable_vram_gb - RUNTIME_VRAM_OVERHEAD_GB).max(0.0);
    let ratio = (available_for_weights_gb / model_size_gb.max(0.1)).clamp(0.05, 0.99);
    let safe_layers = (layer_count as f64 * ratio).floor() as i32;
    let ngl = safe_layers.clamp(1, max_partial);

    (ngl, true)
}

fn speed_tier_ar_for_tps(tps: u32) -> String {
    if tps >= 45 {
        "سريع جداً".to_string()
    } else if tps >= 22 {
        "سريع".to_string()
    } else if tps >= 10 {
        "متوسط".to_string()
    } else {
        "بطيء".to_string()
    }
}

fn speed_tier_en_for_tps(tps: u32) -> String {
    if tps >= 45 {
        "Very Fast".to_string()
    } else if tps >= 22 {
        "Fast".to_string()
    } else if tps >= 10 {
        "Medium".to_string()
    } else {
        "Slow".to_string()
    }
}

pub fn estimate_model_speed(
    hw: &HardwareCapabilities,
    model: &CatalogModel,
    backend: BackendKind,
    ngl: i32,
    measured_tok_s: Option<f64>,
) -> (u32, u32, String, String, Option<f64>, bool) {
    if let Some(v) = measured_tok_s.filter(|v| v.is_finite() && *v > 0.0) {
        let rounded = v.round().max(1.0) as u32;
        let tier_ar = speed_tier_ar_for_tps(rounded);
        let hint = format!("~{rounded} tok/s");
        return (rounded, rounded, tier_ar, hint, Some(v), true);
    }

    let active_gb = if model.active_weight_gb.is_finite() && model.active_weight_gb > 0.0 {
        model.active_weight_gb
    } else {
        ((model.size_bytes as f64) / (1024.0 * 1024.0 * 1024.0)).max(0.5)
    };

    let cpu_bw_gb_s = if hw.has_avx2 { 24.0 } else { 12.0 };
    let is_discrete = hw
        .primary_gpu
        .as_ref()
        .map(|g| g.is_discrete)
        .unwrap_or(!hw.is_cpu_only);

    let effective_bw_gb_s = if !backend.is_gpu() || ngl <= 0 {
        cpu_bw_gb_s
    } else {
        match backend {
            BackendKind::Cuda => {
                if hw.usable_memory_mb >= 14500 {
                    240.0
                } else if hw.usable_memory_mb >= 10000 {
                    190.0
                } else if hw.usable_memory_mb >= 6200 {
                    145.0
                } else {
                    105.0
                }
            }
            BackendKind::Vulkan if is_discrete => {
                if hw.usable_memory_mb >= 14500 {
                    185.0
                } else if hw.usable_memory_mb >= 10000 {
                    145.0
                } else if hw.usable_memory_mb >= 6200 {
                    110.0
                } else {
                    80.0
                }
            }
            BackendKind::Vulkan => 42.0,
            BackendKind::CpuAvx2 => 24.0,
            BackendKind::CpuNoAvx => 12.0,
        }
    };

    let mut est_tps = effective_bw_gb_s / active_gb;
    let total_layers = model.total_layers.max(1) as i32;
    if backend.is_gpu() && ngl > 0 && ngl < total_layers {
        let cpu_fraction = (1.0 - (ngl as f64 / total_layers as f64)).clamp(0.0, 1.0);
        let hybrid_penalty = 1.0 / (1.0 + cpu_fraction * 4.5);
        est_tps *= hybrid_penalty;
    }

    let min_tok_s = (est_tps * 0.80).floor().max(1.0) as u32;
    let max_tok_s = (est_tps * 1.10).ceil().max(min_tok_s as f64) as u32;
    let mid_tps = (min_tok_s + max_tok_s) / 2;
    let tier_ar = speed_tier_ar_for_tps(mid_tps);
    let hint = format!("~{min_tok_s}–{max_tok_s} tok/s");
    (min_tok_s, max_tok_s, tier_ar, hint, None, false)
}

fn enrich_model_speed(
    hw: &HardwareCapabilities,
    model: &mut CatalogModel,
    measured_speeds: &HashMap<String, f64>,
) {
    let (ngl, _) = calculate_ngl(hw, model);
    let measured = measured_speeds.get(&model.id).copied();
    let (min_tps, max_tps, tier_ar, hint, measured_val, is_measured) =
        estimate_model_speed(hw, model, hw.recommended_backend, ngl, measured);
    model.estimated_tok_s_min = min_tps;
    model.estimated_tok_s_max = max_tps;
    model.speed_tier_ar = tier_ar;
    model.speed_tier_en = speed_tier_en_for_tps((min_tps + max_tps) / 2);
    model.estimated_tok_s_hint = hint;
    model.measured_tok_s = measured_val;
    model.is_speed_measured = is_measured;
}

pub fn recommend_for_hardware(
    hw: &HardwareCapabilities,
    catalog: &ModelsCatalog,
    selected_model_id: Option<&str>,
) -> ModelRecommendation {
    let empty = HashMap::new();
    recommend_for_hardware_with_speeds(hw, catalog, selected_model_id, &empty)
}

pub fn recommend_for_hardware_with_speeds(
    hw: &HardwareCapabilities,
    catalog: &ModelsCatalog,
    selected_model_id: Option<&str>,
    measured_speeds: &HashMap<String, f64>,
) -> ModelRecommendation {
    let tier = classify_tier(hw);
    let recommend_cloud_fallback = tier == ModelTier::Tier0CloudRecommended;

    let mut all_models = catalog.models.clone();
    for m in &mut all_models {
        enrich_model_speed(hw, m, measured_speeds);
    }

    let tier_default = all_models
        .iter()
        .find(|m| m.tier == tier && m.is_primary_for_tier)
        .or_else(|| all_models.iter().find(|m| m.tier == tier))
        .cloned();

    let selected = selected_model_id
        .and_then(|id| all_models.iter().find(|m| m.id == id).cloned())
        .or(tier_default);

    let (
        quality_badge,
        quality_label_ar,
        quality_label_en,
        verdict_ar,
        verdict_en,
        upgrade_hint_ar,
        upgrade_hint_en,
    ) = if recommend_cloud_fallback && selected_model_id.is_none() {
        (
            QualityBadge::Weak,
            "يوصى بالسحابي".to_string(),
            "Cloud Recommended".to_string(),
            "موارد الجهاز الحالية غير كافية لتشغيل نموذج محلي بجودة جيدة وسرعة مناسبة.".to_string(),
            "Current hardware is insufficient to run a local model with good quality and speed."
                .to_string(),
            "ننصح باستخدام مزود سحابي سريع للترجمة الدقيقة، أو الترقية إلى بطاقة رسوميات بذاكرة 6 جيجابايت فأكثر.".to_string(),
            "Use a fast cloud provider for accurate translation, or upgrade to a GPU with 6 GB VRAM or more.".to_string(),
        )
    } else if let Some(model) = &selected {
        (
            model.quality_badge,
            model.quality_label_ar.clone(),
            model.quality_label_en.clone(),
            model.verdict_ar.clone(),
            model.verdict_en.clone(),
            model.upgrade_hint_ar.clone(),
            model.upgrade_hint_en.clone(),
        )
    } else {
        (
            QualityBadge::Weak,
            "يوصى بالسحابي".to_string(),
            "Cloud Recommended".to_string(),
            "لا يتوفر نموذج محلي مناسب لمواصفات الجهاز الحالية.".to_string(),
            "No local model fits the current hardware profile.".to_string(),
            "استخدم أحد المزودين السحابيين للحصول على أفضل جودة ترجمة.".to_string(),
            "Use a cloud provider for the best translation quality.".to_string(),
        )
    };

    let (suggested_ngl, is_hybrid_override) = match &selected {
        Some(model) => calculate_ngl(hw, model),
        None => (0, false),
    };

    let hybrid_warning_ar = if is_hybrid_override {
        Some(format!(
            "هذا النموذج أكبر من الذاكرة المتاحة للبطاقة؛ سيتم تحميل {} طبقة على البطاقة والباقي على المعالج وقد تنخفض السرعة.",
            suggested_ngl
        ))
    } else {
        None
    };
    let hybrid_warning_en = if is_hybrid_override {
        Some(format!(
            "This model exceeds available GPU memory; {suggested_ngl} layers will offload to the GPU and the rest to system RAM, which may reduce speed."
        ))
    } else {
        None
    };

    ModelRecommendation {
        tier,
        recommended_model: selected,
        all_models,
        quality_badge,
        quality_label_ar,
        quality_label_en,
        verdict_ar,
        verdict_en,
        upgrade_hint_ar,
        upgrade_hint_en,
        recommend_cloud_fallback,
        suggested_ngl,
        is_hybrid_override,
        hybrid_warning_ar,
        hybrid_warning_en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::build_hardware_capabilities;
    use crate::{BackendKind, GpuAdapterInfo, GpuVendor};

    fn make_gpu_hw(vram_mb: u64, total_ram_mb: u64, available_ram_mb: u64) -> HardwareCapabilities {
        build_hardware_capabilities(
            vec![GpuAdapterInfo {
                name: "Test GPU".to_string(),
                vendor: GpuVendor::Nvidia,
                vendor_id: 0x10DE,
                device_id: 0x2803,
                dedicated_vram_mb: vram_mb,
                shared_system_mb: 8192,
                is_discrete: true,
                is_software: false,
            }],
            total_ram_mb,
            available_ram_mb,
            50000,
            12,
            true,
        )
    }

    fn make_cpu_hw(total_ram_mb: u64, available_ram_mb: u64) -> HardwareCapabilities {
        build_hardware_capabilities(Vec::new(), total_ram_mb, available_ram_mb, 50000, 8, true)
    }

    #[test]
    fn bundled_catalog_deserializes_with_valid_sha256_and_cuda_two_archives() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };

        assert_eq!(catalog.version, "2026.12.24");
        assert_eq!(catalog.engines.len(), 3);
        assert_eq!(catalog.models.len(), 6);

        let cuda = catalog
            .engines
            .iter()
            .find(|e| e.backend == BackendKind::Cuda);
        assert!(cuda.is_some());
        if let Some(c) = cuda {
            assert_eq!(c.archives.len(), 2);
        }

        for engine in &catalog.engines {
            assert_eq!(engine.tag, "b13702");
            assert_eq!(engine.exe_name, "llama-server.exe");
            for archive in &engine.archives {
                assert_eq!(archive.sha256.len(), 64, "bad sha256 len for {}", archive.filename);
                assert!(
                    archive.sha256.chars().all(|c| c.is_ascii_hexdigit()),
                    "non-hex sha256 for {}",
                    archive.filename
                );
            }
        }

        for model in &catalog.models {
            assert_eq!(model.sha256.len(), 64, "bad sha256 len for {}", model.id);
            assert!(
                model.sha256.chars().all(|c| c.is_ascii_hexdigit()),
                "non-hex sha256 for {}",
                model.id
            );
            assert!(!model.quality_label_en.is_empty(), "missing quality_label_en for {}", model.id);
            assert!(!model.verdict_en.is_empty(), "missing verdict_en for {}", model.id);
            assert!(!model.upgrade_hint_en.is_empty(), "missing upgrade_hint_en for {}", model.id);
            assert!(model.extra_args.contains(&"--chat-template-kwargs".to_string()));
            for pair in model.extra_args.windows(2) {
                if pair[0] == "--chat-template-kwargs" {
                    assert!(
                        serde_json::from_str::<serde_json::Value>(&pair[1]).is_ok(),
                        "invalid JSON for --chat-template-kwargs in {}: {}",
                        model.id,
                        pair[1]
                    );
                }
            }
        }
    }

    #[test]
    fn classifies_all_four_tiers() {
        let t0_low_vram = make_gpu_hw(2048, 16384, 12000);
        assert_eq!(classify_tier(&t0_low_vram), ModelTier::Tier0CloudRecommended);

        let t0_cpu_8gb = make_cpu_hw(8192, 6000);
        assert_eq!(classify_tier(&t0_cpu_8gb), ModelTier::Tier0CloudRecommended);

        let t1 = make_gpu_hw(6144, 16384, 12000);
        assert_eq!(classify_tier(&t1), ModelTier::Tier1Compact);

        let t2 = make_gpu_hw(8192, 16384, 12000);
        assert_eq!(classify_tier(&t2), ModelTier::Tier2Balanced);

        let t3 = make_gpu_hw(16384, 32768, 24000);
        assert_eq!(classify_tier(&t3), ModelTier::Tier3Pro);
    }

    #[test]
    fn calculates_ngl_for_cpu_fit_and_hybrid_override() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };
        let model = match catalog.models.iter().find(|m| m.id == "gemma-4-12b-it-q4km") {
            Some(m) => m,
            None => panic!("missing gemma-4-12b-it-q4km"),
        };

        let cpu_hw = make_cpu_hw(16384, 12000);
        assert_eq!(calculate_ngl(&cpu_hw, model), (0, false));

        let fit_hw = make_gpu_hw(12288, 32768, 24000);
        assert_eq!(calculate_ngl(&fit_hw, model), (99, false));

        let small_gpu_hw = make_gpu_hw(4628, 16384, 12000);
        let (ngl, hybrid) = calculate_ngl(&small_gpu_hw, model);
        assert!(hybrid);
        assert!(ngl >= 1 && ngl < model.total_layers as i32);

        let rec = recommend_for_hardware(&small_gpu_hw, &catalog, Some("gemma-4-12b-it-q4km"));
        assert!(rec.is_hybrid_override);
        assert!(rec.hybrid_warning_ar.is_some());
        assert!(rec.hybrid_warning_en.is_some());
    }

    #[test]
    fn large_moe_15_8gb_on_16gb_gpu_uses_hybrid_offload_not_full_gpu() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };
        let moe = match catalog.models.iter().find(|m| m.id == "gemma-4-26b-a4b-it-q4km") {
            Some(m) => m,
            None => panic!("missing gemma-4-26b-a4b-it-q4km"),
        };
        // 16 GB VRAM -> usable ~14.8 GB; 15.8 GB + 1.8 GB overhead > 14.8 GB
        let hw_16gb = make_gpu_hw(16384, 32768, 24000);
        let (ngl, is_hybrid) = calculate_ngl(&hw_16gb, moe);
        assert!(is_hybrid, "expected hybrid offload for 15.8 GB model on 16 GB GPU");
        assert!(ngl >= 1 && ngl <= moe.total_layers.saturating_sub(2) as i32);
    }

    #[test]
    fn recommend_tier0_sets_cloud_fallback() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };
        let t0 = make_cpu_hw(8192, 5000);
        let rec = recommend_for_hardware(&t0, &catalog, None);
        assert_eq!(rec.tier, ModelTier::Tier0CloudRecommended);
        assert!(rec.recommend_cloud_fallback);
        assert_eq!(rec.quality_badge, QualityBadge::Weak);
        assert_eq!(rec.suggested_ngl, 0);
    }

    #[test]
    fn moe_model_estimates_faster_than_dense_on_same_gpu() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };
        let gpu_hw = make_gpu_hw(16384, 32768, 24000);
        let moe = match catalog.models.iter().find(|m| m.id == "gemma-4-26b-a4b-it-q4km") {
            Some(m) => m,
            None => panic!("missing gemma-4-26b-a4b-it-q4km"),
        };
        let dense = match catalog.models.iter().find(|m| m.id == "qwen3.5-27b-q4km") {
            Some(m) => m,
            None => panic!("missing qwen3.5-27b-q4km"),
        };

        let (moe_min, moe_max, _, _, _, moe_measured) =
            estimate_model_speed(&gpu_hw, moe, BackendKind::Cuda, 99, None);
        let (dense_min, dense_max, _, _, _, dense_measured) =
            estimate_model_speed(&gpu_hw, dense, BackendKind::Cuda, 99, None);

        assert!(!moe_measured && !dense_measured);
        assert!(moe_min > dense_max, "MoE ({moe_min}-{moe_max}) should be faster than dense ({dense_min}-{dense_max})");
    }

    #[test]
    fn discrete_gpu_faster_than_hybrid_spill_and_cpu_only() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };
        let model = match catalog.models.iter().find(|m| m.id == "gemma-4-12b-it-q4km") {
            Some(m) => m,
            None => panic!("missing gemma-4-12b-it-q4km"),
        };
        let gpu_hw = make_gpu_hw(12288, 32768, 24000);
        let cpu_hw = make_cpu_hw(16384, 12000);

        let (full_min, full_max, _, _, _, _) =
            estimate_model_speed(&gpu_hw, model, BackendKind::Cuda, 99, None);
        let (hyb_min, hyb_max, _, _, _, _) =
            estimate_model_speed(&gpu_hw, model, BackendKind::Cuda, 24, None);
        let (cpu_min, cpu_max, _, _, _, _) =
            estimate_model_speed(&cpu_hw, model, BackendKind::CpuAvx2, 0, None);

        let full_mid = (full_min + full_max) / 2;
        let hyb_mid = (hyb_min + hyb_max) / 2;
        let cpu_mid = (cpu_min + cpu_max) / 2;
        assert!(full_mid > hyb_mid, "full GPU ({full_mid}) must beat hybrid ({hyb_mid})");
        assert!(full_mid > cpu_mid, "full GPU ({full_mid}) must beat CPU ({cpu_mid})");
    }

    #[test]
    fn measured_speed_overrides_estimate_in_recommendation() {
        let catalog = match load_bundled_catalog() {
            Ok(c) => c,
            Err(e) => panic!("failed to load bundled catalog: {e}"),
        };
        let gpu_hw = make_gpu_hw(12288, 32768, 24000);
        let mut speeds = HashMap::new();
        speeds.insert("gemma-4-12b-it-q4km".to_string(), 52.4);

        let rec = recommend_for_hardware_with_speeds(
            &gpu_hw,
            &catalog,
            Some("gemma-4-12b-it-q4km"),
            &speeds,
        );
        let selected = match rec.recommended_model {
            Some(m) => m,
            None => panic!("expected recommended model"),
        };
        assert!(selected.is_speed_measured);
        assert_eq!(selected.measured_tok_s, Some(52.4));
        assert_eq!(selected.estimated_tok_s_hint, "~52 tok/s");
        assert_eq!(selected.speed_tier_ar, "سريع جداً");
        assert_eq!(selected.speed_tier_en, "Very Fast");
        assert_eq!(speed_tier_en_for_tps(45), "Very Fast");
        assert_eq!(speed_tier_en_for_tps(22), "Fast");
        assert_eq!(speed_tier_en_for_tps(10), "Medium");
        assert_eq!(speed_tier_en_for_tps(9), "Slow");

        let from_all = rec
            .all_models
            .iter()
            .find(|m| m.id == "gemma-4-12b-it-q4km");
        assert!(from_all.map(|m| m.is_speed_measured).unwrap_or(false));
    }
}
