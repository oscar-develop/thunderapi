//! Writes YAML exactly as Bruno does.
//!
//! Bruno writes with the `yaml` npm package (2.9) and the options `lineWidth: 0, indent: 2,
//! minContentWidth: 0, defaultStringType: 'PLAIN'`, then adds a blank line before some top-level
//! blocks. This module follows the same rules (which strings go plain, quoted or as a literal
//! block, the chomping indicators, the escapes of double quotes), so a file saved by ThunderAPI
//! has no differences with the one Bruno would save, and Git shows only what really changed.
//! The tests compare the output with files written by that package.

use super::{Map, Value};

/// Top-level keys with a blank line before them, as Bruno writes them.
const BLOCK_KEYS: &[&str] = &[
    "info",
    "http",
    "graphql",
    "grpc",
    "websocket",
    "routes",
    "runtime",
    "settings",
    "examples",
    "docs",
    "items",
    "request",
];

/// Spaces per level.
const STEP: usize = 2;
/// Double-quoted strings shorter than this keep their `\n` escapes on one line.
const MIN_MULTILINE: usize = 40;

/// The document as `YAML.stringify` writes it.
pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    match value {
        Value::Map(map) if !map.is_empty() => write_map(&mut out, map, 0, false),
        Value::Seq(items) if !items.is_empty() => write_seq(&mut out, items, 0, false),
        other => {
            out.push_str(&scalar(other, 0));
            out.push('\n');
        }
    }
    out
}

/// The document as Bruno saves it: with a blank line before the main blocks.
pub fn bruno(value: &Value) -> String {
    let text = to_string(value);
    let mut result: Vec<&str> = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 && !line.starts_with(' ') && !line.starts_with('\t') {
            let key = line.split(':').next().unwrap_or_default();
            if BLOCK_KEYS.contains(&key)
                && result.last().is_some_and(|last| !last.trim().is_empty())
            {
                result.push("");
            }
        }
        result.push(line);
    }
    result.join("\n")
}

fn pad(out: &mut String, indent: usize) {
    out.extend(std::iter::repeat_n(' ', indent));
}

fn write_map(out: &mut String, map: &Map, indent: usize, first_inline: bool) {
    for (i, (key, value)) in map.iter().enumerate() {
        if i > 0 || !first_inline {
            pad(out, indent);
        }
        out.push_str(&key_string(key));
        out.push(':');
        match value {
            Value::Map(m) if !m.is_empty() => {
                out.push('\n');
                write_map(out, m, indent + STEP, false);
            }
            Value::Seq(s) if !s.is_empty() => {
                out.push('\n');
                write_seq(out, s, indent + STEP, false);
            }
            other => {
                out.push(' ');
                out.push_str(&scalar(other, indent + STEP));
                out.push('\n');
            }
        }
    }
}

fn write_seq(out: &mut String, items: &[Value], indent: usize, first_inline: bool) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 || !first_inline {
            pad(out, indent);
        }
        out.push_str("- ");
        match item {
            Value::Map(m) if !m.is_empty() => write_map(out, m, indent + STEP, true),
            Value::Seq(s) if !s.is_empty() => write_seq(out, s, indent + STEP, true),
            other => {
                out.push_str(&scalar(other, indent + STEP));
                out.push('\n');
            }
        }
    }
}

/// A value on the line of its key or dash. `indent` is the one its continuation lines take.
fn scalar(value: &Value, indent: usize) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(text) => text.clone(),
        Value::Str(s) => string(s, indent),
        Value::Seq(_) => "[]".into(),
        Value::Map(_) => "{}".into(),
    }
}

fn key_string(key: &str) -> String {
    if has_control(key) || key.contains('\n') || !plain_allowed(key) || looks_typed(key) {
        quoted(key, 0, true)
    } else {
        key.to_owned()
    }
}

fn string(value: &str, indent: usize) -> String {
    if has_control(value) {
        return double_quoted(value, indent, false);
    }
    if !plain_allowed(value) {
        return if value.contains('\n') {
            block(value, indent)
        } else {
            quoted(value, indent, false)
        };
    }
    if value.contains('\n') {
        return block(value, indent);
    }
    if looks_typed(value) {
        return quoted(value, indent, false);
    }
    value.to_owned()
}

/// Characters that force double quotes: C0 controls but tab and newline, DEL and C1.
fn has_control(s: &str) -> bool {
    s.chars().any(|c| {
        let n = c as u32;
        (n <= 0x08) || (0x0b..=0x1f).contains(&n) || (0x7f..=0x9f).contains(&n)
    })
}

/// The `yaml` package's test for a plain scalar:
/// `/^[\n\t ,[\]{}#&*!|>'"%@`]|^[?-]$|^[?-][ \t]|[\n:][ \t]|[ \t]\n|[\n\t ]#|[\n\t :]$/`.
fn plain_allowed(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    let Some(&first) = chars.first() else {
        return true;
    };
    if "\n\t ,[]{}#&*!|>'\"%@`".contains(first) {
        return false;
    }
    if (first == '?' || first == '-')
        && (chars.len() == 1 || chars.get(1).is_some_and(|c| *c == ' ' || *c == '\t'))
    {
        return false;
    }
    for pair in chars.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if (a == '\n' || a == ':') && (b == ' ' || b == '\t') {
            return false;
        }
        if (a == ' ' || a == '\t') && b == '\n' {
            return false;
        }
        if (a == '\n' || a == '\t' || a == ' ') && b == '#' {
            return false;
        }
    }
    let last = chars[chars.len() - 1];
    !matches!(last, '\n' | '\t' | ' ' | ':')
}

/// A plain scalar that would be read back as null, a boolean or a number (YAML 1.2 core schema).
fn looks_typed(s: &str) -> bool {
    matches!(s, "" | "~" | "null" | "Null" | "NULL")
        || matches!(s, "true" | "True" | "TRUE" | "false" | "False" | "FALSE")
        || is_oct(s)
        || is_int(s)
        || is_hex(s)
        || matches!(
            s,
            ".inf"
                | ".Inf"
                | ".INF"
                | "+.inf"
                | "+.Inf"
                | "+.INF"
                | "-.inf"
                | "-.Inf"
                | "-.INF"
                | ".nan"
                | ".NaN"
                | ".NAN"
        )
        || is_float(s)
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn strip_sign(s: &str) -> &str {
    s.strip_prefix(['-', '+']).unwrap_or(s)
}

fn is_int(s: &str) -> bool {
    digits(strip_sign(s))
}

fn is_oct(s: &str) -> bool {
    s.strip_prefix("0o")
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| (b'0'..=b'7').contains(&b)))
}

fn is_hex(s: &str) -> bool {
    s.strip_prefix("0x")
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?`, where without an exponent the dot is
/// required.
fn is_float(s: &str) -> bool {
    let body = strip_sign(s);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let mantissa_ok = match mantissa.split_once('.') {
        Some(("", frac)) => digits(frac),
        Some((int, frac)) => digits(int) && (frac.is_empty() || digits(frac)),
        None => exponent.is_some() && digits(mantissa),
    };
    match exponent {
        Some(e) => mantissa_ok && digits(strip_sign(e)),
        None => mantissa_ok && mantissa.contains('.'),
    }
}

/// Double quotes unless the text has `"` and no `'`.
fn quoted(value: &str, indent: usize, implicit_key: bool) -> String {
    let has_double = value.contains('"');
    let has_single = value.contains('\'');
    if has_double && !has_single {
        single_quoted(value, indent, implicit_key)
    } else {
        double_quoted(value, indent, implicit_key)
    }
}

fn single_quoted(value: &str, indent: usize, implicit_key: bool) -> String {
    let spaced_newline = value.contains(" \n")
        || value.contains("\t\n")
        || value.contains("\n ")
        || value.contains("\n\t");
    if (implicit_key && value.contains('\n')) || spaced_newline {
        return double_quoted(value, indent, implicit_key);
    }
    let escaped = value.replace('\'', "''");
    let mut out = String::from("'");
    out.push_str(&newline_runs(
        &escaped,
        &format!("\n{}", " ".repeat(indent)),
    ));
    out.push('\'');
    out
}

/// After each run of newlines, adds `after`.
fn newline_runs(text: &str, after: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\n' && chars.peek() != Some(&'\n') {
            out.push_str(after);
        }
    }
    out
}

/// `JSON.stringify` of a string.
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The `yaml` package's double-quoted string: JSON with YAML's short escapes, and long strings
/// with newlines written over several lines.
fn double_quoted(value: &str, indent: usize, implicit_key: bool) -> String {
    let json: Vec<char> = json_string(value).chars().collect();
    let pad = " ".repeat(indent);
    let mut out = String::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let at = |k: usize| json.get(k).copied();
    let slice = |a: usize, b: usize| json[a..b.min(json.len())].iter().collect::<String>();
    while i < json.len() {
        let mut ch = json[i];
        if ch == ' ' && at(i + 1) == Some('\\') && at(i + 2) == Some('n') {
            // A space before a newline is escaped so that folding doesn't eat it.
            out.push_str(&slice(start, i));
            out.push_str("\\ ");
            i += 1;
            start = i;
            ch = '\\';
        }
        if ch == '\\' {
            match at(i + 1) {
                Some('u') => {
                    out.push_str(&slice(start, i));
                    let code = slice(i + 2, i + 6);
                    match code.as_str() {
                        "0000" => out.push_str("\\0"),
                        "0007" => out.push_str("\\a"),
                        "000b" => out.push_str("\\v"),
                        "001b" => out.push_str("\\e"),
                        "0085" => out.push_str("\\N"),
                        "00a0" => out.push_str("\\_"),
                        "2028" => out.push_str("\\L"),
                        "2029" => out.push_str("\\P"),
                        _ if code.starts_with("00") => {
                            out.push_str("\\x");
                            out.push_str(&code[2..]);
                        }
                        _ => out.push_str(&slice(i, i + 6)),
                    }
                    i += 5;
                    start = i + 1;
                }
                Some('n') => {
                    if implicit_key || at(i + 2) == Some('"') || json.len() < MIN_MULTILINE {
                        i += 1;
                    } else {
                        // The first line break is eaten when read: it is written twice.
                        out.push_str(&slice(start, i));
                        out.push_str("\n\n");
                        while at(i + 2) == Some('\\')
                            && at(i + 3) == Some('n')
                            && at(i + 4) != Some('"')
                        {
                            out.push('\n');
                            i += 2;
                        }
                        out.push_str(&pad);
                        if at(i + 2) == Some(' ') {
                            out.push('\\');
                        }
                        i += 1;
                        start = i + 1;
                    }
                }
                _ => i += 1,
            }
        }
        i += 1;
    }
    if start > 0 {
        out.push_str(&slice(start, json.len()));
        out
    } else {
        json.iter().collect()
    }
}

/// A literal block (`|`), with the chomping and indentation indicators of the `yaml` package.
fn block(value: &str, indent: usize) -> String {
    // A block can't end in spaces after a line break, and only spaces read better quoted.
    let trailing_blank = value.rfind('\n').is_some_and(|nl| {
        nl + 1 < value.len() && value[nl + 1..].chars().all(|c| c == ' ' || c == '\t')
    });
    if trailing_blank || value.chars().all(char::is_whitespace) {
        return quoted(value, indent, false);
    }
    let pad = " ".repeat(indent);
    let chars: Vec<char> = value.chars().collect();
    // Chomping from the whitespace at the end.
    let mut end_start = chars.len();
    while end_start > 0 && matches!(chars[end_start - 1], '\n' | '\t' | ' ') {
        end_start -= 1;
    }
    let mut end: String = chars[end_start..].iter().collect();
    let chomp = match end.find('\n') {
        None => "-",
        Some(pos) if end_start == 0 || pos != end.len() - 1 => "+",
        Some(_) => "",
    };
    let mut body: String = chars[..end_start].iter().collect();
    if !end.is_empty() {
        if end.ends_with('\n') {
            end.pop();
        }
        end = end_newlines(&end, &pad);
    }
    // Indentation indicator when the text starts with spaces.
    let mut starts_with_space = false;
    let mut start_end = 0usize;
    let mut start_nl: Option<usize> = None;
    let body_chars: Vec<char> = body.chars().collect();
    while start_end < body_chars.len() {
        match body_chars[start_end] {
            ' ' => starts_with_space = true,
            '\n' => start_nl = Some(start_end),
            _ => break,
        }
        start_end += 1;
    }
    let cut = start_nl.map_or(0, |nl| nl + 1);
    let mut start: String = body_chars[..cut].iter().collect();
    if !start.is_empty() {
        body = body_chars[cut..].iter().collect();
        start = newline_runs(&start, &pad);
    }
    let header = format!("|{}{chomp}", if starts_with_space { "2" } else { "" });
    let body = newline_runs(&body, &pad);
    format!("{header}\n{pad}{start}{body}{end}")
}

/// `end.replace(/\n+(?!\n|$)/g, '$&' + indent)`: newline runs not at the end take the indent.
fn end_newlines(end: &str, pad: &str) -> String {
    let chars: Vec<char> = end.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\n' {
            let run_start = i;
            while i < chars.len() && chars[i] == '\n' {
                i += 1;
            }
            out.extend(&chars[run_start..i]);
            if i < chars.len() {
                out.push_str(pad);
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emit(json: &str) -> String {
        to_string(&Value::from_json(&serde_json::from_str(json).unwrap()))
    }

    #[test]
    fn plain_and_quoted() {
        assert_eq!(emit(r#"{"a":"x y"}"#), "a: x y\n");
        assert_eq!(emit(r#"{"a":"1"}"#), "a: \"1\"\n");
        assert_eq!(emit(r#"{"a":"{{url}}"}"#), "a: \"{{url}}\"\n");
        assert_eq!(emit(r#"{"a":"\"q\""}"#), "a: '\"q\"'\n");
    }

    #[test]
    fn floats() {
        for (s, typed) in [
            ("1.5", true),
            (".5", true),
            ("1.", true),
            ("1e3", true),
            ("1_000", false),
            ("1.2.3", false),
            ("e3", false),
        ] {
            assert_eq!(is_float(s), typed, "{s}");
        }
    }

    #[test]
    fn bruno_adds_blank_lines_before_blocks() {
        let v = Value::from_json(
            &serde_json::json!({"info": {"name": "x"}, "http": {"method": "GET"}}),
        );
        assert_eq!(bruno(&v), "info:\n  name: x\n\nhttp:\n  method: GET\n");
    }
}
