use subnova_ai::cloud::{ClaudeAdapter, CloudOpenAIAdapter, GeminiAdapter};
use subnova_ai::gemma4_profile::append_vlm_frame_note;
use subnova_ai::local::LocalAIAdapter;
use subnova_core::{ProviderId, SubtitleCue, VisualFrameAttachment};
use subnova_media::frame_extract::{select_ambiguous_vlm_cue_ids, MAX_VLM_FRAMES_PER_BATCH};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[tokio::test]
async fn ollama_empty_images_is_byte_identical_to_chat() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": { "content": "[1] مرحباً" },
            "done_reason": "stop"
        })))
        .mount(&server)
        .await;

    let adapter = LocalAIAdapter::new(ProviderId::Ollama, Some(&server.uri()), None)
        .expect("adapter init");

    adapter
        .chat("gemma4:e4b", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, Some(64), Some(4096), 0, 1, false)
        .await
        .expect("chat ok");
    adapter
        .chat_with_images("gemma4:e4b", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, Some(64), Some(4096), 0, 1, false, &[])
        .await
        .expect("chat_with_images empty ok");

    let reqs = server.received_requests().await.expect("requests");
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].body, reqs[1].body);
}

#[tokio::test]
async fn openai_compat_empty_images_is_byte_identical_to_chat() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "[1] أهلاً" },
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    let adapter = LocalAIAdapter::new(ProviderId::Lmstudio, Some(&server.uri()), None)
        .expect("adapter init");

    adapter
        .chat("gemma4-12b", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, None, None, 0, 1, false)
        .await
        .expect("chat ok");
    adapter
        .chat_with_images("gemma4-12b", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, None, None, 0, 1, false, &[])
        .await
        .expect("chat_with_images empty ok");

    let reqs = server.received_requests().await.expect("requests");
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].body, reqs[1].body);
}

#[tokio::test]
async fn ollama_multimodal_payload_includes_images_array() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": { "content": "[1] انتظر!" },
            "done_reason": "stop"
        })))
        .mount(&server)
        .await;

    let adapter = LocalAIAdapter::new(ProviderId::Ollama, Some(&server.uri()), None)
        .expect("adapter init");
    let imgs = vec!["AAAA".to_string(), "BBBB".to_string()];

    adapter
        .chat_with_images("gemma4:e4b", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, None, None, 0, 1, false, &imgs)
        .await
        .expect("multimodal ollama ok");

    let reqs = server.received_requests().await.expect("requests");
    let body: serde_json::Value = serde_json::from_slice(&reqs[0].body).expect("json body");
    assert_eq!(body["messages"][1]["role"], "user");
    assert_eq!(body["messages"][1]["content"], "USER");
    assert_eq!(body["messages"][1]["images"], serde_json::json!(["AAAA", "BBBB"]));
}

#[tokio::test]
async fn cloud_adapters_emit_exact_multimodal_wire_formats() {
    let server = MockServer::start().await;
    let img = vec!["JPEGDATA".to_string()];

    // OpenAI-compatible cloud
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "choices": [{
                "message": { "content": "{\"translations\": []}" },
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    // Claude
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "content": [{ "text": "[]" }],
            "stop_reason": "end_turn"
        })))
        .mount(&server)
        .await;

    // Gemini
    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-2.5-flash:generateContent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "candidates": [{
                "content": { "parts": [{ "text": "[]" }] },
                "finishReason": "STOP"
            }]
        })))
        .mount(&server)
        .await;

    let openai = CloudOpenAIAdapter::new(
        ProviderId::Openai,
        Some(&format!("{}/v1", server.uri())),
        Some("sk-test".to_string()),
    )
    .expect("openai init");
    openai
        .chat_with_images("gpt-4o-mini", "SYS", "USER", 0.2, &img)
        .await
        .expect("openai ok");

    let claude = ClaudeAdapter::new(
        Some(&format!("{}/v1", server.uri())),
        Some("ant-test".to_string()),
    )
    .expect("claude init");
    claude
        .chat_with_images("claude-3-5-sonnet", "SYS", "USER", 0.2, &img)
        .await
        .expect("claude ok");

    let gemini = GeminiAdapter::new(
        Some(&format!("{}/v1beta", server.uri())),
        Some("gem-test".to_string()),
    )
    .expect("gemini init");
    gemini
        .chat_with_images("gemini-2.5-flash", "SYS", "USER", 0.2, &img)
        .await
        .expect("gemini ok");

    let reqs = server.received_requests().await.expect("requests");
    assert_eq!(reqs.len(), 3);

    let openai_body: serde_json::Value = serde_json::from_slice(&reqs[0].body).expect("openai json");
    assert_eq!(
        openai_body["messages"][1]["content"],
        serde_json::json!([
            { "type": "text", "text": "USER" },
            { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,JPEGDATA" } }
        ])
    );

    let claude_body: serde_json::Value = serde_json::from_slice(&reqs[1].body).expect("claude json");
    assert_eq!(
        claude_body["messages"][0]["content"],
        serde_json::json!([
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/jpeg",
                    "data": "JPEGDATA"
                }
            },
            { "type": "text", "text": "USER" }
        ])
    );

    let gemini_body: serde_json::Value = serde_json::from_slice(&reqs[2].body).expect("gemini json");
    assert_eq!(
        gemini_body["contents"][0]["parts"],
        serde_json::json!([
            { "text": "USER" },
            { "inlineData": { "mimeType": "image/jpeg", "data": "JPEGDATA" } }
        ])
    );
}

struct RejectImageThenSucceed;

impl Respond for RejectImageThenSucceed {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let has_image = body["messages"]
            .as_array()
            .and_then(|arr| arr.iter().find(|m| m["role"] == "user"))
            .is_some_and(|m| m["content"].is_array() || m.get("images").is_some());
        if has_image {
            ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": "model does not support image input / multimodal disabled"
            }))
        } else {
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{
                    "message": { "content": "[1] تمت الترجمة" },
                    "finish_reason": "stop"
                }],
                "message": { "content": "[1] تمت الترجمة" },
                "done_reason": "stop"
            }))
        }
    }
}

#[tokio::test]
async fn local_http_400_image_unsupported_falls_back_to_text_only() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(RejectImageThenSucceed)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .respond_with(RejectImageThenSucceed)
        .mount(&server)
        .await;

    let imgs = vec!["IMGBASE64".to_string()];

    // OpenAI-compatible fallback
    let lmstudio = LocalAIAdapter::new(ProviderId::Lmstudio, Some(&server.uri()), None)
        .expect("lmstudio init");
    let res = lmstudio
        .chat_with_images("llama3", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, None, None, 0, 1, false, &imgs)
        .await
        .expect("openai fallback ok");
    assert_eq!(res.content, "[1] تمت الترجمة");

    // Ollama fallback
    let ollama = LocalAIAdapter::new(ProviderId::Ollama, Some(&server.uri()), None)
        .expect("ollama init");
    let res2 = ollama
        .chat_with_images("llama3", Some("SYS"), "USER", 0.2, 1.1, 0.9, 0.05, 512, None, None, 0, 1, false, &imgs)
        .await
        .expect("ollama fallback ok");
    assert_eq!(res2.content, "[1] تمت الترجمة");

    let reqs = server.received_requests().await.expect("requests");
    assert_eq!(reqs.len(), 4);
}

#[test]
fn select_ambiguous_vlm_cue_ids_respects_threshold_and_cap() {
    let cues = vec![
        SubtitleCue {
            id: 1,
            text: "A very long dialogue line that exceeds the thirty-two character threshold easily.".to_string(),
            ..Default::default()
        },
        SubtitleCue { id: 2, text: "Run!".to_string(), ..Default::default() },
        SubtitleCue { id: 3, text: "Who is it?".to_string(), ..Default::default() },
        SubtitleCue { id: 4, text: "Now!".to_string(), ..Default::default() },
        SubtitleCue { id: 5, text: "Wait.".to_string(), ..Default::default() },
    ];
    let ids = select_ambiguous_vlm_cue_ids(&cues, 0, 99);
    assert_eq!(ids.len(), MAX_VLM_FRAMES_PER_BATCH);
    assert_eq!(ids, vec![2, 3, 4]);
}

#[test]
fn append_vlm_frame_note_is_noop_when_empty() {
    let prompt = "[Translate]\n[1] Wait.";
    assert_eq!(append_vlm_frame_note(prompt, &[]), prompt);

    let frames = vec![VisualFrameAttachment {
        cue_id: 42,
        timestamp_ms: 12_345,
        mime_type: "image/jpeg".to_string(),
        base64_jpeg: "AAAA".to_string(),
    }];
    let with_note = append_vlm_frame_note(prompt, &frames);
    assert!(with_note.starts_with(prompt));
    assert!(with_note.contains("[Visual Context]"));
    assert!(with_note.contains("cue 42"));
    assert!(with_note.contains("12345ms"));
}
