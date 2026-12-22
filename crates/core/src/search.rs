//! What every search of the interface has in common: it makes no difference between capital and
//! small letters, or between letters with and without accents.

use std::ops::Range;

/// Small letters and the ones that only differ from them in an accent or another mark.
const MARKED: [(char, &str); 19] = [
    ('a', "àáâãäåāăą"),
    ('c', "çćĉċč"),
    ('d', "ď"),
    ('e', "èéêëēĕėęě"),
    ('g', "ĝğġģ"),
    ('h', "ĥ"),
    ('i', "ìíîïĩīĭį"),
    ('j', "ĵ"),
    ('k', "ķ"),
    ('l', "ĺļľ"),
    ('n', "ñńņň"),
    ('o', "òóôõöōŏő"),
    ('r', "ŕŗř"),
    ('s', "śŝşšș"),
    ('t', "ţťț"),
    ('u', "ùúûüũūŭůűų"),
    ('w', "ŵ"),
    ('y', "ýÿŷ"),
    ('z', "źżž"),
];

/// The text as it is compared: `Logística` is `logistica`. Both what is searched and where it is
/// searched have to go through here.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        // An accent of its own, after its letter: how macOS writes file names.
        if ('\u{300}'..='\u{36f}').contains(&c) && out.ends_with(|c: char| c.is_ascii_alphabetic())
        {
            continue;
        }
        let plain = MARKED.iter().find(|(_, marked)| marked.contains(c));
        out.push(if c.is_ascii() {
            c
        } else {
            plain.map_or(c, |(plain, _)| *plain)
        });
    }
    out
}

/// The byte ranges of `text` where `query` appears, without capitals or accents counting, up to
/// `limit`. They don't overlap.
pub fn find_all(text: &str, query: &str, limit: usize) -> Vec<Range<usize>> {
    let query = fold(query);
    if query.is_empty() {
        return Vec::new();
    }
    if text.is_ascii() {
        // Without a copy of the text: it may be a big one.
        let (bytes, query) = (text.as_bytes(), query.as_bytes());
        let mut out = Vec::new();
        let mut i = 0;
        while i + query.len() <= bytes.len() && out.len() < limit {
            if bytes[i..i + query.len()].eq_ignore_ascii_case(query) {
                out.push(i..i + query.len());
                i += query.len();
            } else {
                i += 1;
            }
        }
        return out;
    }
    // Where each byte of the folded text comes from.
    let mut folded = String::with_capacity(text.len());
    let mut from: Vec<usize> = Vec::with_capacity(text.len());
    let mut buffer = [0u8; 4];
    for (at, c) in text.char_indices() {
        let plain = fold(c.encode_utf8(&mut buffer));
        from.extend(std::iter::repeat_n(at, plain.len()));
        folded.push_str(&plain);
    }
    from.push(text.len());
    folded
        .match_indices(&query)
        .take(limit)
        .map(|(start, found)| {
            let last = from[start + found.len() - 1];
            let end = text[last..].chars().next().map_or(0, char::len_utf8);
            from[start]..last + end
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_where_it_is() {
        let text = "Añadió ANADIO, añil";
        let found: Vec<&str> = find_all(text, "anadio", 9)
            .into_iter()
            .map(|r| &text[r])
            .collect();
        assert_eq!(found, ["Añadió", "ANADIO"]);
        assert_eq!(find_all("aAaA", "aa", 9), [0..2, 2..4]);
        assert_eq!(find_all("aAaA", "aa", 1).len(), 1);
        assert!(find_all("x", "", 9).is_empty());
    }

    #[test]
    fn capitals_and_accents_make_no_difference() {
        assert_eq!(fold("Logística"), "logistica");
        assert_eq!(fold("LOGI\u{301}STICA"), "logistica");
        assert_eq!(fold("Añadió ÇA, Über l'Àvia"), "anadio ca, uber l'avia");
        assert_eq!(fold("col·lecció €"), "col·leccio €");
        // Other alphabets only lose the capitals.
        assert_eq!(fold("Йод ガ"), "йод ガ");
    }
}
