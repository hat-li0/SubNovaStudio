use crate::ass::{
    extract_header, normalize_text_newlines, parse_ass, parse_ass_timestamp_ms, serialize_ass,
};
use crate::sbv::{parse_sbv, serialize_sbv};
use crate::srt::{parse_srt, serialize_srt};
use crate::sub::{parse_sub, serialize_sub};
use crate::vtt::{parse_vtt, serialize_vtt};
use crate::{SerializeOptions, SubtitleError, SubtitleFormat};
use regex::Regex;
use std::sync::OnceLock;
use subnova_core::SubtitleCue;

fn sub_sniff_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(&RE, r"(?m)^\{\d+\}\{\d+\}")
}

fn sbv_sniff_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"(?m)^(?:\d+:)?\d{1,2}:\d{2}\.\d{1,3},(?:\d+:)?\d{1,2}:\d{2}\.\d{1,3}$",
    )
}

fn detect_utf16_without_bom(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    if bytes.len() < 4 {
        return None;
    }
    let sample_len = bytes.len().min(1024) & !1;
    let pairs = sample_len / 2;
    if pairs < 2 {
        return None;
    }
    let mut even_nuls = 0usize;
    let mut odd_nuls = 0usize;
    for chunk in bytes[..sample_len].as_chunks::<2>().0 {
        if chunk[0] == 0 {
            even_nuls += 1;
        }
        if chunk[1] == 0 {
            odd_nuls += 1;
        }
    }
    if odd_nuls * 4 >= pairs && even_nuls * 20 <= pairs {
        return Some(encoding_rs::UTF_16LE);
    }
    if even_nuls * 4 >= pairs && odd_nuls * 20 <= pairs {
        return Some(encoding_rs::UTF_16BE);
    }
    None
}

#[derive(Debug, Clone)]
pub struct ParsedSubtitles {
    pub format: SubtitleFormat,
    pub cues: Vec<SubtitleCue>,
    pub raw_ass_header: Option<String>,
}

pub fn decode_subtitle_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (decoded, _, _) = encoding_rs::UTF_16LE.decode(rest);
        return decoded.trim_start_matches('\u{FEFF}').to_string();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (decoded, _, _) = encoding_rs::UTF_16BE.decode(rest);
        return decoded.trim_start_matches('\u{FEFF}').to_string();
    }
    if let Some(stripped) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if let Ok(s) = std::str::from_utf8(stripped) {
            return s.trim_start_matches('\u{FEFF}').to_string();
        }
        let mut detector = chardetng::EncodingDetector::new();
        detector.feed(stripped, true);
        let encoding = detector.guess(None, true);
        let (decoded, _, _) = encoding.decode(stripped);
        return decoded.trim_start_matches('\u{FEFF}').to_string();
    }
    if let Some(utf16_enc) = detect_utf16_without_bom(bytes) {
        let (decoded, _, _) = utf16_enc.decode(bytes);
        return decoded.trim_start_matches('\u{FEFF}').to_string();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.trim_start_matches('\u{FEFF}').to_string();
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(bytes, true);
    let encoding = detector.guess(None, true);
    let (decoded, _, _) = encoding.decode(bytes);
    decoded.trim_start_matches('\u{FEFF}').to_string()
}

fn is_ass_dialogue_line(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix("Dialogue:") else {
        return false;
    };
    let mut parts = rest.splitn(10, ',');
    let Some(_layer) = parts.next() else {
        return false;
    };
    let Some(start) = parts.next() else {
        return false;
    };
    let Some(end) = parts.next() else {
        return false;
    };
    if parts.count() < 7 {
        return false;
    }
    parse_ass_timestamp_ms(start).is_some() && parse_ass_timestamp_ms(end).is_some()
}

pub fn detect_format(filename: Option<&str>, content: &str) -> Option<SubtitleFormat> {
    let norm = normalize_text_newlines(content);
    let trimmed = norm.trim_start();

    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("[script info]")
        || lower.contains("[v4+ styles]")
        || lower.contains("[v4 styles]")
        || lower.contains("[events]")
    {
        return Some(SubtitleFormat::Ass);
    }
    if trimmed.starts_with("WEBVTT") {
        return Some(SubtitleFormat::Vtt);
    }
    if sub_sniff_re().is_some_and(|re| re.is_match(trimmed)) {
        return Some(SubtitleFormat::Sub);
    }
    if sbv_sniff_re().is_some_and(|re| re.is_match(trimmed)) {
        return Some(SubtitleFormat::Sbv);
    }
    if trimmed.lines().any(is_ass_dialogue_line) {
        return Some(SubtitleFormat::Ass);
    }
    if trimmed.contains("-->") {
        return Some(SubtitleFormat::Srt);
    }

    filename
        .and_then(|name| name.rsplit_once('.').map(|(_, ext)| ext))
        .and_then(SubtitleFormat::from_ext)
}

pub fn parse_subtitles(filename: Option<&str>, content: &str) -> Result<ParsedSubtitles, SubtitleError> {
    let norm = normalize_text_newlines(content);
    let format = detect_format(filename, &norm)
        .ok_or_else(|| SubtitleError::UnsupportedFormat("Unknown subtitle format".to_string()))?;

    let raw_ass_header = if format == SubtitleFormat::Ass {
        extract_header(&norm)
    } else {
        None
    };

    let cues = match format {
        SubtitleFormat::Ass => parse_ass(&norm),
        SubtitleFormat::Srt => parse_srt(&norm),
        SubtitleFormat::Vtt => parse_vtt(&norm),
        SubtitleFormat::Sbv => parse_sbv(&norm),
        SubtitleFormat::Sub => parse_sub(&norm, 23.976),
    };

    if cues.is_empty() {
        return Err(SubtitleError::ParseError(
            "No subtitle cues found in file".to_string(),
        ));
    }

    Ok(ParsedSubtitles {
        format,
        cues,
        raw_ass_header,
    })
}

pub fn serialize_subtitles(
    format: SubtitleFormat,
    cues: &[SubtitleCue],
    opts: &SerializeOptions,
) -> String {
    match format {
        SubtitleFormat::Ass => serialize_ass(cues, opts),
        SubtitleFormat::Srt => serialize_srt(cues, opts),
        SubtitleFormat::Vtt => serialize_vtt(cues, opts),
        SubtitleFormat::Sbv => serialize_sbv(cues, opts),
        SubtitleFormat::Sub => serialize_sub(cues, opts, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_regexes_compile() {
        assert!(sub_sniff_re().is_some());
        assert!(sbv_sniff_re().is_some());
    }

    #[test]
    fn decode_subtitle_bytes_handles_utf16_le_and_be_without_bom() {
        let sample = "1\n00:00:01,000 --> 00:00:02,000\nمرحبا بالعالم";

        let mut le_bytes = Vec::new();
        for unit in sample.encode_utf16() {
            le_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_subtitle_bytes(&le_bytes), sample);

        let mut be_bytes = Vec::new();
        for unit in sample.encode_utf16() {
            be_bytes.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_subtitle_bytes(&be_bytes), sample);
    }

    #[test]
    fn decode_subtitle_bytes_handles_utf16_le_and_be_bom() {
        let sample = "1\n00:00:01,000 --> 00:00:02,000\nمرحبا";

        let mut le_bytes = vec![0xFF, 0xFE];
        for unit in sample.encode_utf16() {
            le_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_subtitle_bytes(&le_bytes), sample);

        let mut be_bytes = vec![0xFE, 0xFF];
        for unit in sample.encode_utf16() {
            be_bytes.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_subtitle_bytes(&be_bytes), sample);
    }

    #[test]
    fn detect_format_does_not_misclassify_srt_with_dialogue_literal_as_ass() {
        let srt = "1\n00:00:01,000 --> 00:00:03,000\nDialogue: Hello world\n";
        assert_eq!(detect_format(Some("sample.srt"), srt), Some(SubtitleFormat::Srt));
        assert_eq!(detect_format(None, srt), Some(SubtitleFormat::Srt));

        let bare_ass = "Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Hello world\n";
        assert_eq!(detect_format(None, bare_ass), Some(SubtitleFormat::Ass));
    }

    #[test]
    fn detect_format_classifies_headerless_ass_with_arrow_as_ass() {
        let bare_ass_arrow = "Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Next --> Scene\n";
        assert_eq!(detect_format(None, bare_ass_arrow), Some(SubtitleFormat::Ass));

        let lowercase_styles = "[v4 styles]\nFormat: Name, Fontname\n";
        assert_eq!(detect_format(None, lowercase_styles), Some(SubtitleFormat::Ass));
    }
}
