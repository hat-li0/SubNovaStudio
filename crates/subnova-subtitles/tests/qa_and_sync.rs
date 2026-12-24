use subnova_core::{GlossaryEntry, QAWarningType, SubtitleCue};
use subnova_subtitles::qa_linter::{auto_fix_all, lint_cues, normalize_glossary_terms};
use subnova_subtitles::sync_engine::{
    convert_framerate, enforce_minimum_gap, linear_drift_sync, shift_time,
};

#[test]
fn test_oracle_44_qa_linter_rules_autofix_and_glossary_normalize() {
    let glossary = vec![GlossaryEntry {
        term: "Titan".to_string(),
        target: "العملاق".to_string(),
        forbidden_alternatives: vec!["تايتن".to_string()],
        ..Default::default()
    }];

    let cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 2000,
            end_ms: 1000, // invalid_timing
            text: "Hello".to_string(),
            translated_text: "\\مرحباً<0x20>".to_string(), // broken_tag
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 1500,
            end_ms: 2500, // overlap with cue 1 if 1 fixed, or test explicit overlap
            text: "Watch out!".to_string(),
            translated_text: "احذر monster".to_string(), // leaked_english
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 2200,
            end_ms: 4000, // overlap with cue 2
            text: "The Titan arrived".to_string(),
            translated_text: "وصل التايتن".to_string(), // forbidden_term + glossary_mismatch
            ..Default::default()
        },
        SubtitleCue {
            id: 4,
            start_ms: 5000,
            end_ms: 7000,
            text: "First line".to_string(),
            translated_text: "السطر الأول مكرر".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 5,
            start_ms: 8000,
            end_ms: 10000,
            text: "Completely different".to_string(),
            translated_text: "السطر الأول مكرر".to_string(), // line_shift
            ..Default::default()
        },
        SubtitleCue {
            id: 6,
            start_ms: 11000,
            end_ms: 13000,
            text: "Third distinct line".to_string(),
            translated_text: "السطر الأول مكرر".to_string(), // batch_repetition
            ..Default::default()
        },
    ];

    let warnings = lint_cues(&cues, &glossary, 20.0, 42);
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::InvalidTiming));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::BrokenTag));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::LeakedEnglish));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::Overlap));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::ForbiddenTerm));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::GlossaryMismatch));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::LineShift));
    assert!(warnings
        .iter()
        .any(|w| w.warning_type == QAWarningType::ContextBleed));

    let mut mutable = cues;
    let fixes = auto_fix_all(&mut mutable, 80);
    assert!(fixes > 0);
    assert!(mutable[0].end_ms > mutable[0].start_ms);
    assert!(!mutable[0].translated_text.contains("<0x20>"));

    let norm_count = normalize_glossary_terms(&mut mutable, &glossary);
    assert_eq!(norm_count, 1);
    assert!(mutable.iter().any(|c| c.translated_text.contains("العملاق")));
}

#[test]
fn test_oracle_45_sync_engine_operations() {
    let mut cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 2000,
            text: "A".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 1950,
            end_ms: 3000,
            text: "B".to_string(),
            ..Default::default()
        },
    ];

    enforce_minimum_gap(&mut cues, 80);
    assert!(cues[1].start_ms >= cues[0].end_ms + 80);
    assert!(cues[0].end_ms - cues[0].start_ms >= 100);

    shift_time(&mut cues, -1500);
    assert_eq!(cues[0].start_ms, 0);
    assert!(cues[0].end_ms >= 100);

    let mut drift_cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 2000,
            text: "A".to_string(),
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 11000,
            end_ms: 12000,
            text: "B".to_string(),
            ..Default::default()
        },
    ];
    linear_drift_sync(&mut drift_cues, 1000, 2000, 11000, 22000);
    assert_eq!(drift_cues[0].start_ms, 2000);
    assert_eq!(drift_cues[1].start_ms, 22000);

    convert_framerate(&mut drift_cues, 24.0, 48.0);
    assert_eq!(drift_cues[0].start_ms, 1000);
    assert_eq!(drift_cues[1].start_ms, 11000);
}

#[test]
fn test_auto_fix_all_skips_locked_cues_and_summarizes_warnings() {
    use subnova_core::CueReviewStatus;
    use subnova_subtitles::qa_linter::{auto_fix_all, summarize_qa_warnings};

    let mut cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 500, // invalid timing, but LOCKED
            text: "Locked".to_string(),
            translated_text: "<0xFF>سطر مقفل".to_string(),
            review_status: CueReviewStatus::Locked,
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 2000,
            end_ms: 1500, // invalid timing, unlocked
            text: "Unlocked".to_string(),
            translated_text: "<0xFF>سطر غير مقفل".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
    ];

    let fixes = auto_fix_all(&mut cues, 80);
    assert!(fixes >= 1);
    // Locked cue untouched
    assert_eq!(cues[0].start_ms, 1000);
    assert_eq!(cues[0].end_ms, 500);
    assert_eq!(cues[0].translated_text, "<0xFF>سطر مقفل");
    // Unlocked cue fixed
    assert!(cues[1].end_ms > cues[1].start_ms);
    assert!(!cues[1].translated_text.contains("<0xFF>"));

    let warnings = lint_cues(&cues, &[], 20.0, 42);
    let summary = summarize_qa_warnings(&warnings, true, fixes);
    assert_eq!(summary.total_warnings, warnings.len());
    assert!(summary.error_count >= 1);
    assert!(summary.auto_fix_applied);
    assert_eq!(summary.auto_fixes_count, fixes);
    assert!(!summary.top_issues.is_empty());
}

#[test]
fn test_normalize_glossary_terms_skips_locked_cues() {
    use subnova_core::CueReviewStatus;

    let glossary = vec![GlossaryEntry {
        term: "Titan".to_string(),
        target: "العملاق".to_string(),
        forbidden_alternatives: vec!["تايتن".to_string()],
        ..Default::default()
    }];

    let mut cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 2500,
            text: "The Titan is here".to_string(),
            translated_text: "وصل التايتن".to_string(),
            review_status: CueReviewStatus::Locked,
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 3000,
            end_ms: 4500,
            text: "The Titan attacks".to_string(),
            translated_text: "يهاجم تايتن".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
    ];

    let updated = normalize_glossary_terms(&mut cues, &glossary);
    assert_eq!(updated, 1);
    assert_eq!(cues[0].translated_text, "وصل التايتن");
    assert_eq!(cues[1].translated_text, "يهاجم العملاق");
}

#[test]
fn test_auto_qc_scan_and_idempotent_autofix_preserves_ass_tags() {
    use subnova_core::{CueReviewStatus, QcIssueCategory};
    use subnova_subtitles::qa_linter::{auto_fix_safe_issues, scan_qc_issues};

    let mut cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 3000,
            text: r"{\an8}Are you ready?".to_string(),
            translated_text: "\u{200F}\u{200F}{\\an8}هل أنت مستعد? نعم, أنا جاهز\u{200F}".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 2980,
            end_ms: 4500,
            text: "Locked line?".to_string(),
            translated_text: "\u{200F}\u{200F}سطر مراجع?".to_string(),
            review_status: CueReviewStatus::Reviewed,
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 5000,
            end_ms: 4000,
            text: "Negative duration".to_string(),
            translated_text: "مدة سالبة".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
    ];

    let issues = scan_qc_issues(&cues, &[], 20.0, 42);
    assert!(issues
        .iter()
        .any(|i| i.category == QcIssueCategory::ArabicRtlBidi));
    assert!(issues
        .iter()
        .any(|i| i.category == QcIssueCategory::TimingOverlap));
    assert!(issues
        .iter()
        .any(|i| i.category == QcIssueCategory::NegativeDuration));

    let (sum1, mod1) = auto_fix_safe_issues("proj-1", &mut cues, &[], 80, 20.0, 42);
    assert!(sum1.total_fixes >= 3);
    assert_eq!(sum1.skipped_locked_cues, 1);
    assert!(mod1.contains(&1));
    assert!(!mod1.contains(&2));
    assert!(mod1.contains(&3));
    assert!(cues[0].translated_text.contains(r"{\an8}"));
    assert!(cues[0].translated_text.contains('؟'));
    assert!(cues[0].translated_text.contains('،'));
    assert!(!cues[0].translated_text.contains("\u{200F}\u{200F}"));
    assert_eq!(cues[1].translated_text, "\u{200F}\u{200F}سطر مراجع?");
    assert_eq!(cues[1].start_ms, 2980);
    assert!(cues[2].end_ms > cues[2].start_ms);

    let (sum2, mod2) = auto_fix_safe_issues("proj-1", &mut cues, &[], 80, 20.0, 42);
    assert_eq!(sum2.total_fixes, 0);
    assert_eq!(sum2.fixed_cues, 0);
    assert!(mod2.is_empty());
}

#[test]
fn test_smart_bidi_autofix_leaves_zero_bidi_warnings_and_diacritics_opt_in() {
    use subnova_core::{CueReviewStatus, QcIssueCategory};
    use subnova_subtitles::qa_linter::{
        auto_fix_safe_issues, scan_qc_issues, scan_qc_issues_with_options, QcScanOptions,
    };

    let mut cues = vec![
        SubtitleCue {
            id: 1,
            start_ms: 1000,
            end_ms: 3000,
            text: "Goku arrived!".to_string(),
            translated_text: r"{\an8}وصل Goku!".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
        SubtitleCue {
            id: 2,
            start_ms: 3500,
            end_ms: 5500,
            text: "Hello!".to_string(),
            translated_text: "مرحبا!".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
        SubtitleCue {
            id: 3,
            start_ms: 6000,
            end_ms: 8000,
            text: "You read".to_string(),
            translated_text: "أنت كتب".to_string(),
            review_status: CueReviewStatus::Draft,
            ..Default::default()
        },
    ];

    let before = scan_qc_issues(&cues, &[], 20.0, 42);
    assert!(before.iter().any(|i| i.code == "bidi_player_compat"));
    assert!(before
        .iter()
        .all(|i| i.category != QcIssueCategory::ArabicDiacritics));

    let (_sum, modified) = auto_fix_safe_issues("proj-bidi", &mut cues, &[], 80, 20.0, 42);
    assert!(modified.contains(&1));
    assert!(modified.contains(&2));
    assert!(cues[0].translated_text.contains('\u{202B}'));
    assert!(cues[0].translated_text.contains('\u{202C}'));
    assert!(cues[0].translated_text.contains("!\u{200F}\u{202C}"));
    assert_eq!(cues[1].translated_text, "\u{200F}مرحبا!\u{200F}");

    let after = scan_qc_issues(&cues, &[], 20.0, 42);
    assert!(
        after
            .iter()
            .all(|i| i.code != "bidi_player_compat" && i.code != "bidi_control_clutter"),
        "expected 0 BiDi warnings after auto_fix_safe_issues, got: {after:?}"
    );

    let after_diacritics = scan_qc_issues_with_options(
        &cues,
        &[],
        20.0,
        42,
        QcScanOptions {
            check_diacritics: true,
        },
    );
    let diac_count = after_diacritics
        .iter()
        .filter(|i| i.category == QcIssueCategory::ArabicDiacritics)
        .count();
    assert_eq!(diac_count, 1);
}
