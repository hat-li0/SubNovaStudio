use crate::{serialize_subtitles, ExportMode, SerializeOptions, SubtitleFormat};
use subnova_core::{LiveAssPreviewResponse, Project};

fn synthesize_rtl_ass_header(font_name: &str, font_size: u32) -> String {
    format!(
        "[Script Info]\n\
Title: SubNova Studio Live Preview\n\
ScriptType: v4.00+\n\
PlayResX: 1920\n\
PlayResY: 1080\n\
WrapStyle: 0\n\
ScaledBorderAndShadow: yes\n\
\n\
[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Default,{font_name},{font_size},&H00FFFFFF,&H000000FF,&H00000000,&H90000000,-1,0,0,0,100,100,0,0,1,2.5,1.2,2,60,60,48,178"
    )
}

pub fn build_live_ass_preview(
    project: &Project,
    mode: ExportMode,
    font_name: &str,
    font_size: u32,
) -> LiveAssPreviewResponse {
    let font = if font_name.trim().is_empty() {
        "Cairo"
    } else {
        font_name.trim()
    };
    let size = if font_size == 0 { 54 } else { font_size };

    let has_raw_ass_header = project
        .raw_ass_header
        .as_deref()
        .is_some_and(|h| !h.trim().is_empty());

    let raw_ass_header = if has_raw_ass_header {
        project.raw_ass_header.clone()
    } else {
        Some(synthesize_rtl_ass_header(font, size))
    };

    let opts = SerializeOptions {
        mode,
        font_name: font.to_string(),
        font_size: size,
        preserve_source_style: true,
        raw_ass_header,
        bidi_rlm_anchor: true,
        remap_latin_fonts: true,
        fps: 23.976,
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
}
