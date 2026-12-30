//! Helpers used by the HTTP handlers: encoding, content-types, HTML escaping,
//! download naming, blocking IO off the async workers and outgoing GETs.

use auris_core::{AudioFormat, Codec};

use crate::{ApiError, ApiResult, AppState};

/// Minimal percent-encoding for query parameters.
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Content-Type of an image, guessed from magic bytes then the extension.
pub fn content_type_for_image(name: &str, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    if bytes.starts_with(b"GIF8") {
        return "image/gif";
    }
    if bytes.starts_with(b"BM") {
        return "image/bmp";
    }
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

/// "Clean" ZIP file name for the Content-Disposition header.
pub fn zip_download_name(raw: &str) -> String {
    let ascii: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " -_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ascii = ascii.trim_matches('_').to_string();
    let name = if ascii.is_empty() {
        "export".to_string()
    } else {
        ascii
    };
    format!("{name}.zip")
}

pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn audio_content_type(uri: &str) -> &'static str {
    let after_dot = uri.rsplit('.').next().unwrap_or("");
    let ext = after_dot
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" => "audio/mp4",
        "ogg" => "audio/ogg",
        "opus" => "audio/ogg",
        "aif" | "aiff" => "audio/aiff",
        "dsf" | "dff" => "audio/dsd",
        _ => "application/octet-stream",
    }
}

/// `trackType` of the Volumio v1 API: as a real Volumio does with the file
/// extension, it names the codec (#855); « pcm » when it is unknown.
pub(crate) fn volumio_track_type(format: AudioFormat) -> &'static str {
    match format {
        AudioFormat::Dsd { .. } => "dsd",
        AudioFormat::CodecOnly { codec }
        | AudioFormat::Pcm {
            codec: Some(codec), ..
        } if codec != Codec::Other => codec.name(),
        _ => "pcm",
    }
}

/// Strips ANSI escape sequences (`ESC [ ... m`) from a log text.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // skip until the final letter of the CSI sequence
            for c2 in chars.by_ref() {
                if c2.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Runs a blocking IO operation (disk/network listing of sources,
/// embedded cover probe...) on tokio's blocking thread pool
/// instead of an async worker: the web UI stays responsive while browsing
/// folders, even on a slow SMB source.
pub(crate) async fn offload_io<T, F>(f: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> auris_core::Result<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map_err(ApiError::from),
        Err(e) => Err(ApiError(auris_core::AurisError::other(format!(
            "tâche d'IO interrompue: {e}"
        )))),
    }
}

/// Blocking HTTP GET (6 s max) via the injected fetcher, or reqwest by default.
/// Returns the body of a 2xx answer, else the status (`None`: no answer).
pub(crate) fn http_get(s: &AppState, url: &str) -> Result<String, Option<u16>> {
    let answer = match &s.ext_http {
        Some(f) => f(url),
        None => fetch(url),
    };
    if let Err(Some(status @ (429 | 500..))) = answer {
        // a query may hold a key or a token: it stays out of the log
        let address = url.split('?').next().unwrap_or_default();
        tracing::warn!("GET {address} answered {status}");
    }
    answer
}

fn fetch(url: &str) -> Result<String, Option<u16>> {
    let url = url.to_string();
    let get = move || {
        let response = reqwest::blocking::Client::builder()
            .user_agent(concat!("Auris/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(6))
            .build()
            .and_then(|client| client.get(&url).send())
            .map_err(|_| None)?;
        let status = response.status();
        if !status.is_success() {
            return Err(Some(status.as_u16()));
        }
        response.text().map_err(|_| None)
    };
    std::thread::spawn(get).join().unwrap_or(Err(None))
}

/// Async `http_get` for who only needs a body (does not block the executor).
pub(crate) async fn http_get_async(s: &AppState, url: &str) -> Option<String> {
    let s = s.clone();
    let url = url.to_string();
    tokio::task::spawn_blocking(move || http_get(&s, &url))
        .await
        .ok()
        .and_then(Result::ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urlencode_garde_les_caracteres_surs() {
        assert_eq!(urlencode("abc-DEF_123.~"), "abc-DEF_123.~");
    }

    #[test]
    fn urlencode_encode_le_reste_en_pourcent_majuscules() {
        assert_eq!(urlencode("a b+c&="), "a%20b%2Bc%26%3D");
        assert_eq!(urlencode("é"), "%C3%A9");
    }

    #[test]
    fn content_type_for_image_detecte_les_octets_magiques() {
        assert_eq!(
            content_type_for_image("x.bin", &[0xFF, 0xD8, 0xFF, 0x00]),
            "image/jpeg"
        );
        assert_eq!(
            content_type_for_image("x.bin", &[0x89, b'P', b'N', b'G', 0, 0]),
            "image/png"
        );
        let mut webp = b"RIFF1234WEBP".to_vec();
        webp.resize(12, 0);
        assert_eq!(content_type_for_image("x.bin", &webp), "image/webp");
    }

    #[test]
    fn content_type_for_image_retombe_sur_l_extension() {
        assert_eq!(content_type_for_image("cover.PNG", &[0, 1, 2]), "image/png");
        assert_eq!(content_type_for_image("cover.webp", &[]), "image/webp");
        assert_eq!(content_type_for_image("cover.jpg", &[]), "image/jpeg");
        assert_eq!(content_type_for_image("sans_extension", &[]), "image/jpeg");
    }

    #[test]
    fn zip_download_name_nettoie_les_caracteres() {
        assert_eq!(
            zip_download_name("Artiste - Titre: live?"),
            "Artiste - Titre_ live.zip"
        );
        assert_eq!(zip_download_name("___"), "export.zip");
        assert_eq!(zip_download_name("déjà là"), "d_j_ l.zip");
    }

    #[test]
    fn html_escape_echappe_les_cinq_caracteres() {
        assert_eq!(
            html_escape("<a href=\"x\">&</a>"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;"
        );
    }

    #[test]
    fn audio_content_type_selon_extension() {
        assert_eq!(audio_content_type("file:///music/t.flac"), "audio/flac");
        assert_eq!(
            audio_content_type("http://radio/live.mp3?ts=1"),
            "audio/mpeg"
        );
        assert_eq!(audio_content_type("a.OPUS#frag"), "audio/ogg");
        assert_eq!(audio_content_type("x.dsf"), "audio/dsd");
        assert_eq!(audio_content_type("x.bin"), "application/octet-stream");
    }

    #[test]
    fn a_refused_get_tells_its_status_847() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let statuses = ["200 OK", "429 Too Many Requests"];
            for (mut sock, status) in listener.incoming().flatten().zip(statuses) {
                let mut request = [0; 4096];
                let n = sock.read(&mut request).unwrap_or(0);
                // lrclib refuses sooner a client that does not name itself
                let named = String::from_utf8_lossy(&request[..n]).contains("user-agent: Auris/");
                let status = if named { status } else { "400 Unnamed" };
                let _ = write!(
                    sock,
                    "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                );
            }
        });
        assert_eq!(fetch(&url), Ok("ok".into()));
        assert_eq!(fetch(&url), Err(Some(429)));
        // port 1: nothing listens
        assert_eq!(fetch("http://127.0.0.1:1/x"), Err(None));
    }

    #[test]
    fn an_unknown_codec_keeps_pcm_as_track_type_855() {
        let codec = Codec::Other;
        assert_eq!(volumio_track_type(AudioFormat::CodecOnly { codec }), "pcm");
    }

    #[test]
    fn strip_ansi_retire_les_sequences_csi() {
        assert_eq!(strip_ansi("\x1b[31mrouge\x1b[0m"), "rouge");
        assert_eq!(strip_ansi("pas de code"), "pas de code");
    }
}
