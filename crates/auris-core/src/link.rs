//! What of a link may be written in a log or an error message (#1039).

/// `link` without its private parts: user and password, query and fragment.
/// The query of a stream link can hold the listener's address or a signature,
/// and people paste their log in bug reports. Every link goes through here
/// before it is written; the scheme, the host and the path stay (of the path
/// of a googlevideo.com link, the first segment). Only for texts: such a link
/// cannot be opened again.
///
/// A `src://` address is a file path, where `?` and `#` are plain characters:
/// only a web link inside it is shortened.
pub fn public_link(link: &str) -> String {
    let start = if link.starts_with("src://") {
        let web = ["http://", "https://"].iter().filter_map(|s| link.find(s));
        match web.min() {
            Some(i) => i,
            None => return link.to_string(),
        }
    } else {
        0
    };
    let (before, link) = link.split_at(start);
    let link = link.split(['?', '#']).next().unwrap_or("");
    let Some((scheme, rest)) = link.split_once("://") else {
        return format!("{before}{link}");
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.rsplit('@').next().unwrap_or("");
    // A password holding `/`, `?` or `#` ends the authority too early: what
    // looks like a port is then the start of that password.
    let port = host.rsplit(']').next().and_then(|h| h.split_once(':'));
    if port.is_some_and(|(_, p)| !p.bytes().all(|b| b.is_ascii_digit())) {
        return format!("{before}{scheme}://…");
    }
    // The live and manifest links of YouTube hold the listener's address and
    // the signature in their path.
    if is_googlevideo(host)
        && let Some(end) = path.get(1..).and_then(|p| p.find('/'))
    {
        return format!("{before}{scheme}://{host}{}/…", &path[..=end]);
    }
    format!("{before}{scheme}://{host}{path}")
}

/// Whether `host` (with its port) is `googlevideo.com` or under it.
fn is_googlevideo(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or("").to_ascii_lowercase();
    name == "googlevideo.com" || name.ends_with(".googlevideo.com")
}

#[cfg(test)]
mod tests {
    use super::public_link;

    #[test]
    fn the_query_and_the_fragment_are_removed() {
        for (link, shown) in [
            ("http://h/a.mp3?ip=1&sig=S", "http://h/a.mp3"),
            ("https://h:8000/a#S", "https://h:8000/a"),
            ("https://h?sig=S", "https://h"),
            ("http://h/a?next=http://x/?sig=S", "http://h/a"),
            ("http://h/a b?sig=S S", "http://h/a b"),
            ("/a/b?sig=S", "/a/b"),
        ] {
            assert_eq!(public_link(link), shown);
        }
    }

    #[test]
    fn the_user_and_the_password_are_removed() {
        for (link, shown) in [
            ("http://bob:pw@h:80/a", "http://h:80/a"),
            ("http://bob:p@w@h/a", "http://h/a"),
            ("http://token@[::1]:80/a", "http://[::1]:80/a"),
            // the password is cut by its own special character
            ("http://bob:p?w@h/a", "http://…"),
            ("http://bob:p#w@h/a", "http://…"),
            ("http://bob:p/w@h/a", "http://…"),
        ] {
            assert_eq!(public_link(link), shown);
        }
    }

    #[test]
    fn the_path_of_a_youtube_stream_is_shortened() {
        for (link, shown) in [
            (
                "https://manifest.googlevideo.com/api/manifest/hls_playlist/expire/1/ip/198.51.100.7/sig/S/file/index.m3u8",
                "https://manifest.googlevideo.com/api/…",
            ),
            (
                "https://bob:pw@RR1.GoogleVideo.COM:443/videoplayback/ip/198.51.100.7?sig=S",
                "https://RR1.GoogleVideo.COM:443/videoplayback/…",
            ),
            ("https://googlevideo.com/a/b", "https://googlevideo.com/a/…"),
            (
                "src://web/https://m.googlevideo.com/api/ip/198.51.100.7",
                "src://web/https://m.googlevideo.com/api/…",
            ),
            // one segment: nothing private in it
            (
                "https://r1.googlevideo.com/videoplayback?ip=198.51.100.7",
                "https://r1.googlevideo.com/videoplayback",
            ),
            ("https://r1.googlevideo.com", "https://r1.googlevideo.com"),
            // other hosts keep their path
            (
                "https://notgooglevideo.com/a/b",
                "https://notgooglevideo.com/a/b",
            ),
            (
                "https://googlevideo.com.example.org/a/b",
                "https://googlevideo.com.example.org/a/b",
            ),
        ] {
            assert_eq!(public_link(link), shown);
        }
    }

    #[test]
    fn the_rest_is_kept() {
        for link in [
            "http://h:8000/live/@radio/a.mp3",
            "http://[2001:db8::1]/a",
            "src://nas/Where is my mind?/#1 hit.flac",
            "spotify:track:abc",
            "",
        ] {
            assert_eq!(public_link(link), link);
        }
    }

    #[test]
    fn a_web_link_inside_a_source_address_is_shortened() {
        assert_eq!(
            public_link("src://web/http://bob:pw@h/a?sig=S"),
            "src://web/http://h/a"
        );
        // the first link counts, whatever its scheme
        for (link, shown) in [
            (
                "src://web/https://cdn.example/a.mp3?sig=S&next=http://other.example/x",
                "src://web/https://cdn.example/a.mp3",
            ),
            (
                "src://web/http://cdn.example/a.mp3?sig=S&next=https://other.example/x",
                "src://web/http://cdn.example/a.mp3",
            ),
        ] {
            assert_eq!(public_link(link), shown);
        }
    }
}
