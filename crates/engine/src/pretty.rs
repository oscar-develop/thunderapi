//! JSON and XML laid out to be read. Both work on the text, not on a parsed value: numbers stay
//! as they were written, and `{{variables}}` may stand anywhere, also where JSON would not allow
//! them.

/// Indents JSON. `None` if the brackets don't match or a string isn't closed.
pub fn json(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len() * 2);
    let mut open: Vec<u8> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("  ");
        }
    };
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'"' => {
                let start = i;
                i += 1;
                loop {
                    match bytes.get(i)? {
                        b'\\' => i += 2,
                        b'"' => break,
                        _ => i += 1,
                    }
                }
                i += 1;
                out.push_str(text.get(start..i)?);
            }
            b'{' if text[i..].starts_with("{{") && text[i..].contains("}}") => {
                let end = i + text[i..].find("}}")? + 2;
                let inside = &text[i + 2..end - 2];
                // `{{` may also be an object right inside another by mistake: not a name.
                if inside.contains(['"', '\n', '{']) {
                    return None;
                }
                out.push_str(&text[i..end]);
                i = end;
            }
            b @ (b'{' | b'[') => {
                let close = if b == b'{' { b'}' } else { b']' };
                out.push(b as char);
                let rest = text[i + 1..].trim_start();
                if rest.as_bytes().first() == Some(&close) {
                    out.push(close as char);
                    i = text.len() - rest.len() + 1;
                } else {
                    open.push(close);
                    line(&mut out, open.len());
                    i += 1;
                }
            }
            b @ (b'}' | b']') => {
                if open.pop() != Some(b) {
                    return None;
                }
                line(&mut out, open.len());
                out.push(b as char);
                i += 1;
            }
            b',' => {
                out.push(',');
                line(&mut out, open.len());
                i += 1;
            }
            b':' => {
                out.push_str(": ");
                i += 1;
            }
            _ => {
                let len = text[i..]
                    .find(|c: char| c.is_whitespace() || ",:{}[]\"".contains(c))
                    .unwrap_or(text.len() - i)
                    .max(1);
                out.push_str(text.get(i..i + len)?);
                i += len;
            }
        }
    }
    open.is_empty().then_some(out)
}

/// Indents XML or HTML-like text. An element with only text stays on its line; mixed content is
/// left as it is. `None` if the tags don't match.
pub fn xml(text: &str) -> Option<String> {
    let mut pieces: Vec<&str> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let len = if let Some(after) = rest.strip_prefix("<!--") {
            after.find("-->")? + 7
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            after.find("]]>")? + 12
        } else if rest.starts_with('<') {
            tag_end(rest)?
        } else {
            rest.find('<').unwrap_or(rest.len())
        };
        pieces.push(&rest[..len]);
        rest = &rest[len..];
    }
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut i = 0;
    let line = |out: &mut String, depth: usize, piece: &str| {
        if !out.is_empty() {
            out.push('\n');
        }
        for _ in 0..depth {
            out.push_str("  ");
        }
        out.push_str(piece);
    };
    while i < pieces.len() {
        let piece = pieces[i];
        i += 1;
        if piece.trim().is_empty() {
            continue;
        }
        if piece.starts_with("</") {
            depth = depth.checked_sub(1)?;
            line(&mut out, depth, piece);
        } else if is_open(piece) {
            // `<a>text</a>` and `<a></a>` in one line.
            let (value, close) = match (pieces.get(i), pieces.get(i + 1)) {
                (Some(c), _) if c.starts_with("</") => ("", Some((c, 1))),
                (Some(t), Some(c)) if !is_markup(t) && c.starts_with("</") => {
                    (t.trim(), Some((c, 2)))
                }
                _ => ("", None),
            };
            match close {
                Some((close, used)) => {
                    line(&mut out, depth, piece);
                    out.push_str(value);
                    out.push_str(close);
                    i += used;
                }
                None => {
                    line(&mut out, depth, piece);
                    depth += 1;
                }
            }
        } else {
            line(&mut out, depth, piece.trim());
        }
    }
    (depth == 0).then_some(out)
}

fn is_markup(piece: &str) -> bool {
    piece.starts_with('<') && !piece.starts_with("<![CDATA[")
}

fn is_open(piece: &str) -> bool {
    piece.starts_with('<')
        && !piece.starts_with("<!")
        && !piece.starts_with("<?")
        && !piece.ends_with("/>")
}

/// Where a tag ends, with `>` allowed inside quoted attributes.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i + 1),
            (Some(q), c) if c == q => quote = None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_keeps_numbers_and_variables() {
        let text = r#"{"id":12345678901234567890123,"p":1.50,"n":{{n}},"e":{},"l":[1,{"a":"x, {y}"}],"s":"\"{{v}}\""}"#;
        assert_eq!(
            json(text).unwrap(),
            "{\n  \"id\": 12345678901234567890123,\n  \"p\": 1.50,\n  \"n\": {{n}},\n  \"e\": {},\n  \"l\": [\n    1,\n    {\n      \"a\": \"x, {y}\"\n    }\n  ],\n  \"s\": \"\\\"{{v}}\\\"\"\n}"
        );
        let again = json(text).unwrap();
        assert_eq!(json(&again).unwrap(), again);
        for bad in ["{", "[1}", "\"open", "{\"a\\"] {
            assert_eq!(json(bad), None, "{bad}");
        }
        assert_eq!(json("ñ").unwrap(), "ñ");
    }

    #[test]
    fn xml_is_indented() {
        let text =
            "<?xml version=\"1.0\"?><a x=\"1>0\"><b>t</b><c/><d></d><!-- n --><e><f>1</f></e></a>";
        assert_eq!(
            xml(text).unwrap(),
            "<?xml version=\"1.0\"?>\n<a x=\"1>0\">\n  <b>t</b>\n  <c/>\n  <d></d>\n  <!-- n -->\n  <e>\n    <f>1</f>\n  </e>\n</a>"
        );
        assert_eq!(xml("<a><b></a>"), None);
        assert_eq!(xml("</a>"), None);
    }
}
