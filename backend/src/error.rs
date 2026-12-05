use axum::{http::StatusCode, response::{IntoResponse, Response}, Json};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("authentication required")]
    Unauthorized,
    #[error("{0}")]
    Forbidden(String),
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Invalid(String),
    #[error("too many requests")]
    TooMany,
    #[error("internal error")]
    Internal(#[from] anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

pub fn bad(msg: impl Into<String>) -> AppError { AppError::BadRequest(msg.into()) }
pub fn invalid(msg: impl Into<String>) -> AppError { AppError::Invalid(msg.into()) }
pub fn conflict(msg: impl Into<String>) -> AppError { AppError::Conflict(msg.into()) }
pub fn forbidden(msg: impl Into<String>) -> AppError { AppError::Forbidden(msg.into()) }

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::RowNotFound = e {
            return AppError::NotFound;
        }
        if let Some(db) = e.as_database_error() {
            let code = db.code().map(|c| c.to_string()).unwrap_or_default();
            let detail = db.constraint().map(|c| format!(" ({c})")).unwrap_or_default();
            return match code.as_str() {
                "23505" => AppError::Conflict(format!("A record with the same unique value already exists{detail}")),
                "23503" => AppError::Conflict(format!("The record is referenced by, or refers to, another record{detail}")),
                "23514" => AppError::Invalid(format!("A value is out of the allowed range{detail}")),
                "23502" => AppError::Invalid(format!("A required value is missing{}", db.message().split('"').nth(1).map(|c| format!(": {c}")).unwrap_or_default())),
                "22P02" | "22007" | "22008" | "22003" | "22001" | "22023" => AppError::Invalid("A value has an invalid format".into()),
                "42501" => AppError::Forbidden("You are not allowed to perform this operation".into()),
                "P0001" => AppError::Conflict(db.message().to_string()),
                _ => AppError::Internal(anyhow::anyhow!("database error {code}: {}", db.message())),
            };
        }
        AppError::Internal(anyhow::Error::new(e))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            AppError::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            AppError::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden"),
            AppError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            AppError::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            AppError::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
            AppError::TooMany => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            AppError::Internal(e) => {
                tracing::error!(error = ?e, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal")
            }
        };
        let message = match &self {
            AppError::Internal(_) => "Something went wrong. Please try again.".to_string(),
            other => other.to_string(),
        };
        (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
    }
}

impl From<validator::ValidationErrors> for AppError {
    fn from(e: validator::ValidationErrors) -> Self {
        let fields: Vec<String> = e.field_errors().keys().map(|k| k.to_string()).collect();
        AppError::Invalid(format!("Invalid fields: {}", fields.join(", ")))
    }
}
