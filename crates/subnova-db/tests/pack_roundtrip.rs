use subnova_core::{
    decode_subnova_pack, encode_subnova_pack, CharacterCard, CharacterGender, CharacterRole,
    EntryOrigin, GlossaryEntry, MediaWorkType, Project, SeriesBible, SeriesTmEntry,
    SpeechFormality, TermCategory, WorkArchiveItem, WorkCharacter, WorkTerm,
};
use subnova_db::Database;
use tempfile::tempdir;

#[test]
fn subnova_pack_full_db_zip_db_roundtrip() {
    let dir = tempdir().unwrap();
    let src_db = Database::open(&dir.path().join("source.db")).unwrap();
    let dst_db = Database::open(&dir.path().join("dest.db")).unwrap();

    let src_project = Project {
        id: "proj-src".to_string(),
        name: "Episode 1".to_string(),
        work_id: Some("work-1".to_string()),
        series_bible_id: Some("bible-1".to_string()),
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: None,
        raw_ass_header: None,
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: "modern_standard_arabic".to_string(),
        created_at: 100.0,
        updated_at: 100.0,
        cues: vec![],
        glossary: vec![GlossaryEntry {
            term: "Shadow Blade".to_string(),
            target: "نصل الظل".to_string(),
            notes: Some("Keep consistent".to_string()),
            gender: Some("male".to_string()),
            category: Some("ability".to_string()),
            keep_original: false,
            ..Default::default()
        }],
        speaker_map: Default::default(),
    };
    src_db.save_project(&src_project).unwrap();

    let bible = SeriesBible {
        id: "bible-1".to_string(),
        title: "Chronicles of Dawn".to_string(),
        arabic_title: "سجلات الفجر".to_string(),
        description: "Fantasy series".to_string(),
        world_notes: "Old kingdom register".to_string(),
        default_formality: "formal".to_string(),
        characters: vec![CharacterCard {
            id: "char-1".to_string(),
            bible_id: "bible-1".to_string(),
            name: "Kael".to_string(),
            arabic_name: "كايل".to_string(),
            aliases: vec!["The Wanderer".to_string()],
            gender: "male".to_string(),
            pronoun_lock: "هو/ضمائر المذكر".to_string(),
            speech_register: "formal".to_string(),
            addressing_notes: "Uses formal address with elders".to_string(),
            relationship_notes: "Lyra: sister؛ Elder: mentor".to_string(),
            is_locked: true,
            created_at: 100.0,
            updated_at: 100.0,
        }],
        created_at: 100.0,
        updated_at: 100.0,
    };
    src_db.create_series_bible(&bible).unwrap();

    let tm_entries = vec![
        SeriesTmEntry {
            bible_id: "bible-1".to_string(),
            source_hash: "hash-1".to_string(),
            source_text: "Dawn is breaking.".to_string(),
            translated_text: "الفجر يبزغ.".to_string(),
            episode_id: "ep-1".to_string(),
            updated_at: 101.0,
        },
        SeriesTmEntry {
            bible_id: "bible-1".to_string(),
            source_hash: "hash-2".to_string(),
            source_text: "Draw your blade.".to_string(),
            translated_text: "استل نصلك.".to_string(),
            episode_id: "ep-1".to_string(),
            updated_at: 102.0,
        },
    ];
    src_db
        .upsert_series_tm_entries("bible-1", "ep-1", &tm_entries)
        .unwrap();

    let work = WorkArchiveItem {
        id: "work-1".to_string(),
        canonical_title: "Chronicles of Dawn".to_string(),
        arabic_title: "سجلات الفجر".to_string(),
        media_type: MediaWorkType::Anime,
        aliases: vec!["CoD".to_string()],
        synopsis: "An epic tale".to_string(),
        world_rules: "Use Classical Arabic".to_string(),
        default_style_preset: Some("formal".to_string()),
        cover_url: String::new(),
        sources: vec![],
        origin: EntryOrigin::Manual,
        characters: vec![WorkCharacter {
            id: "wc-1".to_string(),
            work_id: "work-1".to_string(),
            source_name: "Kael".to_string(),
            arabic_name: "كايل".to_string(),
            aliases: vec!["The Wanderer".to_string()],
            gender: CharacterGender::Male,
            role: CharacterRole::Main,
            is_pinned: true,
            personality: "Calm".to_string(),
            speech_style: "Measured".to_string(),
            formality: SpeechFormality::Formal,
            address_rules: "Formal".to_string(),
            relationships: vec![],
            catchphrases: vec![],
            notes: "Lead".to_string(),
            origin: EntryOrigin::Manual,
            is_locked: true,
            created_at: 100.0,
            updated_at: 100.0,
        }],
        terms: vec![WorkTerm {
            id: "wt-1".to_string(),
            work_id: "work-1".to_string(),
            term: "Shadow Blade".to_string(),
            target: "نصل الظل".to_string(),
            plural_term: String::new(),
            plural_target: String::new(),
            category: TermCategory::Ability,
            gender: None,
            notes: String::new(),
            forbidden_alternatives: vec!["سيف الظل".to_string()],
            origin: EntryOrigin::Manual,
            is_locked: true,
            created_at: 100.0,
            updated_at: 100.0,
        }],
        created_at: 100.0,
        updated_at: 100.0,
        last_researched_at: None,
    };
    src_db.save_work(&work).unwrap();

    let exported = src_db
        .export_subnova_pack_bundle("bible-1", Some("proj-src"), Some("work-1"))
        .unwrap()
        .expect("bundle should exist");

    let zip_bytes = encode_subnova_pack(&exported).unwrap();
    let (manifest, decoded) = decode_subnova_pack(&zip_bytes).unwrap();
    assert_eq!(manifest.counts.characters, 1);
    assert_eq!(manifest.counts.glossary_entries, 1);
    assert_eq!(manifest.counts.series_tm_entries, 2);
    assert!(manifest.counts.has_work_metadata);

    let dst_project = Project {
        id: "proj-dst".to_string(),
        name: "Episode 2".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: None,
        raw_ass_header: None,
        source_lang: "English".to_string(),
        target_lang: "Arabic".to_string(),
        style_preset: "modern_standard_arabic".to_string(),
        created_at: 200.0,
        updated_at: 200.0,
        cues: vec![],
        glossary: vec![],
        speaker_map: Default::default(),
    };
    dst_db.save_project(&dst_project).unwrap();

    let summary = dst_db
        .import_subnova_pack_bundle(&decoded, Some("proj-dst"))
        .unwrap();
    assert_eq!(summary.bible_id.as_deref(), Some("bible-1"));
    assert_eq!(summary.bible_title.as_deref(), Some("Chronicles of Dawn"));
    assert_eq!(summary.characters_imported, 1);
    assert_eq!(summary.glossary_imported, 1);
    assert_eq!(summary.series_tm_imported, 2);
    assert!(summary.work_imported);
    assert_eq!(summary.bound_project_id.as_deref(), Some("proj-dst"));

    // Verify bible + character + relationship notes
    let loaded_bible = dst_db.get_series_bible("bible-1").unwrap().unwrap();
    assert_eq!(loaded_bible.title, "Chronicles of Dawn");
    assert_eq!(loaded_bible.characters.len(), 1);
    assert_eq!(loaded_bible.characters[0].name, "Kael");
    assert_eq!(
        loaded_bible.characters[0].relationship_notes,
        "Lyra: sister؛ Elder: mentor"
    );

    // Verify Series TM
    let loaded_tm = dst_db.list_series_tm_entries("bible-1").unwrap();
    assert_eq!(loaded_tm.len(), 2);
    assert!(loaded_tm
        .iter()
        .any(|e| e.source_hash == "hash-1" && e.translated_text == "الفجر يبزغ."));

    // Verify project binding and glossary merge
    let loaded_project = dst_db.get_project("proj-dst").unwrap().unwrap();
    assert_eq!(loaded_project.series_bible_id.as_deref(), Some("bible-1"));
    assert_eq!(loaded_project.glossary.len(), 1);
    assert_eq!(loaded_project.glossary[0].term, "Shadow Blade");
    assert_eq!(loaded_project.glossary[0].target, "نصل الظل");

    // Verify work metadata survived
    let loaded_work = dst_db.get_work("work-1").unwrap().unwrap();
    assert_eq!(loaded_work.canonical_title, "Chronicles of Dawn");
    assert_eq!(loaded_work.characters.len(), 1);
    assert_eq!(loaded_work.terms.len(), 1);
}
