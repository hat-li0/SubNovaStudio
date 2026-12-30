use crate::ass::normalize_text_newlines;
use crate::formatting::anchor_arabic_bidi;
use crate::{ExportMode, SerializeOptions};
use regex::Regex;
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

fn sbv_ts_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"^(?:(\d+):)?(\d{1,2}):(\d{2})\.(\d{1,3}),(?:(\d+):)?(\d{1,2}):(\d{2})\.(\d{1,3})$",
    )
}

fn parse_sbv_time(h: Option<&str>, m: &str, s: &str, frac: &str) -> Option<i64> {
    let hh: i64 = h.unwrap_or("0").parse().ok()?;
    let mm: i64 = m.parse().ok()?;
    let ss: i64 = s.parse().ok()?;
    let ms: i64 = match frac.len() {
        1 => frac.parse::<i64>().ok()? * 100,
        2 => frac.parse::<i64>().ok()? * 10,
        3 => frac.parse::<i64>().ok()?,
        _ => return None,
    };
    Some(((hh * 3600) + (mm * 60) + ss) * 1000 + ms)
}

pub fn format_sbv_timestamp(ms: i64) -> String {
    let clamped = ms.max(0);
    let rem_ms = clamped % 1000;
    let total_secs = clamped / 1000;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours}:{mins:02}:{secs:02}.{rem_ms:03}")
}

pub fn parse_sbv(content: &str) -> Vec<SubtitleCue> {
    let norm = normalize_text_newlines(content);
    let mut cues = Vec::new();
    let mut next_id = 1i64;

    for block in norm.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.is_empty() {
            continue;
        }
        let Some(caps) = sbv_ts_re().and_then(|re| re.captures(lines[0].trim())) else {
            continue;
        };
        let Some(start_ms) = parse_sbv_time(caps.get(1).map(|m| m.as_str()), &caps[2], &caps[3], &caps[4]) else {
            continue;
        };
        let Some(end_ms) = parse_sbv_time(caps.get(5).map(|m| m.as_str()), &caps[6], &caps[7], &caps[8]) else {
            continue;
        };
        let text = lines[1..].join("\n").trim_end().to_string();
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

pub fn serialize_sbv(cues: &[SubtitleCue], opts: &SerializeOptions) -> String {
    let do_bidi = opts.should_anchor_bidi();
    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    let mut out = String::new();
    for cue in sorted {
        let start = format_sbv_timestamp(cue.start_ms);
        let end = format_sbv_timestamp(cue.end_ms.max(cue.start_ms));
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
                        format!("{tr}\n{}", cue.text)
                    }
                }
            }
        };
        out.push_str(&format!("{start},{end}\n{body}\n\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(sbv_ts_re().is_some());
    }

    #[test]
    fn serialize_sbv_bilingual_does_not_duplicate_untranslated_source() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 2000,
            text: "Hello world".to_string(),
            translated_text: String::new(),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Bilingual,
            bidi_rlm_anchor: false,
            ..Default::default()
        };
        let out = serialize_sbv(&[cue], &opts);
        assert_eq!(out, "0:00:01.000,0:00:02.000\nHello world\n\n");
    }
}
