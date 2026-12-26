//! Answers of the methods and their OpenSubsonic envelope, written in the
//! format the client asked for (#79, #1086).

use std::collections::HashMap;

use auris_core::AurisError;
use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use super::{SUBSONIC_VERSION, util::param, xml};

/// What a method answers, whatever the format.
pub(super) enum Reply {
    /// Object merged into the envelope.
    Ok(Value),
    Failed {
        status: StatusCode,
        code: u32,
        message: String,
    },
    /// Sent as it is: a file, a picture.
    Binary(Response),
}

pub(super) fn ok(payload: Value) -> Reply {
    Reply::Ok(payload)
}

/// Failure in HTTP 200, the convention of the protocol. Codes: 0 generic,
/// 10 missing parameter, 40 credentials, 50 not allowed, 70 not found.
pub(super) fn fail(code: u32, message: &str) -> Reply {
    Reply::Failed {
        status: StatusCode::OK,
        code,
        message: message.to_string(),
    }
}

pub(super) fn missing(parameter: &str) -> Reply {
    fail(10, &format!("Required parameter is missing: {parameter}"))
}

/// The library refused a write. Its message is not in English: it goes to the
/// log, and the client only learns whether the disk is full.
pub(super) fn not_saved(e: &AurisError) -> Reply {
    tracing::warn!("subsonic: write refused: {e}");
    match e {
        AurisError::DiskFull(_) => fail(0, "Not saved: the disk of the server is almost full"),
        _ => fail(0, "Not saved: see the log of the server"),
    }
}

/// For a change that can also be refused by the library.
impl From<AurisError> for Box<Reply> {
    fn from(e: AurisError) -> Self {
        Box::new(not_saved(&e))
    }
}

/// `f`: XML when absent, as the protocol says.
pub(super) enum Format {
    Xml,
    Json,
    /// With its callback, safe to write in a script.
    Jsonp(String),
}

impl Format {
    /// The error is ready to send.
    pub(super) fn requested(params: &HashMap<String, String>) -> Result<Self, Box<Response>> {
        let (error, format) = match param(params, "f") {
            None | Some("xml") => return Ok(Self::Xml),
            Some("json") => return Ok(Self::Json),
            Some("jsonp") => match param(params, "callback") {
                None => (missing("callback"), Self::Json),
                Some(name) if is_identifier(name) => return Ok(Self::Jsonp(name.to_string())),
                Some(_) => (fail(0, "Invalid callback"), Self::Json),
            },
            Some(other) => (fail(0, &format!("Unknown format: {other}")), Self::Xml),
        };
        Err(Box::new(error.render(&format)))
    }
}

/// The callback is written into a script: nothing but a plain name.
fn is_identifier(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

impl Reply {
    pub(super) fn render(self, format: &Format) -> Response {
        let (status, result, payload) = match self {
            Self::Binary(response) => return response,
            Self::Ok(payload) => (StatusCode::OK, "ok", payload),
            Self::Failed {
                status,
                code,
                message,
            } => (
                status,
                "failed",
                json!({ "error": { "code": code, "message": message } }),
            ),
        };
        let mut envelope = json!({
            "status": result,
            "version": SUBSONIC_VERSION,
            "type": "auris",
            "serverVersion": env!("CARGO_PKG_VERSION"),
            "openSubsonic": true,
        });
        if let (Value::Object(envelope), Value::Object(payload)) = (&mut envelope, payload) {
            envelope.extend(payload);
        }
        const ROOT: &str = "subsonic-response";
        match format {
            Format::Xml => {
                envelope["xmlns"] = json!("http://subsonic.org/restapi");
                let content_type = [(header::CONTENT_TYPE, "application/xml; charset=utf-8")];
                (status, content_type, xml::document(ROOT, &envelope)).into_response()
            }
            Format::Json => (status, Json(Value::from_iter([(ROOT, envelope)]))).into_response(),
            Format::Jsonp(callback) => {
                // both are line breaks in the scripts of older web views
                let json = Value::from_iter([(ROOT, envelope)])
                    .to_string()
                    .replace('\u{2028}', "\\u2028")
                    .replace('\u{2029}', "\\u2029");
                let content_type = [(
                    header::CONTENT_TYPE,
                    "application/javascript; charset=utf-8",
                )];
                (status, content_type, format!("{callback}({json});")).into_response()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn body(reply: Reply, format: &Format) -> String {
        let body = reply.render(format).into_body();
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn a_script_holds_no_raw_line_separator() {
        let reply = ok(json!({ "title": "a\u{2028}b\u{2029}c" }));
        let script = body(reply, &Format::Jsonp("cb".into())).await;
        assert!(script.contains(r#""a\u2028b\u2029c""#), "{script}");
    }

    #[tokio::test]
    async fn a_refused_write_says_why_without_the_inner_message() {
        for (e, message) in [
            (
                AurisError::DiskFull("disque".into()),
                "Not saved: the disk of the server is almost full",
            ),
            (
                AurisError::Storage("disque".into()),
                "Not saved: see the log of the server",
            ),
        ] {
            let answer: Value =
                serde_json::from_str(&body(not_saved(&e), &Format::Json).await).unwrap();
            let error = &answer["subsonic-response"]["error"];
            assert_eq!(*error, json!({ "code": 0, "message": message }));
        }
    }
}
