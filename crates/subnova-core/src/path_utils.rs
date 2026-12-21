use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const ALLOWED_MEDIA_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "ts", "m4v", "flv", "wmv", "mp3", "wav", "ogg", "m4a",
    "aac", "flac",
];

pub const ALLOWED_UPLOAD_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "ts", "m4v", "flv", "wmv",
];

pub const ALLOWED_SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "sbv"];

pub fn is_allowed_media_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            let lower = ext.to_ascii_lowercase();
            ALLOWED_MEDIA_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

pub fn is_allowed_upload_extension(filename: &str) -> bool {
    Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            let lower = ext.to_ascii_lowercase();
            ALLOWED_UPLOAD_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

/// Strips known media/subtitle extensions and trailing `.ara` (case-insensitive)
/// to prevent `.ara.ara`, and replaces `[<>:"/\\|?*]` with `_`.
pub fn get_clean_stem(filename: &str) -> String {
    let base = filename
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(filename)
        .trim()
        .to_string();

    let mut stem = base.clone();
    if let Some((before, ext)) = base.rsplit_once('.') {
        let ext_lower = ext.to_ascii_lowercase();
        if ALLOWED_MEDIA_EXTENSIONS.contains(&ext_lower.as_str())
            || ALLOWED_SUBTITLE_EXTENSIONS.contains(&ext_lower.as_str())
        {
            stem = before.to_string();
        }
    }

    if stem.to_ascii_lowercase().ends_with(".ara") {
        let new_len = stem.len().saturating_sub(4);
        stem.truncate(new_len);
    }

    let sanitized: String = stem
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();

    let trimmed = sanitized.trim();
    if trimmed.is_empty() {
        "subtitles".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn build_subtitle_filename(original: &str, ext: &str) -> String {
    let clean_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let stem = get_clean_stem(original);
    format!("{stem}.ara.{clean_ext}")
}

pub fn build_muxed_video_filename(original: &str, container: &str) -> String {
    let clean_ext = container.trim().trim_start_matches('.').to_ascii_lowercase();
    let stem = get_clean_stem(original);
    format!("{stem}.ara.{clean_ext}")
}

fn normalize_path_for_prefix(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn path_starts_with_ci(candidate: &Path, root: &Path) -> bool {
    let c_str = candidate
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_ascii_lowercase();
    let r_str = root
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_ascii_lowercase();
    if c_str == r_str {
        return true;
    }
    let r_with_sep = if r_str.ends_with('\\') || r_str.ends_with('/') {
        r_str
    } else {
        format!("{r_str}\\")
    };
    c_str.starts_with(&r_with_sep)
}

#[cfg(not(target_os = "windows"))]
fn path_starts_with_ci(candidate: &Path, root: &Path) -> bool {
    candidate.starts_with(root)
}

pub fn is_internal_project_dir(
    path: &Path,
    base_dir: &Path,
    data_dir: &Path,
    media_dir: &Path,
) -> bool {
    let cand = normalize_path_for_prefix(path);
    let data_norm = normalize_path_for_prefix(data_dir);
    let media_norm = normalize_path_for_prefix(media_dir);
    let base_data_norm = normalize_path_for_prefix(&base_dir.join("data"));

    path_starts_with_ci(&cand, &data_norm)
        || path_starts_with_ci(&cand, &media_norm)
        || path_starts_with_ci(&cand, &base_data_norm)
}

pub fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".subnova_write_probe_{}", uuid::Uuid::new_v4()));
    match fs::write(&probe, b"1") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DestinationInfo {
    pub resolved_dir: String,
    pub source_dir: Option<String>,
    pub is_source_dir: bool,
    pub is_fallback: bool,
    pub writable: bool,
    pub needs_folder_selection: bool,
}

fn user_fallback_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile);
        dirs.push(p.join("Downloads"));
        dirs.push(p.join("Desktop"));
        dirs.push(p.join("Documents"));
    }
    #[cfg(not(target_os = "windows"))]
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home);
        dirs.push(p.join("Downloads"));
        dirs.push(p.join("Desktop"));
        dirs.push(p.join("Documents"));
    }
    dirs
}

pub fn resolve_destination_info(
    source_dir: Option<&str>,
    media_path: Option<&str>,
    base_dir: &Path,
    data_dir: &Path,
    media_dir: &Path,
) -> DestinationInfo {
    let clean_source_dir = source_dir
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    if let Some(ref src_dir) = clean_source_dir {
        if !is_internal_project_dir(src_dir, base_dir, data_dir, media_dir) && src_dir.is_dir() {
            let writable = is_dir_writable(src_dir);
            return DestinationInfo {
                resolved_dir: src_dir.to_string_lossy().to_string(),
                source_dir: Some(src_dir.to_string_lossy().to_string()),
                is_source_dir: true,
                is_fallback: false,
                writable,
                needs_folder_selection: !writable,
            };
        }
    }

    if let Some(mp) = media_path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(parent) = Path::new(mp).parent() {
            if !is_internal_project_dir(parent, base_dir, data_dir, media_dir) && parent.is_dir() {
                let writable = is_dir_writable(parent);
                return DestinationInfo {
                    resolved_dir: parent.to_string_lossy().to_string(),
                    source_dir: clean_source_dir.map(|p| p.to_string_lossy().to_string()),
                    is_source_dir: true,
                    is_fallback: false,
                    writable,
                    needs_folder_selection: !writable,
                };
            }
        }
    }

    for fallback in user_fallback_dirs() {
        if !is_internal_project_dir(&fallback, base_dir, data_dir, media_dir)
            && is_dir_writable(&fallback)
        {
            return DestinationInfo {
                resolved_dir: fallback.to_string_lossy().to_string(),
                source_dir: None,
                is_source_dir: false,
                is_fallback: true,
                writable: true,
                needs_folder_selection: false,
            };
        }
    }

    DestinationInfo {
        resolved_dir: String::new(),
        source_dir: None,
        is_source_dir: false,
        is_fallback: true,
        writable: false,
        needs_folder_selection: true,
    }
}

pub fn resolve_unique_output_path(
    dest_dir: &Path,
    filename: &str,
    protected_paths: &[PathBuf],
) -> PathBuf {
    let candidate = dest_dir.join(filename);
    let protected_norms: Vec<PathBuf> = protected_paths
        .iter()
        .map(|p| normalize_path_for_prefix(p))
        .collect();

    let is_taken = |p: &Path| -> bool {
        if p.exists() {
            return true;
        }
        let norm = normalize_path_for_prefix(p);
        protected_norms.iter().any(|prot| prot == &norm)
    };

    if !is_taken(&candidate) {
        return candidate;
    }

    let (stem, ext) = match filename.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (filename, None),
    };

    let mut idx = 1usize;
    loop {
        let next_name = match ext {
            Some(e) => format!("{stem} ({idx}).{e}"),
            None => format!("{stem} ({idx})"),
        };
        let next_path = dest_dir.join(next_name);
        if !is_taken(&next_path) {
            return next_path;
        }
        idx += 1;
    }
}
