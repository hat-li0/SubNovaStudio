use crate::ass::normalize_text_newlines;
use crate::formatting::anchor_arabic_bidi;
use crate::{ExportMode, SerializeOptions};
use regex::Regex;
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

fn vtt_ts_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"^(?:(\d{2,}):)?(\d{2}):(\d{2})\.(\d{1,3})\s*-->\s*(?:(\d{2,}):)?(\d{2}):(\d{2})\.(\d{1,3})",
    )
}

fn parse_vtt_time(h: Option<&str>, m: &str, s: &str, frac: &str) -> Option<i64> {
    let hh: i64 = h.unwrap_or("0").parse().ok()?;
    let mm: i64 = m.parse().ok()?;
    let ss: i64 = s.parse().ok()?;
    let ms: i64 = match frac.len() {
        1 => frac.parse::<i64>().ok()?.checked_mul(100)?,
        2 => frac.parse::<i64>().ok()?.checked_mul(10)?,
        3 => frac.parse::<i64>().ok()?,
        _ => return None,
    };
    hh.checked_mul(3600)?
        .checked_add(mm.checked_mul(60)?)?
        .checked_add(ss)?
        .checked_mul(1000)?
        .checked_add(ms)
}

pub fn format_vtt_timestamp(ms: i64) -> String {
    let clamped = ms.max(0);
    let rem_ms = clamped % 1000;
    let total_secs = clamped / 1000;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours:02}:{mins:02}:{secs:02}.{rem_ms:03}")
}

pub fn parse_vtt(content: &str) -> Vec<SubtitleCue> {
    let Some(ts_re) = vtt_ts_re() else {
        return Vec::new();
    };
    let norm = normalize_text_newlines(content);
    let mut cues = Vec::new();
    let mut next_id = 1i64;

    for block in norm.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        if lines.is_empty() {
            continue;
        }
        if lines[0].trim_start().starts_with("WEBVTT") || lines[0].trim_start().starts_with("NOTE") {
            continue;
        }
        let mut ts_idx = None;
        for (i, line) in lines.iter().enumerate() {
            if ts_re.is_match(line.trim()) {
                ts_idx = Some(i);
                break;
            }
        }
        let Some(idx) = ts_idx else {
            continue;
        };
        let Some(caps) = ts_re.captures(lines[idx].trim()) else {
            continue;
        };
        let Some(start_ms) = parse_vtt_time(caps.get(1).map(|m| m.as_str()), &caps[2], &caps[3], &caps[4]) else {
            continue;
        };
        let Some(end_ms) = parse_vtt_time(caps.get(5).map(|m| m.as_str()), &caps[6], &caps[7], &caps[8]) else {
            continue;
        };
        let text = lines[idx + 1..].join("\n").trim_end().to_string();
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

pub fn serialize_vtt(cues: &[SubtitleCue], opts: &SerializeOptions) -> String {
    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    let mut out = String::from("WEBVTT\n\n");
    for cue in sorted {
        let start = format_vtt_timestamp(cue.start_ms);
        let end = format_vtt_timestamp(cue.end_ms.max(cue.start_ms));
        let body = match opts.mode {
            ExportMode::Source => cue.text.clone(),
            ExportMode::Translated => {
                let raw = if cue.translated_text.trim().is_empty() {
                    &cue.text
                } else {
                    &cue.translated_text
                };
                if opts.bidi_rlm_anchor {
                    anchor_arabic_bidi(raw)
                } else {
                    raw.to_string()
                }
            }
            ExportMode::Bilingual => {
                let tr = if cue.translated_text.trim().is_empty() {
                    cue.text.clone()
                } else if opts.bidi_rlm_anchor {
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
        };
        out.push_str(&format!("{start} --> {end}\n{body}\n\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(vtt_ts_re().is_some());
    }
}
