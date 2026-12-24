use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use subnova_core::security::{validate_external_research_url, SecretVault};
use subnova_core::{
    SubtitleFetchCandidate, SubtitleFetchSearchRequest, SubtitleFetchSearchResponse,
};
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::time::Instant;

pub const OPENSUBTITLES_API_BASE: &str = "https://api.opensubtitles.com/api/v1";
pub const OPENSUBTITLES_USER_AGENT: &str = "SubNovaStudio/2.0";
pub const HASH_CHUNK_BYTES: usize = 65_536;
pub const MAX_SUBTITLE_DOWNLOAD_BYTES: usize = 10 * 1024 * 1024;
pub const MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(250);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Error)]
pub enum SubtitleFetchError {
    #[error("Invalid subtitle fetch input: {0}")]
    InvalidInput(String),
    #[error("Blocked subtitle URL: {0}")]
    BlockedUrl(String),
    #[error("Rate limited by subtitle API")]
    RateLimited,
    #[error("Subtitle API request failed: {0}")]
    RequestFailed(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Computes the standard OpenSubtitles 64-bit movie hash.
///
/// The hash is the wrapping sum of the file size in bytes plus every
/// little-endian 64-bit word in the first 64 KiB and last 64 KiB of the file,
/// formatted as a 16-character lowercase hex string.
pub fn compute_opensubtitles_hash(path: &Path) -> Result<(String, u64), SubtitleFetchError> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    if file_size < HASH_CHUNK_BYTES as u64 {
        return Err(SubtitleFetchError::InvalidInput(format!(
            "File is too small for OpenSubtitles hash ({file_size} bytes; minimum is {HASH_CHUNK_BYTES} bytes)"
        )));
    }

    let mut hash = file_size;
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];

    file.read_exact(&mut buf)?;
    for &chunk in buf.as_chunks::<8>().0 {
        let word = u64::from_le_bytes(chunk);
        hash = hash.wrapping_add(word);
    }

    file.seek(SeekFrom::End(-(HASH_CHUNK_BYTES as i64)))?;
    file.read_exact(&mut buf)?;
    for &chunk in buf.as_chunks::<8>().0 {
        let word = u64::from_le_bytes(chunk);
        hash = hash.wrapping_add(word);
    }

    Ok((format!("{hash:016x}"), file_size))
}

fn is_allowed_download_domain(host: &str) -> bool {
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    normalized == "opensubtitles.com"
        || normalized.ends_with(".opensubtitles.com")
        || normalized == "opensubtitles.org"
        || normalized.ends_with(".opensubtitles.org")
}

pub fn resolve_api_key(req_api_key: Option<&str>, vault: Option<&SecretVault>) -> Option<String> {
    if let Some(key) = req_api_key.map(str::trim).filter(|k| !k.is_empty()) {
        return Some(key.to_string());
    }
    if let Some(v) = vault {
        if let Ok(Some(key)) = v.get("opensubtitles") {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    std::env::var("OPENSUBTITLES_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

fn parse_retry_after(headers: &HeaderMap) -> Duration {
    headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|secs| Duration::from_secs(secs.min(5)))
        .unwrap_or(Duration::from_secs(1))
}

fn build_http_client(timeout: Duration) -> Client {
    Client::builder()
        .user_agent(OPENSUBTITLES_USER_AGENT)
        .connect_timeout(Duration::from_secs(5))
        .timeout(timeout)
        .redirect(Policy::none())
        .build()
        .unwrap_or_else(|_| Client::new())
}

#[derive(Debug, Deserialize)]
struct OsSearchResponse {
    #[serde(default)]
    data: Vec<OsSearchItem>,
}

#[derive(Debug, Deserialize)]
struct OsSearchItem {
    #[serde(default)]
    attributes: OsSubtitleAttributes,
}

#[derive(Debug, Default, Deserialize)]
struct OsSubtitleAttributes {
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    download_count: Option<u64>,
    #[serde(default)]
    fps: Option<f64>,
    #[serde(default)]
    moviehash_match: Option<bool>,
    #[serde(default)]
    release: Option<String>,
    #[serde(default)]
    feature_details: Option<OsFeatureDetails>,
    #[serde(default)]
    files: Vec<OsSubtitleFile>,
}

#[derive(Debug, Default, Deserialize)]
struct OsFeatureDetails {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    movie_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct OsSubtitleFile {
    #[serde(default)]
    file_id: Option<u64>,
    #[serde(default)]
    file_name: Option<String>,
}

#[derive(Debug, Serialize)]
struct OsDownloadRequest {
    file_id: u64,
}

#[derive(Debug, Deserialize)]
struct OsDownloadResponse {
    link: String,
    #[serde(default)]
    file_name: Option<String>,
}

#[derive(Clone)]
pub struct OpenSubtitlesClient {
    base_url: String,
    client: Client,
    last_request_at: Arc<Mutex<Option<Instant>>>,
    allow_insecure_local_for_tests: bool,
}

impl Default for OpenSubtitlesClient {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenSubtitlesClient {
    pub fn new() -> Self {
        Self::with_base_url(OPENSUBTITLES_API_BASE)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client: build_http_client(REQUEST_TIMEOUT),
            last_request_at: Arc::new(Mutex::new(None)),
            allow_insecure_local_for_tests: false,
        }
    }

    /// Test-only constructor for local `wiremock` servers.
    ///
    /// Allows `http://` loopback URLs and skips the production OpenSubtitles
    /// domain allowlist and external IP SSRF check on download URLs.
    pub fn new_for_test(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client: build_http_client(Duration::from_secs(5)),
            last_request_at: Arc::new(Mutex::new(None)),
            allow_insecure_local_for_tests: true,
        }
    }

    /// Test-only constructor with a custom request timeout for offline fallback tests.
    pub fn new_for_test_with_timeout(base_url: impl Into<String>, timeout: Duration) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client: build_http_client(timeout),
            last_request_at: Arc::new(Mutex::new(None)),
            allow_insecure_local_for_tests: true,
        }
    }

    async fn enforce_rate_limit(&self) {
        let mut last = self.last_request_at.lock().await;
        if let Some(prev) = *last {
            let elapsed = prev.elapsed();
            if elapsed < MIN_REQUEST_INTERVAL {
                tokio::time::sleep(MIN_REQUEST_INTERVAL - elapsed).await;
            }
        }
        *last = Some(Instant::now());
    }

    pub async fn validate_download_url(&self, raw_url: &str) -> Result<Url, SubtitleFetchError> {
        let parsed = Url::parse(raw_url.trim())
            .map_err(|e| SubtitleFetchError::BlockedUrl(format!("Invalid download URL: {e}")))?;

        if self.allow_insecure_local_for_tests {
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err(SubtitleFetchError::BlockedUrl(format!(
                    "Disallowed scheme: {}",
                    parsed.scheme()
                )));
            }
            return Ok(parsed);
        }

        if parsed.scheme() != "https" {
            return Err(SubtitleFetchError::BlockedUrl(format!(
                "Download URL must use HTTPS, got: {}",
                parsed.scheme()
            )));
        }

        let host = parsed
            .host_str()
            .ok_or_else(|| SubtitleFetchError::BlockedUrl("Missing download host".to_string()))?;
        if !is_allowed_download_domain(host) {
            return Err(SubtitleFetchError::BlockedUrl(format!(
                "Disallowed subtitle download domain: {host}"
            )));
        }

        validate_external_research_url(raw_url)
            .await
            .map_err(|e| SubtitleFetchError::BlockedUrl(e.to_string()))?;

        Ok(parsed)
    }

    pub async fn search_subtitles(
        &self,
        req: &SubtitleFetchSearchRequest,
        vault: Option<&SecretVault>,
    ) -> Result<SubtitleFetchSearchResponse, SubtitleFetchError> {
        let (movie_hash, file_size) = match req.media_path.as_deref().map(str::trim) {
            Some(mp) if !mp.is_empty() => {
                let (h, s) = compute_opensubtitles_hash(Path::new(mp))?;
                (Some(h), Some(s))
            }
            _ => (None, None),
        };

        let Some(api_key) = resolve_api_key(req.api_key.as_deref(), vault) else {
            return Ok(SubtitleFetchSearchResponse {
                movie_hash,
                file_size,
                candidates: Vec::new(),
                api_key_configured: false,
                offline_fallback: false,
                message: Some(
                    "OpenSubtitles API key not configured. Add an API key in Settings or set OPENSUBTITLES_API_KEY."
                        .to_string(),
                ),
            });
        };

        let mut url = Url::parse(&format!("{}/subtitles", self.base_url)).map_err(|e| {
            SubtitleFetchError::InvalidInput(format!("Invalid API base URL: {e}"))
        })?;
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(ref h) = movie_hash {
                pairs.append_pair("moviehash", h);
            }
            if let Some(q) = req.query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                pairs.append_pair("query", q);
            }
            if let Some(lang) = req
                .language
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                pairs.append_pair("languages", lang);
            }
        }

        let api_key_header = HeaderValue::from_str(&api_key).map_err(|_| {
            SubtitleFetchError::InvalidInput("Invalid OpenSubtitles API key characters".to_string())
        })?;

        let mut attempts = 0u8;
        let response = loop {
            self.enforce_rate_limit().await;
            let res = self
                .client
                .get(url.clone())
                .header("Api-Key", api_key_header.clone())
                .header(ACCEPT, "application/json")
                .send()
                .await;

            match res {
                Ok(resp) if resp.status() == StatusCode::TOO_MANY_REQUESTS && attempts == 0 => {
                    attempts += 1;
                    let wait = parse_retry_after(resp.headers());
                    tokio::time::sleep(wait).await;
                    continue;
                }
                Ok(resp) => break resp,
                Err(err) => {
                    tracing::warn!("OpenSubtitles search network error: {err}");
                    return Ok(SubtitleFetchSearchResponse {
                        movie_hash,
                        file_size,
                        candidates: Vec::new(),
                        api_key_configured: true,
                        offline_fallback: true,
                        message: Some(format!(
                            "OpenSubtitles API unreachable (offline fallback): {err}"
                        )),
                    });
                }
            }
        };

        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            return Err(SubtitleFetchError::RateLimited);
        }
        if !response.status().is_success() {
            return Err(SubtitleFetchError::RequestFailed(format!(
                "OpenSubtitles search returned HTTP {}",
                response.status()
            )));
        }

        let payload: OsSearchResponse = response.json().await.map_err(|e| {
            SubtitleFetchError::RequestFailed(format!("Invalid search JSON response: {e}"))
        })?;

        let mut candidates = Vec::new();
        for item in payload.data {
            let attr = item.attributes;
            let base_title = attr
                .feature_details
                .as_ref()
                .and_then(|d| d.movie_name.as_deref().or(d.title.as_deref()))
                .or(attr.release.as_deref())
                .unwrap_or("Subtitle")
                .to_string();
            let lang = attr.language.unwrap_or_else(|| "und".to_string());
            let matched_by_hash = attr.moviehash_match.unwrap_or(false);
            let download_count = attr.download_count.unwrap_or(0);
            let fps = attr.fps;

            for file in attr.files {
                let Some(file_id) = file.file_id else {
                    continue;
                };
                let fname = file.file_name.unwrap_or_default();
                let format = fname
                    .rsplit_once('.')
                    .map(|(_, ext)| ext.to_ascii_lowercase())
                    .filter(|ext| !ext.is_empty())
                    .unwrap_or_else(|| "srt".to_string());
                let title = if !fname.trim().is_empty() {
                    fname
                } else {
                    base_title.clone()
                };
                candidates.push(SubtitleFetchCandidate {
                    file_id: file_id.to_string(),
                    title,
                    language: lang.clone(),
                    format,
                    matched_by_hash,
                    download_count,
                    fps,
                });
            }
        }

        Ok(SubtitleFetchSearchResponse {
            movie_hash,
            file_size,
            candidates,
            api_key_configured: true,
            offline_fallback: false,
            message: None,
        })
    }

    pub async fn download_subtitle_bytes(
        &self,
        file_id: &str,
        req_api_key: Option<&str>,
        vault: Option<&SecretVault>,
    ) -> Result<(Vec<u8>, String), SubtitleFetchError> {
        let numeric_id: u64 = file_id.trim().parse().map_err(|_| {
            SubtitleFetchError::InvalidInput(format!("Invalid subtitle file_id: {file_id}"))
        })?;

        let api_key = resolve_api_key(req_api_key, vault).ok_or_else(|| {
            SubtitleFetchError::InvalidInput(
                "OpenSubtitles API key not configured. Add an API key in Settings or set OPENSUBTITLES_API_KEY."
                    .to_string(),
            )
        })?;
        let api_key_header = HeaderValue::from_str(&api_key).map_err(|_| {
            SubtitleFetchError::InvalidInput("Invalid OpenSubtitles API key characters".to_string())
        })?;

        let endpoint = format!("{}/download", self.base_url);
        let body = OsDownloadRequest {
            file_id: numeric_id,
        };

        let mut attempts = 0u8;
        let meta_resp = loop {
            self.enforce_rate_limit().await;
            let res = self
                .client
                .post(&endpoint)
                .header("Api-Key", api_key_header.clone())
                .header(ACCEPT, "application/json")
                .header(CONTENT_TYPE, "application/json")
                .json(&body)
                .send()
                .await;

            match res {
                Ok(resp) if resp.status() == StatusCode::TOO_MANY_REQUESTS && attempts == 0 => {
                    attempts += 1;
                    let wait = parse_retry_after(resp.headers());
                    tokio::time::sleep(wait).await;
                    continue;
                }
                Ok(resp) => break resp,
                Err(err) => {
                    return Err(SubtitleFetchError::RequestFailed(format!(
                        "Download metadata request failed: {err}"
                    )));
                }
            }
        };

        if meta_resp.status() == StatusCode::TOO_MANY_REQUESTS {
            return Err(SubtitleFetchError::RateLimited);
        }
        if !meta_resp.status().is_success() {
            return Err(SubtitleFetchError::RequestFailed(format!(
                "OpenSubtitles download endpoint returned HTTP {}",
                meta_resp.status()
            )));
        }

        let dl_meta: OsDownloadResponse = meta_resp.json().await.map_err(|e| {
            SubtitleFetchError::RequestFailed(format!("Invalid download JSON response: {e}"))
        })?;

        let safe_url = self.validate_download_url(&dl_meta.link).await?;
        let suggested_name = dl_meta
            .file_name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| format!("subtitle_{numeric_id}.srt"));

        let mut file_resp = self.client.get(safe_url).send().await.map_err(|e| {
            SubtitleFetchError::RequestFailed(format!("Subtitle file download failed: {e}"))
        })?;

        if !file_resp.status().is_success() {
            return Err(SubtitleFetchError::RequestFailed(format!(
                "Subtitle file download returned HTTP {}",
                file_resp.status()
            )));
        }

        if let Some(len) = file_resp.content_length() {
            if len > MAX_SUBTITLE_DOWNLOAD_BYTES as u64 {
                return Err(SubtitleFetchError::RequestFailed(format!(
                    "Subtitle file exceeds maximum allowed size ({MAX_SUBTITLE_DOWNLOAD_BYTES} bytes)"
                )));
            }
        }

        let mut bytes = Vec::new();
        while let Some(chunk) = file_resp.chunk().await.map_err(|e| {
            SubtitleFetchError::RequestFailed(format!("Failed reading subtitle body: {e}"))
        })? {
            if bytes.len().saturating_add(chunk.len()) > MAX_SUBTITLE_DOWNLOAD_BYTES {
                return Err(SubtitleFetchError::RequestFailed(format!(
                    "Subtitle file exceeds maximum allowed size ({MAX_SUBTITLE_DOWNLOAD_BYTES} bytes)"
                )));
            }
            bytes.extend_from_slice(&chunk);
        }

        Ok((bytes, suggested_name))
    }
}
