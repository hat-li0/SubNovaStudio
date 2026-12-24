use crate::ass::{format_ass_timestamp, has_arabic_script};
use subnova_core::{SubtitleCue, WordTiming};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShortsKaraokePreset {
    #[default]
    Highlight,
    Pop,
    Karaoke,
}

impl ShortsKaraokePreset {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pop" => Self::Pop,
            "karaoke" => Self::Karaoke,
            _ => Self::Highlight,
        }
    }
}

fn build_shorts_ass_header(font_name: &str, font_size: u32) -> String {
    format!(
        "[Script Info]\n\
Title: SubNova Studio Shorts Karaoke Export\n\
ScriptType: v4.00+\n\
PlayResX: 1080\n\
PlayResY: 1920\n\
WrapStyle: 0\n\
ScaledBorderAndShadow: yes\n\
\n\
[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Shorts,{font_name},{font_size},&H0000FFFF,&H00FFFFFF,&H00000000,&H80000000,-1,0,0,0,100,100,0,0,1,4.0,2.0,2,60,60,220,178\n\
\n\
[Events]\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    )
}

fn proportional_word_timings(text: &str, start_ms: i64, end_ms: i64) -> Vec<WordTiming> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let total_dur = (end_ms - start_ms).max(words.len() as i64 * 10);
    let weights: Vec<i64> = words
        .iter()
        .map(|w| (w.chars().count() as i64).max(1))
        .collect();
    let total_weight: i64 = weights.iter().sum::<i64>().max(1);

    let mut out = Vec::with_capacity(words.len());
    let mut cursor = start_ms;
    for (idx, (word, weight)) in words.iter().zip(weights.iter()).enumerate() {
        let w_end = if idx + 1 == words.len() {
            start_ms + total_dur
        } else {
            let slice = ((total_dur * *weight) / total_weight).max(10);
            (cursor + slice).min(start_ms + total_dur)
        };
        out.push(WordTiming {
            word: (*word).to_string(),
            start_ms: cursor,
            end_ms: w_end.max(cursor + 10),
            probability: None,
        });
        cursor = w_end;
    }
    out
}

fn format_karaoke_word(word: &WordTiming, preset: ShortsKaraokePreset, is_rtl: bool) -> String {
    let dur_ms = (word.end_ms - word.start_ms).max(10);
    let dur_cs = ((dur_ms + 5) / 10).max(1);
    let rlm = if is_rtl { "\u{200F}" } else { "" };

    let tag = match preset {
        ShortsKaraokePreset::Highlight => format!("{{\\kf{dur_cs}}}"),
        ShortsKaraokePreset::Karaoke => format!("{{\\k{dur_cs}}}"),
        ShortsKaraokePreset::Pop => {
            let pop_ms = dur_ms.clamp(50, 180);
            format!("{{\\kf{dur_cs}\\fscx115\\fscy115\\t(0,{pop_ms},\\fscx100\\fscy100)}}")
        }
    };

    format!("{tag}{rlm}{}", word.word)
}

pub fn export_shorts_karaoke_ass(
    cues: &[SubtitleCue],
    preset: ShortsKaraokePreset,
    font_name: &str,
    font_size: u32,
) -> String {
    let font = if font_name.trim().is_empty() {
        "Cairo"
    } else {
        font_name.trim()
    };
    let size = if font_size == 0 { 72 } else { font_size };

    let mut out = build_shorts_ass_header(font, size);

    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    for cue in sorted {
        let chosen = if cue.translated_text.trim().is_empty() {
            cue.text.trim()
        } else {
            cue.translated_text.trim()
        };
        let fallback_timings;
        let words: &[WordTiming] = match cue.word_timings.as_deref() {
            Some(wt) if !wt.is_empty() => wt,
            _ => {
                fallback_timings = proportional_word_timings(chosen, cue.start_ms, cue.end_ms);
                &fallback_timings
            }
        };
        if words.is_empty() {
            continue;
        }

        let is_rtl = words.iter().any(|w| has_arabic_script(&w.word));
        let rendered_words: Vec<String> = words
            .iter()
            .map(|w| format_karaoke_word(w, preset, is_rtl))
            .collect();
        let mut line = rendered_words.join(" ");
        if is_rtl {
            line.push('\u{200F}');
        }

        let start = format_ass_timestamp(cue.start_ms);
        let end = format_ass_timestamp(cue.end_ms.max(cue.start_ms));
        out.push_str(&format!(
            "Dialogue: 0,{start},{end},Shorts,,0,0,0,,{line}\n"
        ));
    }

    out
}
