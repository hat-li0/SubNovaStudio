use subnova_core::{Project, QcIssueCategory, SubtitleCue};
use subnova_subtitles::ass::{parse_ass, serialize_ass};
use subnova_subtitles::live_preview::build_live_ass_preview;
use subnova_subtitles::qa_linter::{auto_fix_safe_issues, scan_qc_issues};
use subnova_subtitles::tag_guardian::{protect_ass_tags, restore_and_repair_ass_tags};
use subnova_subtitles::{ExportMode, SerializeOptions};

const VISUAL_TAGS: &[&str] = &[
    r"\pos(960,240)",
    r"\move(100,200,900,200,0,1200)",
    r"\frz-12.5",
    r"\fscx120\fscy120",
    r"\an8",
    r"\fad(150,150)",
    r"\fade(255,0,255,0,200,1000,1200)",
    r"\org(640,360)",
];

fn sample_visual_cues() -> Vec<SubtitleCue> {
    vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 3500,
            text: r"{\an8\pos(960,240)\fad(150,150)}STATION ALPHA".to_string(),
            translated_text: r"{\an8\pos(960,240)\fad(150,150)}محطة ألفا".to_string(),
            style: Some("Signs".to_string()),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 3600,
            end_ms: 6000,
            text: r"{\move(100,200,900,200,0,1200)\frz-12.5}Warning sign".to_string(),
            translated_text: r"{\move(100,200,900,200,0,1200)\frz-12.5}لافتة تحذير".to_string(),
            style: Some("Signs".to_string()),
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 6100,
            end_ms: 8500,
            text: r"{\org(640,360)\fscx120\fscy120\fade(255,0,255,0,200,1000,1200)}TOKYO 2099".to_string(),
            translated_text: r"{\org(640,360)\fscx120\fscy120\fade(255,0,255,0,200,1000,1200)}طوكيو 2099!".to_string(),
            style: Some("Signs".to_string()),
            ..Default::default()
        },
        SubtitleCue {
            id: 4,
            start_ms: 8600,
            end_ms: 11000,
            text: r"{\an8\pos(960,240)\fnArial}Welcome to SubNova!".to_string(),
            translated_text: r"{\an8\pos(960,240)\fnArial}مرحبا بكم في SubNova!".to_string(),
            style: Some("Default".to_string()),
            ..Default::default()
        },
    ]
}

fn sample_project(raw_ass_header: Option<&str>, cues: Vec<SubtitleCue>) -> Project {
    Project {
        id: "proj-visual-roundtrip".to_string(),
        name: "Visual Tag Roundtrip".to_string(),
        work_id: None,
        series_bible_id: None,
        media_path: None,
        media_filename: None,
        media_duration_sec: None,
        source_dir: None,
        original_filename: Some("episode.ass".to_string()),
        raw_ass_header: raw_ass_header.map(ToOwned::to_owned),
        source_lang: "en".to_string(),
        target_lang: "ar".to_string(),
        style_preset: "modern_standard_arabic".to_string(),
        created_at: 0.0,
        updated_at: 0.0,
        cues,
        glossary: Vec::new(),
        speaker_map: Default::default(),
    }
}

fn assert_no_bidi_inside_override_blocks(ass_text: &str) {
    let mut in_brace = false;
    for ch in ass_text.chars() {
        match ch {
            '{' => in_brace = true,
            '}' => in_brace = false,
            '\u{200F}' | '\u{200E}' | '\u{202A}' | '\u{202B}' | '\u{202C}' if in_brace => {
                panic!("Found BiDi control char U+{:04X} inside ASS override block: {ass_text}", ch as u32);
            }
            _ => {}
        }
    }
}

#[test]
fn tag_guardian_protects_and_restores_all_visual_tags_intact() {
    let src = r"{\an8\pos(960,240)\fad(150,150)\org(640,360)}Title {\move(100,200,900,200,0,1200)\frz-12.5\fscx120\fscy120\fade(255,0,255,0,200,1000,1200)}TOKYO 2099";
    let protected = protect_ass_tags(src);
    assert!(!protected.is_vector_drawing);
    assert_eq!(protected.tokens.len(), 2);
    for tag in VISUAL_TAGS {
        assert!(!protected.masked.contains(tag), "tag leaked into masked text: {tag}");
    }

    let llm_out = format!(
        "{}عنوان {}طوكيو 2099",
        protected.placeholder_for(0),
        protected.placeholder_for(1)
    );
    let (restored, report) = restore_and_repair_ass_tags(&protected, &llm_out);
    assert!(report.is_lossless);
    assert_eq!(report.original_tag_count, 2);
    assert_eq!(report.restored_tag_count, 2);
    for tag in VISUAL_TAGS {
        assert!(restored.contains(tag), "missing tag after restore: {tag} in {restored}");
    }
}

#[test]
fn tag_guardian_repairs_dropped_reordered_and_spaced_visual_placeholders() {
    // 1. Dropped leading visual block combined with \r reset tag
    let src_reset = r"{\rDefault\an8\pos(960,240)\fad(150,150)}Hello world";
    let prot_reset = protect_ass_tags(src_reset);
    let (restored_reset, report_reset) = restore_and_repair_ass_tags(&prot_reset, "مرحبا بالعالم");
    assert!(
        restored_reset.starts_with(r"{\rDefault\an8\pos(960,240)\fad(150,150)}"),
        "leading visual block with \\r must restore at start: {restored_reset}"
    );
    assert!(report_reset.is_lossless);
    assert_eq!(report_reset.missing_tags_repaired, 1);

    // 2. Non-zero leading visual block dropped after an opening style tag
    let src_multi = r"{\i1}{\pos(960,240)\move(100,200,900,200,0,1200)\org(640,360)\an8\fad(150,150)\fade(255,0,255,0,200,1000,1200)}Alert";
    let prot_multi = protect_ass_tags(src_multi);
    let llm_dropped_visual = format!("{}تنبيه", prot_multi.placeholder_for(0));
    let (restored_multi, report_multi) =
        restore_and_repair_ass_tags(&prot_multi, &llm_dropped_visual);
    assert!(
        restored_multi.starts_with(r"{\pos(960,240)\move(100,200,900,200,0,1200)\org(640,360)\an8\fad(150,150)\fade(255,0,255,0,200,1000,1200)}"),
        "dropped leading visual block must restore at start: {restored_multi}"
    );
    assert!(report_multi.is_lossless);

    // 3. LLM injected spaces/newlines inside placeholder token and reordered text around it
    let src_spaced = r"{\pos(960,240)\frz-12.5\fscx120\fscy120}Slide text";
    let prot_spaced = protect_ass_tags(src_spaced);
    let llm_spaced = "نص شريحة __SNTAG_\n 0 __مختلط";
    let (restored_spaced, report_spaced) =
        restore_and_repair_ass_tags(&prot_spaced, llm_spaced);
    assert!(
        restored_spaced.contains(r"{\pos(960,240)\frz-12.5\fscx120\fscy120}"),
        "visual block must recover despite injected spaces/newlines: {restored_spaced}"
    );
    assert!(!restored_spaced.contains("__SNTAG_"));
    assert!(report_spaced.is_lossless);
    assert!(report_spaced.repaired_tag_count >= 1);
}

#[test]
fn autofix_and_qc_scan_yield_zero_bidi_warnings_and_keep_visual_tags() {
    let mut cues = sample_visual_cues();
    let (summary, _modified) = auto_fix_safe_issues("proj-qc", &mut cues, &[], 50, 25.0, 42);
    assert_eq!(summary.scanned_cues, 4);

    let issues = scan_qc_issues(&cues, &[], 25.0, 42);
    let bidi_issues: Vec<_> = issues
        .iter()
        .filter(|i| i.category == QcIssueCategory::ArabicRtlBidi)
        .collect();
    assert!(
        bidi_issues.is_empty(),
        "expected 0 BiDi issues after auto_fix_safe_issues, got: {bidi_issues:?}"
    );

    let combined: String = cues.iter().map(|c| c.translated_text.as_str()).collect();
    for tag in VISUAL_TAGS {
        assert!(combined.contains(tag), "visual tag lost in auto_fix: {tag}");
    }
    assert_no_bidi_inside_override_blocks(&combined);

    // Verify strict idempotency on second run
    let (summary_2, modified_2) = auto_fix_safe_issues("proj-qc", &mut cues, &[], 50, 25.0, 42);
    assert_eq!(summary_2.total_fixes, 0);
    assert!(modified_2.is_empty());
}

#[test]
fn live_preview_preserves_custom_play_res_and_visual_tags_across_all_modes() {
    let header_custom = "[Script Info]\nTitle: 4K Test\nPlayResX: 3840\nPlayResY: 2160\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,72,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3,1,2,40,40,40,1\nStyle: Signs,Arial,64,&H0000FFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,0,8,20,20,20,1";
    let project = sample_project(Some(header_custom), sample_visual_cues());

    for mode in [ExportMode::Translated, ExportMode::Source, ExportMode::Bilingual] {
        let resp = build_live_ass_preview(&project, mode, "Cairo", 54);
        assert!(resp.ass_content.contains("PlayResX: 3840"), "mode {mode:?}");
        assert!(resp.ass_content.contains("PlayResY: 2160"), "mode {mode:?}");
        for tag in VISUAL_TAGS {
            assert!(
                resp.ass_content.contains(tag),
                "missing visual tag {tag} in mode {mode:?}"
            );
        }
        assert_no_bidi_inside_override_blocks(&resp.ass_content);
    }

    // Partial header without [V4+ Styles] must still preserve PlayResX/PlayResY
    let partial_header = "[Script Info]\nTitle: Partial\nPlayResX: 1280\nPlayResY: 720";
    let partial_proj = sample_project(Some(partial_header), sample_visual_cues());
    let partial_resp = build_live_ass_preview(&partial_proj, ExportMode::Translated, "Cairo", 54);
    assert!(partial_resp.ass_content.contains("PlayResX: 1280"));
    assert!(partial_resp.ass_content.contains("PlayResY: 720"));

    // Absent header falls back to 1920x1080
    let no_header_proj = sample_project(None, sample_visual_cues());
    let fallback_resp = build_live_ass_preview(&no_header_proj, ExportMode::Translated, "Cairo", 54);
    assert!(fallback_resp.ass_content.contains("PlayResX: 1920"));
    assert!(fallback_resp.ass_content.contains("PlayResY: 1080"));
}

#[test]
fn serialize_and_parse_ass_roundtrip_with_bidi_rlm_and_font_remap() {
    let header = "[Script Info]\nTitle: Roundtrip\nPlayResX: 1920\nPlayResY: 1080\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,54,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,40,40,40,1\nStyle: Signs,Arial,48,&H0000FFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,0,8,20,20,20,1";
    let cues = sample_visual_cues();
    let opts = SerializeOptions {
        mode: ExportMode::Translated,
        font_name: "Tajawal".to_string(),
        font_size: 54,
        preserve_source_style: true,
        raw_ass_header: Some(header.to_string()),
        bidi_rlm_anchor: true,
        remap_latin_fonts: true,
        fps: 23.976,
        target_lang: None,
    };

    let ass = serialize_ass(&cues, &opts);
    assert_no_bidi_inside_override_blocks(&ass);
    assert!(ass.contains(r"{\an8\pos(960,240)\fnArial}") || ass.contains(r"{\an8\pos(960,240)\fnTajawal}"));
    // All visual tags must survive verbatim alongside Arabic RTL text and RLM anchoring.
    for tag in VISUAL_TAGS {
        assert!(ass.contains(tag), "missing visual tag after serialize_ass: {tag}\n{ass}");
    }
    assert!(ass.contains('\u{200F}'), "expected RLM anchor on Arabic RTL cues");

    // Round-trip through parse_ass and verify raw_tags and text still contain every visual tag.
    let parsed = parse_ass(&ass);
    assert_eq!(parsed.len(), cues.len());
    let parsed_tags: String = parsed.iter().map(|c| c.raw_tags.as_str()).collect();
    for tag in VISUAL_TAGS {
        assert!(parsed_tags.contains(tag), "missing visual tag after parse_ass: {tag}");
    }
    assert_no_bidi_inside_override_blocks(&parsed_tags);
}
