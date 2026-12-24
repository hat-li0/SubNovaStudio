use subnova_core::{SubtitleCue, WordTiming};
use subnova_subtitles::karaoke_ass::{export_shorts_karaoke_ass, ShortsKaraokePreset};

fn sample_english_cue_with_words() -> SubtitleCue {
    SubtitleCue {
        id: 1,
        start_ms: 1000,
        end_ms: 2500,
        text: "Hello world".to_string(),
        word_timings: Some(vec![
            WordTiming {
                word: "Hello".to_string(),
                start_ms: 1000,
                end_ms: 1600,
                probability: Some(0.95),
            },
            WordTiming {
                word: "world".to_string(),
                start_ms: 1600,
                end_ms: 2500,
                probability: Some(0.92),
            },
        ]),
        ..SubtitleCue::default()
    }
}

#[test]
fn preset_parse_maps_expected_variants() {
    assert_eq!(
        ShortsKaraokePreset::parse("highlight"),
        ShortsKaraokePreset::Highlight
    );
    assert_eq!(ShortsKaraokePreset::parse("POP"), ShortsKaraokePreset::Pop);
    assert_eq!(
        ShortsKaraokePreset::parse("karaoke"),
        ShortsKaraokePreset::Karaoke
    );
    assert_eq!(
        ShortsKaraokePreset::parse("unknown"),
        ShortsKaraokePreset::Highlight
    );
}

#[test]
fn header_is_vertical_1080x1920_and_arabic_safe() {
    let ass = export_shorts_karaoke_ass(&[], ShortsKaraokePreset::Highlight, "Cairo", 72);
    assert!(ass.contains("PlayResX: 1080"));
    assert!(ass.contains("PlayResY: 1920"));
    assert!(ass.contains("Style: Shorts,Cairo,72,"));
    assert!(ass.contains(",178\n"));
}

#[test]
fn all_three_presets_emit_expected_word_tags() {
    let cues = [sample_english_cue_with_words()];

    let highlight = export_shorts_karaoke_ass(&cues, ShortsKaraokePreset::Highlight, "Cairo", 72);
    assert!(highlight.contains("{\\kf60}Hello {\\kf90}world"));

    let karaoke = export_shorts_karaoke_ass(&cues, ShortsKaraokePreset::Karaoke, "Cairo", 72);
    assert!(karaoke.contains("{\\k60}Hello {\\k90}world"));

    let pop = export_shorts_karaoke_ass(&cues, ShortsKaraokePreset::Pop, "Cairo", 72);
    assert!(pop.contains("{\\kf60\\fscx115\\fscy115\\t(0,180,\\fscx100\\fscy100)}Hello"));
    assert!(pop.contains("{\\kf90\\fscx115\\fscy115\\t(0,180,\\fscx100\\fscy100)}world"));
}

#[test]
fn proportional_fallback_splits_words_when_word_timings_missing() {
    let cue = SubtitleCue {
        id: 1,
        start_ms: 0,
        end_ms: 1000,
        text: "Hi there".to_string(),
        word_timings: None,
        ..SubtitleCue::default()
    };

    let ass = export_shorts_karaoke_ass(&[cue], ShortsKaraokePreset::Karaoke, "Cairo", 64);
    let dialogue = ass
        .lines()
        .find(|l| l.starts_with("Dialogue:"))
        .expect("dialogue line present");
    assert!(dialogue.contains("Hi"));
    assert!(dialogue.contains("there"));
    assert!(dialogue.contains("{\\k"));
}

#[test]
fn arabic_rtl_anchors_outside_override_blocks() {
    let cue = SubtitleCue {
        id: 1,
        start_ms: 500,
        end_ms: 2000,
        text: "مرحباً بالعالم!".to_string(),
        word_timings: Some(vec![
            WordTiming {
                word: "مرحباً".to_string(),
                start_ms: 500,
                end_ms: 1100,
                probability: Some(0.9),
            },
            WordTiming {
                word: "بالعالم!".to_string(),
                start_ms: 1100,
                end_ms: 2000,
                probability: Some(0.9),
            },
        ]),
        ..SubtitleCue::default()
    };

    let ass = export_shorts_karaoke_ass(&[cue], ShortsKaraokePreset::Highlight, "Cairo", 72);
    let dialogue = ass
        .lines()
        .find(|l| l.starts_with("Dialogue:"))
        .expect("dialogue line present");

    assert!(dialogue.contains("{\\kf60}\u{200F}مرحباً"));
    assert!(dialogue.contains("{\\kf90}\u{200F}بالعالم!"));
    assert!(dialogue.ends_with('\u{200F}'));

    // Ensure no RLM leaked inside `{...}` override blocks and braces are balanced.
    let mut in_brace = false;
    for ch in dialogue.chars() {
        match ch {
            '{' => {
                assert!(!in_brace, "nested brace in dialogue: {dialogue}");
                in_brace = true;
            }
            '}' => {
                assert!(in_brace, "unmatched closing brace in dialogue: {dialogue}");
                in_brace = false;
            }
            '\u{200F}' => assert!(!in_brace, "RLM inside override block: {dialogue}"),
            _ => {}
        }
    }
    assert!(!in_brace, "unclosed brace in dialogue: {dialogue}");
}
