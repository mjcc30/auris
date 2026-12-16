//! Caseless, accent-insensitive folding for search (#629).

/// Search key of a string: lowercase, diacritics removed, so that
/// "beyonce" matches its accented spelling. Folds both precomposed (NFC) and decomposed
/// (NFD) input. Applied at query time only: nothing folded is stored.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // char by char: 'İ' lowercases to "i" + U+0307, which is then dropped
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {} // combining marks of decomposed input
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            _ => out.push(base_letter(c)),
        }
    }
    out
}

// shortcut: Latin-1 and Latin Extended-A only (Vietnamese and accented Greek or
// Cyrillic keep their accents); switch to `unicode-normalization` if needed.
fn base_letter(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ð' | 'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ſ' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search_semantic::{query_terms, score_field, tokenize};

    fn all_chars() -> impl Iterator<Item = char> {
        (0..=u32::from(char::MAX)).filter_map(char::from_u32)
    }

    #[test]
    fn fold_ignores_case_and_accents() {
        assert_eq!(fold("Beyoncé"), "beyonce");
        assert_eq!(fold("BEYONCÉ"), fold("beyonce"));
        assert_eq!(fold("Beyonce\u{301}"), "beyonce"); // NFD, as in macOS tags
        assert_eq!(fold("Işık İstanbul"), "isik istanbul");
        assert_eq!(fold("Sigur Rós, Mötley Crüe"), "sigur ros, motley crue");
        assert_eq!(fold("Cœur Æther Straße"), "coeur aether strasse");
        assert_eq!(fold("Łódź Đorđe Øystein"), "lodz dorde oystein");
        assert_eq!(fold("Кино 東京 が"), "кино 東京 が");
    }

    #[test]
    fn property_fold_is_idempotent_for_every_char() {
        for c in all_chars() {
            let once = fold(&c.to_string());
            assert_eq!(fold(&once), once, "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn property_latin_letters_fold_to_ascii_in_both_cases() {
        // Latin-1 and Latin Extended-A letters, minus those with no ASCII spelling.
        for c in ('\u{c0}'..='\u{17f}').filter(|c| c.is_alphabetic()) {
            if "Þþĸŉ Ŋŋĳ Ĳ".contains(c) {
                continue;
            }
            let s = c.to_string();
            assert!(fold(&s).is_ascii(), "{c} -> {}", fold(&s));
            assert_eq!(fold(&s.to_uppercase()), fold(&s), "{c}");
        }
    }

    #[test]
    fn property_tokenize_is_fold_invariant() {
        for c in all_chars() {
            let s = format!("ab{c}cd");
            assert_eq!(tokenize(&s), tokenize(&fold(&s)), "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn tokenize_and_query_terms_are_folded() {
        assert_eq!(tokenize("Beyoncé — Bjo\u{308}rk"), ["beyonce", "bjork"]);
        assert_eq!(query_terms("BEYONCÉ"), query_terms("beyonce"));
        assert!(tokenize("Très où").is_empty()); // accented stopwords still dropped
    }

    #[test]
    fn mood_expansion_works_with_or_without_accents() {
        for (accented, plain) in [("détente", "detente"), ("métal", "metal"), ("Noël", "noel")] {
            assert_eq!(query_terms(accented), query_terms(plain));
            assert!(query_terms(plain).len() > 1, "{plain} must expand");
        }
    }

    #[test]
    fn short_accented_name_is_found() {
        // too short for the fuzzy match: only folding can find it
        assert!(score_field(&query_terms("isik"), "Işık", 2.0) > 0.0);
    }
}
