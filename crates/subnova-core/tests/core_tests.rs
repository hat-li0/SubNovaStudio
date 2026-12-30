use subnova_core::{
    build_muxed_video_filename, build_subtitle_filename, build_win32_filter,
    generate_session_token, is_allowed_ws_origin, is_internal_project_dir, load_desktop_prefs,
    resolve_unique_output_path, sanitize_upload_filename, save_desktop_prefs,
    validate_endpoint_url, validate_external_research_url, verify_session_token,
    DesktopPerformancePrefs, SecretVault,
};
use tempfile::TempDir;

#[test]
fn test_session_token_constant_time() {
    let tok = generate_session_token();
    assert!(!tok.is_empty());
    assert!(verify_session_token(&tok, &tok));
    assert!(!verify_session_token(&tok, "wrong-token"));
    assert!(!verify_session_token(&tok, ""));
}

#[test]
fn test_ssrf_endpoint_validation() {
    assert!(validate_endpoint_url("http://127.0.0.1:1234/v1").is_ok());
    assert!(validate_endpoint_url("https://api.openai.com/v1").is_ok());
    assert!(validate_endpoint_url("http://[::1]:8080/v1").is_ok());

    assert!(validate_endpoint_url("http://169.254.169.254/latest/meta-data").is_err());
    assert!(validate_endpoint_url("http://metadata.google.internal/computeMetadata").is_err());
    assert!(validate_endpoint_url("http://metadata.goog/").is_err());
    assert!(validate_endpoint_url("http://100.100.100.200/").is_err());
    assert!(validate_endpoint_url("http://0.0.0.0:8000").is_err());
    assert!(validate_endpoint_url("http://224.0.0.1:8000").is_err());
    assert!(validate_endpoint_url("http://169.254.10.20:8000").is_err());
    assert!(validate_endpoint_url("http://[fe80::1]:8000").is_err());
    assert!(validate_endpoint_url("http://[::ffff:169.254.169.254]/latest").is_err());
    assert!(validate_endpoint_url("file:///etc/passwd").is_err());
    assert!(validate_endpoint_url("ftp://example.com").is_err());
}

#[test]
fn test_ws_origin_validation() {
    assert!(is_allowed_ws_origin(None));
    assert!(is_allowed_ws_origin(Some("")));
    assert!(!is_allowed_ws_origin(Some("null")));
    assert!(is_allowed_ws_origin(Some("http://localhost:5173")));
    assert!(is_allowed_ws_origin(Some("http://127.0.0.1:8080")));
    assert!(is_allowed_ws_origin(Some("https://[::1]:8080")));
    assert!(!is_allowed_ws_origin(Some("https://evil.example.com")));
    assert!(!is_allowed_ws_origin(Some("ws://localhost:5173")));
}

#[test]
fn test_dpapi_vault_roundtrip_and_masking() {
    let dir = TempDir::new().expect("tempdir");
    let vault = SecretVault::new(dir.path().join("provider_keys.vault"));

    vault.set("openai", "sk-1234567890abcdef").expect("set");
    vault.set("gemini", "short").expect("set short");

    let fetched = vault.get("openai").expect("get").expect("present");
    assert_eq!(fetched, "sk-1234567890abcdef");

    let status = vault.get_masked_status().expect("masked");
    assert_eq!(status["openai"].masked, "sk-1••••cdef");
    assert!(status["openai"].configured);
    assert_eq!(status["gemini"].masked, "••••••••");

    vault.delete("openai").expect("delete");
    assert!(vault.get("openai").expect("get after del").is_none());
}

#[test]
fn test_win32_filter_preserves_embedded_nuls() {
    let buf = build_win32_filter(&[
        ("Subtitles", "*.srt;*.ass"),
        ("All Files", "*.*"),
    ]);
    let nul_count = buf.iter().filter(|&&c| c == 0).count();
    // 2 pairs * 2 NULs + 1 final NUL = 5 NULs
    assert_eq!(nul_count, 5);
    assert!(buf.ends_with(&[0, 0]));
}

#[test]
fn test_desktop_prefs_atomic_roundtrip() {
    let dir = TempDir::new().expect("tempdir");
    let prefs_path = dir.path().join("desktop_prefs.json");
    let prefs = DesktopPerformancePrefs {
        disable_webview_gpu: false,
        lower_backend_priority: true,
        active_webview_gpu_disabled: None,
        restart_required: false,
    };
    save_desktop_prefs(&prefs_path, &prefs).expect("save prefs");
    let loaded = load_desktop_prefs(&prefs_path);
    assert!(!loaded.disable_webview_gpu);
    assert!(loaded.lower_backend_priority);
}

#[test]
fn test_path_utils_naming_internal_guard_and_collision() {
    assert_eq!(
        build_subtitle_filename("Episode 01.ara.srt", "ass"),
        "Episode 01.ara.ass"
    );
    assert_eq!(
        build_muxed_video_filename("Movie [1080p].mkv", "mp4"),
        "Movie [1080p].ara.mp4"
    );
    assert_eq!(
        sanitize_upload_filename("../../evil\\path/video?.mp4"),
        "video_.mp4"
    );

    let dir = TempDir::new().expect("tempdir");
    let base_dir = dir.path().join("base");
    let data_dir = dir.path().join("data");
    let media_dir = data_dir.join("media");
    std::fs::create_dir_all(&media_dir).expect("mkdir");
    std::fs::create_dir_all(dir.path().join("external")).expect("mkdir ext");

    assert!(is_internal_project_dir(&media_dir, &base_dir, &data_dir, &media_dir));
    assert!(!is_internal_project_dir(
        &dir.path().join("external"),
        &base_dir,
        &data_dir,
        &media_dir
    ));

    let ext_dir = dir.path().join("external");
    let name = "الحلقة 01, الجزء الأول.ara.srt";
    std::fs::write(ext_dir.join(name), b"1").expect("write");
    let u1 = resolve_unique_output_path(&ext_dir, name, &[]);
    assert_eq!(
        u1.file_name().unwrap().to_string_lossy(),
        "الحلقة 01, الجزء الأول.ara (1).srt"
    );
    std::fs::write(&u1, b"2").expect("write");
    let u2 = resolve_unique_output_path(&ext_dir, name, &[]);
    assert_eq!(
        u2.file_name().unwrap().to_string_lossy(),
        "الحلقة 01, الجزء الأول.ara (2).srt"
    );
}

#[tokio::test]
async fn test_external_research_ssrf_blocks_private_and_loopback_while_local_llm_allowed() {
    // External research URLs must reject loopback, RFC1918, link-local, CGNAT, and metadata IPs.
    for blocked in [
        "http://127.0.0.1:8080/",
        "http://[::1]:8080/",
        "http://localhost:8080/",
        "http://10.0.0.1/api",
        "http://172.16.0.1/api",
        "http://192.168.1.1/api",
        "http://169.254.169.254/latest/meta-data",
        "http://100.64.0.1/api",
        "http://0.0.0.0:8000/",
        "http://224.0.0.1:8000/",
        "http://[fc00::1]/",
        "http://[fe80::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://[::ffff:192.168.1.1]/",
    ] {
        assert!(
            validate_external_research_url(blocked).await.is_err(),
            "Expected external research URL to be blocked: {blocked}"
        );
    }

    assert!(validate_external_research_url("https://1.1.1.1/").await.is_ok());

    // Local LLM endpoints must still permit explicit loopback addresses.
    for local_llm in [
        "http://127.0.0.1:11434",
        "http://127.0.0.1:1234/v1",
        "http://127.0.0.1:8080/v1",
        "http://127.0.0.1:8000/v1",
        "http://[::1]:8080/v1",
    ] {
        assert!(
            validate_endpoint_url(local_llm).is_ok(),
            "Expected local LLM endpoint to remain allowed: {local_llm}"
        );
    }
}

#[test]
fn qc_issue_category_gender_mismatch_serializes_as_snake_case() {
    let serialized = serde_json::to_string(&subnova_core::QcIssueCategory::GenderMismatch)
        .expect("serialize QcIssueCategory::GenderMismatch");
    assert_eq!(serialized, "\"gender_mismatch\"");
    let roundtrip: subnova_core::QcIssueCategory =
        serde_json::from_str(&serialized).expect("deserialize QcIssueCategory::GenderMismatch");
    assert_eq!(roundtrip, subnova_core::QcIssueCategory::GenderMismatch);
}
