use std::time::Instant;
use subnova_subtitles::ass::{parse_ass, serialize_ass};
use subnova_subtitles::srt::parse_srt;
use subnova_subtitles::vtt::parse_vtt;
use subnova_subtitles::{
    decode_subtitle_bytes, parse_subtitles, ExportMode, SerializeOptions, SubtitleFormat,
};

#[test]
fn chaos_encodings_all_target_formats_and_broken_bytes() {
    let arabic_sample = "1\n00:00:01,000 --> 00:00:03,000\nمرحبا بكم في عالم الترجمة الاحترافية\n\n2\n00:00:04,000 --> 00:00:06,500\nهذه تجربة لاكتشاف الترميز التلقائي للنصوص العربية الطويلة بشكل صحيح\n";
    let japanese_sample = "1\n00:00:01,000 --> 00:00:03,000\nこんにちは、世界！字幕テストです。\n\n2\n00:00:04,000 --> 00:00:06,500\n日本語のシフトJISエンコーディングを確認しています。\n";

    // UTF-8
    assert_eq!(decode_subtitle_bytes(arabic_sample.as_bytes()), arabic_sample);

    // UTF-8 BOM
    let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
    utf8_bom.extend_from_slice(arabic_sample.as_bytes());
    assert_eq!(decode_subtitle_bytes(&utf8_bom), arabic_sample);

    // UTF-16 LE with BOM
    let mut utf16le_bom = vec![0xFF, 0xFE];
    for u in arabic_sample.encode_utf16() {
        utf16le_bom.extend_from_slice(&u.to_le_bytes());
    }
    assert_eq!(decode_subtitle_bytes(&utf16le_bom), arabic_sample);

    // UTF-16 BE with BOM
    let mut utf16be_bom = vec![0xFE, 0xFF];
    for u in arabic_sample.encode_utf16() {
        utf16be_bom.extend_from_slice(&u.to_be_bytes());
    }
    assert_eq!(decode_subtitle_bytes(&utf16be_bom), arabic_sample);

    // UTF-16 LE without BOM
    let mut utf16le_nobom = Vec::new();
    for u in arabic_sample.encode_utf16() {
        utf16le_nobom.extend_from_slice(&u.to_le_bytes());
    }
    assert_eq!(decode_subtitle_bytes(&utf16le_nobom), arabic_sample);

    // UTF-16 BE without BOM
    let mut utf16be_nobom = Vec::new();
    for u in arabic_sample.encode_utf16() {
        utf16be_nobom.extend_from_slice(&u.to_be_bytes());
    }
    assert_eq!(decode_subtitle_bytes(&utf16be_nobom), arabic_sample);

    // Windows-1256 Arabic
    let (win1256_bytes, _, had_errors) = encoding_rs::WINDOWS_1256.encode(arabic_sample);
    assert!(!had_errors);
    let win1256_decoded = decode_subtitle_bytes(&win1256_bytes);
    assert!(
        win1256_decoded.contains("مرحبا"),
        "expected Arabic text from Windows-1256, got: {win1256_decoded}"
    );

    // Shift-JIS Japanese
    let (sjis_bytes, _, had_errors) = encoding_rs::SHIFT_JIS.encode(japanese_sample);
    assert!(!had_errors);
    let sjis_decoded = decode_subtitle_bytes(&sjis_bytes);
    assert!(
        sjis_decoded.contains("こんにちは"),
        "expected Japanese text from Shift-JIS, got: {sjis_decoded}"
    );

    // Broken / truncated / empty / odd-length byte sequences never panic
    let broken_cases: Vec<Vec<u8>> = vec![
        vec![],
        vec![0xFF],
        vec![0xFF, 0xFE, 0x41],
        vec![0xFE, 0xFF, 0x00],
        vec![0xEF, 0xBB, 0xBF, 0xFF, 0xFE, 0x80],
        vec![0xE2, 0x82], // truncated UTF-8
        vec![0x81, 0x40, 0x82], // truncated Shift-JIS
        (0u64..128)
            .map(|i| ((i.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)) >> 56) as u8)
            .collect(),
    ];
    for bytes in broken_cases {
        let _ = decode_subtitle_bytes(&bytes);
    }
}

#[test]
fn chaos_malformed_timestamps_tags_and_mixed_newlines() {
    let chaotic_srt = "\
1\r\n-00:00:01,000 --> 00:00:02,000\r\nNegative start\r\n\r
2\n00:00:05,000 --> 00:00:02,000\nReversed timestamps\n\n\
3\r\n9999999999999999999:00:00,000 --> 9999999999999999999:00:05,000\r\nOverflow timestamp\r\n\r\n\
4\n00:00:06,000 --> 00:00:07,000\n\n\
5\r00:00:08,000 --> 00:00:09,000\r{\\an8unclosed {{{text}}}}\r\n";

    let srt_cues = parse_srt(chaotic_srt);
    assert!(srt_cues.iter().all(|c| c.start_ms >= 0 && c.end_ms >= c.start_ms));

    let chaotic_vtt = "\
WEBVTT\r\n\r\n\
NOTE chaos comment\n\n\
-00:01.000 --> 00:02.000\nNegative\n\n\
00:10.000 --> 00:05.000\rReversed\r\n\r\n\
9999999999999999999:00:00.000 --> 9999999999999999999:00:05.000\nOverflow\n\n\
00:11.000 --> 00:12.000\n\n";
    let vtt_cues = parse_vtt(chaotic_vtt);
    assert!(vtt_cues.iter().all(|c| c.start_ms >= 0 && c.end_ms >= c.start_ms));

    let chaotic_ass = "\
[Script Info]\r\nScriptType: v4.00+\r\n\r
[Events]\r\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
Dialogue: 0,-0:00:01.00,0:00:02.00,Default,,0,0,0,,neg\r\n\
Dialogue: 0,0:00:10.00,0:00:05.00,Default,,0,0,0,,reversed\n\
Dialogue: 0,9999999999999999999:00:00.00,9999999999999999999:00:05.00,Default,,0,0,0,,overflow\r\
Dialogue: 0,0:00:06.00,0:00:07.00,Default,,0,0,0,,\n\
Dialogue: 0,0:00:08.00,0:00:09.00,Default,,0,0,0,,{\\an8\\pos(100,200unclosed {{{text}}}\n";
    let ass_cues = parse_ass(chaotic_ass);
    assert!(ass_cues.iter().all(|c| c.start_ms >= 0 && c.end_ms >= c.start_ms));
    let _ = serialize_ass(&ass_cues, &SerializeOptions::default());
}

#[test]
fn chaos_ass_lossless_roundtrip_preserves_unknown_sections_comments_styles_and_tags() {
    let original = "\
[Script Info]
; Embedded script metadata
Title: Chaos Roundtrip Episode
Original Script: Studio SubNova
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080
YCbCr Matrix: TV.709

[Aegisub Project Garbage]
Last Style Storage: Default
Audio File: episode01.mkv

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,48,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1
Style: CustomSign,Georgia,36,&H0000FFFF,&H000000FF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,3,0,8,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Comment: 0,0:00:00.00,0:00:01.00,Default,Editor,0,0,0,,Keep this comment line intact
Dialogue: 0,0:00:01.00,0:00:03.50,Default,Hero,0,0,0,,{\\an8\\pos(960,120)\\fad(100,200)}Hello world!
Dialogue: 1,0:00:04.00,0:00:06.00,CustomSign,,0,0,0,,{\\frz15\\bord3}CAUTION

[Fonts]
fontname: DummyFont_B0.ttf
00000000000000000000000000000000

[Graphics]
filename: logo.bmp
11111111111111111111111111111111

[Aegisub Extradata]
Data: 1,aegisub-motion,e30=

[MyCustomSection]
Key1: Value1
Key2: Preserve me untouched
";

    let parsed = parse_subtitles(Some("roundtrip.ass"), original).expect("parse ass");
    assert_eq!(parsed.format, SubtitleFormat::Ass);
    assert_eq!(parsed.cues.len(), 2);

    let serialized = serialize_ass(
        &parsed.cues,
        &SerializeOptions {
            mode: ExportMode::Source,
            preserve_source_style: true,
            raw_ass_header: parsed.raw_ass_header.clone(),
            remap_latin_fonts: false,
            ..Default::default()
        },
    );

    for expected in [
        "; Embedded script metadata",
        "Original Script: Studio SubNova",
        "YCbCr Matrix: TV.709",
        "[Aegisub Project Garbage]",
        "Audio File: episode01.mkv",
        "Style: CustomSign,Georgia,36",
        "Comment: 0,0:00:00.00,0:00:01.00,Default,Editor,0,0,0,,Keep this comment line intact",
        "{\\an8\\pos(960,120)\\fad(100,200)}Hello world!",
        "{\\frz15\\bord3}CAUTION",
        "[Fonts]",
        "fontname: DummyFont_B0.ttf",
        "[Graphics]",
        "filename: logo.bmp",
        "[Aegisub Extradata]",
        "Data: 1,aegisub-motion,e30=",
        "[MyCustomSection]",
        "Key2: Preserve me untouched",
    ] {
        assert!(
            serialized.contains(expected),
            "round-trip missing expected content: {expected}\n---\n{serialized}"
        );
    }

    // Second pass stability
    let reparsed = parse_subtitles(Some("roundtrip2.ass"), &serialized).expect("reparse ass");
    assert_eq!(reparsed.cues.len(), parsed.cues.len());
    let reserialized = serialize_ass(
        &reparsed.cues,
        &SerializeOptions {
            mode: ExportMode::Source,
            preserve_source_style: true,
            raw_ass_header: reparsed.raw_ass_header,
            remap_latin_fonts: false,
            ..Default::default()
        },
    );
    assert_eq!(reserialized, serialized);
}

#[test]
fn chaos_30k_line_stress_srt_and_ass() {
    // 7,500 cues * 4 lines = 30,000 lines of SRT
    let mut srt = String::with_capacity(600_000);
    for i in 0..7_500u64 {
        let start_s = i * 2;
        let end_s = start_s + 1;
        let sh = start_s / 3600;
        let sm = (start_s / 60) % 60;
        let ss = start_s % 60;
        let eh = end_s / 3600;
        let em = (end_s / 60) % 60;
        let es = end_s % 60;
        srt.push_str(&format!(
            "{}\n{sh:02}:{sm:02}:{ss:02},000 --> {eh:02}:{em:02}:{es:02},500\nLine {i} deterministic stress test\n\n",
            i + 1
        ));
    }

    // 30,000 dialogue lines of ASS
    let mut ass = String::with_capacity(1_800_000);
    ass.push_str("[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    for i in 0..30_000u64 {
        let s = i;
        let e = s + 1;
        ass.push_str(&format!(
            "Dialogue: 0,{}:{:02}:{:02}.00,{}:{:02}:{:02}.50,Default,,0,0,0,,{{\\an2}}Stress line {i}\n",
            s / 3600,
            (s / 60) % 60,
            s % 60,
            e / 3600,
            (e / 60) % 60,
            e % 60,
        ));
    }

    let t0 = Instant::now();
    let srt_cues = parse_srt(&srt);
    let ass_cues = parse_ass(&ass);
    let elapsed = t0.elapsed();

    assert_eq!(srt_cues.len(), 7_500);
    assert_eq!(ass_cues.len(), 30_000);
    assert!(
        elapsed.as_secs() < 10,
        "30k-line stress parse took too long: {elapsed:?}"
    );
}
