use crate::ass::normalize_text_newlines;
use crate::formatting::anchor_arabic_bidi;
use crate::{ExportMode, SerializeOptions};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

fn srt_ts_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"^(\d{2,}):(\d{2}):(\d{2})[,.](\d{1,3})\s*-->\s*(\d{2,}):(\d{2}):(\d{2})[,.](\d{1,3})",
    )
}

fn parse_hms_ms(h: &str, m: &str, s: &str, frac: &str) -> Option<i64> {
    let hh: i64 = h.parse().ok()?;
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

pub fn format_srt_timestamp(ms: i64) -> String {
    let clamped = ms.max(0);
    let rem_ms = clamped % 1000;
    let total_secs = clamped / 1000;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours:02}:{mins:02}:{secs:02},{rem_ms:03}")
}

fn split_srt_blocks(norm: &str) -> Vec<Vec<&str>> {
    let Some(ts_re) = srt_ts_re() else {
        return Vec::new();
    };
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut current_ts_idx: Option<usize> = None;

    for line in norm.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !current.is_empty() {
                blocks.push(std::mem::take(&mut current));
                current_ts_idx = None;
            }
            continue;
        }

        if let Some(prev_ts_idx) = current_ts_idx {
            if ts_re.is_match(trimmed) {
                let mut next_block = Vec::new();
                if current.len() > prev_ts_idx + 1 {
                    if let Some(id_line) = current.pop_if(|last| last.trim().parse::<i64>().is_ok())
                    {
                        next_block.push(id_line);
                    }
                }
                if !current.is_empty() {
                    blocks.push(std::mem::take(&mut current));
                }
                current = next_block;
                current_ts_idx = Some(current.len());
                current.push(line);
                continue;
            }
        } else if ts_re.is_match(trimmed) {
            current_ts_idx = Some(current.len());
        }

        current.push(line);
    }

    if !current.is_empty() {
        blocks.push(current);
    }

    blocks
}

pub fn parse_srt(content: &str) -> Vec<SubtitleCue> {
    let Some(ts_re) = srt_ts_re() else {
        return Vec::new();
    };
    let norm = normalize_text_newlines(content);
    let mut cues = Vec::new();
    let mut used_ids: HashSet<i64> = HashSet::new();
    let mut next_id = 1i64;

    for lines in split_srt_blocks(&norm) {
        if lines.is_empty() {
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
        let Some(start_ms) = parse_hms_ms(&caps[1], &caps[2], &caps[3], &caps[4]) else {
            continue;
        };
        let Some(end_ms) = parse_hms_ms(&caps[5], &caps[6], &caps[7], &caps[8]) else {
            continue;
        };

        let parsed_id = if idx > 0 {
            lines[idx - 1].trim().parse::<i64>().ok()
        } else {
            None
        };
        let cue_id = match parsed_id {
            Some(id) if id > 0 && !used_ids.contains(&id) => id,
            _ => {
                while used_ids.contains(&next_id) {
                    next_id = next_id.saturating_add(1);
                }
                next_id
            }
        };
        used_ids.insert(cue_id);
        next_id = next_id.max(cue_id.saturating_add(1));

        let text = lines[idx + 1..].join("\n").trim_end().to_string();

        cues.push(
            SubtitleCue {
                id: cue_id,
                start_ms,
                end_ms,
                text,
                ..Default::default()
            }
            .normalized(),
        );
    }

    cues
}

pub fn serialize_srt(cues: &[SubtitleCue], opts: &SerializeOptions) -> String {
    let do_bidi = opts.should_anchor_bidi();
    let mut sorted: Vec<&SubtitleCue> = cues.iter().collect();
    sorted.sort_by_key(|c| (c.start_ms, c.id));

    let mut out = String::new();
    for (idx, cue) in sorted.iter().enumerate() {
        let start = format_srt_timestamp(cue.start_ms);
        let end = format_srt_timestamp(cue.end_ms.max(cue.start_ms));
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
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", idx + 1, start, end, body));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(srt_ts_re().is_some());
    }

    #[test]
    fn parse_srt_handles_whitespace_separators_and_missing_blank_lines() {
        let raw = "1\n00:00:01,000 --> 00:00:02,000\nFirst line\n   \t  \n2\n00:00:02,500 --> 00:00:04,000\nSecond line\n00:00:04,500 --> 00:00:06,000\nThird without blank\n4\n00:00:06,500 --> 00:00:08,000\nFourth with id";
        let cues = parse_srt(raw);
        assert_eq!(cues.len(), 4);
        assert_eq!(cues[0].text, "First line");
        assert_eq!(cues[1].text, "Second line");
        assert_eq!(cues[2].text, "Third without blank");
        assert_eq!(cues[3].text, "Fourth with id");
        assert_eq!(cues[0].id, 1);
        assert_eq!(cues[1].id, 2);
        assert_eq!(cues[2].id, 3);
        assert_eq!(cues[3].id, 4);
    }

    #[test]
    fn parse_srt_deduplicates_and_replaces_non_positive_ids() {
        let raw = "0\n00:00:01,000 --> 00:00:02,000\nZero id\n\n-5\n00:00:02,000 --> 00:00:03,000\nNegative id\n\n2\n00:00:03,000 --> 00:00:04,000\nDuplicate two\n\n1\n00:00:04,000 --> 00:00:05,000\nDuplicate one\n\n10\n00:00:05,000 --> 00:00:06,000\nValid ten";
        let cues = parse_srt(raw);
        assert_eq!(cues.len(), 5);
        let ids: Vec<i64> = cues.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 10]);
    }

    #[test]
    fn serialize_srt_bilingual_does_not_duplicate_untranslated_source() {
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
        let out = serialize_srt(&[cue], &opts);
        assert_eq!(out, "1\n00:00:01,000 --> 00:00:02,000\nHello world\n\n");
    }
}
