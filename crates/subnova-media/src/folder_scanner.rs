use crate::ffprobe::FfprobeInspector;
use crate::{MediaError, MediaResult};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use subnova_core::{
    get_clean_stem, BatchFileType, BatchScanResult, MediaTrack, ScannedFileItem,
    ScannedTrackInfo, TrackType, ALLOWED_SUBTITLE_EXTENSIONS, ALLOWED_UPLOAD_EXTENSIONS,
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NaturalToken {
    Num(u64),
    Text(String),
}

pub fn natural_sort_key(input: &str) -> Vec<NaturalToken> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut num_str = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    num_str.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            let val = num_str.parse::<u64>().unwrap_or(u64::MAX);
            tokens.push(NaturalToken::Num(val));
        } else {
            let mut text = String::new();
            while let Some(&t) = chars.peek() {
                if !t.is_ascii_digit() {
                    text.extend(t.to_lowercase());
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(NaturalToken::Text(text));
        }
    }
    tokens
}

pub fn select_best_subtitle_track(tracks: &[MediaTrack]) -> Option<i64> {
    let sub_tracks: Vec<&MediaTrack> = tracks
        .iter()
        .filter(|t| t.track_type == TrackType::Subtitle && !t.is_bitmap)
        .collect();
    if sub_tracks.is_empty() {
        return None;
    }

    let score = |t: &&MediaTrack| -> i32 {
        let mut s = 0i32;
        let lang = t.language.as_deref().unwrap_or("und").to_ascii_lowercase();
        let title = t.title.as_deref().unwrap_or("").to_ascii_lowercase();

        if matches!(lang.as_str(), "eng" | "en" | "english") {
            s += 100;
        } else if lang == "und" {
            s += 20;
        }

        if title.contains("dialogue") || title.contains("full") || title.contains("subtitles") {
            s += 40;
        }
        if title.contains("sign")
            || title.contains("song")
            || title.contains("karaoke")
            || title.contains("op/ed")
            || title.contains("lyric")
        {
            s -= 80;
        }
        if t.is_forced || title.contains("forced") {
            s -= 50;
        }
        if t.is_default {
            s += 15;
        }
        if t.codec_name.eq_ignore_ascii_case("ass") || t.codec_name.eq_ignore_ascii_case("ssa") {
            s += 5;
        }
        s
    };

    sub_tracks
        .into_iter()
        .max_by_key(|t| (score(t), -t.index))
        .map(|t| t.index)
}

pub const MAX_SCAN_DEPTH: usize = 16;

fn collect_files_recursive(
    dir: &Path,
    depth: usize,
    cancel: Option<&CancellationToken>,
    out: &mut Vec<PathBuf>,
) -> MediaResult<()> {
    if depth > MAX_SCAN_DEPTH {
        return Ok(());
    }
    if cancel.is_some_and(|c| c.is_cancelled()) {
        return Err(MediaError::Cancelled);
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            return Err(MediaError::Cancelled);
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let p = entry.path();
        if file_type.is_dir() {
            collect_files_recursive(&p, depth + 1, cancel, out)?;
        } else if file_type.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

pub async fn scan_folder(
    inspector: &FfprobeInspector,
    folder_path: &Path,
    cancel: Option<CancellationToken>,
) -> MediaResult<BatchScanResult> {
    let is_dir = tokio::fs::metadata(folder_path)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if !is_dir {
        return Err(MediaError::InvalidInput(format!(
            "Folder does not exist: {}",
            folder_path.display()
        )));
    }
    if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
        return Err(MediaError::Cancelled);
    }

    let scan_root = folder_path.to_path_buf();
    let scan_cancel = cancel.clone();
    let all_files = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        collect_files_recursive(&scan_root, 0, scan_cancel.as_ref(), &mut out)?;
        Ok::<Vec<PathBuf>, MediaError>(out)
    })
    .await
    .map_err(|e| MediaError::Io(std::io::Error::other(e.to_string())))??;

    let mut videos: Vec<PathBuf> = Vec::new();
    let mut subtitles: Vec<PathBuf> = Vec::new();

    for p in all_files {
        let Some(ext) = p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()) else {
            continue;
        };
        if ALLOWED_UPLOAD_EXTENSIONS.contains(&ext.as_str()) {
            videos.push(p);
        } else if ALLOWED_SUBTITLE_EXTENSIONS.contains(&ext.as_str()) {
            subtitles.push(p);
        }
    }

    videos.sort_by_key(|p| {
        natural_sort_key(
            p.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .as_deref()
                .unwrap_or(""),
        )
    });
    subtitles.sort_by_key(|p| {
        natural_sort_key(
            p.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .as_deref()
                .unwrap_or(""),
        )
    });

    let mut sub_by_stem: HashMap<String, PathBuf> = HashMap::new();
    for s in &subtitles {
        if let Some(name) = s.file_name().and_then(|n| n.to_str()) {
            let stem = get_clean_stem(name).to_ascii_lowercase();
            sub_by_stem.entry(stem).or_insert_with(|| s.clone());
        }
    }

    let sem = Arc::new(Semaphore::new(4));
    let mut handles = Vec::with_capacity(videos.len());

    for v in &videos {
        let permit_sem = sem.clone();
        let insp = inspector.clone();
        let v_path = v.clone();
        let tok = cancel.clone();
        let matched_sub = v
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|name| sub_by_stem.get(&get_clean_stem(name).to_ascii_lowercase()).cloned());

        handles.push(tokio::spawn(async move {
            let _permit = permit_sem.acquire().await.map_err(|_| MediaError::Cancelled)?;
            if tok.as_ref().map(|c| c.is_cancelled()).unwrap_or(false) {
                return Err(MediaError::Cancelled);
            }
            let size_bytes = tokio::fs::metadata(&v_path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            let filename = v_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            let probe = insp.inspect(&v_path, tok).await.ok();
            let (duration_sec, tracks, suggested_stream_index) = match probe {
                Some(p) => {
                    let best = select_best_subtitle_track(&p.tracks);
                    let scanned_tracks: Vec<ScannedTrackInfo> = p
                        .tracks
                        .into_iter()
                        .filter(|t| t.track_type == TrackType::Subtitle && !t.is_bitmap)
                        .map(|t| ScannedTrackInfo {
                            index: t.index,
                            codec_name: t.codec_name,
                            language: t.language,
                            title: t.title,
                            is_default: t.is_default,
                        })
                        .collect();
                    (p.duration, scanned_tracks, best)
                }
                None => (0.0, Vec::new(), None),
            };

            Ok::<ScannedFileItem, MediaError>(ScannedFileItem {
                file_path: v_path.to_string_lossy().to_string(),
                filename,
                file_type: BatchFileType::Video,
                size_bytes,
                duration_sec,
                matched_sub_path: matched_sub.map(|p| p.to_string_lossy().to_string()),
                tracks,
                suggested_stream_index,
            })
        }));
    }

    let mut items = Vec::new();
    let mut iter = handles.into_iter();
    while let Some(mut h) = iter.next() {
        let res = if let Some(ref tok) = cancel {
            tokio::select! {
                _ = tok.cancelled() => {
                    h.abort();
                    for rem in iter {
                        rem.abort();
                    }
                    return Err(MediaError::Cancelled);
                }
                r = &mut h => r,
            }
        } else {
            h.await
        };
        match res {
            Ok(Ok(item)) => items.push(item),
            Ok(Err(MediaError::Cancelled)) => {
                for rem in iter {
                    rem.abort();
                }
                return Err(MediaError::Cancelled);
            }
            Ok(Err(_)) | Err(_) => {}
        }
    }

    if videos.is_empty() {
        for s in &subtitles {
            if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
                return Err(MediaError::Cancelled);
            }
            let size_bytes = tokio::fs::metadata(s)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            let filename = s
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            items.push(ScannedFileItem {
                file_path: s.to_string_lossy().to_string(),
                filename,
                file_type: BatchFileType::Subtitle,
                size_bytes,
                duration_sec: 0.0,
                matched_sub_path: None,
                tracks: Vec::new(),
                suggested_stream_index: None,
            });
        }
    }

    let folder_name = folder_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| folder_path.to_string_lossy().to_string());

    Ok(BatchScanResult {
        folder_path: folder_path.to_string_lossy().to_string(),
        folder_name,
        total_videos: videos.len(),
        total_subtitles: subtitles.len(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_scan_dir(label: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "subnova_scan_test_{label}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp scan dir");
        dir
    }

    #[test]
    fn collect_files_respects_max_scan_depth() {
        let root = temp_scan_dir("depth");
        let mut cur = root.clone();
        for depth in 1..=(MAX_SCAN_DEPTH + 2) {
            cur = cur.join(format!("d{depth}"));
            fs::create_dir_all(&cur).expect("create nested dir");
            if depth == MAX_SCAN_DEPTH {
                fs::write(cur.join("within_limit.srt"), b"1\n00:00:00,000 --> 00:00:01,000\nhi\n")
                    .expect("write shallow file");
            }
            if depth == MAX_SCAN_DEPTH + 2 {
                fs::write(cur.join("too_deep.srt"), b"1\n00:00:00,000 --> 00:00:01,000\nhi\n")
                    .expect("write deep file");
            }
        }

        let mut out = Vec::new();
        collect_files_recursive(&root, 0, None, &mut out).expect("recursive scan ok");

        let names: Vec<String> = out
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
        assert!(names.contains(&"within_limit.srt".to_string()));
        assert!(!names.contains(&"too_deep.srt".to_string()));

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn scan_folder_returns_cancelled_when_token_cancelled() {
        let root = temp_scan_dir("cancel");
        fs::write(root.join("ep1.srt"), b"1\n00:00:00,000 --> 00:00:01,000\nhi\n")
            .expect("write subtitle");

        let token = CancellationToken::new();
        token.cancel();

        let inspector = FfprobeInspector::new();
        let res = scan_folder(&inspector, &root, Some(token)).await;
        assert!(matches!(res, Err(MediaError::Cancelled)));

        let _ = fs::remove_dir_all(&root);
    }
}
