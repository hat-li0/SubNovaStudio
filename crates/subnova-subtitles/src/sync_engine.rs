use std::collections::HashMap;
use subnova_core::{CueReviewStatus, SubtitleCue};

pub const MIN_CUE_DURATION_MS: i64 = 100;

pub fn shift_time(cues: &mut [SubtitleCue], delta_ms: i64) {
    for cue in cues.iter_mut() {
        let new_start = (cue.start_ms + delta_ms).max(0);
        let orig_dur = (cue.end_ms - cue.start_ms).max(MIN_CUE_DURATION_MS);
        let new_end = (cue.end_ms + delta_ms).max(new_start + MIN_CUE_DURATION_MS.min(orig_dur));
        cue.start_ms = new_start;
        cue.end_ms = new_end.max(new_start + MIN_CUE_DURATION_MS);
    }
}

pub fn linear_drift_sync(
    cues: &mut [SubtitleCue],
    t1_orig: i64,
    t1_target: i64,
    t2_orig: i64,
    t2_target: i64,
) {
    let (t1_orig, t1_target, t2_orig, t2_target) = if t1_orig > t2_orig {
        (t2_orig, t2_target, t1_orig, t1_target)
    } else {
        (t1_orig, t1_target, t2_orig, t2_target)
    };
    let denom = t2_orig - t1_orig;
    if denom == 0 {
        shift_time(cues, t1_target - t1_orig);
        return;
    }
    let scale = (t2_target - t1_target) as f64 / denom as f64;
    for cue in cues.iter_mut() {
        let ns = (t1_target as f64 + (cue.start_ms - t1_orig) as f64 * scale).round() as i64;
        let ne = (t1_target as f64 + (cue.end_ms - t1_orig) as f64 * scale).round() as i64;
        cue.start_ms = ns.max(0);
        cue.end_ms = ne.max(cue.start_ms + MIN_CUE_DURATION_MS);
    }
}

pub fn convert_framerate(cues: &mut [SubtitleCue], from_fps: f64, to_fps: f64) {
    if from_fps <= 0.0 || to_fps <= 0.0 || !from_fps.is_finite() || !to_fps.is_finite() {
        return;
    }
    let ratio = from_fps / to_fps;
    for cue in cues.iter_mut() {
        let ns = (cue.start_ms as f64 * ratio).round() as i64;
        let ne = (cue.end_ms as f64 * ratio).round() as i64;
        cue.start_ms = ns.max(0);
        cue.end_ms = ne.max(cue.start_ms + MIN_CUE_DURATION_MS);
    }
}

pub fn enforce_minimum_gap(cues: &mut [SubtitleCue], min_gap_ms: i64) {
    let gap = min_gap_ms.max(0);
    cues.sort_by_key(|c| (c.start_ms, c.id));

    let mut last_idx_by_layer: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for idx in 0..cues.len() {
        let layer = cues[idx].layer;
        if let Some(&prev_idx) = last_idx_by_layer.get(&layer) {
            let next_start = cues[idx].start_ms;
            let allowed_prev_end = (next_start - gap).max(cues[prev_idx].start_ms + MIN_CUE_DURATION_MS);
            if cues[prev_idx].end_ms > next_start - gap {
                cues[prev_idx].end_ms = allowed_prev_end;
            }
            if cues[idx].start_ms < cues[prev_idx].end_ms + gap {
                let shifted_start = cues[prev_idx].end_ms + gap;
                let dur = (cues[idx].end_ms - cues[idx].start_ms).max(MIN_CUE_DURATION_MS);
                cues[idx].start_ms = shifted_start;
                cues[idx].end_ms = cues[idx].end_ms.max(shifted_start + dur);
            }
        }
        last_idx_by_layer.insert(layer, idx);
    }
}

fn nearest_cut_within(cuts: &[i64], ts: i64, max_snap_ms: i64) -> Option<i64> {
    if cuts.is_empty() || max_snap_ms <= 0 {
        return None;
    }
    let idx = cuts.partition_point(|&c| c < ts);
    let mut best: Option<(i64, i64)> = None;
    if idx < cuts.len() {
        let c = cuts[idx];
        let d = (c - ts).abs();
        if d <= max_snap_ms {
            best = Some((d, c));
        }
    }
    if idx > 0 {
        let c = cuts[idx - 1];
        let d = (c - ts).abs();
        if d <= max_snap_ms && best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}

pub fn snap_to_scene_cuts(
    cues: &mut [SubtitleCue],
    cuts_ms: &[i64],
    max_snap_ms: i64,
    lead_in_ms: i64,
    lead_out_ms: i64,
    respect_locked: bool,
) -> usize {
    if cues.is_empty() || cuts_ms.is_empty() || max_snap_ms <= 0 {
        return 0;
    }

    let mut cuts: Vec<i64> = cuts_ms.iter().copied().filter(|&c| c >= 0).collect();
    if cuts.is_empty() {
        return 0;
    }
    cuts.sort_unstable();
    cuts.dedup();

    // Group indices by layer and process each layer in chronological order.
    let mut by_layer: HashMap<i64, Vec<usize>> = HashMap::new();
    for (idx, cue) in cues.iter().enumerate() {
        by_layer.entry(cue.layer).or_default().push(idx);
    }

    let mut changed = 0usize;
    for indices in by_layer.values_mut() {
        indices.sort_by_key(|&i| (cues[i].start_ms, cues[i].id, i));
        let len = indices.len();

        for pos in 0..len {
            let idx = indices[pos];
            let orig_start = cues[idx].start_ms;
            let orig_end = cues[idx].end_ms;

            if respect_locked
                && matches!(
                    cues[idx].review_status,
                    CueReviewStatus::Locked | CueReviewStatus::Reviewed
                )
            {
                continue;
            }

            let mut new_start = orig_start;
            let mut new_end = orig_end;

            if let Some(cut) = nearest_cut_within(&cuts, orig_start, max_snap_ms) {
                new_start = (cut + lead_in_ms).max(0);
            }
            if let Some(cut) = nearest_cut_within(&cuts, orig_end, max_snap_ms) {
                new_end = (cut - lead_out_ms).max(0);
            }

            let prev_end = if pos > 0 {
                Some(cues[indices[pos - 1]].end_ms)
            } else {
                None
            };
            let next_start = if pos + 1 < len {
                Some(cues[indices[pos + 1]].start_ms)
            } else {
                None
            };

            if let Some(pe) = prev_end {
                if new_start < pe {
                    new_start = pe;
                }
            }
            if let Some(ns) = next_start {
                if new_end > ns {
                    new_end = ns;
                }
            }

            new_start = new_start.max(0);
            if new_end < new_start + MIN_CUE_DURATION_MS {
                // Keep original timings if snapping would collapse below minimum duration.
                continue;
            }

            if new_start != orig_start || new_end != orig_end {
                cues[idx].start_ms = new_start;
                cues[idx].end_ms = new_end;
                changed += 1;
            }
        }
    }

    changed
}

pub fn apply_audio_sync_alignment(
    cues: &mut [SubtitleCue],
    offset_ms: i64,
    drift_scale: f64,
    respect_locked: bool,
) -> usize {
    if cues.is_empty() || !drift_scale.is_finite() || drift_scale <= 0.0 {
        return 0;
    }

    let mut changed = 0usize;
    for cue in cues.iter_mut() {
        if respect_locked
            && matches!(
                cue.review_status,
                CueReviewStatus::Locked | CueReviewStatus::Reviewed
            )
        {
            continue;
        }

        let orig_start = cue.start_ms;
        let orig_end = cue.end_ms;
        let new_start = ((orig_start as f64 * drift_scale).round() as i64)
            .saturating_add(offset_ms)
            .max(0);
        let new_end = ((orig_end as f64 * drift_scale).round() as i64)
            .saturating_add(offset_ms)
            .max(new_start.saturating_add(MIN_CUE_DURATION_MS));

        if new_start != orig_start || new_end != orig_end {
            cue.start_ms = new_start;
            cue.end_ms = new_end;
            changed += 1;
        }
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: i64, start_ms: i64, end_ms: i64, layer: i64, status: CueReviewStatus) -> SubtitleCue {
        SubtitleCue {
            id,
            start_ms,
            end_ms,
            layer,
            review_status: status,
            ..Default::default()
        }
    }

    #[test]
    fn snap_to_scene_cuts_snaps_within_window_with_offsets() {
        let mut cues = vec![
            cue(1, 920, 1940, 0, CueReviewStatus::Draft),
            cue(2, 4000, 5000, 0, CueReviewStatus::Draft),
        ];
        let changed = snap_to_scene_cuts(&mut cues, &[1000, 2000], 180, 20, 40, true);
        assert_eq!(changed, 1);
        assert_eq!(cues[0].start_ms, 1020);
        assert_eq!(cues[0].end_ms, 1960);
        assert_eq!(cues[1].start_ms, 4000);
        assert_eq!(cues[1].end_ms, 5000);
    }

    #[test]
    fn snap_to_scene_cuts_respects_locked_and_reviewed_cues() {
        let mut cues = vec![
            cue(1, 950, 1950, 0, CueReviewStatus::Locked),
            cue(2, 2950, 3950, 0, CueReviewStatus::Reviewed),
            cue(3, 4950, 5950, 0, CueReviewStatus::Draft),
        ];
        let changed = snap_to_scene_cuts(
            &mut cues,
            &[1000, 2000, 3000, 4000, 5000, 6000],
            180,
            0,
            0,
            true,
        );
        assert_eq!(changed, 1);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (950, 1950));
        assert_eq!((cues[1].start_ms, cues[1].end_ms), (2950, 3950));
        assert_eq!((cues[2].start_ms, cues[2].end_ms), (5000, 6000));
    }

    #[test]
    fn snap_to_scene_cuts_prevents_same_layer_overlap_but_allows_cross_layer() {
        let mut cues = vec![
            cue(1, 1000, 1950, 0, CueReviewStatus::Draft),
            cue(2, 2000, 3000, 0, CueReviewStatus::Draft),
            cue(3, 1980, 2500, 1, CueReviewStatus::Draft),
        ];
        let changed = snap_to_scene_cuts(&mut cues, &[2100], 180, 0, 0, true);
        // Cue 1 end would snap to 2100, clamped to next same-layer start 2000.
        // Cue 2 start snaps to 2100.
        // Cue 3 (layer 1) start snaps to 2100 independently.
        assert_eq!(changed, 3);
        assert_eq!(cues[0].end_ms, 2000);
        assert_eq!(cues[1].start_ms, 2100);
        assert!(cues[0].end_ms <= cues[1].start_ms);
        assert_eq!(cues[2].start_ms, 2100);
    }

    #[test]
    fn snap_to_scene_cuts_enforces_non_negative_and_min_duration() {
        let mut cues = vec![cue(1, 50, 120, 0, CueReviewStatus::Draft)];
        let changed = snap_to_scene_cuts(&mut cues, &[0, 60], 100, 0, 0, true);
        assert_eq!(changed, 0);
        assert_eq!(cues[0].start_ms, 50);
        assert_eq!(cues[0].end_ms, 120);
    }

    #[test]
    fn apply_audio_sync_alignment_applies_offset_and_drift_scale() {
        let mut cues = vec![
            cue(1, 1000, 2000, 0, CueReviewStatus::Draft),
            cue(2, 10_000, 12_000, 0, CueReviewStatus::Draft),
        ];
        let changed = apply_audio_sync_alignment(&mut cues, 500, 1.05, true);
        assert_eq!(changed, 2);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1550, 2600));
        assert_eq!((cues[1].start_ms, cues[1].end_ms), (11_000, 13_100));
    }

    #[test]
    fn apply_audio_sync_alignment_clamps_non_negative_and_min_duration() {
        let mut cues = vec![cue(1, 200, 250, 0, CueReviewStatus::Draft)];
        let changed = apply_audio_sync_alignment(&mut cues, -1000, 1.0, false);
        assert_eq!(changed, 1);
        assert_eq!(cues[0].start_ms, 0);
        assert_eq!(cues[0].end_ms, MIN_CUE_DURATION_MS);
    }

    #[test]
    fn apply_audio_sync_alignment_respects_locked_and_reviewed() {
        let mut cues = vec![
            cue(1, 1000, 2000, 0, CueReviewStatus::Locked),
            cue(2, 3000, 4000, 0, CueReviewStatus::Reviewed),
            cue(3, 5000, 6000, 0, CueReviewStatus::Draft),
        ];
        let changed = apply_audio_sync_alignment(&mut cues, 400, 1.0, true);
        assert_eq!(changed, 1);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 2000));
        assert_eq!((cues[1].start_ms, cues[1].end_ms), (3000, 4000));
        assert_eq!((cues[2].start_ms, cues[2].end_ms), (5400, 6400));

        let changed_all = apply_audio_sync_alignment(&mut cues, 100, 1.0, false);
        assert_eq!(changed_all, 3);
    }

    #[test]
    fn apply_audio_sync_alignment_rejects_invalid_drift_scale() {
        let mut cues = vec![cue(1, 1000, 2000, 0, CueReviewStatus::Draft)];
        assert_eq!(apply_audio_sync_alignment(&mut cues, 500, 0.0, true), 0);
        assert_eq!(apply_audio_sync_alignment(&mut cues, 500, -1.0, true), 0);
        assert_eq!(apply_audio_sync_alignment(&mut cues, 500, f64::NAN, true), 0);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (1000, 2000));
    }

    #[test]
    fn linear_drift_sync_swaps_reversed_anchor_points() {
        let mut forward = vec![
            cue(1, 1000, 2000, 0, CueReviewStatus::Draft),
            cue(2, 5000, 6000, 0, CueReviewStatus::Draft),
            cue(3, 11_000, 12_000, 0, CueReviewStatus::Draft),
        ];
        let mut reversed = forward.clone();

        linear_drift_sync(&mut forward, 1000, 2000, 11_000, 14_000);
        linear_drift_sync(&mut reversed, 11_000, 14_000, 1000, 2000);

        for (a, b) in forward.iter().zip(reversed.iter()) {
            assert_eq!((a.start_ms, a.end_ms), (b.start_ms, b.end_ms));
        }
        assert_eq!(reversed[0].start_ms, 2000);
        assert_eq!(reversed[2].start_ms, 14_000);
    }
}
