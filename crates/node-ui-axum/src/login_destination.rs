use axum::http::HeaderValue;
use serde::Deserialize;

/// A root-relative login destination, retaining its accepted bytes verbatim.
///
/// Validation deliberately does not decode escapes or normalize paths/queries.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct LoginDestination {
    /// Validated text suitable for a Location header.
    text: String,
}

impl TryFrom<String> for LoginDestination {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if !text.starts_with('/')
            || text.starts_with("//")
            || text.contains('\\')
            || text.chars().any(char::is_control)
            || HeaderValue::from_str(&text).is_err()
        {
            return Err("login destination must be a safe root-relative path");
        }
        Ok(Self { text })
    }
}

impl LoginDestination {
    /// Borrow the unchanged destination text.
    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }
}
