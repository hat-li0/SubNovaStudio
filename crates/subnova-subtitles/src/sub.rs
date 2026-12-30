use crate::ass::normalize_text_newlines;
use crate::formatting::anchor_arabic_bidi;
use crate::{ExportMode, SerializeOptions};
use regex::Regex;
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

fn sub_line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"^\{(\d+)\}\{(\d+)\}(.*)$")
}

pub fn parse_sub(content: &str, default_fps: f64) -> Vec<SubtitleCue> {
    let norm = normalize_text_newlines(content);
    let mut fps = if default_fps > 0.0 && default_fps.is_finite() {
        default_fps
    } else {
        23.976
    };

    let mut cues = Vec::new();
    let mut next_id = 1i64;

    for (idx, line) in norm.lines().enumerate() {
        let trimmed = line.trim();
        let Some(caps) = sub_line_re().and_then(|re| re.captures(trimmed)) else {
            continue;
        };
        let Ok(start_frame) = caps[1].parse::<i64>() else {
            continue;
        };
        let Ok(end_frame) = caps[2].parse::<i64>() else {
            continue;
        };
        let raw_text = caps[3].trim();

        if idx == 0 && start_frame <= 1 && end_frame <= 1 {
            if let Ok(parsed_fps) = raw_text.parse::<f64>() {
                if parsed_fps > 1.0 && parsed_fps < 240.0 {
                    fps = parsed_fps;
                    continue;
                }
            }
        }

        let start_ms = ((start_frame as f64) * 1000.0 / fps).round() as i64;
        let end_ms = ((end_frame as f64) * 1000.0 / fps).round() as i64;
        let text = raw_text.replace('|', "\n");

        cues.push(
            SubtitleCue {
                id: next_id,
                start_ms,
                end_ms,
                text,
                ..Default::default()
            }
            .normalized(),
        );
        next_id += 1;
    }

    cues
}

pub fn serialize_sub(cues: &[SubtitleCue], opts: &SerializeOptions, include_fps_header: bool) -> String {
    let do_bidi = opts.should_anchor_bidi();
    let fps = if opts.fps > 0.0 && opts.fps.is_finite() {
        opts.fps
    } else {
        23.976
    };
    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    let mut out = String::new();
    if include_fps_header {
        out.push_str(&format!("{{1}}{{1}}{fps:.3}\n"));
    }

    for cue in sorted {
        let start_frame = ((cue.start_ms.max(0) as f64) * fps / 1000.0).round() as i64;
        let end_frame = ((cue.end_ms.max(cue.start_ms) as f64) * fps / 1000.0).round() as i64;
        let body = match opts.mode {
            ExportMode::Source => cue.text.clone(),
            ExportMode::Translated => {
                let raw = if cue.translated_text.trim().is_empty() {
                    &cue.text
                } else {
                    &cue.translated_text
                };
                if do_bidi {
                    anchor_arabic_bidi(raw)
                } else {
                    raw.to_string()
                }
            }
            ExportMode::Bilingual => {
                if cue.translated_text.trim().is_empty() {
                    cue.text.clone()
                } else {
                    let tr = if do_bidi {
                        anchor_arabic_bidi(&cue.translated_text)
                    } else {
                        cue.translated_text.clone()
                    };
                    if cue.text.trim().is_empty() {
                        tr
                    } else {
                        format!("{tr}|{}", cue.text)
                    }
                }
            }
        };
        let single = body.replace('\n', "|");
        out.push_str(&format!("{{{start_frame}}}{{{end_frame}}}{single}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(sub_line_re().is_some());
    }

    #[test]
    fn bilingual_export_does_not_duplicate_source_when_translation_empty() {
        let cues = vec![
            SubtitleCue {
                id: 1,
                start_ms: 1000,
                end_ms: 2000,
                text: "Hello world".to_string(),
                translated_text: "   ".to_string(),
                ..Default::default()
            },
            SubtitleCue {
                id: 2,
                start_ms: 3000,
                end_ms: 4000,
                text: "Good morning".to_string(),
                translated_text: "صباح الخير".to_string(),
                ..Default::default()
            },
        ];
        let opts = SerializeOptions {
            mode: ExportMode::Bilingual,
            bidi_rlm_anchor: false,
            fps: 25.0,
            ..Default::default()
        };
        let out = serialize_sub(&cues, &opts, false);
        assert!(out.contains("{25}{50}Hello world\n"), "got: {out}");
        assert!(!out.contains("Hello world|Hello world"), "got: {out}");
        assert!(out.contains("{75}{100}صباح الخير|Good morning\n"), "got: {out}");
    }
}
