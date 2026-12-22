//! Syntax highlighting for diffs, blame and the conflict editor.
//!
//! The grammars come from `two-face` (syntect's plus many more). Lines are classified into a
//! handful of token kinds and the colours come from the palette when painting, so a change of
//! theme needs no new work. It runs away from the UI thread and its result is cached by the
//! caller.

use std::ops::Range;
use std::sync::OnceLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// Longer lines are left plain: grammars get slow on minified files.
const MAX_LINE: usize = 2_000;
/// Files with more lines than this are not highlighted at all.
pub const MAX_LINES: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    Type,
    Function,
    Constant,
}

/// Token kinds of one line, by byte range; gaps are plain.
pub type LineSpans = Vec<(Range<usize>, Tok)>;

static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();

fn syntaxes() -> &'static SyntaxSet {
    SYNTAXES.get_or_init(two_face::syntax::extra_newlines)
}

/// Loads the grammars in the background, so the first diff doesn't wait for them.
pub fn warm_up() {
    let _ = std::thread::Builder::new()
        .name("syntaxes".into())
        .spawn(|| {
            let _ = syntaxes();
        });
}

fn syntax_for(path: &str) -> Option<&'static SyntaxReference> {
    let set = syntaxes();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let ext = name.rsplit_once('.').map_or(name, |(_, ext)| ext);
    set.find_syntax_by_extension(ext)
        .or_else(|| set.find_syntax_by_extension(name))
        .or_else(|| set.find_syntax_by_extension(&ext.to_lowercase()))
        .filter(|s| s.name != "Plain Text")
}

struct Classes {
    rules: Vec<(Scope, Tok)>,
}

impl Classes {
    fn new() -> Self {
        let rules = [
            ("comment", Tok::Comment),
            ("string", Tok::String),
            ("constant.numeric", Tok::Number),
            ("constant.character", Tok::String),
            ("constant.language", Tok::Constant),
            ("constant", Tok::Constant),
            ("entity.name.function", Tok::Function),
            ("support.function", Tok::Function),
            ("meta.function-call", Tok::Function),
            ("entity.name.type", Tok::Type),
            ("entity.name.class", Tok::Type),
            ("entity.name.struct", Tok::Type),
            ("entity.name.enum", Tok::Type),
            ("entity.name.tag", Tok::Keyword),
            ("entity.other.attribute-name", Tok::Type),
            ("support.type", Tok::Type),
            ("support.class", Tok::Type),
            ("storage.type", Tok::Keyword),
            ("storage.modifier", Tok::Keyword),
            ("keyword.operator", Tok::Plain),
            ("keyword", Tok::Keyword),
            ("markup.heading", Tok::Keyword),
            ("markup.raw", Tok::String),
        ]
        .into_iter()
        .filter_map(|(name, tok)| Some((Scope::new(name).ok()?, tok)))
        .collect();
        Self { rules }
    }

    /// The kind of the innermost scope that has one.
    fn classify(&self, stack: &ScopeStack) -> Tok {
        for scope in stack.as_slice().iter().rev() {
            if let Some((_, tok)) = self.rules.iter().find(|(s, _)| s.is_prefix_of(*scope)) {
                return *tok;
            }
        }
        Tok::Plain
    }
}

/// Highlights consecutive lines of one file (no newline at the end of each). `None` if there
/// is no grammar for it.
pub fn lines<'a>(path: &str, lines: impl IntoIterator<Item = &'a str>) -> Option<Vec<LineSpans>> {
    let syntax = syntax_for(path)?;
    let set = syntaxes();
    let classes = Classes::new();
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut out = Vec::new();
    let mut buffer = String::new();
    for line in lines {
        if line.len() > MAX_LINE {
            out.push(Vec::new());
            continue;
        }
        buffer.clear();
        buffer.push_str(line);
        buffer.push('\n');
        let Ok(ops) = state.parse_line(&buffer, set) else {
            // A grammar that fails once is not trusted for the rest of the file.
            out.push(Vec::new());
            state = ParseState::new(syntax);
            stack = ScopeStack::new();
            continue;
        };
        let mut spans: LineSpans = Vec::new();
        let mut at = 0;
        let mut push = |range: Range<usize>, tok: Tok| {
            let range = range.start.min(line.len())..range.end.min(line.len());
            if range.is_empty() || tok == Tok::Plain {
                return;
            }
            match spans.last_mut() {
                Some((last, kind)) if *kind == tok && last.end == range.start => {
                    last.end = range.end;
                }
                _ => spans.push((range, tok)),
            }
        };
        for (pos, op) in ops {
            if pos > at {
                push(at..pos, classes.classify(&stack));
                at = pos;
            }
            if stack.apply(&op).is_err() {
                stack = ScopeStack::new();
            }
        }
        push(at..line.len(), classes.classify(&stack));
        out.push(spans);
    }
    Some(out)
}

/// The pieces of a line of JSON with a colour, without a grammar: for bodies too big for one. A
/// line may be a piece cut from a longer one.
pub fn json_line(line: &str) -> Vec<(std::ops::Range<usize>, Tok)> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(bytes.len());
                while !line.is_char_boundary(i) {
                    i += 1;
                }
                let key = line[i..].trim_start().starts_with(':');
                out.push((start..i, if key { Tok::Type } else { Tok::String }));
            }
            b'-' | b'0'..=b'9' => {
                while i < bytes.len()
                    && matches!(bytes[i], b'-' | b'+' | b'.' | b'0'..=b'9' | b'e' | b'E')
                {
                    i += 1;
                }
                out.push((start..i, Tok::Number));
            }
            b if b.is_ascii_alphabetic() => {
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if matches!(&line[start..i], "true" | "false" | "null") {
                    out.push((start..i, Tok::Constant));
                }
            }
            _ => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_by_hand() {
        let line = r#"  "a\"b": [-1.5e3, true, "ñ"], x"#;
        let found: Vec<(&str, Tok)> = json_line(line)
            .into_iter()
            .map(|(r, tok)| (&line[r], tok))
            .collect();
        assert_eq!(
            found,
            [
                (r#""a\"b""#, Tok::Type),
                ("-1.5e3", Tok::Number),
                ("true", Tok::Constant),
                ("\"ñ\"", Tok::String),
            ]
        );
        // Cut in the middle of a text.
        assert_eq!(json_line("\"ab\\").len(), 1);
        assert_eq!(json_line("\"ab\\ñ").len(), 1);
    }

    #[test]
    fn rust_keywords_strings_and_comments() {
        let text = ["fn main() {", "    let s = \"hi\"; // done", "}"];
        let spans = lines("src/main.rs", text).unwrap();
        assert_eq!(spans.len(), 3);
        let kind_at = |line: usize, col: usize| {
            spans[line]
                .iter()
                .find(|(r, _)| r.contains(&col))
                .map_or(Tok::Plain, |(_, t)| *t)
        };
        assert_eq!(kind_at(0, 0), Tok::Keyword);
        assert_eq!(kind_at(1, 13), Tok::String);
        assert_eq!(kind_at(1, 22), Tok::Comment);
        assert!(lines("notes.unknown-extension", ["x"]).is_none());
        assert!(syntax_for("Cargo.toml").is_some() && syntax_for("app.tsx").is_some());
    }
}
