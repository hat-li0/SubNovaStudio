use std::collections::HashSet;
use std::path::Path;
use subnova_media::font_subsetter::{
    scan_ass_font_usage, subset_font_for_chars, SubsetOutcome,
};
use subnova_media::muxer::{build_hard_burn_encoder_args, parse_gpu_encoders_output};

#[test]
fn scan_ass_font_usage_parses_styles_inline_fn_and_arabic() {
    let ass = r#"[Script Info]
Title: Test

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Cairo,54,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,1,2,10,10,10,1
Style: Signs,Arial,36,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,1,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:04.00,Default,,0,0,0,,مرحباً\Nبالعالم {\fnNoto Sans Arabic}سلام{\fn} شكراً
Dialogue: 0,0:00:05.00,0:00:06.00,Signs,,0,0,0,,{\p1}m 0 0 l 10 10{\p0}Title
"#;

    let usage = scan_ass_font_usage(ass);

    let cairo = usage.get("Cairo").expect("Cairo font should be tracked");
    assert!(cairo.contains(&'م'));
    assert!(cairo.contains(&'ر'));
    assert!(cairo.contains(&'ش'));
    assert!(!cairo.contains(&'N'));

    let noto = usage
        .get("Noto Sans Arabic")
        .expect("Inline \\fn override font should be tracked");
    assert!(noto.contains(&'س'));
    assert!(noto.contains(&'ل'));
    assert!(noto.contains(&'م'));

    let arial = usage.get("Arial").expect("Signs style font should be tracked");
    assert!(arial.contains(&'T'));
    assert!(arial.contains(&'e'));
    // Vector drawing coordinates must be skipped.
    assert!(!arial.contains(&'0'));
}

#[test]
fn subset_cairo_ttf_handles_arabic_variable_font_safely() {
    let cairo_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/public/fonts/Cairo.ttf");
    let font_bytes = std::fs::read(&cairo_path).expect("Cairo.ttf should exist in frontend/public/fonts");
    let chars: HashSet<char> = "مرحباً بالعالم".chars().collect();

    let outcome = subset_font_for_chars(&font_bytes, &chars)
        .expect("subset_font_for_chars must succeed cleanly for Cairo.ttf");

    match outcome {
        SubsetOutcome::FallbackFullFont { bytes, reason } => {
            assert_eq!(bytes.len(), font_bytes.len());
            assert!(
                reason == "variable_font_fvar" || reason == "arabic_shaping_tables",
                "unexpected fallback reason: {reason}"
            );
        }
        SubsetOutcome::Subsetted { bytes, glyph_count } => {
            assert!(!bytes.is_empty());
            assert!(glyph_count > 1);
        }
    }
}

#[test]
fn build_hard_burn_encoder_args_matches_expected_flags() {
    assert_eq!(
        build_hard_burn_encoder_args("h264_nvenc", "medium", 20),
        vec!["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "20", "-b:v", "0"]
    );
    assert_eq!(
        build_hard_burn_encoder_args("h264_amf", "medium", 22),
        vec!["-c:v", "h264_amf", "-quality", "balanced", "-rc", "cqp", "-qp_i", "22", "-qp_p", "22"]
    );
    assert_eq!(
        build_hard_burn_encoder_args("h264_qsv", "medium", 21),
        vec!["-c:v", "h264_qsv", "-preset", "medium", "-global_quality", "21"]
    );
    assert_eq!(
        build_hard_burn_encoder_args("libx264", "fast", 18),
        vec!["-c:v", "libx264", "-preset", "fast", "-crf", "18"]
    );
}

#[test]
fn parse_gpu_encoders_output_detects_hardware_and_keeps_libx264() {
    let sample = "\
Encoders:
 V..... libx264              libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10
 V....D h264_qsv             H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10 (Intel Quick Sync Video acceleration)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder
";
    let caps = parse_gpu_encoders_output(sample);
    assert_eq!(caps.available, vec!["h264_nvenc", "h264_qsv", "libx264"]);
    assert_eq!(caps.recommended, "h264_nvenc");

    let cpu_only = parse_gpu_encoders_output(" V..... libx264 libx264 H.264\n");
    assert_eq!(cpu_only.available, vec!["libx264"]);
    assert_eq!(cpu_only.recommended, "libx264");
}
