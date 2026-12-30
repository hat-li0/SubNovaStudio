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

const VTT_META_PREFIX: &str = "vtt:";
const VTT_META_SEP: char = '\x1f';

fn encode_vtt_meta(cue_id: Option<&str>, settings: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(id) = cue_id.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("id={id}"));
    }
    if let Some(st) = settings.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("settings={st}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("{VTT_META_PREFIX}{}", parts.join(&VTT_META_SEP.to_string()))
    }
}

fn decode_vtt_meta(effect: &str) -> (Option<&str>, Option<&str>) {
    let Some(rest) = effect.strip_prefix(VTT_META_PREFIX) else {
        return (None, None);
    };
    let mut cue_id = None;
    let mut settings = None;
    for part in rest.split(VTT_META_SEP) {
        if let Some(val) = part.strip_prefix("id=") {
            if !val.is_empty() {
                cue_id = Some(val);
            }
        } else if let Some(val) = part.strip_prefix("settings=") {
            if !val.is_empty() {
                settings = Some(val);
            }
        }
    }
    (cue_id, settings)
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
        let first = lines[0].trim_start();
        if first.starts_with("WEBVTT")
            || first == "NOTE"
            || first.starts_with("NOTE ")
            || first.starts_with("NOTE\t")
        {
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
        let timing_line = lines[idx].trim();
        let Some(caps) = ts_re.captures(timing_line) else {
            continue;
        };
        let Some(start_ms) = parse_vtt_time(caps.get(1).map(|m| m.as_str()), &caps[2], &caps[3], &caps[4]) else {
            continue;
        };
        let Some(end_ms) = parse_vtt_time(caps.get(5).map(|m| m.as_str()), &caps[6], &caps[7], &caps[8]) else {
            continue;
        };
        let settings = caps.get(0).map(|m| timing_line[m.end()..].trim()).unwrap_or("");
        let cue_id = if idx > 0 {
            let candidate = lines[idx - 1].trim();
            if candidate.is_empty() {
                None
            } else {
                Some(candidate)
            }
        } else {
            None
        };
        let effect = encode_vtt_meta(cue_id, Some(settings));
        let text = lines[idx + 1..].join("\n").trim_end().to_string();
        cues.push(
            SubtitleCue {
                id: next_id,
                start_ms,
                end_ms,
                text,
                effect,
                ..Default::default()
            }
            .normalized(),
        );
        next_id += 1;
    }

    cues
}

pub fn serialize_vtt(cues: &[SubtitleCue], opts: &SerializeOptions) -> String {
    let do_bidi = opts.should_anchor_bidi();
    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    let mut out = String::from("WEBVTT\n\n");
    for cue in sorted {
        let start = format_vtt_timestamp(cue.start_ms);
        let end = format_vtt_timestamp(cue.end_ms.max(cue.start_ms));
        let (vtt_id, vtt_settings) = decode_vtt_meta(&cue.effect);
        let id_line = vtt_id.map(|id| format!("{id}\n")).unwrap_or_default();
        let timing = match vtt_settings {
            Some(st) => format!("{start} --> {end} {st}"),
            None => format!("{start} --> {end}"),
        };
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
        out.push_str(&format!("{id_line}{timing}\n{body}\n\n"));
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

    #[test]
    fn parse_vtt_keeps_notebook_identifier_and_skips_note_comments() {
        let raw = "WEBVTT\n\nNOTE this is a comment\n\nNOTE\nmultiline comment\n\nNOTEBOOK\n00:00:01.000 --> 00:00:02.000\nHello world\n";
        let cues = parse_vtt(raw);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Hello world");
        assert_eq!(decode_vtt_meta(&cues[0].effect), (Some("NOTEBOOK"), None));
    }

    #[test]
    fn parse_and_serialize_vtt_round_trips_cue_id_and_settings() {
        let raw = "WEBVTT\n\nNOTEBOOK\n00:00:01.000 --> 00:00:02.500 line:10% position:20% align:start size:40%\nHello world\n\n";
        let cues = parse_vtt(raw);
        assert_eq!(cues.len(), 1);
        let opts = SerializeOptions {
            mode: ExportMode::Source,
            ..Default::default()
        };
        let out = serialize_vtt(&cues, &opts);
        assert_eq!(out, raw);
    }

    #[test]
    fn serialize_vtt_bilingual_does_not_duplicate_untranslated_source() {
        let cue = SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 2000,
            text: "Hello world".to_string(),
            translated_text: "   ".to_string(),
            ..Default::default()
        };
        let opts = SerializeOptions {
            mode: ExportMode::Bilingual,
            bidi_rlm_anchor: false,
            ..Default::default()
        };
        let out = serialize_vtt(&[cue], &opts);
        assert_eq!(out, "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello world\n\n");
    }
}
