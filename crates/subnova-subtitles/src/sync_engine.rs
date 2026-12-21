use subnova_core::SubtitleCue;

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
    let denom = t2_orig - t1_orig;
    if denom <= 0 {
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
