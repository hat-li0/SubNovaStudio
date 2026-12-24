use crate::error::ApiError;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, Method, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use regex::Regex;
use std::sync::OnceLock;
use subnova_core::verify_session_token;
use tower_http::cors::{AllowOrigin, CorsLayer};

fn cors_origin_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    subnova_core::static_regex(
        &RE,
        r"^(?:https?://(localhost|127\.0\.0\.1|tauri\.localhost)(:\d+)?|tauri://localhost)$",
    )
}

pub fn build_cors_layer() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _| {
            origin
                .to_str()
                .map(|s| cors_origin_re().is_some_and(|re| re.is_match(s)))
                .unwrap_or(false)
        }))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::HeaderName::from_static("x-subnova-token"),
        ])
        .allow_credentials(true)
}

fn is_trusted_host(host_header: &str) -> bool {
    let trimmed = host_header.trim().to_ascii_lowercase();
    let host_only = if trimmed.starts_with('[') {
        trimmed
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        trimmed.split(':').next().unwrap_or("")
    };

    let is_loopback = matches!(host_only, "127.0.0.1" | "localhost" | "::1")
        || host_only.ends_with(".localhost");
    #[cfg(test)]
    let is_test_host = matches!(host_only, "testserver" | "test");
    #[cfg(not(test))]
    let is_test_host = false;
    is_loopback || is_test_host
}

pub async fn trusted_host_middleware(
    request: Request<Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    if let Some(host_val) = request.headers().get(header::HOST) {
        let Ok(host_str) = host_val.to_str() else {
            return Err(StatusCode::BAD_REQUEST);
        };
        if !is_trusted_host(host_str) {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    Ok(next.run(request).await)
}

pub fn extract_query_token(query: Option<&str>) -> Option<String> {
    let q = query?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "token" {
                let decoded = percent_encoding::percent_decode_str(v)
                    .decode_utf8_lossy()
                    .to_string();
                return Some(decoded);
            }
        }
    }
    None
}

pub async fn session_token_middleware(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let Some(expected) = state.config.session_token.as_deref() else {
        return next.run(request).await;
    };
    if request.method() == Method::OPTIONS {
        return next.run(request).await;
    }

    let path = request.uri().path();
    if path == "/api/health" || path == "/api/ready" {
        return next.run(request).await;
    }
    if !path.starts_with("/api/") && path != "/media/stream" {
        return next.run(request).await;
    }

    let header_token = request
        .headers()
        .get("X-SubNova-Token")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let query_token = extract_query_token(request.uri().query());

    let provided = header_token.or(query_token).unwrap_or_default();
    if !verify_session_token(expected, &provided) {
        return ApiError::unauthorized("Unauthorized local session token").into_response();
    }

    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cors_origin_regex_compiles() {
        assert!(cors_origin_re().is_some());
    }
}
