use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{1}")]
    Http(StatusCode, &'static str),
    #[error("base de datos: {0}")]
    Db(#[from] sqlx::Error),
    #[error("interno: {0}")]
    Interno(String),
}

impl Error {
    pub fn conflicto(m: &'static str) -> Self {
        Self::Http(StatusCode::CONFLICT, m)
    }
    pub fn no_existe() -> Self {
        Self::Http(StatusCode::NOT_FOUND, "No existe")
    }
    pub fn invalido(m: &'static str) -> Self {
        Self::Http(StatusCode::BAD_REQUEST, m)
    }
    pub fn sin_permiso() -> Self {
        Self::Http(StatusCode::UNAUTHORIZED, "Sin permiso")
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (estado, mensaje) = match &self {
            Self::Http(e, m) => (*e, *m),
            otro => {
                tracing::error!("{otro}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Error interno")
            }
        };
        (estado, Json(json!({ "error": mensaje }))).into_response()
    }
}
