use crate::{serialize_subtitles, ExportMode, SerializeOptions, SubtitleFormat};
use subnova_core::{LiveAssPreviewResponse, Project};

const DEFAULT_PLAY_RES_X: u32 = 1920;
const DEFAULT_PLAY_RES_Y: u32 = 1080;

fn extract_play_res(header: &str, key: &str) -> Option<u32> {
    let mut in_script_info = true;
    for line in header.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(';') || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_script_info = trimmed.eq_ignore_ascii_case("[Script Info]");
            continue;
        }
        if !in_script_info {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.trim().eq_ignore_ascii_case(key) {
                if let Ok(parsed) = v.trim().parse::<u32>() {
                    if parsed > 0 {
                        return Some(parsed);
                    }
                }
            }
        }
    }
    None
}

fn ensure_play_res_in_header(header: &str) -> String {
    let has_x = extract_play_res(header, "PlayResX").is_some();
    let has_y = extract_play_res(header, "PlayResY").is_some();
    if has_x && has_y {
        return header.to_string();
    }

    let mut missing = Vec::new();
    if !has_x {
        missing.push(format!("PlayResX: {DEFAULT_PLAY_RES_X}"));
    }
    if !has_y {
        missing.push(format!("PlayResY: {DEFAULT_PLAY_RES_Y}"));
    }

    let lines: Vec<&str> = header.lines().collect();
    if let Some(info_idx) = lines
        .iter()
        .position(|l| l.trim().eq_ignore_ascii_case("[Script Info]"))
    {
        let mut insert_at = lines.len();
        for (idx, line) in lines.iter().enumerate().skip(info_idx + 1) {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                insert_at = idx;
                while insert_at > info_idx + 1 && lines[insert_at - 1].trim().is_empty() {
                    insert_at -= 1;
                }
                break;
            }
        }
        let mut out: Vec<String> = lines[..insert_at].iter().map(|s| (*s).to_string()).collect();
        out.extend(missing);
        out.extend(lines[insert_at..].iter().map(|s| (*s).to_string()));
        out.join("\n")
    } else {
        format!(
            "[Script Info]\n{}\n\n{}",
            missing.join("\n"),
            header.trim_start()
        )
    }
}

fn has_styles_section(header: &str) -> bool {
    let lower = header.to_ascii_lowercase();
    lower.contains("[v4+ styles]") || lower.contains("[v4 styles]")
}

fn synthesize_preview_ass_header(
    font_name: &str,
    font_size: u32,
    play_res_x: u32,
    play_res_y: u32,
    encoding: u32,
) -> String {
    format!(
        "[Script Info]\n\
Title: SubNova Studio Live Preview\n\
ScriptType: v4.00+\n\
PlayResX: {play_res_x}\n\
PlayResY: {play_res_y}\n\
WrapStyle: 0\n\
ScaledBorderAndShadow: yes\n\
\n\
[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Default,{font_name},{font_size},&H00FFFFFF,&H000000FF,&H00000000,&H90000000,-1,0,0,0,100,100,0,0,1,2.5,1.2,2,60,60,48,{encoding}"
    )
}

pub fn build_live_ass_preview(
    project: &Project,
    mode: ExportMode,
    font_name: &str,
    font_size: u32,
) -> LiveAssPreviewResponse {
    let is_arabic = subnova_core::languages::is_arabic_language(&project.target_lang);
    let is_rtl = subnova_core::languages::is_rtl_language(&project.target_lang);
    let font = if font_name.trim().is_empty()
        || (!is_arabic && font_name.trim().eq_ignore_ascii_case("cairo"))
    {
        if is_arabic { "Cairo" } else { "Arial" }
    } else {
        font_name.trim()
    };
    let encoding = if is_arabic { 178 } else { 1 };
    let size = if font_size == 0 { 54 } else { font_size };

    let raw_ass_header = match project.raw_ass_header.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(raw) if has_styles_section(raw) => Some(ensure_play_res_in_header(raw)),
        Some(raw) => {
            let res_x = extract_play_res(raw, "PlayResX").unwrap_or(DEFAULT_PLAY_RES_X);
            let res_y = extract_play_res(raw, "PlayResY").unwrap_or(DEFAULT_PLAY_RES_Y);
            Some(synthesize_preview_ass_header(font, size, res_x, res_y, encoding))
        }
        None => Some(synthesize_preview_ass_header(
            font,
            size,
            DEFAULT_PLAY_RES_X,
            DEFAULT_PLAY_RES_Y,
            encoding,
        )),
    };

    let opts = SerializeOptions {
        mode,
        font_name: font.to_string(),
        font_size: size,
        preserve_source_style: true,
        raw_ass_header,
        bidi_rlm_anchor: is_rtl,
        remap_latin_fonts: is_arabic,
        fps: 23.976,
        target_lang: Some(project.target_lang.clone()),
    };

    let ass_content = serialize_subtitles(SubtitleFormat::Ass, &project.cues, &opts);

    LiveAssPreviewResponse {
        project_id: project.id.clone(),
        format: "ass".to_string(),
        ass_content,
        cue_count: project.cues.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subnova_core::SubtitleCue;

    fn sample_project(original_filename: &str, raw_ass_header: Option<&str>, cues: Vec<SubtitleCue>) -> Project {
        Project {
            id: "proj-preview-1".to_string(),
            name: "Preview Test".to_string(),
            work_id: None,
            series_bible_id: None,
            media_path: None,
            media_filename: None,
            media_duration_sec: None,
            source_dir: None,
            original_filename: Some(original_filename.to_string()),
            raw_ass_header: raw_ass_header.map(ToOwned::to_owned),
            source_lang: "en".to_string(),
            target_lang: "ar".to_string(),
            style_preset: "modern_standard_arabic".to_string(),
            created_at: 0.0,
            updated_at: 0.0,
            cues,
            glossary: Vec::new(),
            speaker_map: Default::default(),
        }
    }

    #[test]
    fn preserves_existing_ass_header_and_styles_without_mutating_project() {
        let header = "[Script Info]\nTitle: Custom Show\nPlayResX: 1280\nPlayResY: 720\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Signs,CustomSignFont,42,&H0000FFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,8,20,20,20,1";
        let cues = vec![SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 3000,
            text: "Hello".to_string(),
            translated_text: "مرحبا".to_string(),
            style: Some("Signs".to_string()),
            ..Default::default()
        }];
        let project = sample_project("episode.ass", Some(header), cues);

        let resp = build_live_ass_preview(&project, ExportMode::Translated, "Tajawal", 50);
        assert_eq!(resp.project_id, "proj-preview-1");
        assert_eq!(resp.format, "ass");
        assert_eq!(resp.cue_count, 1);
        assert!(resp.ass_content.contains("Title: Custom Show"));
        assert!(resp.ass_content.contains("PlayResX: 1280"));
        assert!(resp.ass_content.contains("Style: Signs,Tajawal,42"));
        assert_eq!(project.raw_ass_header.as_deref(), Some(header));
    }

    #[test]
    fn synthesizes_rtl_ass_header_for_srt_projects() {
        let cues = vec![SubtitleCue {
            id: 1,
            start_ms: 500,
            end_ms: 2500,
            text: "Welcome".to_string(),
            translated_text: "أهلا بكم".to_string(),
            ..Default::default()
        }];
        let project = sample_project("movie.srt", None, cues);

        let resp = build_live_ass_preview(&project, ExportMode::Translated, "Cairo", 54);
        assert_eq!(resp.format, "ass");
        assert_eq!(resp.cue_count, 1);
        assert!(resp.ass_content.contains("PlayResX: 1920"));
        assert!(resp.ass_content.contains("PlayResY: 1080"));
        assert!(resp.ass_content.contains("Style: Default,Cairo,54"));
        assert!(resp.ass_content.contains(",2,60,60,48,178"));
        assert!(resp.ass_content.contains("أهلا بكم"));
    }

    #[test]
    fn preserves_arabic_text_and_ass_override_tags() {
        let cues = vec![SubtitleCue {
            id: 1,
            start_ms: 0,
            end_ms: 2000,
            text: "{\\pos(960,200)}Hello".to_string(),
            translated_text: "{\\pos(960,200)}مرحبا".to_string(),
            ..Default::default()
        }];
        let project = sample_project("tags.srt", None, cues);

        let resp = build_live_ass_preview(&project, ExportMode::Translated, "", 0);
        assert!(resp.ass_content.contains("{\\pos(960,200)}"));
        assert!(resp.ass_content.contains("مرحبا"));
        assert!(resp.ass_content.contains("Style: Default,Cairo,54"));
    }

    #[test]
    fn supports_source_translated_and_bilingual_modes() {
        let cues = vec![SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 4000,
            text: "Good morning".to_string(),
            translated_text: "صباح الخير".to_string(),
            ..Default::default()
        }];
        let project = sample_project("modes.srt", None, cues);

        let source = build_live_ass_preview(&project, ExportMode::Source, "Cairo", 54);
        assert!(source.ass_content.contains("Good morning"));
        assert!(!source.ass_content.contains("صباح الخير"));

        let translated = build_live_ass_preview(&project, ExportMode::Translated, "Cairo", 54);
        assert!(translated.ass_content.contains("صباح الخير"));
        assert!(!translated.ass_content.contains("Good morning"));

        let bilingual = build_live_ass_preview(&project, ExportMode::Bilingual, "Cairo", 54);
        assert!(bilingual.ass_content.contains("صباح الخير"));
        assert!(bilingual.ass_content.contains("Good morning"));
        assert!(bilingual.ass_content.contains("SubNova_Source"));
    }

    #[test]
    fn non_arabic_target_preview_skips_cairo_and_rlm_anchor() {
        let cues = vec![SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 4000,
            text: "こんにちは".to_string(),
            translated_text: "¡Hola! ¿Cómo estás?".to_string(),
            ..Default::default()
        }];
        let mut project = sample_project("spanish.srt", None, cues);
        project.source_lang = "Japanese".to_string();
        project.target_lang = "Spanish".to_string();

        let resp = build_live_ass_preview(&project, ExportMode::Translated, "Cairo", 54);
        assert!(
            resp.ass_content.contains("Style: Default,Arial,54"),
            "non-Arabic target should not force Cairo font:\n{}",
            resp.ass_content
        );
        assert!(resp.ass_content.contains("¡Hola! ¿Cómo estás?"));
        assert!(!resp.ass_content.contains('\u{200F}'));
    }
}
