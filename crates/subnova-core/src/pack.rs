use crate::{
    now_unix_secs, GlossaryEntry, SeriesBible, SeriesTmEntry, SubnovaPackBundle, SubnovaPackCounts,
    SubnovaPackManifest, WorkArchiveItem,
};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const PACK_SCHEMA_VERSION: u32 = 1;
pub const MAX_PACK_ARCHIVE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_PACK_UNCOMPRESSED_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_PACK_ENTRIES: usize = 16;

const MANIFEST_ENTRY: &str = "manifest.json";
const SERIES_BIBLE_ENTRY: &str = "series_bible.json";
const GLOSSARY_ENTRY: &str = "glossary.json";
const SERIES_TM_ENTRY: &str = "series_tm.json";
const WORK_ENTRY: &str = "work.json";

const ALLOWED_ENTRIES: &[&str] = &[
    MANIFEST_ENTRY,
    SERIES_BIBLE_ENTRY,
    GLOSSARY_ENTRY,
    SERIES_TM_ENTRY,
    WORK_ENTRY,
];

const CANONICAL_PAYLOAD_ORDER: &[&str] = &[
    SERIES_BIBLE_ENTRY,
    GLOSSARY_ENTRY,
    SERIES_TM_ENTRY,
    WORK_ENTRY,
];

#[derive(Debug, Error)]
pub enum PackError {
    #[error("Invalid pack archive: {0}")]
    InvalidArchive(String),
    #[error("Unsupported pack schema version: {0}")]
    UnsupportedSchema(u32),
    #[error("Pack integrity check failed: {0}")]
    IntegrityFailed(String),
    #[error("Pack security violation: {0}")]
    SecurityViolation(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

fn validate_entry_name(name: &str, enclosed_is_some: bool) -> Result<(), PackError> {
    if name.is_empty()
        || name.contains('\0')
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || !enclosed_is_some
    {
        return Err(PackError::SecurityViolation(format!(
            "Unsafe pack entry path rejected: {name}"
        )));
    }
    if !ALLOWED_ENTRIES.contains(&name) {
        return Err(PackError::SecurityViolation(format!(
            "Disallowed pack entry name: {name}"
        )));
    }
    Ok(())
}

fn compute_payload_sha256(entries: &[(&str, &[u8])]) -> String {
    let mut hasher = Sha256::new();
    for (name, data) in entries {
        hasher.update(name.as_bytes());
        hasher.update([0u8]);
        hasher.update((data.len() as u64).to_le_bytes());
        hasher.update(data);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn encode_subnova_pack(bundle: &SubnovaPackBundle) -> Result<Vec<u8>, PackError> {
    let series_bible_bytes = serde_json::to_vec_pretty(&bundle.series_bible)?;
    let glossary_bytes = serde_json::to_vec_pretty(&bundle.glossary)?;
    let series_tm_bytes = serde_json::to_vec_pretty(&bundle.series_tm)?;
    let work_bytes = match &bundle.work_metadata {
        Some(work) => Some(serde_json::to_vec_pretty(work)?),
        None => None,
    };

    let mut payload_for_hash: Vec<(&str, &[u8])> = vec![
        (SERIES_BIBLE_ENTRY, &series_bible_bytes),
        (GLOSSARY_ENTRY, &glossary_bytes),
        (SERIES_TM_ENTRY, &series_tm_bytes),
    ];
    if let Some(ref wb) = work_bytes {
        payload_for_hash.push((WORK_ENTRY, wb));
    }

    let sha256 = compute_payload_sha256(&payload_for_hash);
    let counts = SubnovaPackCounts {
        characters: bundle
            .series_bible
            .as_ref()
            .map(|b| b.characters.len())
            .unwrap_or(0),
        glossary_entries: bundle.glossary.len(),
        series_tm_entries: bundle.series_tm.len(),
        has_work_metadata: work_bytes.is_some(),
    };

    let manifest = SubnovaPackManifest {
        schema_version: PACK_SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at: now_unix_secs(),
        sha256,
        counts,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let all_entries: Vec<(&str, &[u8])> = std::iter::once((MANIFEST_ENTRY, manifest_bytes.as_slice()))
            .chain(payload_for_hash)
            .collect();

        for (name, data) in all_entries {
            writer
                .start_file(name, options)
                .map_err(|e| PackError::InvalidArchive(e.to_string()))?;
            writer.write_all(data)?;
        }
        writer
            .finish()
            .map_err(|e| PackError::InvalidArchive(e.to_string()))?;
    }

    let out = cursor.into_inner();
    if out.len() > MAX_PACK_ARCHIVE_BYTES {
        return Err(PackError::SecurityViolation(format!(
            "Encoded pack archive exceeds maximum size of {MAX_PACK_ARCHIVE_BYTES} bytes"
        )));
    }
    Ok(out)
}

pub fn decode_subnova_pack(
    bytes: &[u8],
) -> Result<(SubnovaPackManifest, SubnovaPackBundle), PackError> {
    if bytes.len() > MAX_PACK_ARCHIVE_BYTES {
        return Err(PackError::SecurityViolation(format!(
            "Pack archive exceeds maximum size of {MAX_PACK_ARCHIVE_BYTES} bytes"
        )));
    }

    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| PackError::InvalidArchive(e.to_string()))?;

    if archive.len() > MAX_PACK_ENTRIES {
        return Err(PackError::SecurityViolation(format!(
            "Pack archive contains {} entries (max {MAX_PACK_ENTRIES})",
            archive.len()
        )));
    }

    let mut entries: HashMap<String, Vec<u8>> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut total_uncompressed: usize = 0;

    for i in 0..archive.len() {
        let file = archive
            .by_index(i)
            .map_err(|e| PackError::InvalidArchive(e.to_string()))?;
        let name = file.name().to_string();
        let enclosed_ok = file.enclosed_name().is_some();

        if file.is_dir() {
            return Err(PackError::SecurityViolation(format!(
                "Directory entry not allowed in pack: {name}"
            )));
        }
        validate_entry_name(&name, enclosed_ok)?;

        if !seen.insert(name.clone()) {
            return Err(PackError::InvalidArchive(format!(
                "Duplicate pack entry: {name}"
            )));
        }

        let remaining = MAX_PACK_UNCOMPRESSED_BYTES.saturating_sub(total_uncompressed);
        let limit = (remaining as u64).saturating_add(1);
        let mut buf = Vec::new();
        file.take(limit).read_to_end(&mut buf)?;
        if buf.len() > remaining {
            return Err(PackError::SecurityViolation(format!(
                "Decompressed pack payload exceeds maximum size of {MAX_PACK_UNCOMPRESSED_BYTES} bytes"
            )));
        }
        total_uncompressed = total_uncompressed.saturating_add(buf.len());
        entries.insert(name, buf);
    }

    let manifest_bytes = entries
        .get(MANIFEST_ENTRY)
        .ok_or_else(|| PackError::InvalidArchive("Missing manifest.json".to_string()))?;
    let manifest: SubnovaPackManifest = serde_json::from_slice(manifest_bytes)?;

    if manifest.schema_version == 0 || manifest.schema_version > PACK_SCHEMA_VERSION {
        return Err(PackError::UnsupportedSchema(manifest.schema_version));
    }

    let series_bible_bytes = entries
        .get(SERIES_BIBLE_ENTRY)
        .ok_or_else(|| PackError::InvalidArchive("Missing series_bible.json".to_string()))?;
    let glossary_bytes = entries
        .get(GLOSSARY_ENTRY)
        .ok_or_else(|| PackError::InvalidArchive("Missing glossary.json".to_string()))?;
    let series_tm_bytes = entries
        .get(SERIES_TM_ENTRY)
        .ok_or_else(|| PackError::InvalidArchive("Missing series_tm.json".to_string()))?;

    let mut payload_for_hash: Vec<(&str, &[u8])> = Vec::with_capacity(4);
    for &entry_name in CANONICAL_PAYLOAD_ORDER {
        if let Some(data) = entries.get(entry_name) {
            payload_for_hash.push((entry_name, data.as_slice()));
        }
    }
    let computed_sha256 = compute_payload_sha256(&payload_for_hash);
    if computed_sha256 != manifest.sha256.trim().to_ascii_lowercase() {
        return Err(PackError::IntegrityFailed(format!(
            "SHA-256 mismatch (expected {}, got {computed_sha256})",
            manifest.sha256
        )));
    }

    let series_bible: Option<SeriesBible> = serde_json::from_slice(series_bible_bytes)?;
    let glossary: Vec<GlossaryEntry> = serde_json::from_slice(glossary_bytes)?;
    let series_tm: Vec<SeriesTmEntry> = serde_json::from_slice(series_tm_bytes)?;
    let work_metadata: Option<WorkArchiveItem> = match entries.get(WORK_ENTRY) {
        Some(wb) => Some(serde_json::from_slice(wb)?),
        None => None,
    };

    Ok((
        manifest,
        SubnovaPackBundle {
            series_bible,
            glossary,
            series_tm,
            work_metadata,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharacterCard, CharacterGender, MediaWorkType, WorkArchiveItem};

    fn sample_bundle(with_work: bool) -> SubnovaPackBundle {
        let bible = SeriesBible {
            id: "bible-1".to_string(),
            title: "Test Series".to_string(),
            arabic_title: "سلسلة اختبار".to_string(),
            description: "Desc".to_string(),
            world_notes: "World".to_string(),
            default_formality: "formal".to_string(),
            characters: vec![CharacterCard {
                id: "char-1".to_string(),
                bible_id: "bible-1".to_string(),
                name: "Ali".to_string(),
                arabic_name: "علي".to_string(),
                aliases: vec!["Captain".to_string()],
                gender: "male".to_string(),
                pronoun_lock: "هو".to_string(),
                speech_register: "formal".to_string(),
                addressing_notes: "Respectful".to_string(),
                relationship_notes: "Mentor".to_string(),
                is_locked: true,
                created_at: 100.0,
                updated_at: 100.0,
            }],
            created_at: 100.0,
            updated_at: 100.0,
        };
        let work_metadata = if with_work {
            Some(WorkArchiveItem {
                id: "work-1".to_string(),
                canonical_title: "Test Series".to_string(),
                arabic_title: "سلسلة اختبار".to_string(),
                media_type: MediaWorkType::Anime,
                aliases: vec!["TS".to_string()],
                synopsis: "Synopsis".to_string(),
                world_rules: "Rules".to_string(),
                default_style_preset: Some("formal".to_string()),
                cover_url: String::new(),
                sources: vec![],
                origin: crate::EntryOrigin::Manual,
                characters: vec![crate::WorkCharacter {
                    id: "wc-1".to_string(),
                    work_id: "work-1".to_string(),
                    source_name: "Ali".to_string(),
                    arabic_name: "علي".to_string(),
                    aliases: vec![],
                    gender: CharacterGender::Male,
                    role: crate::CharacterRole::Main,
                    is_pinned: true,
                    personality: String::new(),
                    speech_style: String::new(),
                    formality: crate::SpeechFormality::Formal,
                    address_rules: String::new(),
                    relationships: vec![],
                    catchphrases: vec![],
                    notes: String::new(),
                    origin: crate::EntryOrigin::Manual,
                    is_locked: true,
                    created_at: 100.0,
                    updated_at: 100.0,
                }],
                terms: vec![],
                created_at: 100.0,
                updated_at: 100.0,
                last_researched_at: None,
            })
        } else {
            None
        };

        SubnovaPackBundle {
            series_bible: Some(bible),
            glossary: vec![GlossaryEntry {
                term: "Blade".to_string(),
                target: "نصل".to_string(),
                ..Default::default()
            }],
            series_tm: vec![SeriesTmEntry {
                bible_id: "bible-1".to_string(),
                source_hash: "abc123".to_string(),
                source_text: "Hello".to_string(),
                translated_text: "مرحبا".to_string(),
                episode_id: "ep-1".to_string(),
                updated_at: 100.0,
            }],
            work_metadata,
        }
    }

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for (name, data) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn round_trip_encode_decode() {
        for with_work in [false, true] {
            let bundle = sample_bundle(with_work);
            let archive = encode_subnova_pack(&bundle).unwrap();
            let (manifest, decoded) = decode_subnova_pack(&archive).unwrap();

            assert_eq!(manifest.schema_version, PACK_SCHEMA_VERSION);
            assert_eq!(manifest.counts.characters, 1);
            assert_eq!(manifest.counts.glossary_entries, 1);
            assert_eq!(manifest.counts.series_tm_entries, 1);
            assert_eq!(manifest.counts.has_work_metadata, with_work);
            assert_eq!(decoded.series_bible, bundle.series_bible);
            assert_eq!(decoded.glossary, bundle.glossary);
            assert_eq!(decoded.series_tm, bundle.series_tm);
            assert_eq!(decoded.work_metadata.is_some(), with_work);
        }
    }

    #[test]
    fn rejects_zip_slip_entries() {
        for bad_name in ["../evil.json", "/abs.json", "C:\\evil.json", "sub/file.json"] {
            let zip_bytes = build_zip(&[(bad_name, b"{}")]);
            let err = decode_subnova_pack(&zip_bytes).unwrap_err();
            assert!(
                matches!(err, PackError::SecurityViolation(_)),
                "expected SecurityViolation for {bad_name}, got {err:?}"
            );
        }
    }

    #[test]
    fn rejects_disallowed_and_duplicate_entries() {
        let bad_entry = build_zip(&[("evil.txt", b"nope")]);
        assert!(matches!(
            decode_subnova_pack(&bad_entry),
            Err(PackError::SecurityViolation(_))
        ));

        let valid_manifest = serde_json::to_vec(&SubnovaPackManifest {
            schema_version: PACK_SCHEMA_VERSION,
            app_version: "2.0.1".to_string(),
            created_at: 1.0,
            sha256: "0".repeat(64),
            counts: SubnovaPackCounts::default(),
        })
        .unwrap();
        let mut dup = build_zip(&[
            (MANIFEST_ENTRY, &valid_manifest),
            (GLOSSARY_ENTRY, &valid_manifest),
        ]);
        let needle = GLOSSARY_ENTRY.as_bytes();
        let replacement = MANIFEST_ENTRY.as_bytes();
        assert_eq!(needle.len(), replacement.len());
        let mut i = 0;
        while i + needle.len() <= dup.len() {
            if &dup[i..i + needle.len()] == needle {
                dup[i..i + needle.len()].copy_from_slice(replacement);
                i += needle.len();
            } else {
                i += 1;
            }
        }
        assert!(matches!(
            decode_subnova_pack(&dup),
            Err(PackError::InvalidArchive(_))
        ));
    }

    #[test]
    fn rejects_oversized_archive_and_zip_bomb() {
        let oversized = vec![0u8; MAX_PACK_ARCHIVE_BYTES + 1];
        assert!(matches!(
            decode_subnova_pack(&oversized),
            Err(PackError::SecurityViolation(_))
        ));

        // Highly compressible payload slightly above MAX_PACK_UNCOMPRESSED_BYTES
        let bomb_payload = vec![b'A'; MAX_PACK_UNCOMPRESSED_BYTES + 1024];
        let bomb_zip = build_zip(&[(SERIES_BIBLE_ENTRY, &bomb_payload)]);
        assert!(bomb_zip.len() < MAX_PACK_ARCHIVE_BYTES);
        assert!(matches!(
            decode_subnova_pack(&bomb_zip),
            Err(PackError::SecurityViolation(_))
        ));
    }

    #[test]
    fn rejects_bad_checksum() {
        let sb = b"null";
        let gl = b"[]";
        let tm = b"[]";
        let manifest = serde_json::to_vec(&SubnovaPackManifest {
            schema_version: PACK_SCHEMA_VERSION,
            app_version: "2.0.1".to_string(),
            created_at: 1.0,
            sha256: "0".repeat(64),
            counts: SubnovaPackCounts::default(),
        })
        .unwrap();
        let zip_bytes = build_zip(&[
            (MANIFEST_ENTRY, &manifest),
            (SERIES_BIBLE_ENTRY, sb),
            (GLOSSARY_ENTRY, gl),
            (SERIES_TM_ENTRY, tm),
        ]);
        assert!(matches!(
            decode_subnova_pack(&zip_bytes),
            Err(PackError::IntegrityFailed(_))
        ));
    }

    #[test]
    fn rejects_unsupported_schema() {
        for bad_version in [0u32, PACK_SCHEMA_VERSION + 10] {
            let manifest = serde_json::to_vec(&SubnovaPackManifest {
                schema_version: bad_version,
                app_version: "2.0.1".to_string(),
                created_at: 1.0,
                sha256: String::new(),
                counts: SubnovaPackCounts::default(),
            })
            .unwrap();
            let zip_bytes = build_zip(&[(MANIFEST_ENTRY, &manifest)]);
            assert!(matches!(
                decode_subnova_pack(&zip_bytes),
                Err(PackError::UnsupportedSchema(v)) if v == bad_version
            ));
        }
    }
}
