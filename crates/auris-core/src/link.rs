//! What of a link may be written in a log or an error message (#1039).

/// `link` without its private parts: user and password, query and fragment.
/// The query of a stream link can hold the listener's address or a signature,
/// and people paste their log in bug reports. Every link goes through here
/// before it is written; the scheme, the host and the path stay.
///
/// A `src://` address is a file path, where `?` and `#` are plain characters:
/// only a web link inside it is shortened.
pub fn public_link(link: &str) -> String {
    let start = if link.starts_with("src://") {
        match link.find("http://").or_else(|| link.find("https://")) {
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
    format!("{before}{scheme}://{host}{path}")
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
    }
}
