//! Public-safe HTTP error mapping. Upstream messages may contain URLs or account details.

use axum::{
    Json,
    response::{IntoResponse, Response},
};
use http::StatusCode;
use suyori_contracts::connectrpc::{ConnectError, ErrorCode};

pub(crate) type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Failure {
    Unauthorized,
    Forbidden,
    BadRequest,
    NotFound,
    Upstream,
    Unsupported,
    Busy,
    Deadline,
    Gone,
}

impl From<ConnectError> for Failure {
    fn from(error: ConnectError) -> Self {
        match error.code {
            ErrorCode::Unauthenticated => Self::Unauthorized,
            ErrorCode::PermissionDenied => Self::Forbidden,
            ErrorCode::InvalidArgument => Self::BadRequest,
            ErrorCode::NotFound => Self::NotFound,
            ErrorCode::FailedPrecondition | ErrorCode::Unimplemented => Self::Unsupported,
            ErrorCode::ResourceExhausted => Self::Busy,
            ErrorCode::DeadlineExceeded => Self::Deadline,
            _ => Self::Upstream,
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::BadRequest => StatusCode::BAD_REQUEST,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Upstream => StatusCode::BAD_GATEWAY,
            Self::Unsupported => StatusCode::PRECONDITION_FAILED,
            Self::Busy => StatusCode::TOO_MANY_REQUESTS,
            Self::Deadline => StatusCode::GATEWAY_TIMEOUT,
            Self::Gone => StatusCode::GONE,
        };
        (
            status,
            Json(serde_json::json!({"status":status.as_u16(), "title":status.canonical_reason()})),
        )
            .into_response()
    }
}
