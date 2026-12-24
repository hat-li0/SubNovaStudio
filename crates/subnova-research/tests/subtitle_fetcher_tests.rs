use std::fs;
use std::time::Duration;
use subnova_core::security::SecretVault;
use subnova_core::SubtitleFetchSearchRequest;
use subnova_research::subtitle_fetcher::{
    compute_opensubtitles_hash, OpenSubtitlesClient, SubtitleFetchError, HASH_CHUNK_BYTES,
};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn reference_hash(data: &[u8]) -> (String, u64) {
    let size = data.len() as u64;
    let mut hash = size;
    for &chunk in data[..HASH_CHUNK_BYTES].as_chunks::<8>().0 {
        let word = u64::from_le_bytes(chunk);
        hash = hash.wrapping_add(word);
    }
    let tail_start = data.len() - HASH_CHUNK_BYTES;
    for &chunk in data[tail_start..].as_chunks::<8>().0 {
        let word = u64::from_le_bytes(chunk);
        hash = hash.wrapping_add(word);
    }
    (format!("{hash:016x}"), size)
}

#[test]
fn compute_opensubtitles_hash_is_deterministic_and_matches_spec() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("sample.mkv");
    let mut data = vec![0u8; 200_000];
    for (idx, b) in data.iter_mut().enumerate() {
        *b = (idx.wrapping_mul(37).wrapping_add(11)) as u8;
    }
    fs::write(&file_path, &data).unwrap();

    let (expected_hash, expected_size) = reference_hash(&data);
    let (h1, s1) = compute_opensubtitles_hash(&file_path).unwrap();
    let (h2, s2) = compute_opensubtitles_hash(&file_path).unwrap();

    assert_eq!(h1, expected_hash);
    assert_eq!(s1, expected_size);
    assert_eq!(h1, h2);
    assert_eq!(s1, s2);
    assert_eq!(h1.len(), 16);
}

#[test]
fn compute_opensubtitles_hash_rejects_files_under_64kb() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("tiny.mkv");
    fs::write(&file_path, vec![1u8; HASH_CHUNK_BYTES - 1]).unwrap();

    let err = compute_opensubtitles_hash(&file_path).unwrap_err();
    assert!(matches!(err, SubtitleFetchError::InvalidInput(_)));
}

#[tokio::test]
async fn search_subtitles_without_api_key_returns_hash_and_graceful_response() {
    let dir = tempfile::tempdir().unwrap();
    let media_path = dir.path().join("episode.mkv");
    fs::write(&media_path, vec![7u8; HASH_CHUNK_BYTES * 2]).unwrap();
    let vault = SecretVault::new(dir.path().join("empty.vault"));

    let (expected_hash, expected_size) = compute_opensubtitles_hash(&media_path).unwrap();
    let client = OpenSubtitlesClient::new_for_test("http://127.0.0.1:9");
    let req = SubtitleFetchSearchRequest {
        media_path: Some(media_path.to_string_lossy().to_string()),
        query: Some("test".to_string()),
        language: Some("en".to_string()),
        api_key: None,
    };

    // Guard against OPENSUBTITLES_API_KEY being set in the test environment.
    if std::env::var_os("OPENSUBTITLES_API_KEY").is_some() {
        return;
    }

    let resp = client.search_subtitles(&req, Some(&vault)).await.unwrap();
    assert!(!resp.api_key_configured);
    assert!(!resp.offline_fallback);
    assert!(resp.candidates.is_empty());
    assert_eq!(resp.movie_hash.as_deref(), Some(expected_hash.as_str()));
    assert_eq!(resp.file_size, Some(expected_size));
    assert!(resp.message.is_some());
}

#[tokio::test]
async fn search_subtitles_hash_success_via_wiremock() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let media_path = dir.path().join("movie.mkv");
    fs::write(&media_path, vec![42u8; HASH_CHUNK_BYTES * 2]).unwrap();
    let (expected_hash, expected_size) = compute_opensubtitles_hash(&media_path).unwrap();

    Mock::given(method("GET"))
        .and(path("/subtitles"))
        .and(query_param("moviehash", expected_hash.as_str()))
        .and(query_param("languages", "en"))
        .and(header("Api-Key", "test-key-123"))
        .and(header("User-Agent", "SubNovaStudio/2.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "attributes": {
                    "language": "en",
                    "download_count": 420,
                    "fps": 23.976,
                    "moviehash_match": true,
                    "feature_details": { "movie_name": "Sample Movie" },
                    "files": [{
                        "file_id": 987654,
                        "file_name": "sample.movie.en.srt"
                    }]
                }
            }]
        })))
        .mount(&server)
        .await;

    let client = OpenSubtitlesClient::new_for_test(server.uri());
    let req = SubtitleFetchSearchRequest {
        media_path: Some(media_path.to_string_lossy().to_string()),
        query: None,
        language: Some("en".to_string()),
        api_key: Some("test-key-123".to_string()),
    };

    let resp = client.search_subtitles(&req, None).await.unwrap();
    assert!(resp.api_key_configured);
    assert!(!resp.offline_fallback);
    assert_eq!(resp.movie_hash.as_deref(), Some(expected_hash.as_str()));
    assert_eq!(resp.file_size, Some(expected_size));
    assert_eq!(resp.candidates.len(), 1);
    assert_eq!(resp.candidates[0].file_id, "987654");
    assert_eq!(resp.candidates[0].title, "sample.movie.en.srt");
    assert_eq!(resp.candidates[0].format, "srt");
    assert!(resp.candidates[0].matched_by_hash);
    assert_eq!(resp.candidates[0].download_count, 420);
}

#[tokio::test]
async fn search_subtitles_retries_on_429_rate_limit() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/subtitles"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "0")
                .set_body_string("rate limited"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/subtitles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{
                "attributes": {
                    "language": "en",
                    "download_count": 5,
                    "moviehash_match": false,
                    "files": [{
                        "file_id": 111,
                        "file_name": "retry.srt"
                    }]
                }
            }]
        })))
        .mount(&server)
        .await;

    let client = OpenSubtitlesClient::new_for_test(server.uri());
    let req = SubtitleFetchSearchRequest {
        media_path: None,
        query: Some("retry".to_string()),
        language: None,
        api_key: Some("test-key-429".to_string()),
    };

    let resp = client.search_subtitles(&req, None).await.unwrap();
    assert!(!resp.offline_fallback);
    assert_eq!(resp.candidates.len(), 1);
    assert_eq!(resp.candidates[0].file_id, "111");
}

#[tokio::test]
async fn search_subtitles_offline_fallback_on_timeout() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/subtitles"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(500))
                .set_body_json(serde_json::json!({ "data": [] })),
        )
        .mount(&server)
        .await;

    let client =
        OpenSubtitlesClient::new_for_test_with_timeout(server.uri(), Duration::from_millis(100));
    let req = SubtitleFetchSearchRequest {
        media_path: None,
        query: Some("timeout".to_string()),
        language: None,
        api_key: Some("test-key-timeout".to_string()),
    };

    let resp = client.search_subtitles(&req, None).await.unwrap();
    assert!(resp.api_key_configured);
    assert!(resp.offline_fallback);
    assert!(resp.candidates.is_empty());
    assert!(resp.message.is_some());
}

#[tokio::test]
async fn validate_download_url_blocks_ssrf_and_non_allowlisted_domains() {
    let prod_client = OpenSubtitlesClient::new();

    let loopback = prod_client
        .validate_download_url("http://127.0.0.1/evil.srt")
        .await;
    assert!(matches!(loopback, Err(SubtitleFetchError::BlockedUrl(_))));

    let evil_domain = prod_client
        .validate_download_url("https://evil.example.com/sub.srt")
        .await;
    assert!(matches!(
        evil_domain,
        Err(SubtitleFetchError::BlockedUrl(_))
    ));

    let insecure_allowed = prod_client
        .validate_download_url("http://dl.opensubtitles.org/sub.srt")
        .await;
    assert!(matches!(
        insecure_allowed,
        Err(SubtitleFetchError::BlockedUrl(_))
    ));
}

#[tokio::test]
async fn download_subtitle_valid_flow_via_wiremock() {
    let server = MockServer::start().await;
    let srt_body = "1\n00:00:01,000 --> 00:00:03,000\nHello from OpenSubtitles!\n";
    let file_link = format!("{}/files/downloaded.srt", server.uri());

    Mock::given(method("POST"))
        .and(path("/download"))
        .and(header("Api-Key", "test-key-dl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "link": file_link,
            "file_name": "downloaded.srt"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/files/downloaded.srt"))
        .respond_with(ResponseTemplate::new(200).set_body_string(srt_body))
        .mount(&server)
        .await;

    let client = OpenSubtitlesClient::new_for_test(server.uri());
    let (bytes, fname) = client
        .download_subtitle_bytes("555", Some("test-key-dl"), None)
        .await
        .unwrap();

    assert_eq!(fname, "downloaded.srt");
    assert_eq!(std::str::from_utf8(&bytes).unwrap(), srt_body);
}
