//! Redirects of user-supplied URLs.

/// Follows redirects (at most 10, as reqwest does by default) only to URLs that
/// pass [`auris_core::check_fetch_url`], so a user URL cannot bounce to a
/// blocked host. Set on every client that fetches such a URL.
pub fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("trop de redirections");
        }
        match auris_core::check_fetch_url(attempt.url().as_str()) {
            Ok(_) => attempt.follow(),
            Err(e) => attempt.error(e),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// Answers each request on a local port with `answer(path)`.
    fn serve(answer: fn(&str) -> String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for sock in listener.incoming() {
                let mut sock = sock.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let _ = sock.write_all(answer(&path).as_bytes());
            }
        });
        base
    }

    fn client() -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .redirect(redirect_policy())
            .build()
            .unwrap()
    }

    fn redirect(location: &str) -> String {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
    }

    #[test]
    fn a_redirect_to_a_metadata_host_is_refused() {
        let base = serve(|_| redirect("http://metadata.google.internal/computeMetadata/v1/"));
        let err = client().get(&base).send().unwrap_err();
        assert!(err.is_redirect(), "{err}");
    }

    #[test]
    fn a_redirect_to_an_allowed_host_is_followed() {
        let base = serve(|path| {
            if path == "/ok" {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into()
            } else {
                redirect("/ok")
            }
        });
        let body = client().get(&base).send().unwrap().text().unwrap();
        assert_eq!(body, "ok");
    }

    #[test]
    fn a_redirect_loop_stops() {
        let base = serve(|_| redirect("/again"));
        assert!(client().get(&base).send().unwrap_err().is_redirect());
    }
}
