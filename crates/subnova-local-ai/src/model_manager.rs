use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::catalog::calculate_ngl;
use super::{
    HardwareCapabilities, InstalledModelEntry, LocalAiError, LocalAiResult, ModelSource,
    ModelsCatalog,
};

pub const IMPORTED_REGISTRY_FILENAME: &str = "imported_models.json";
const GGUF_MAGIC: &[u8; 4] = b"GGUF";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportedModelRecord {
    pub id: String,
    pub display_name: String,
    pub path: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub extra_args: Vec<String>,
}

pub fn default_extra_args_for_filename(filename: &str) -> Vec<String> {
    let lower = filename.to_ascii_lowercase();
    if lower.contains("gemma-4")
        || lower.contains("gemma4")
        || lower.contains("qwen3")
        || lower.contains("qwen-3")
    {
        vec![
            "--chat-template-kwargs".to_string(),
            "{\"enable_thinking\":false}".to_string(),
        ]
    } else {
        Vec::new()
    }
}

pub fn validate_gguf_file(path: &Path) -> LocalAiResult<u64> {
    if !path.exists() {
        return Err(LocalAiError::Install(
            "ملف النموذج غير موجود في المسار المحدد.".to_string(),
        ));
    }
    if !path.is_file() {
        return Err(LocalAiError::Install(
            "المسار المحدد لا يشير إلى ملف نموذج صالح.".to_string(),
        ));
    }
    let has_gguf_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gguf"))
        .unwrap_or(false);
    if !has_gguf_ext {
        return Err(LocalAiError::Install(
            "صيغة الملف غير مدعومة؛ يجب أن ينتهي الملف بامتداد .gguf.".to_string(),
        ));
    }

    let metadata = std::fs::metadata(path).map_err(|e| {
        LocalAiError::Install(format!("تعذر قراءة بيانات ملف النموذج: {e}"))
    })?;
    let size_bytes = metadata.len();
    if size_bytes < GGUF_MAGIC.len() as u64 {
        return Err(LocalAiError::Install(
            "ملف النموذج تالف أو غير مكتمل (أصغر من ترويسة GGUF).".to_string(),
        ));
    }

    let mut file = File::open(path).map_err(|e| {
        LocalAiError::Install(format!("تعذر فتح ملف النموذج للتحقق: {e}"))
    })?;
    let mut header = [0u8; 4];
    file.read_exact(&mut header).map_err(|e| {
        LocalAiError::Install(format!("تعذر قراءة ترويسة ملف GGUF: {e}"))
    })?;
    if &header != GGUF_MAGIC {
        return Err(LocalAiError::Install(
            "الملف ليس بتنسيق GGUF صالح (ترويسة السحر غير مطابقة).".to_string(),
        ));
    }

    Ok(size_bytes)
}

pub fn load_imported_registry(registry_path: &Path) -> Vec<ImportedModelRecord> {
    let raw = match std::fs::read_to_string(registry_path) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    serde_json::from_str::<Vec<ImportedModelRecord>>(&raw).unwrap_or_default()
}

pub fn save_imported_registry(
    registry_path: &Path,
    records: &[ImportedModelRecord],
) -> LocalAiResult<()> {
    if let Some(parent) = registry_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let serialized = serde_json::to_string_pretty(records)?;
    let tmp_name = format!(
        "{}.{}.tmp",
        registry_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(IMPORTED_REGISTRY_FILENAME),
        uuid::Uuid::new_v4()
    );
    let tmp_path = registry_path.with_file_name(tmp_name);

    {
        let mut tmp_file = File::create(&tmp_path)?;
        tmp_file.write_all(serialized.as_bytes())?;
        tmp_file.sync_all()?;
    }

    if let Err(err) = std::fs::rename(&tmp_path, registry_path) {
        // On Windows, rename over an existing file can fail in some filesystems.
        if registry_path.exists() {
            let _ = std::fs::remove_file(registry_path);
            if let Err(retry_err) = std::fs::rename(&tmp_path, registry_path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(LocalAiError::Io(retry_err));
            }
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp_path);
        return Err(LocalAiError::Io(err));
    }

    Ok(())
}

const RUNTIME_VRAM_OVERHEAD_GB: f64 = 1.8;

pub fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

pub fn estimate_imported_layer_count(size_bytes: u64) -> u32 {
    let size_gb = (size_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
    if size_gb <= 6.5 {
        30
    } else {
        40
    }
}

pub fn estimate_imported_compatibility(hw: &HardwareCapabilities, size_bytes: u64) -> (String, i32) {
    let (hint_ar, _hint_en, ngl) = estimate_imported_compatibility_bilingual(hw, size_bytes);
    (hint_ar, ngl)
}

pub fn estimate_imported_compatibility_bilingual(
    hw: &HardwareCapabilities,
    size_bytes: u64,
) -> (String, String, i32) {
    let model_size_gb = (size_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
    let usable_vram_gb = (hw.usable_memory_mb as f64) / 1024.0;

    if hw.is_cpu_only || !hw.recommended_backend.is_gpu() {
        return (
            "سيعمل على المعالج المركزي (CPU) بدون تسريع رسومي.".to_string(),
            "Runs on CPU without GPU acceleration.".to_string(),
            0,
        );
    }

    if model_size_gb + RUNTIME_VRAM_OVERHEAD_GB <= usable_vram_gb {
        return (
            "مناسب للتحميل الكامل على بطاقة الرسوميات.".to_string(),
            "Fits fully in GPU memory.".to_string(),
            99,
        );
    }

    let layer_count = estimate_imported_layer_count(size_bytes);
    let max_partial = layer_count.saturating_sub(2).max(1) as i32;
    let available_for_weights_gb = (usable_vram_gb - RUNTIME_VRAM_OVERHEAD_GB).max(0.0);
    let ratio = (available_for_weights_gb / model_size_gb.max(0.1)).clamp(0.05, 0.99);
    let safe_layers = (layer_count as f64 * ratio).floor() as i32;
    let ngl = safe_layers.clamp(1, max_partial);
    (
        format!(
            "تشغيل هجين — جزء على البطاقة والباقي على الرام ({ngl} طبقة مقدرة على البطاقة)."
        ),
        format!(
            "Hybrid offload: partial GPU and system RAM (estimated {ngl} GPU layers)."
        ),
        ngl,
    )
}

fn make_imported_model_id(canonical_path: &Path) -> String {
    let stem = canonical_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    let mut slug = String::with_capacity(stem.len());
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch == '.' || ch == ' ') && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "model" } else { slug };

    let mut hasher = Sha256::new();
    hasher.update(canonical_path.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let short_hex = format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    );
    format!("imported-{slug}-{short_hex}")
}

fn canonical_path_eq(a: &str, b: &Path) -> bool {
    let pa = Path::new(a);
    match (std::fs::canonicalize(pa), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => pa == b,
    }
}

fn is_single_safe_filename(filename: &str) -> bool {
    if filename.is_empty() || filename.contains('/') || filename.contains('\\') {
        return false;
    }
    let mut components = Path::new(filename).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

pub fn list_installed_models(
    models_dir: &Path,
    registry_path: &Path,
    hw: &HardwareCapabilities,
    catalog: &ModelsCatalog,
    active_model_id: Option<&str>,
) -> Vec<InstalledModelEntry> {
    let mut entries = Vec::new();

    for model in &catalog.models {
        let model_path = models_dir.join(&model.filename);
        if !model_path.is_file() {
            continue;
        }
        let size_bytes = std::fs::metadata(&model_path)
            .map(|m| m.len())
            .unwrap_or(model.size_bytes);
        let (ngl, is_hybrid) = calculate_ngl(hw, model);
        let (compatibility_hint_ar, compatibility_hint_en) =
            if hw.is_cpu_only || !hw.recommended_backend.is_gpu() {
                (
                    "سيعمل على المعالج المركزي (CPU).".to_string(),
                    "Runs on CPU.".to_string(),
                )
            } else if is_hybrid {
                (
                    format!("تشغيل هجين: {ngl} طبقة على البطاقة والباقي على المعالج."),
                    format!("Hybrid offload: {ngl} layers on GPU, remainder on CPU."),
                )
            } else {
                (
                    "مناسب للتحميل الكامل على بطاقة الرسوميات.".to_string(),
                    "Fits fully in GPU memory.".to_string(),
                )
            };

        entries.push(InstalledModelEntry {
            id: model.id.clone(),
            display_name: model.display_name.clone(),
            path: strip_windows_verbatim_prefix(&model_path.to_string_lossy()),
            size_bytes,
            source: ModelSource::Catalog,
            is_active: active_model_id == Some(model.id.as_str()),
            file_exists: true,
            compatibility_hint_ar,
            compatibility_hint_en,
            estimated_hybrid_ngl: ngl,
            extra_args: model.extra_args.clone(),
        });
    }

    for rec in load_imported_registry(registry_path) {
        let file_path = Path::new(&rec.path);
        let file_exists = file_path.is_file();
        let size_bytes = if file_exists {
            std::fs::metadata(file_path)
                .map(|m| m.len())
                .unwrap_or(rec.size_bytes)
        } else {
            rec.size_bytes
        };
        let (compatibility_hint_ar, compatibility_hint_en, estimated_hybrid_ngl) =
            estimate_imported_compatibility_bilingual(hw, size_bytes);
        entries.push(InstalledModelEntry {
            id: rec.id.clone(),
            display_name: rec.display_name,
            path: strip_windows_verbatim_prefix(&rec.path),
            size_bytes,
            source: ModelSource::Imported,
            is_active: active_model_id == Some(rec.id.as_str()),
            file_exists,
            compatibility_hint_ar,
            compatibility_hint_en,
            estimated_hybrid_ngl,
            extra_args: rec.extra_args,
        });
    }

    entries
}

pub fn import_local_model(
    registry_path: &Path,
    file_path: &Path,
    hw: &HardwareCapabilities,
) -> LocalAiResult<InstalledModelEntry> {
    let size_bytes = validate_gguf_file(file_path)?;
    let canonical = std::fs::canonicalize(file_path).map_err(|e| {
        LocalAiError::Install(format!("تعذر تحديد المسار الفعلي لملف النموذج: {e}"))
    })?;
    let filename = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("model.gguf")
        .to_string();
    let display_name = canonical
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Local GGUF Model")
        .to_string();
    let extra_args = default_extra_args_for_filename(&filename);
    let canonical_str = canonical.to_string_lossy().to_string();

    let mut records = load_imported_registry(registry_path);
    let record = if let Some(existing) = records
        .iter_mut()
        .find(|r| canonical_path_eq(&r.path, &canonical))
    {
        existing.size_bytes = size_bytes;
        existing.path = canonical_str;
        if existing.extra_args.is_empty() && !extra_args.is_empty() {
            existing.extra_args = extra_args;
        }
        existing.clone()
    } else {
        let new_record = ImportedModelRecord {
            id: make_imported_model_id(&canonical),
            display_name,
            path: canonical_str,
            size_bytes,
            extra_args,
        };
        records.push(new_record.clone());
        new_record
    };

    save_imported_registry(registry_path, &records)?;

    let (compatibility_hint_ar, compatibility_hint_en, estimated_hybrid_ngl) =
        estimate_imported_compatibility_bilingual(hw, record.size_bytes);
    Ok(InstalledModelEntry {
        id: record.id,
        display_name: record.display_name,
        path: record.path,
        size_bytes: record.size_bytes,
        source: ModelSource::Imported,
        is_active: false,
        file_exists: true,
        compatibility_hint_ar,
        compatibility_hint_en,
        estimated_hybrid_ngl,
        extra_args: record.extra_args,
    })
}

pub fn delete_model_entry(
    models_dir: &Path,
    registry_path: &Path,
    catalog: &ModelsCatalog,
    model_id: &str,
    active_model_id: Option<&str>,
) -> LocalAiResult<String> {
    if active_model_id == Some(model_id) {
        return Err(LocalAiError::Install(
            "لا يمكن حذف أو فك ارتباط النموذج أثناء تشغيله. أوقف المحرك أو ألغِ تحميل النموذج أولاً.".to_string(),
        ));
    }

    let mut imported = load_imported_registry(registry_path);
    if let Some(pos) = imported.iter().position(|r| r.id == model_id) {
        let removed = imported.remove(pos);
        save_imported_registry(registry_path, &imported)?;
        return Ok(format!(
            "تم فك ارتباط النموذج المستورد ({}) من القائمة دون حذف الملف الأصلي من القرص.",
            removed.display_name
        ));
    }

    let catalog_model = catalog
        .models
        .iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| {
            LocalAiError::Install(format!("لم يتم العثور على النموذج المطلوب: {model_id}"))
        })?;

    if !is_single_safe_filename(&catalog_model.filename) {
        return Err(LocalAiError::Install(
            "تم رفض عملية الحذف: اسم ملف النموذج يحتوي على مسار غير آمن.".to_string(),
        ));
    }

    let canonical_models_dir = std::fs::canonicalize(models_dir).map_err(|e| {
        LocalAiError::Install(format!("تعذر الوصول إلى مجلد النماذج: {e}"))
    })?;

    let target_path = models_dir.join(&catalog_model.filename);
    let part_path = models_dir.join(format!("{}.part", catalog_model.filename));

    let mut deleted_any = false;
    if target_path.exists() {
        let canonical_target = std::fs::canonicalize(&target_path).map_err(|e| {
            LocalAiError::Install(format!("تعذر التحقق من مسار ملف النموذج: {e}"))
        })?;
        if !canonical_target.starts_with(&canonical_models_dir)
            || canonical_target.parent() != Some(canonical_models_dir.as_path())
        {
            return Err(LocalAiError::Install(
                "تم رفض عملية الحذف: مسار الملف خارج مجلد النماذج المسموح به.".to_string(),
            ));
        }
        std::fs::remove_file(&canonical_target)?;
        deleted_any = true;
    }

    if part_path.exists() {
        let canonical_part = std::fs::canonicalize(&part_path).map_err(|e| {
            LocalAiError::Install(format!("تعذر التحقق من مسار الملف المؤقت: {e}"))
        })?;
        if !canonical_part.starts_with(&canonical_models_dir)
            || canonical_part.parent() != Some(canonical_models_dir.as_path())
        {
            return Err(LocalAiError::Install(
                "تم رفض عملية الحذف: مسار الملف المؤقت خارج مجلد النماذج المسموح به.".to_string(),
            ));
        }
        std::fs::remove_file(&canonical_part)?;
        deleted_any = true;
    }

    if deleted_any {
        Ok(format!(
            "تم حذف ملفات النموذج ({}) من مجلد النماذج بنجاح.",
            catalog_model.display_name
        ))
    } else {
        Ok(format!(
            "لا توجد ملفات محلية للنموذج ({}) لحذفها.",
            catalog_model.display_name
        ))
    }
}

pub fn resolve_launch_model(
    models_dir: &Path,
    registry_path: &Path,
    hw: &HardwareCapabilities,
    catalog: &ModelsCatalog,
    model_id: &str,
) -> LocalAiResult<(PathBuf, String, i32, Vec<String>)> {
    if let Some(model) = catalog.models.iter().find(|m| m.id == model_id) {
        let model_path = models_dir.join(&model.filename);
        if !model_path.is_file() {
            return Err(LocalAiError::Install(format!(
                "ملف النموذج غير موجود محلياً: {}",
                model.filename
            )));
        }
        let (calc_ngl, _) = calculate_ngl(hw, model);
        return Ok((model_path, model.id.clone(), calc_ngl, model.extra_args.clone()));
    }

    let imported = load_imported_registry(registry_path);
    if let Some(rec) = imported.into_iter().find(|r| r.id == model_id) {
        let model_path = PathBuf::from(&rec.path);
        let size_bytes = validate_gguf_file(&model_path)?;
        let (_, estimated_ngl) = estimate_imported_compatibility(hw, size_bytes);
        return Ok((model_path, rec.id, estimated_ngl, rec.extra_args));
    }

    Err(LocalAiError::Catalog(format!(
        "النموذج المطلوب غير مسجل في الكتالوج أو النماذج المستوردة: {model_id}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::load_bundled_catalog;
    use crate::hardware::build_hardware_capabilities;
    use crate::{CatalogModel, GpuAdapterInfo, GpuVendor, ModelTier, QualityBadge};

    fn make_gpu_hw(vram_mb: u64) -> HardwareCapabilities {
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
            32768,
            24576,
            50000,
            12,
            true,
        )
    }

    fn write_fake_gguf(path: &Path, magic: &[u8]) {
        let mut f = File::create(path).expect("create file");
        f.write_all(magic).expect("write magic");
        f.write_all(&[0u8; 64]).expect("write padding");
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "subnova_model_mgr_{label}_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn validates_gguf_magic_and_rejects_invalid_files() {
        let dir = temp_dir("magic");
        let valid_path = dir.join("valid.gguf");
        let bad_magic = dir.join("bad.gguf");
        let wrong_ext = dir.join("model.bin");
        let missing = dir.join("missing.gguf");

        write_fake_gguf(&valid_path, b"GGUF");
        write_fake_gguf(&bad_magic, b"NOPE");
        write_fake_gguf(&wrong_ext, b"GGUF");

        let size = validate_gguf_file(&valid_path).expect("valid gguf");
        assert_eq!(size, 68);
        assert!(validate_gguf_file(&bad_magic).is_err());
        assert!(validate_gguf_file(&wrong_ext).is_err());
        assert!(validate_gguf_file(&missing).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_thinking_off_extra_args_for_gemma4_and_qwen3() {
        let expected = vec![
            "--chat-template-kwargs".to_string(),
            "{\"enable_thinking\":false}".to_string(),
        ];
        assert_eq!(
            default_extra_args_for_filename("Gemma-4-12B-IT-Q4_K_M.gguf"),
            expected
        );
        assert_eq!(
            default_extra_args_for_filename("gemma4-e4b.gguf"),
            expected
        );
        assert_eq!(
            default_extra_args_for_filename("Qwen3-8B-Instruct.gguf"),
            expected
        );
        assert_eq!(
            default_extra_args_for_filename("my-qwen-3-14b.gguf"),
            expected
        );
        assert!(default_extra_args_for_filename("llama-3.1-8b-q4km.gguf").is_empty());
    }

    #[test]
    fn external_unlink_preserves_disk_file_and_deduplicates_imports() {
        let dir = temp_dir("import");
        let registry = dir.join(IMPORTED_REGISTRY_FILENAME);
        let models_dir = dir.join("models");
        std::fs::create_dir_all(&models_dir).expect("models dir");
        let external = dir.join("Qwen3-8B.gguf");
        write_fake_gguf(&external, b"GGUF");

        let hw = make_gpu_hw(12288);
        let cat = load_bundled_catalog().expect("catalog");

        let first = import_local_model(&registry, &external, &hw).expect("first import");
        let second = import_local_model(&registry, &external, &hw).expect("second import");
        assert_eq!(first.id, second.id);
        assert_eq!(first.source, ModelSource::Imported);
        assert_eq!(
            first.extra_args,
            vec![
                "--chat-template-kwargs".to_string(),
                "{\"enable_thinking\":false}".to_string(),
            ]
        );
        assert_eq!(load_imported_registry(&registry).len(), 1);

        let (resolved_path, resolved_id, _, _) =
            resolve_launch_model(&models_dir, &registry, &hw, &cat, &first.id)
                .expect("resolve imported");
        assert_eq!(resolved_id, first.id);
        assert!(resolved_path.is_file());

        // Cannot unlink while active
        assert!(delete_model_entry(&models_dir, &registry, &cat, &first.id, Some(&first.id)).is_err());

        // Unlinking removes registry entry only; external file remains on disk
        let msg = delete_model_entry(&models_dir, &registry, &cat, &first.id, None)
            .expect("unlink imported");
        assert!(msg.contains("دون حذف الملف الأصلي"));
        assert!(load_imported_registry(&registry).is_empty());
        assert!(external.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn managed_delete_removes_gguf_and_part_and_blocks_traversal_and_active() {
        let dir = temp_dir("managed");
        let models_dir = dir.join("models");
        let registry = dir.join(IMPORTED_REGISTRY_FILENAME);
        std::fs::create_dir_all(&models_dir).expect("models dir");

        let cat = load_bundled_catalog().expect("catalog");
        let model = &cat.models[0];
        let gguf_path = models_dir.join(&model.filename);
        let part_path = models_dir.join(format!("{}.part", model.filename));
        write_fake_gguf(&gguf_path, b"GGUF");
        std::fs::write(&part_path, b"partial").expect("write part");

        // Block active model deletion
        assert!(
            delete_model_entry(&models_dir, &registry, &cat, &model.id, Some(&model.id)).is_err()
        );
        assert!(gguf_path.is_file());

        // Managed delete removes both .gguf and .part
        let msg = delete_model_entry(&models_dir, &registry, &cat, &model.id, None)
            .expect("managed delete");
        assert!(msg.contains("تم حذف ملفات النموذج"));
        assert!(!gguf_path.exists());
        assert!(!part_path.exists());

        // Path traversal guard
        let evil_file = dir.join("evil.gguf");
        write_fake_gguf(&evil_file, b"GGUF");
        let evil_catalog = ModelsCatalog {
            version: "test".to_string(),
            engines: Vec::new(),
            models: vec![CatalogModel {
                id: "evil-model".to_string(),
                display_name: "Evil".to_string(),
                repo_id: "x/y".to_string(),
                filename: "../evil.gguf".to_string(),
                url: String::new(),
                size_bytes: 68,
                sha256: "0".repeat(64),
                tier: ModelTier::Tier1Compact,
                is_primary_for_tier: false,
                min_usable_mb: 1024,
                total_layers: 10,
                active_weight_gb: 0.0,
                estimated_tok_s_hint: String::new(),
                speed_tier_ar: String::new(),
                speed_tier_en: String::new(),
                estimated_tok_s_min: 0,
                estimated_tok_s_max: 0,
                measured_tok_s: None,
                is_speed_measured: false,
                quality_badge: QualityBadge::Weak,
                quality_label_ar: String::new(),
                quality_label_en: String::new(),
                verdict_ar: String::new(),
                verdict_en: String::new(),
                upgrade_hint_ar: String::new(),
                upgrade_hint_en: String::new(),
                extra_args: Vec::new(),
            }],
        };
        assert!(
            delete_model_entry(&models_dir, &registry, &evil_catalog, "evil-model", None).is_err()
        );
        assert!(evil_file.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strips_windows_verbatim_prefix_for_display_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\Users\hatim\model.gguf"),
            r"C:\Users\hatim\model.gguf"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\model.gguf"),
            r"\\server\share\model.gguf"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"C:\Models\gemma.gguf"),
            r"C:\Models\gemma.gguf"
        );
    }
}
