//! Engine.IO v3 polling payloads: several packets in one body.

/// Encodes an EIO3 polling payload: `len:packet` separated by \x1e.
/// EIO=3: packets are concatenated with a `len:` prefix (no separator).
pub(super) fn encode_payload(packets: &[String]) -> String {
    packets
        .iter()
        .map(|p| format!("{}:{}", p.chars().count(), p))
        .collect::<Vec<_>>()
        .join("")
}

/// EIO=3: payload = concatenation of `len:paquet` (also tolerates the \x1e separator).
pub(super) fn decode_payload(payload: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = payload.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\x1e' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] != ':' && chars[i] != '\x1e' {
            i += 1;
        }
        if i >= chars.len() || chars[i] == '\x1e' {
            // no prefix: raw packet (e.g. "2" on websocket)
            if start < i {
                out.push(chars[start..i].iter().collect());
            }
            continue;
        }
        let len: usize = chars[start..i]
            .iter()
            .collect::<String>()
            .parse()
            .unwrap_or(0);
        i += 1; // skip ':'
        let end = i.saturating_add(len).min(chars.len());
        out.push(chars[i..end].iter().collect());
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_roundtrip() {
        let packets = vec![
            "0{\"sid\":\"abc\"}".to_string(),
            "40".to_string(),
            "42[\"pushState\",{}]".to_string(),
        ];
        let enc = encode_payload(&packets);
        let dec = decode_payload(&enc);
        assert_eq!(dec, packets);
        // EIO=3 concatenation without separator
        assert!(!enc.contains('\x1e'));
    }

    #[test]
    fn a_length_beyond_the_payload_stops_at_its_end_1129() {
        assert_eq!(decode_payload("99:2"), vec!["2".to_string()]);
        let huge = format!("{}:2", usize::MAX);
        assert_eq!(decode_payload(&huge), vec!["2".to_string()]);
    }

    #[test]
    fn payload_sans_prefix() {
        assert_eq!(decode_payload("2"), vec!["2".to_string()]);
        assert_eq!(
            decode_payload("1:21:4"),
            vec!["2".to_string(), "4".to_string()]
        );
        assert_eq!(
            decode_payload("2\x1e4"),
            vec!["2".to_string(), "4".to_string()]
        );
    }
}
