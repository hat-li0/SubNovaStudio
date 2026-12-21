#[derive(Debug, Clone, PartialEq)]
pub struct WhisperModelSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub filename: &'static str,
    pub size_mb: u64,
    pub min_vram_gb: f64,
    pub sha256: &'static str,
    pub download_url: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WhisperBinarySpec {
    pub version: &'static str,
    pub archive_filename: &'static str,
    pub download_url: &'static str,
    pub sha256: &'static str,
    pub exe_name: &'static str,
}

pub fn catalog_models() -> Vec<WhisperModelSpec> {
    vec![
        WhisperModelSpec {
            id: "base",
            display_name: "Base (Fast)",
            filename: "ggml-base.bin",
            size_mb: 142,
            min_vram_gb: 1.0,
            sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
            download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
        },
        WhisperModelSpec {
            id: "small",
            display_name: "Small (Balanced)",
            filename: "ggml-small.bin",
            size_mb: 466,
            min_vram_gb: 2.0,
            sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
            download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
        },
        WhisperModelSpec {
            id: "medium",
            display_name: "Medium (High Accuracy)",
            filename: "ggml-medium.bin",
            size_mb: 1533,
            min_vram_gb: 5.0,
            sha256: "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
            download_url:
                "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.bin",
        },
        WhisperModelSpec {
            id: "large-v3-turbo",
            display_name: "Large v3 Turbo (Best Quality)",
            filename: "ggml-large-v3-turbo.bin",
            size_mb: 1620,
            min_vram_gb: 6.0,
            sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
            download_url:
                "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin",
        },
    ]
}

pub fn binary_release_spec() -> WhisperBinarySpec {
    WhisperBinarySpec {
        version: "v1.7.6",
        archive_filename: "whisper-bin-x64.zip",
        download_url:
            "https://github.com/ggml-org/whisper.cpp/releases/download/v1.7.6/whisper-bin-x64.zip",
        sha256: "0d2eca299c248f965bd0341bcb219db4b433c7f0c0ce2200d4df85765e8156a9",
        exe_name: "whisper-cli.exe",
    }
}

pub fn find_model(id: &str) -> Option<WhisperModelSpec> {
    catalog_models().into_iter().find(|m| m.id == id)
}

pub fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_models_have_unique_ids_and_valid_sha256() {
        let models = catalog_models();
        assert!(!models.is_empty());
        let mut seen = HashSet::new();
        for model in &models {
            assert!(seen.insert(model.id), "duplicate model id: {}", model.id);
            assert!(
                is_valid_sha256_hex(model.sha256),
                "invalid sha256 for model {}: {}",
                model.id,
                model.sha256
            );
            assert!(model.download_url.starts_with("https://"));
            assert!(!model.filename.is_empty());
        }
    }

    #[test]
    fn binary_release_spec_has_valid_sha256() {
        let spec = binary_release_spec();
        assert!(is_valid_sha256_hex(spec.sha256));
        assert!(spec.download_url.starts_with("https://"));
        assert_eq!(spec.exe_name, "whisper-cli.exe");
    }

    #[test]
    fn find_model_hit_and_miss() {
        let found = find_model("base");
        assert!(found.is_some());
        assert_eq!(found.map(|m| m.filename), Some("ggml-base.bin"));
        assert!(find_model("does-not-exist").is_none());
    }

    #[test]
    fn is_valid_sha256_hex_rejects_invalid_inputs() {
        assert!(!is_valid_sha256_hex(""));
        assert!(!is_valid_sha256_hex("abc123"));
        assert!(!is_valid_sha256_hex(
            "60ED5BC3DD14EEA856493D334349B405782DDCAF0028D4B5DF4088345FBA2EFE"
        ));
        assert!(!is_valid_sha256_hex(
            "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efg"
        ));
    }
}
