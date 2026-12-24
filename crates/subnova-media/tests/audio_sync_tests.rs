use subnova_core::SubtitleCue;
use subnova_media::audio_sync::{
    align_envelopes_dp, build_cue_activity_envelope, compute_vad_envelope, DEFAULT_FRAME_MS,
};

fn make_cues(spans_ms: &[(i64, i64)]) -> Vec<SubtitleCue> {
    spans_ms
        .iter()
        .enumerate()
        .map(|(i, &(start_ms, end_ms))| SubtitleCue {
            id: (i + 1) as i64,
            start_ms,
            end_ms,
            text: format!("Line {}", i + 1),
            ..Default::default()
        })
        .collect()
}

fn build_transformed_vad(
    cues: &[SubtitleCue],
    total_ms: i64,
    frame_ms: u32,
    offset_ms: i64,
    drift_scale: f64,
) -> Vec<f32> {
    let total_frames = (total_ms / i64::from(frame_ms)).max(1) as usize;
    let shifted: Vec<SubtitleCue> = cues
        .iter()
        .map(|c| SubtitleCue {
            start_ms: ((c.start_ms as f64 * drift_scale).round() as i64 + offset_ms).max(0),
            end_ms: ((c.end_ms as f64 * drift_scale).round() as i64 + offset_ms).max(0),
            ..c.clone()
        })
        .collect();
    build_cue_activity_envelope(&shifted, total_frames, frame_ms)
}

fn sample_dialogue_cues() -> Vec<SubtitleCue> {
    let spans: Vec<(i64, i64)> = vec![
        (2_000, 3_600),
        (5_100, 6_800),
        (9_400, 11_200),
        (14_000, 16_500),
        (19_200, 21_000),
        (25_500, 28_000),
        (31_100, 33_200),
        (38_000, 41_400),
        (45_200, 47_600),
        (52_000, 55_100),
        (60_300, 63_000),
        (68_700, 71_500),
        (77_200, 79_900),
        (86_000, 89_200),
        (95_500, 98_400),
        (104_000, 107_600),
        (113_200, 116_000),
    ];
    make_cues(&spans)
}

#[test]
fn recovers_positive_constant_offset_within_40ms() {
    let cues = sample_dialogue_cues();
    let true_offset_ms = 1_200;
    let vad = build_transformed_vad(&cues, 125_000, DEFAULT_FRAME_MS, true_offset_ms, 1.0);

    let res = align_envelopes_dp(&vad, &cues, DEFAULT_FRAME_MS, 5_000, false);
    assert!(
        (res.offset_ms - true_offset_ms).abs() <= 40,
        "expected offset ~{true_offset_ms}ms, got {}ms (conf={:.3})",
        res.offset_ms,
        res.confidence
    );
    assert!((res.drift_scale - 1.0).abs() < 1e-6);
    assert!(res.confidence > 0.85, "expected high confidence, got {}", res.confidence);
}

#[test]
fn recovers_negative_constant_offset_within_40ms() {
    let cues = sample_dialogue_cues();
    let true_offset_ms = -850;
    let vad = build_transformed_vad(&cues, 125_000, DEFAULT_FRAME_MS, true_offset_ms, 1.0);

    let res = align_envelopes_dp(&vad, &cues, DEFAULT_FRAME_MS, 5_000, false);
    assert!(
        (res.offset_ms - true_offset_ms).abs() <= 40,
        "expected offset ~{true_offset_ms}ms, got {}ms (conf={:.3})",
        res.offset_ms,
        res.confidence
    );
    assert!((res.drift_scale - 1.0).abs() < 1e-6);
    assert!(res.confidence > 0.85, "expected high confidence, got {}", res.confidence);
}

#[test]
fn recovers_linear_fps_drift_and_offset() {
    let cues = sample_dialogue_cues();
    let true_scale = 23.976_023_976 / 25.0; // ~0.959041
    let true_offset_ms = 600;
    let vad = build_transformed_vad(&cues, 125_000, DEFAULT_FRAME_MS, true_offset_ms, true_scale);

    let res = align_envelopes_dp(&vad, &cues, DEFAULT_FRAME_MS, 5_000, true);
    assert!(
        (res.drift_scale - true_scale).abs() < 0.002,
        "expected drift_scale ~{true_scale:.6}, got {:.6} (offset={}ms, conf={:.3})",
        res.drift_scale,
        res.offset_ms,
        res.confidence
    );
    assert!(
        (res.offset_ms - true_offset_ms).abs() <= 120,
        "expected offset ~{true_offset_ms}ms, got {}ms (scale={:.6}, conf={:.3})",
        res.offset_ms,
        res.drift_scale,
        res.confidence
    );
    assert!(res.confidence > 0.8, "expected high confidence, got {}", res.confidence);
}

#[test]
fn handles_empty_and_silent_audio_gracefully() {
    let cues = sample_dialogue_cues();

    let empty = align_envelopes_dp(&[], &cues, DEFAULT_FRAME_MS, 5_000, true);
    assert_eq!(empty.offset_ms, 0);
    assert!((empty.drift_scale - 1.0).abs() < 1e-6);
    assert!(empty.confidence <= 0.05);

    let silent = vec![0.0f32; 5_000];
    let res = align_envelopes_dp(&silent, &cues, DEFAULT_FRAME_MS, 5_000, true);
    assert_eq!(res.offset_ms, 0);
    assert!((res.drift_scale - 1.0).abs() < 1e-6);
    assert!(res.confidence <= 0.05);

    let no_cues = align_envelopes_dp(&vec![0.5f32; 500], &[], DEFAULT_FRAME_MS, 5_000, true);
    assert_eq!(no_cues.offset_ms, 0);
    assert!((no_cues.drift_scale - 1.0).abs() < 1e-6);
    assert_eq!(no_cues.confidence, 0.0);
}

#[test]
fn compute_vad_envelope_detects_speech_bursts_from_pcm() {
    let sr = 8_000u32;
    let frame_ms = 20u32;
    // 1 second silence, 0.5 second loud tone, 1 second silence.
    let mut pcm = vec![0i16; sr as usize];
    for i in 0..(sr as usize / 2) {
        let phase = (i as f64 * 440.0 * std::f64::consts::TAU) / f64::from(sr);
        pcm.push((phase.sin() * 20_000.0) as i16);
    }
    pcm.extend(std::iter::repeat_n(0i16, sr as usize));

    let vad = compute_vad_envelope(&pcm, sr, frame_ms);
    assert_eq!(vad.len(), 125); // 2500ms / 20ms
    assert!(vad[10] < 0.05);
    assert!(vad[60] > 0.8);
    assert!(vad[110] < 0.05);
}
