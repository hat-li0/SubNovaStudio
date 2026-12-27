use std::collections::HashMap;
use std::path::PathBuf;
use subnova_core::SubtitleCue;
use subnova_subtitles::ass::{
    extract_header, parse_ass, remap_ass_header_fonts, remap_inline_fn_tags, serialize_ass,
};
use subnova_subtitles::formatting::{
    anchor_arabic_bidi, balance_arabic_lines, clean_corrupted_backslashes,
    deduplicate_cues_for_translation, extract_clean_dialogue, is_non_translatable_cue,
    normalize_stutter, restore_deduplicated_translations, restore_formatting, sanitize_ass_tags,
    strip_raw_byte_tokens_and_stray_html, fix_arabic_orthography,
};
use subnova_subtitles::sbv::parse_sbv;
use subnova_subtitles::srt::parse_srt;
use subnova_subtitles::sub::{parse_sub, serialize_sub};
use subnova_subtitles::{
    decode_subtitle_bytes, detect_format, parse_subtitles, serialize_subtitles, ExportMode,
    SerializeOptions, SubtitleFormat,
};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(name)
}

#[test]
fn test_oracle_1_bom_and_content_sniffing() {
    let bom_srt = "\u{FEFF}1\n00:00:01,000 --> 00:00:02,000\nHello\n";
    let decoded = decode_subtitle_bytes(bom_srt.as_bytes());
    assert!(!decoded.starts_with('\u{FEFF}'));
    assert_eq!(detect_format(Some("wrong.txt"), &decoded), Some(SubtitleFormat::Srt));

    let ass_content = std::fs::read_to_string(fixture_path("arabic_sub.ass")).expect("read ass");
    assert_eq!(detect_format(None, &ass_content), Some(SubtitleFormat::Ass));

    let vtt_content = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n";
    assert_eq!(detect_format(None, vtt_content), Some(SubtitleFormat::Vtt));
}

#[test]
fn test_oracle_2_ass_centiseconds_milliseconds_dynamic_format_and_margins() {
    let ass = "\
[Script Info]
ScriptType: v4.00+

[Events]
Format: Text, End, Start, Style, Name, Layer, MarginL, MarginR, MarginV, Effect
Dialogue: Hello world,0:00:02.500,0:00:01.25,Default,Hero,2,0,0,0,Banner
";
    let cues = parse_ass(ass);
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].start_ms, 1250);
    assert_eq!(cues[0].end_ms, 2500);
    assert_eq!(cues[0].layer, 2);
    assert_eq!(cues[0].margin_l, 0);
    assert_eq!(cues[0].margin_r, 0);
    assert_eq!(cues[0].margin_v, 0);
    assert_eq!(cues[0].speaker.as_deref(), Some("Hero"));
    assert_eq!(cues[0].text, "Hello world");
}

#[test]
fn test_oracle_3_ass_style_preservation_and_bilingual_injection() {
    let ass_raw = std::fs::read_to_string(fixture_path("arabic_sub.ass")).expect("fixture");
    let header = extract_header(&ass_raw).expect("header");
    let mut cues = parse_ass(&ass_raw);
    cues[0].translated_text = "مرحباً".to_string();

    let out = serialize_ass(
        &cues,
        &SerializeOptions {
            mode: ExportMode::Bilingual,
            preserve_source_style: true,
            raw_ass_header: Some(header),
            ..Default::default()
        },
    );
    assert!(out.contains("Style: Default,Cairo,52"));
    assert!(out.contains("Style: SubNova_Source,Arial,28"));
    assert!(out.contains("Dialogue: 0,0:00:00.50,0:00:02.50,Default,"));
    assert!(out.contains("Dialogue: 0,0:00:00.50,0:00:02.50,SubNova_Source,"));
}

#[test]
fn test_oracle_4_srt_extended_hours_and_fractions() {
    let srt = "\
1
102:05:09,5 --> 102:05:12.25
Extended hours test
";
    let cues = parse_srt(srt);
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].start_ms, ((102 * 3600 + 5 * 60 + 9) * 1000) + 500);
    assert_eq!(cues[0].end_ms, ((102 * 3600 + 5 * 60 + 12) * 1000) + 250);

    let out = serialize_subtitles(
        SubtitleFormat::Srt,
        &cues,
        &SerializeOptions {
            mode: ExportMode::Source,
            ..Default::default()
        },
    );
    assert!(out.contains("102:05:09,500 --> 102:05:12,250"));
}

#[test]
fn test_oracle_5_and_6_vtt_sbv_sub_and_lossless_roundtrip() {
    let sbv = "1:02.500,1:05.000\nTwo segment SBV\n";
    let sbv_cues = parse_sbv(sbv);
    assert_eq!(sbv_cues.len(), 1);
    assert_eq!(sbv_cues[0].start_ms, 62500);

    let sub = "{1}{1}25.000\n{25}{75}Frame cue|Line two\n";
    let sub_cues = parse_sub(sub, 23.976);
    assert_eq!(sub_cues.len(), 1);
    assert_eq!(sub_cues[0].start_ms, 1000);
    assert_eq!(sub_cues[0].end_ms, 3000);
    assert_eq!(sub_cues[0].text, "Frame cue\nLine two");

    let serialized_sub = serialize_sub(
        &sub_cues,
        &SerializeOptions {
            mode: ExportMode::Source,
            fps: 25.0,
            ..Default::default()
        },
        true,
    );
    assert!(serialized_sub.starts_with("{1}{1}25.000\n{25}{75}"));

    let srt_fixture = std::fs::read_to_string(fixture_path("test_sub.srt")).expect("srt fixture");
    for fmt in [
        SubtitleFormat::Ass,
        SubtitleFormat::Srt,
        SubtitleFormat::Vtt,
        SubtitleFormat::Sbv,
        SubtitleFormat::Sub,
    ] {
        let parsed = parse_subtitles(Some("test.srt"), &srt_fixture).expect("parse");
        let serialized = serialize_subtitles(
            fmt,
            &parsed.cues,
            &SerializeOptions {
                mode: ExportMode::Source,
                ..Default::default()
            },
        );
        let reparsed = parse_subtitles(Some(&format!("out.{}", fmt.ext())), &serialized)
            .expect("reparse");
        assert_eq!(reparsed.cues.len(), parsed.cues.len());
    }
}

#[test]
fn test_oracle_7_to_14_formatting_isolation_and_dedup() {
    // Item 7: Leading/trailing tag isolation
    let (clean, meta) = extract_clean_dialogue("{\\an8\\pos(960,100)}[Hello world]{\\r}");
    assert_eq!(clean, "Hello world");
    assert_eq!(meta.leading_tags, "{\\an8\\pos(960,100)}");
    assert_eq!(meta.trailing_tags, "{\\r}");
    assert_eq!(
        meta.bracket_pair,
        Some(("[".to_string(), "]".to_string()))
    );
    let restored = restore_formatting("{\\an8}مرحباً بالعالم{\\r}", "", &meta);
    assert_eq!(restored, "{\\an8\\pos(960,100)}[مرحباً بالعالم]{\\r}");

    // Item 8: Vector drawing & symbol fonts
    let (vec_clean, vec_meta) = extract_clean_dialogue("{\\p1}m 0 0 l 100 0 100 100{\\p0}");
    assert!(vec_clean.is_empty());
    assert!(vec_meta.is_vector_drawing);
    let (sym_clean, sym_meta) = extract_clean_dialogue("{\\fnWebdings}a");
    assert!(sym_clean.is_empty());
    assert!(sym_meta.is_symbol_font);

    // Item 9: Corrupted backslashes & Spanish punctuation
    assert_eq!(
        clean_corrupted_backslashes("¿\\تأخذ\\\\Nهذا¡"),
        "تأخذ\\Nهذا"
    );

    // Item 10: Raw byte tokens & stray HTML
    assert_eq!(
        strip_raw_byte_tokens_and_stray_html("<div><0x20><i>مرحباً</i><br/></div>"),
        "<i>مرحباً</i>"
    );

    // Item 11: Arabic line balancing & BiDi RLM
    let long_ar = "هذا نص عربي طويل جداً يحتاج إلى تقسيم متوازن بين السطرين ليظهر بشكل جميل على الشاشة";
    let balanced = balance_arabic_lines(long_ar, 1);
    assert!(balanced.contains('\n'));
    let anchored = anchor_arabic_bidi("مرحباً بكم.");
    assert!(anchored.starts_with('\u{200F}'));
    assert!(anchored.ends_with('\u{200F}'));

    // Item 12: Stutter normalization
    assert_eq!(normalize_stutter("A-A-Amona and W-Wait", &[]), "Amona and Wait");

    // Item 13: Karaoke/Romaji & short animated frame protection
    let op_cue = SubtitleCue {
        id: 1,
        start_ms: 0,
        end_ms: 2000,
        text: "{\\k20}Sakura".to_string(),
        style: Some("OP".to_string()),
        ..Default::default()
    };
    assert!(is_non_translatable_cue(&op_cue, true, false));

    let short_cue = SubtitleCue {
        id: 2,
        start_ms: 0,
        end_ms: 80,
        text: "A".to_string(),
        ..Default::default()
    };
    assert!(is_non_translatable_cue(&short_cue, false, false));

    let title_sign = SubtitleCue {
        id: 3,
        start_ms: 0,
        end_ms: 3000,
        text: "[Title] Episode 1".to_string(),
        style: Some("Default".to_string()),
        ..Default::default()
    };
    assert!(!is_non_translatable_cue(&title_sign, true, false));

    // Item 14: Exact deduplication preserving distinct tags
    let dup_cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 1000,
            text: "{\\an8}Next Episode".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 2000,
            end_ms: 3000,
            text: "{\\pos(100,200)}Next Episode".to_string(),
            ..Default::default()
        },
    ];
    let groups = deduplicate_cues_for_translation(&dup_cues);
    assert_eq!(groups.len(), 1);
    let mut rep_map = HashMap::new();
    rep_map.insert(1, "الحلقة القادمة".to_string());
    let restored_map = restore_deduplicated_translations(&groups, &rep_map);
    assert_eq!(restored_map[&1], "{\\an8}الحلقة القادمة");
    assert_eq!(restored_map[&2], "{\\pos(100,200)}الحلقة القادمة");
}

#[test]
fn test_ass_tag_sanitizer_edge_cases() {
    // Adjacent empty override pairs
    assert_eq!(sanitize_ass_tags("{\\i1\\b1}{\\i0\\b0}مرحباً"), "مرحباً");
    assert_eq!(sanitize_ass_tags("{\\an8\\i1}{\\i0}مرحباً"), "{\\an8}مرحباً");

    // Orphaned closing tags without opener
    assert_eq!(sanitize_ass_tags("{\\i0\\b0}مرحباً"), "مرحباً");
    assert_eq!(sanitize_ass_tags("{\\an8\\i0}مرحباً"), "{\\an8}مرحباً");

    // Valid paired tags preserved
    assert_eq!(
        sanitize_ass_tags("{\\i1}مرحباً{\\i0}"),
        "{\\i1}مرحباً{\\i0}"
    );

    // Malformed double backslashes inside override blocks
    assert_eq!(
        sanitize_ass_tags("{\\\\an4}مرحباً"),
        "{\\an4}مرحباً"
    );
    assert_eq!(
        sanitize_ass_tags("{\\\\pos(100,200)\\\\i1}مرحباً{\\\\i0}"),
        "{\\pos(100,200)\\i1}مرحباً{\\i0}"
    );

    // Unbalanced braces
    assert_eq!(sanitize_ass_tags("{\\an8مرحباً"), "{\\an8مرحباً}");
    assert_eq!(sanitize_ass_tags("مرحباً}"), "مرحباً");

    // Vector drawings (\p1) left 100% untouched
    let drawing = "{\\p1\\pos(100,200)}m 0 0 l 100 0 100 100{\\p0}";
    assert_eq!(sanitize_ass_tags(drawing), drawing);
}

#[test]
fn test_latin_font_remapping_and_oped_toggle_and_ass_roundtrip() {
    let raw_ass = "\
[Script Info]
Title: Test
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Volkhov,48,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1
Style: OP_Eng,Cardo,44,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,8,20,20,30,1
Style: SignIcon,Webdings,30,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,5,20,20,30,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\\\an4}{\\i1\\b1}{\\i0\\b0}{\\fnVolkhov}Hello world!{\\i0}
Dialogue: 0,0:00:04.00,0:00:08.00,OP_Eng,,0,0,0,,{\\fad(200,200)}Shining star
Dialogue: 0,0:00:09.00,0:00:12.00,OP_Eng,,0,0,0,,{\\k20}Sa{\\k30}ku{\\k40}ra
Dialogue: 0,0:00:13.00,0:00:15.00,Default,,0,0,0,,{\\p1\\pos(100,200)}m 0 0 l 100 0 100 100{\\p0}
";

    let parsed = parse_subtitles(Some("ep01.ass"), raw_ass).expect("parse ass");
    assert_eq!(parsed.format, SubtitleFormat::Ass);
    let mut cues = parsed.cues;
    assert_eq!(cues.len(), 4);

    // OP/ED toggle behavior:
    // skip_songs = true skips OP_Eng; skip_songs = false allows OP_Eng but still protects multi-syllable \k karaoke
    assert!(is_non_translatable_cue(&cues[1], true, false));
    assert!(!is_non_translatable_cue(&cues[1], false, false));
    assert!(is_non_translatable_cue(&cues[2], false, false));

    // Simulate translation on dialogue + OP_Eng
    cues[0].translated_text = "{\\\\an4}{\\i1\\b1}{\\i0\\b0}{\\fnVolkhov}مرحباً بالعالم!{\\i0}".to_string();
    cues[1].translated_text = "{\\fad(200,200)}نجم ساطع".to_string();

    let out = serialize_ass(
        &cues,
        &SerializeOptions {
            mode: ExportMode::Translated,
            bidi_rlm_anchor: false,
            font_name: "Cairo".to_string(),
            preserve_source_style: true,
            raw_ass_header: parsed.raw_ass_header,
            remap_latin_fonts: true,
            ..Default::default()
        },
    );

    // Header fonts: Volkhov & Cardo remapped to Cairo; Webdings preserved
    assert!(out.contains("Style: Default,Cairo,48"));
    assert!(out.contains("Style: OP_Eng,Cairo,44"));
    assert!(out.contains("Style: SignIcon,Webdings,30"));

    // Sanitizer + inline font remapping on cue 0
    assert!(out.contains("{\\an4}{\\fnCairo}مرحباً بالعالم!"));
    assert!(!out.contains("{\\\\an4}"));
    assert!(!out.contains("{\\i1\\b1}{\\i0\\b0}"));
    assert!(!out.contains("\\fnVolkhov"));

    // OP_Eng effect preserved
    assert!(out.contains("{\\fad(200,200)}نجم ساطع"));

    // Vector drawing preserved untouched
    assert!(out.contains("{\\p1\\pos(100,200)}m 0 0 l 100 0 100 100{\\p0}"));

    // Direct helper checks
    assert_eq!(
        remap_inline_fn_tags("{\\fnCardo}نص", "IBM Plex Sans Arabic"),
        "{\\fnIBM Plex Sans Arabic}نص"
    );
    assert_eq!(
        remap_ass_header_fonts("[V4+ Styles]\nStyle: S1,Volkhov,40,0", "Tajawal"),
        "[V4+ Styles]\nStyle: S1,Tajawal,40,0"
    );
}

#[test]
fn test_arabic_aware_font_remapping_and_orthography() {
    let raw_ass = "\
[Script Info]
Title: Mixed Arabic & Songs
ScriptType: v4.00+

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Volkhov,48,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1
Style: Signs,Cardo,42,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,8,20,20,30,1
Style: OP_Rom,Volkhov,36,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,8,20,20,30,1
Style: ED_Eng,Cardo,36,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1
Style: ED_Eng2,Garamond,36,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\fnOPENCLASSIC}A {\\fnCardo}نص عربي
Dialogue: 0,0:00:04.00,0:00:06.00,Signs,,0,0,0,,{\\fnMS PMincho}① {\\fnCardo}لافتة
Dialogue: 0,0:00:07.00,0:00:09.00,OP_Rom,,0,0,0,,Guren no Yumiya
Dialogue: 0,0:00:10.00,0:00:12.00,ED_Eng,,0,0,0,,This beautiful world
Dialogue: 0,0:00:13.00,0:00:15.00,ED_Eng2,,0,0,0,,Beyond the wall
";

    let parsed = parse_subtitles(Some("mixed.ass"), raw_ass).expect("parse ass");
    let mut cues = parsed.cues;
    cues[0].translated_text = "{\\fnOPENCLASSIC}A {\\fnCardo}نص عربي".to_string();
    cues[1].translated_text = "{\\fnMS PMincho}① {\\fnCardo}لافتة".to_string();
    // OP_Rom, ED_Eng, ED_Eng2 remain untranslated

    let out = serialize_ass(
        &cues,
        &SerializeOptions {
            mode: ExportMode::Translated,
            bidi_rlm_anchor: false,
            font_name: "Cairo".to_string(),
            preserve_source_style: true,
            raw_ass_header: parsed.raw_ass_header,
            remap_latin_fonts: true,
            ..Default::default()
        },
    );

    // Arabic styles remap to Cairo; untranslated song styles preserve original Latin fonts
    assert!(out.contains("Style: Default,Cairo,48"));
    assert!(out.contains("Style: Signs,Cairo,42"));
    assert!(out.contains("Style: OP_Rom,Volkhov,36"));
    assert!(out.contains("Style: ED_Eng,Cardo,36"));
    assert!(out.contains("Style: ED_Eng2,Garamond,36"));

    // Inline \fn: Latin/symbol/Mincho segments stay intact, Arabic segments remap to Cairo
    assert!(out.contains("{\\fnOPENCLASSIC}A {\\fnCairo}نص عربي"));
    assert!(out.contains("{\\fnMS PMincho}① {\\fnCairo}لافتة"));
    assert_eq!(
        remap_inline_fn_tags("{\\fnMS PMincho}②", "Cairo"),
        "{\\fnMS PMincho}②"
    );

    // Arabic orthography post-processor
    assert_eq!(
        fix_arabic_orthography("{\\an8\\pos(100,200)}لقد قبلنا دعوةهم  و حمايةها !\\Nقصةنا وحياةه ؟"),
        "{\\an8\\pos(100,200)}لقد قبلنا دعوتهم و حمايتها!\\Nقصتنا وحياته؟"
    );
    let drawing = "{\\p1\\pos(100,200)}m 0 0 l 100 0 100 100{\\p0}";
    assert_eq!(fix_arabic_orthography(drawing), drawing);
}

#[test]
fn test_source_default_font_preserves_original_ass_fonts_and_falls_back_for_srt() {
    let raw_header = "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Volkhov,48,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1".to_string();
    let cues = vec![SubtitleCue {
        id: 1,
        start_ms: 0,
        end_ms: 2000,
        text: "Hello".to_string(),
        translated_text: "{\\fnOPENCLASSIC}لقد قبلنا دعوةهم !".to_string(),
        speaker: None,
        style: Some("Default".to_string()),
        layer: 0,
        margin_l: 0,
        margin_r: 0,
        margin_v: 0,
        effect: String::new(),
        raw_tags: String::new(),
        ..Default::default()
    }];

    let out_ass = serialize_ass(
        &cues,
        &SerializeOptions {
            mode: ExportMode::Translated,
            bidi_rlm_anchor: false,
            font_name: "__source_default__".to_string(),
            preserve_source_style: true,
            raw_ass_header: Some(raw_header),
            remap_latin_fonts: true,
            ..Default::default()
        },
    );
    assert!(out_ass.contains("Style: Default,Volkhov,48"));
    assert!(out_ass.contains("{\\fnOPENCLASSIC}لقد قبلنا دعوتهم!"));

    let out_no_header = serialize_ass(
        &cues,
        &SerializeOptions {
            mode: ExportMode::Translated,
            bidi_rlm_anchor: false,
            font_name: "__source_default__".to_string(),
            preserve_source_style: false,
            raw_ass_header: None,
            remap_latin_fonts: true,
            ..Default::default()
        },
    );
    assert!(out_no_header.contains("Style: Default,Cairo,54"));
}
