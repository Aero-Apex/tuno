use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// An error whose message is safe to show the user, with an HTTP status. Anything else becomes a plain 500.
#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub message: String,
}

pub type Res<T> = Result<T, AppError>;

impl AppError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        AppError { status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), message: message.into() }
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, message)
    }
    pub fn unauthorized() -> Self {
        Self::new(401, "Please log in")
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

/// Database and I/O failures are logged and shown as a generic message, like the Node server did.
macro_rules! internal_from {
    ($($t:ty),*) => {$(
        impl From<$t> for AppError {
            fn from(err: $t) -> Self {
                tracing::error!("{err}");
                AppError::new(500, "Something went wrong on the server")
            }
        }
    )*};
}
internal_from!(rusqlite::Error, std::io::Error, serde_json::Error, reqwest::Error);

/// Validates a list of numeric ids from a request body.
pub fn id_list(value: Option<&serde_json::Value>) -> Res<Vec<i64>> {
    let bad = || AppError::bad_request("trackIds must be a list of track ids");
    let arr = value.and_then(|v| v.as_array()).ok_or_else(bad)?;
    arr.iter().map(|v| v.as_i64().filter(|_| v.is_i64() || v.is_u64()).ok_or_else(bad)).collect()
}
