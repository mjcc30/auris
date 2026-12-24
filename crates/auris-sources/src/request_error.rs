//! Text of a failed request.

use auris_core::public_link;

/// `GET <link>: <reason>`, without the private parts of the link (#1039).
/// The text of a `reqwest` error repeats the whole link, hence `without_url`.
pub fn get_error(url: &str, e: reqwest::Error) -> String {
    format!("GET {}: {}", public_link(url), e.without_url())
}

/// `GET <link>: HTTP <status>`, for an answer that is not the one expected.
pub fn status_error(url: &str, status: reqwest::StatusCode) -> String {
    format!("GET {}: HTTP {status}", public_link(url))
}
