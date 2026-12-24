use crate::MediaResult;
use allsorts::binary::read::ReadScope;
use allsorts::font::{Font, MatchingPresentation};
use allsorts::font_data::FontData;
use allsorts::tables::{FontTableProvider, NameTable};
use allsorts::tag;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum SubsetOutcome {
    Subsetted { bytes: Vec<u8>, glyph_count: usize },
    FallbackFullFont { bytes: Vec<u8>, reason: String },
}

#[derive(Debug)]
pub struct PreparedFontAttachment {
    pub filename: String,
    pub mime_type: String,
    pub temp_path: PathBuf,
    pub subsetted: bool,
    pub fallback_reason: Option<String>,
}

/// RAII guard that removes temporary prepared font files when dropped.
#[derive(Debug, Default)]
pub struct FontTempGuard {
    paths: Vec<PathBuf>,
}

impl FontTempGuard {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self { paths }
    }

    pub fn push(&mut self, path: PathBuf) {
        self.paths.push(path);
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

impl Drop for FontTempGuard {
    fn drop(&mut self) {
        for path in self.paths.drain(..) {
            let _ = fs::remove_file(&path);
        }
    }
}

fn is_arabic_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

fn normalize_font_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn parse_format_columns(line: &str) -> Vec<String> {
    line.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .collect()
}

fn find_col(cols: &[String], target: &str) -> Option<usize> {
    cols.iter().position(|c| c == target)
}

/// Parses `[V4+ Styles]` font names and `[Events]` dialogue text (including inline `\fn<Name>`
/// overrides) to collect used font families and visible Unicode characters per font.
pub fn scan_ass_font_usage(ass_content: &str) -> HashMap<String, HashSet<char>> {
    let mut section = String::new();
    let mut style_name_idx: usize = 0;
    let mut style_font_idx: usize = 1;
    let mut event_style_idx: usize = 3;
    let mut event_text_idx: usize = 9;

    let mut style_fonts: HashMap<String, String> = HashMap::new();
    let mut usage: HashMap<String, HashSet<char>> = HashMap::new();

    for raw_line in ass_content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }

        if section == "v4+ styles" || section == "v4 styles" {
            if let Some(rest) = line.strip_prefix("Format:") {
                let cols = parse_format_columns(rest);
                if let Some(idx) = find_col(&cols, "name") {
                    style_name_idx = idx;
                }
                if let Some(idx) = find_col(&cols, "fontname") {
                    style_font_idx = idx;
                }
            } else if let Some(rest) = line.strip_prefix("Style:") {
                let max_idx = style_name_idx.max(style_font_idx);
                let parts: Vec<&str> = rest.splitn(max_idx + 2, ',').collect();
                if let (Some(name), Some(font)) =
                    (parts.get(style_name_idx), parts.get(style_font_idx))
                {
                    let style_name = name.trim();
                    let font_name = font.trim().trim_start_matches('@').trim();
                    if !style_name.is_empty() && !font_name.is_empty() {
                        style_fonts.insert(style_name.to_string(), font_name.to_string());
                    }
                }
            }
        } else if section == "events" {
            if let Some(rest) = line.strip_prefix("Format:") {
                let cols = parse_format_columns(rest);
                if let Some(idx) = find_col(&cols, "style") {
                    event_style_idx = idx;
                }
                if let Some(idx) = find_col(&cols, "text") {
                    event_text_idx = idx;
                }
            } else if let Some(rest) = line.strip_prefix("Dialogue:") {
                let parts: Vec<&str> = rest.splitn(event_text_idx + 1, ',').collect();
                let Some(text) = parts.get(event_text_idx) else {
                    continue;
                };
                let style_name = parts
                    .get(event_style_idx)
                    .map(|s| s.trim())
                    .unwrap_or("Default");
                let base_font = style_fonts
                    .get(style_name)
                    .or_else(|| style_fonts.get("Default"))
                    .cloned()
                    .unwrap_or_default();

                scan_dialogue_text(text, &base_font, &mut usage);
            }
        }
    }

    usage
}

fn scan_dialogue_text(
    text: &str,
    base_font: &str,
    usage: &mut HashMap<String, HashSet<char>>,
) {
    let mut current_font = base_font.to_string();
    let mut in_drawing = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '{' {
            let mut block = String::new();
            for inner in chars.by_ref() {
                if inner == '}' {
                    break;
                }
                block.push(inner);
            }
            apply_override_block(&block, base_font, &mut current_font, &mut in_drawing);
            continue;
        }

        if in_drawing {
            continue;
        }

        if ch == '\\' {
            match chars.peek().copied() {
                Some('N') | Some('n') => {
                    let _ = chars.next();
                    continue;
                }
                Some('h') => {
                    let _ = chars.next();
                    if !current_font.is_empty() {
                        usage.entry(current_font.clone()).or_default().insert(' ');
                    }
                    continue;
                }
                _ => {}
            }
        }

        if ch == '\r' || ch == '\n' {
            continue;
        }

        if !current_font.is_empty() {
            usage.entry(current_font.clone()).or_default().insert(ch);
        }
    }
}

fn apply_override_block(
    block: &str,
    base_font: &str,
    current_font: &mut String,
    in_drawing: &mut bool,
) {
    for tag_part in block.split('\\') {
        let trimmed = tag_part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(fn_val) = trimmed.strip_prefix("fn") {
            let name = fn_val.trim().trim_start_matches('@').trim();
            if name.is_empty() {
                *current_font = base_font.to_string();
            } else {
                *current_font = name.to_string();
            }
        } else if let Some(p_val) = trimmed.strip_prefix('p') {
            if let Some(first_digit) = p_val.chars().next() {
                if first_digit == '0' && p_val.len() == 1 {
                    *in_drawing = false;
                } else if first_digit.is_ascii_digit()
                    && first_digit != '0'
                    && p_val.chars().all(|c| c.is_ascii_digit())
                {
                    *in_drawing = true;
                }
            }
        }
    }
}

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local_appdata)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            let home_pb = PathBuf::from(home);
            dirs.push(home_pb.join(".local/share/fonts"));
            dirs.push(home_pb.join(".fonts"));
        }
    }
    dirs
}

fn is_font_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("ttf" | "otf" | "ttc")
    )
}

fn collect_font_files(dir: &Path, max_depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && is_font_extension(&path) {
            out.push(path);
        } else if path.is_dir() && max_depth > 0 {
            collect_font_files(&path, max_depth - 1, out);
        }
    }
}

fn read_font_family_names(path: &Path) -> Vec<String> {
    let Ok(meta) = fs::metadata(path) else {
        return Vec::new();
    };
    if meta.len() > 30 * 1024 * 1024 {
        return Vec::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let scope = ReadScope::new(&bytes);
    let Ok(font_file) = scope.read::<FontData<'_>>() else {
        return Vec::new();
    };
    let Ok(provider) = font_file.table_provider(0) else {
        return Vec::new();
    };
    let Ok(name_data) = provider.read_table_data(tag::NAME) else {
        return Vec::new();
    };
    let Ok(name_table) = ReadScope::new(&name_data).read::<NameTable<'_>>() else {
        return Vec::new();
    };

    let mut names = Vec::new();
    for id in [
        NameTable::TYPOGRAPHIC_FAMILY_NAME,
        NameTable::FONT_FAMILY_NAME,
        NameTable::FULL_FONT_NAME,
    ] {
        if let Some(val) = name_table.string_for_id(id) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                names.push(trimmed.to_string());
            }
        }
    }
    names
}

/// Searches `extra_dirs` followed by OS system font directories, matching filename stem first
/// and then OpenType `name` table family entries.
pub fn resolve_font_file(font_name: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    let target_trimmed = font_name.trim().trim_start_matches('@').trim();
    if target_trimmed.is_empty() {
        return None;
    }
    let target_lower = target_trimmed.to_ascii_lowercase();
    let target_norm = normalize_font_key(target_trimmed);
    if target_norm.is_empty() {
        return None;
    }

    let mut search_dirs: Vec<PathBuf> = extra_dirs.to_vec();
    search_dirs.extend(system_font_dirs());

    let mut candidates = Vec::new();
    for dir in &search_dirs {
        if dir.is_dir() {
            collect_font_files(dir, 2, &mut candidates);
        }
    }

    // Pass 1: exact stem match (case-insensitive)
    for path in &candidates {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            if stem.eq_ignore_ascii_case(target_trimmed) {
                return Some(path.clone());
            }
        }
    }

    // Pass 2: normalized stem match (exact or prefix like "Cairo-Regular")
    let mut prefix_match: Option<PathBuf> = None;
    for path in &candidates {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            let stem_norm = normalize_font_key(stem);
            if stem_norm == target_norm {
                return Some(path.clone());
            }
            if prefix_match.is_none()
                && stem_norm.starts_with(&target_norm)
                && stem.to_ascii_lowercase().contains("regular")
            {
                prefix_match = Some(path.clone());
            }
        }
    }
    if prefix_match.is_some() {
        return prefix_match;
    }

    // Pass 3: OpenType name table lookup
    for path in &candidates {
        let names = read_font_family_names(path);
        if names.iter().any(|n| {
            n.eq_ignore_ascii_case(&target_lower) || normalize_font_key(n) == target_norm
        }) {
            return Some(path.clone());
        }
    }

    None
}

/// Subsets a static font to the supplied Unicode characters using `allsorts`.
///
/// Variable fonts containing an `fvar` table always return `FallbackFullFont` so variation axes
/// and Arabic shaping are never damaged. Fonts with `GSUB`/`GPOS` tables when Arabic characters
/// are requested also fall back cleanly because `allsorts` 0.15 `subset::subset` omits OpenType
/// layout tables. Any parsing or subsetting error falls back cleanly without failing the mux.
pub fn subset_font_for_chars(
    font_bytes: &[u8],
    chars: &HashSet<char>,
) -> MediaResult<SubsetOutcome> {
    if font_bytes.is_empty() {
        return Ok(SubsetOutcome::FallbackFullFont {
            bytes: Vec::new(),
            reason: "empty_font_bytes".to_string(),
        });
    }

    let scope = ReadScope::new(font_bytes);
    let font_file = match scope.read::<FontData<'_>>() {
        Ok(f) => f,
        Err(e) => {
            return Ok(SubsetOutcome::FallbackFullFont {
                bytes: font_bytes.to_vec(),
                reason: format!("font_parse_error: {e}"),
            });
        }
    };

    let provider = match font_file.table_provider(0) {
        Ok(p) => p,
        Err(e) => {
            return Ok(SubsetOutcome::FallbackFullFont {
                bytes: font_bytes.to_vec(),
                reason: format!("table_provider_error: {e}"),
            });
        }
    };

    // Variable Font Safety: never subset fonts carrying an `fvar` table.
    if provider.has_table(tag::FVAR) {
        return Ok(SubsetOutcome::FallbackFullFont {
            bytes: font_bytes.to_vec(),
            reason: "variable_font_fvar".to_string(),
        });
    }

    // Complex Arabic shaping safety: allsorts 0.15 subsetting drops GSUB/GPOS/GDEF.
    let has_layout_tables = provider.has_table(tag::GSUB) || provider.has_table(tag::GPOS);
    if has_layout_tables && chars.iter().any(|c| is_arabic_char(*c)) {
        return Ok(SubsetOutcome::FallbackFullFont {
            bytes: font_bytes.to_vec(),
            reason: "arabic_shaping_tables".to_string(),
        });
    }

    let mut font = match Font::new(provider) {
        Ok(f) => f,
        Err(e) => {
            return Ok(SubsetOutcome::FallbackFullFont {
                bytes: font_bytes.to_vec(),
                reason: format!("font_init_error: {e}"),
            });
        }
    };

    let mut glyph_ids: Vec<u16> = vec![0]; // Always preserve `.notdef` (gid 0)
    for &ch in chars {
        let (gid, _used_var) =
            font.lookup_glyph_index(ch, MatchingPresentation::NotRequired, None);
        if gid != 0 {
            glyph_ids.push(gid);
        }
    }
    glyph_ids.sort_unstable();
    glyph_ids.dedup();

    if glyph_ids.len() <= 1 {
        return Ok(SubsetOutcome::FallbackFullFont {
            bytes: font_bytes.to_vec(),
            reason: "no_matching_glyphs".to_string(),
        });
    }

    let subset_provider = match font_file.table_provider(0) {
        Ok(p) => p,
        Err(e) => {
            return Ok(SubsetOutcome::FallbackFullFont {
                bytes: font_bytes.to_vec(),
                reason: format!("subset_provider_error: {e}"),
            });
        }
    };

    match allsorts::subset::subset(&subset_provider, &glyph_ids) {
        Ok(bytes) if !bytes.is_empty() => Ok(SubsetOutcome::Subsetted {
            bytes,
            glyph_count: glyph_ids.len(),
        }),
        Ok(_) => Ok(SubsetOutcome::FallbackFullFont {
            bytes: font_bytes.to_vec(),
            reason: "empty_subset_result".to_string(),
        }),
        Err(e) => Ok(SubsetOutcome::FallbackFullFont {
            bytes: font_bytes.to_vec(),
            reason: format!("subset_error: {e:?}"),
        }),
    }
}

fn mime_type_for_font(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("otf") => "font/otf",
        Some("ttc") => "font/collection",
        _ => "font/ttf",
    }
}

/// Scans an ASS script, resolves matching font files, subsets each font safely, writes temporary
/// attachments into `temp_dir`, and returns an RAII guard that removes those files on drop.
pub fn prepare_font_attachments(
    ass_content: &str,
    extra_dirs: &[PathBuf],
    temp_dir: &Path,
) -> (Vec<PreparedFontAttachment>, FontTempGuard) {
    let usage = scan_ass_font_usage(ass_content);
    let mut attachments = Vec::new();
    let mut guard = FontTempGuard::default();

    if usage.is_empty() {
        return (attachments, guard);
    }

    if let Err(e) = fs::create_dir_all(temp_dir) {
        tracing::warn!(error = %e, dir = %temp_dir.display(), "Failed creating temp font dir");
        return (attachments, guard);
    }

    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    for (font_name, chars) in &usage {
        let Some(resolved_path) = resolve_font_file(font_name, extra_dirs) else {
            tracing::debug!(font = %font_name, "Font file not found for ASS attachment");
            continue;
        };

        let canonical = fs::canonicalize(&resolved_path).unwrap_or_else(|_| resolved_path.clone());
        if !seen_paths.insert(canonical) {
            continue;
        }

        let Ok(font_bytes) = fs::read(&resolved_path) else {
            continue;
        };

        let outcome = match subset_font_for_chars(&font_bytes, chars) {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(font = %font_name, error = %e, "Font subsetting failed; using full font");
                SubsetOutcome::FallbackFullFont {
                    bytes: font_bytes,
                    reason: e.to_string(),
                }
            }
        };

        let (bytes, subsetted, fallback_reason) = match outcome {
            SubsetOutcome::Subsetted { bytes, .. } => (bytes, true, None),
            SubsetOutcome::FallbackFullFont { bytes, reason } => (bytes, false, Some(reason)),
        };

        let filename = resolved_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("{font_name}.ttf"));
        let mime_type = mime_type_for_font(&resolved_path).to_string();
        let temp_path = temp_dir.join(format!("subnova_font_{}_{}", uuid::Uuid::new_v4(), filename));

        if let Err(e) = fs::write(&temp_path, &bytes) {
            tracing::warn!(font = %font_name, error = %e, "Failed writing temp font attachment");
            continue;
        }

        guard.push(temp_path.clone());
        attachments.push(PreparedFontAttachment {
            filename,
            mime_type,
            temp_path,
            subsetted,
            fallback_reason,
        });
    }

    (attachments, guard)
}
