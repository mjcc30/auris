//! Generic conversion of the JSON answers to the XML of the official schema
//! (<https://www.subsonic.org/pages/api.jsp>): scalars become attributes,
//! objects and arrays child elements, null is left out.

use serde_json::Value;

/// JSON key whose value is the text of its element (`genre`, `lyrics`, lines
/// of `structuredLyrics`): XML has no name for it.
const TEXT_KEY: &str = "value";

/// Elements whose scalars are child elements instead of attributes.
const SCALARS_AS_CHILDREN: [&str; 3] = ["artistInfo", "artistInfo2", "albumInfo"];

/// Order the schema requires between children of one element; the maps of
/// `serde_json` are sorted by name.
const CHILD_ORDER: [&str; 14] = [
    "shortcut",
    "index",
    "child",
    "artist",
    "album",
    "song",
    "notes",
    "biography",
    "musicBrainzId",
    "lastFmUrl",
    "smallImageUrl",
    "mediumImageUrl",
    "largeImageUrl",
    "similarArtist",
];

pub(super) fn document(root: &str, value: &Value) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    element(&mut out, root, value);
    out
}

fn element(out: &mut String, name: &str, value: &Value) {
    let fields = match value {
        Value::Null => return,
        Value::Array(items) => return items.iter().for_each(|v| element(out, name, v)),
        Value::Object(fields) => Some(fields),
        _ => None,
    };
    out.push('<');
    out.push_str(name);
    let mut children: Vec<(&str, &Value)> = Vec::new();
    for (key, v) in fields.into_iter().flatten() {
        let nested = v.is_object() || v.is_array() || SCALARS_AS_CHILDREN.contains(&name);
        if nested {
            children.push((key, v));
        } else if key != TEXT_KEY && !v.is_null() {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            scalar(out, v);
            out.push('"');
        }
    }
    out.push('>');
    match fields {
        Some(fields) => fields
            .get(TEXT_KEY)
            .into_iter()
            .for_each(|v| scalar(out, v)),
        None => scalar(out, value),
    }
    children.sort_by_key(|(key, _)| {
        CHILD_ORDER
            .iter()
            .position(|k| k == key)
            .unwrap_or(CHILD_ORDER.len())
    });
    for (key, v) in children {
        element(out, key, v);
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

fn scalar(out: &mut String, v: &Value) {
    match v {
        Value::String(s) => escape(out, s),
        Value::Null | Value::Array(_) | Value::Object(_) => {}
        number_or_bool => out.push_str(&number_or_bool.to_string()),
    }
}

/// Same rules in a text and in an attribute, where a raw line break or tab
/// would be read as a space.
fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            // forbidden in XML 1.0, even escaped; tags of real files have some
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn xml(name: &str, v: Value) -> String {
        let mut out = String::new();
        element(&mut out, name, &v);
        out
    }

    #[test]
    fn scalars_are_attributes_and_null_is_left_out() {
        assert_eq!(
            xml(
                "song",
                json!({ "id": "a", "isDir": false, "gain": -1.5, "year": 0, "genre": null })
            ),
            "<song gain=\"-1.5\" id=\"a\" isDir=\"false\" year=\"0\"></song>"
        );
        assert_eq!(xml("song", Value::Null), "");
    }

    #[test]
    fn objects_and_arrays_are_children() {
        assert_eq!(
            xml(
                "song",
                json!({
                    "id": 1,
                    "moods": ["calm", "a<b", null],
                    "genres": [{ "name": "Jazz" }, { "name": "Pop" }],
                    "replayGain": { "trackGain": 2 },
                    "works": [],
                })
            ),
            "<song id=\"1\"><genres name=\"Jazz\"></genres><genres name=\"Pop\"></genres>\
             <moods>calm</moods><moods>a&lt;b</moods>\
             <replayGain trackGain=\"2\"></replayGain></song>"
        );
    }

    #[test]
    fn value_is_the_text() {
        assert_eq!(
            xml("line", json!({ "start": 0, "value": "a & b" })),
            "<line start=\"0\">a &amp; b</line>"
        );
        assert_eq!(xml("lyrics", json!({ "value": null })), "<lyrics></lyrics>");
    }

    #[test]
    fn infos_have_text_children_in_the_order_of_the_schema() {
        let info = json!({
            "similarArtist": [{ "id": "a", "musicBrainzId": "m" }],
            "largeImageUrl": "l",
            "smallImageUrl": "s",
            "biography": "b",
            "musicBrainzId": null,
        });
        assert_eq!(
            xml("artistInfo2", info),
            "<artistInfo2><biography>b</biography><smallImageUrl>s</smallImageUrl>\
             <largeImageUrl>l</largeImageUrl>\
             <similarArtist id=\"a\" musicBrainzId=\"m\"></similarArtist></artistInfo2>"
        );
    }

    #[test]
    fn search_results_follow_the_order_of_the_schema() {
        let one = json!([{ "id": 1 }]);
        assert_eq!(
            xml(
                "searchResult3",
                json!({ "song": one, "album": one, "artist": one })
            ),
            "<searchResult3><artist id=\"1\"></artist><album id=\"1\"></album>\
             <song id=\"1\"></song></searchResult3>"
        );
    }

    #[test]
    fn text_is_escaped_and_forbidden_characters_dropped() {
        let mut out = String::new();
        escape(
            &mut out,
            "\0\u{1}\u{8}\t\n\u{b}\u{c}\r\u{e}\u{1f} <>&\"'\u{7f}é\u{fffd}\u{fffe}\u{ffff}😀",
        );
        assert_eq!(out, "&#9;&#10;&#13; &lt;&gt;&amp;&quot;'\u{7f}é\u{fffd}😀");
    }
}
