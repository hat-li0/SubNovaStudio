use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

#[derive(Debug, Serialize)]
struct SimpleErrorBody {
    detail: String,
}

#[derive(Debug, Serialize)]
pub struct StructuredErrorDetail {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_filename: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize)]
struct StructuredErrorBody {
    detail: StructuredErrorDetail,
}

#[derive(Debug)]
pub enum ApiError {
    Simple {
        status: StatusCode,
        message: String,
    },
    Structured {
        status: StatusCode,
        detail: StructuredErrorDetail,
    },
}

impl ApiError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::BAD_REQUEST,
            message: msg.into(),
        }
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::UNAUTHORIZED,
            message: msg.into(),
        }
    }

    pub fn forbidden_detail(
        code: impl Into<String>,
        directory: Option<String>,
        suggested_filename: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Structured {
            status: StatusCode::FORBIDDEN,
            detail: StructuredErrorDetail {
                code: code.into(),
                directory,
                suggested_filename,
                message: message.into(),
            },
        }
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::NOT_FOUND,
            message: msg.into(),
        }
    }

    pub fn conflict_detail(
        code: impl Into<String>,
        directory: Option<String>,
        suggested_filename: Option<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Structured {
            status: StatusCode::CONFLICT,
            detail: StructuredErrorDetail {
                code: code.into(),
                directory,
                suggested_filename,
                message: message.into(),
            },
        }
    }

    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            message: msg.into(),
        }
    }

    pub fn unprocessable(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            message: msg.into(),
        }
    }

    pub fn cancelled(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::from_u16(499).unwrap_or(StatusCode::BAD_REQUEST),
            message: msg.into(),
        }
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: msg.into(),
        }
    }

    pub fn bad_gateway(msg: impl Into<String>) -> Self {
        Self::Simple {
            status: StatusCode::BAD_GATEWAY,
            message: msg.into(),
        }
    }
}

impl From<subnova_db::DbError> for ApiError {
    fn from(value: subnova_db::DbError) -> Self {
        tracing::error!("Database error: {value}");
        Self::internal("Internal database error")
    }
}

impl From<std::io::Error> for ApiError {
    fn from(value: std::io::Error) -> Self {
        tracing::error!("I/O error: {value}");
        Self::internal("Internal I/O error")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            Self::Simple { status, message } => {
                (status, Json(SimpleErrorBody { detail: message })).into_response()
            }
            Self::Structured { status, detail } => {
                (status, Json(StructuredErrorBody { detail })).into_response()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    async fn response_json(err: ApiError) -> (StatusCode, serde_json::Value) {
        let resp = err.into_response();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        (status, json)
    }

    #[tokio::test]
    async fn db_error_is_sanitized_to_500() {
        let err: ApiError =
            subnova_db::DbError::Join("secret internal path C:\\db\\foo".to_string()).into();
        let (status, body) = response_json(err).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, serde_json::json!({ "detail": "Internal database error" }));
    }

    #[tokio::test]
    async fn io_error_is_sanitized_to_500() {
        let err: ApiError = std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "secret path C:\\users\\private",
        )
        .into();
        let (status, body) = response_json(err).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, serde_json::json!({ "detail": "Internal I/O error" }));
    }

    #[tokio::test]
    async fn four_xx_errors_preserve_messages_and_structured_detail() {
        let (status, body) = response_json(ApiError::bad_request("Missing field")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body, serde_json::json!({ "detail": "Missing field" }));

        let (status, body) = response_json(ApiError::conflict_detail(
            "FILE_EXISTS",
            Some("/tmp/out".to_string()),
            Some("ep1.srt".to_string()),
            "Target file already exists",
        ))
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            serde_json::json!({
                "detail": {
                    "code": "FILE_EXISTS",
                    "directory": "/tmp/out",
                    "suggested_filename": "ep1.srt",
                    "message": "Target file already exists"
                }
            })
        );

        let (status, body) = response_json(ApiError::forbidden_detail(
            "PATH_DENIED",
            None,
            None,
            "Access denied",
        ))
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            body,
            serde_json::json!({
                "detail": {
                    "code": "PATH_DENIED",
                    "message": "Access denied"
                }
            })
        );
    }
}
