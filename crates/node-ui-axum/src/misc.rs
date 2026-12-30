use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use maud::Html;

#[derive(Clone, Debug)]
#[must_use]
pub struct Maud(pub Html);

impl IntoResponse for Maud {
    fn into_response(self) -> Response {
        (
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            )],
            self.0.into_string(),
        )
            .into_response()
    }
}
