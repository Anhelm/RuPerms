//! A small TOML-subset reader for RuPerms config files.
//!
//! Supports exactly what our files use: comments, bare `[section]` and
//! `[section.sub]` headers, dotted bare keys inside sections, and values of
//! the following kinds:
//!
//! * basic strings `"…"` and literal strings `'…'`
//! * integers (i64, optional `+`/`-`)
//! * booleans `true` / `false`
//! * arrays of any of the above (`[ "a", 'b', 3 ]`, possibly multi-line)
//!
//! Anything else is refused with a line number, so an admin typo is visible
//! instead of silently ignored.

use std::collections::BTreeMap;

/// A parsed TOML document: `section path -> (key -> raw value)`.
///
/// Values keep their lexical kind so callers can distinguish `"true"` (a
/// string) from `true` (a boolean).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    /// Values keyed by `section.key` (empty section for the top level).
    entries: BTreeMap<String, Raw>,
}

/// One raw value with its lexical kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    Str(String),
    Int(i64),
    Bool(bool),
    Array(Vec<Raw>),
}

impl Raw {
    /// The value as a display string (strings without their quotes).
    pub fn display(&self) -> String {
        match self {
            Raw::Str(s) => s.clone(),
            Raw::Int(i) => i.to_string(),
            Raw::Bool(b) => b.to_string(),
            Raw::Array(items) => items.iter().map(|i| i.display()).collect::<Vec<_>>().join(", "),
        }
    }

    /// The value as a string, or `None` for other kinds.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Raw::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The value as an integer, or `None` for other kinds.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Raw::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The value as a boolean, or `None` for other kinds.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Raw::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The value as a string array (non-string members become their display
    /// form), or `None` when the value is not an array.
    pub fn as_str_list(&self) -> Option<Vec<String>> {
        match self {
            Raw::Array(items) => Some(items.iter().map(|i| i.display()).collect()),
            _ => None,
        }
    }
}

impl Document {
    /// The raw value at `section.key` (section may be empty).
    pub fn get(&self, section: &str, key: &str) -> Option<&Raw> {
        let path = if section.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{}", section, key)
        };
        self.entries.get(&path)
    }

    /// The string at `section.key`.
    pub fn str(&self, section: &str, key: &str) -> Option<&str> {
        self.get(section, key).and_then(|raw| raw.as_str())
    }

    /// The integer at `section.key`.
    pub fn int(&self, section: &str, key: &str) -> Option<i64> {
        self.get(section, key).and_then(|raw| raw.as_int())
    }

    /// The boolean at `section.key`.
    pub fn bool(&self, section: &str, key: &str) -> Option<bool> {
        self.get(section, key).and_then(|raw| raw.as_bool())
    }

    /// The string list at `section.key`.
    pub fn str_list(&self, section: &str, key: &str) -> Option<Vec<String>> {
        self.get(section, key).and_then(|raw| raw.as_str_list())
    }

    /// The names of the tables directly inside `section` (dotted paths
    /// include their own prefix, e.g. `groups.vip` inside `groups`).
    pub fn tables(&self, section: &str) -> Vec<String> {
        let prefix = if section.is_empty() {
            String::new()
        } else {
            format!("{}.", section)
        };
        let mut names: Vec<String> = Vec::new();
        for key in self.entries.keys() {
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() || rest.contains('.') {
            // A deeper table counts as its nearest ancestor section.
            let first = rest.split('.').next().unwrap_or(rest);
            if first.is_empty() || names.iter().any(|n| n == first) {
                continue;
            }
            names.push(first.to_owned());
            continue;
        }
            if !names.iter().any(|n| n == rest) {
                names.push(rest.to_owned());
            }
        }
        names
    }

    /// Inserts (or replaces) a value at `section.key`.
    pub fn set(&mut self, section: &str, key: &str, value: Raw) {
        let path = if section.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{}", section, key)
        };
        self.entries.insert(path, value);
    }
}

/// Parses the document, or refuses with `"line N: reason"`.
pub fn parse(text: &str) -> Result<Document, String> {
    let mut doc = Document::default();
    let mut section = String::new();
    let bytes: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let mut line = 1usize;

    let peek = |pos: usize| bytes.get(pos).copied();
    let advance_line = |pos: &mut usize, line: &mut usize| {
        while let Some(c) = peek(*pos) {
            *pos += 1;
            if c == '\n' {
                *line += 1;
                break;
            }
        }
    };

    loop {
        // Skip whitespace and comments.
        while let Some(c) = peek(pos) {
            if c == '\n' {
                line += 1;
                pos += 1;
            } else if c == ' ' || c == '\t' || c == '\r' {
                pos += 1;
            } else if c == '#' {
                advance_line(&mut pos, &mut line);
            } else {
                break;
            }
        }
        let Some(c) = peek(pos) else { break };

        if c == '[' {
            // Table header.
            pos += 1;
            let start = pos;
            let mut depth = 1usize;
            while let Some(ch) = peek(pos) {
                if ch == '[' {
                    depth += 1;
                } else if ch == ']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if ch == '\n' {
                    return Err(format!("line {}: table header not closed", line));
                }
                pos += 1;
            }
            if depth != 0 {
                return Err(format!("line {}: table header not closed", line));
            }
            let inner: String = bytes[start..pos].iter().collect();
            pos += 1; // the closing ']'
            section = parse_key(&inner, line)?.join(".");
            if section.is_empty() {
                return Err(format!("line {}: empty table name", line));
            }
            continue;
        }

        // A `key = value` line.
        let key_start = pos;
        while let Some(ch) = peek(pos) {
            if ch == '=' || ch == '\n' {
                break;
            }
            pos += 1;
        }
        if peek(pos) != Some('=') {
            return Err(format!("line {}: expected '='", line));
        }
        let key_text: String = bytes[key_start..pos].iter().collect();
        pos += 1;
        let key_parts = parse_key(&key_text, line)?;
        let value = parse_value(&bytes, &mut pos, &mut line)?;
        let key_path = {
            let mut parts = Vec::new();
            if !section.is_empty() {
                parts.push(section.clone());
            }
            parts.extend(key_parts);
            parts.join(".")
        };
        if doc.entries.contains_key(&key_path) {
            return Err(format!("line {}: duplicate key '{}'", line, key_path));
        }
        doc.entries.insert(key_path, value);
    }
    Ok(doc)
}

/// Parses a bare/dotted key: letters, digits, `_` and `-` segments.
fn parse_key(text: &str, line: usize) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    for part in text.trim().split('.') {
        let part = part.trim();
        if part.is_empty()
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(format!("line {}: invalid key '{}'", line, part));
        }
        parts.push(part.to_owned());
    }
    Ok(parts)
}

/// Parses one value starting at `*pos` (which sits on the value's first char).
fn parse_value(chars: &[char], pos: &mut usize, line: &mut usize) -> Result<Raw, String> {
    // "Missing value" reports the line the key sits on, even when the parser
    // consumed the newline before noticing the value is absent.
    let start_line = *line;
    skip_blanks(chars, pos, line);
    let Some(first) = at(chars, *pos) else {
        return Err(format!("line {}: missing value", start_line));
    };
    match first {
        '"' | '\'' => {
            let s = parse_string(chars, pos, line)?;
            Ok(Raw::Str(s))
        }
        '[' => {
            *pos += 1;
            let mut items = Vec::new();
            loop {
                skip_blanks(chars, pos, line);
                match at(chars, *pos) {
                    None => return Err(format!("line {}: array not closed", line)),
                    Some(']') => {
                        *pos += 1;
                        break;
                    }
                    Some(',') | Some('\n') => {
                        *pos += 1;
                        if at(chars, *pos) == Some('\n') {
                            *line += 1;
                        }
                        continue;
                    }
                    Some('#') => {
                        while let Some(c) = at(chars, *pos) {
                            *pos += 1;
                            if c == '\n' {
                                *line += 1;
                                break;
                            }
                        }
                    }
                    Some(_) => {
                        let item = parse_value(chars, pos, line)?;
                        items.push(item);
                    }
                }
            }
            Ok(Raw::Array(items))
        }
        _ => {
            // A bare token: true/false/integer.
            let start = *pos;
            while let Some(c) = at(chars, *pos) {
                if c == ',' || c == ']' || c == '\n' || c == '#' {
                    break;
                }
                *pos += 1;
            }
            let token: String = chars[start..*pos].iter().collect();
            let token = token.trim().to_owned();
            if token.is_empty() {
                return Err(format!("line {}: missing value", start_line));
            }
            if token == "true" {
                return Ok(Raw::Bool(true));
            }
            if token == "false" {
                return Ok(Raw::Bool(false));
            }
            let cleaned = token.replace('_', "");
            if let Ok(i) = cleaned.parse::<i64>() {
                return Ok(Raw::Int(i));
            }
            Err(format!("line {}: unsupported value '{}'", line, token))
        }
    }
}

/// Parses a quoted string; literal strings end at the quote, basic strings
/// additionally decode the two escapes we need (`\"` and `\\`).
fn parse_string(chars: &[char], pos: &mut usize, line: &mut usize) -> Result<String, String> {
    let quote = at(chars, *pos).expect("caller checked the quote");
    *pos += 1;
    let mut out = String::new();
    loop {
        match at(chars, *pos) {
            None | Some('\n') => return Err(format!("line {}: string not closed", line)),
            Some(c) if c == quote => {
                *pos += 1;
                break;
            }
            Some('\\') if quote == '"' => {
                *pos += 1;
                match at(chars, *pos) {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    _ => return Err(format!("line {}: unsupported escape", line)),
                }
                *pos += 1;
            }
            Some(c) => {
                out.push(c);
                *pos += 1;
            }
        }
    }
    Ok(out)
}

fn at(chars: &[char], pos: usize) -> Option<char> {
    chars.get(pos).copied()
}

fn skip_blanks(chars: &[char], pos: &mut usize, line: &mut usize) {
    while let Some(c) = at(chars, *pos) {
        if c == ' ' || c == '\t' || c == '\r' {
            *pos += 1;
        } else if c == '\n' {
            *line += 1;
            *pos += 1;
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config_shapes() {
        let text = "# comment\nchat-prefix = \"&8[&bRu&8]\"\nautosave = true\ncache-ttl = 30\n\
                    [groups.default]\nweight = 0\nnodes = [\"essentials.fly\", 'chat.color']\n\
                    [groups.vip]\ninherit = [\"default\"]\nnodes = [\"vip.*\"]\n";
        let doc = parse(text).expect("parses");
        assert_eq!(doc.str("", "chat-prefix"), Some("&8[&bRu&8]"));
        assert_eq!(doc.bool("", "autosave"), Some(true));
        assert_eq!(doc.int("", "cache-ttl"), Some(30));
        assert_eq!(doc.int("groups.default", "weight"), Some(0));
        assert_eq!(
            doc.str_list("groups.default", "nodes"),
            Some(vec!["essentials.fly".to_owned(), "chat.color".to_owned()])
        );
        assert_eq!(
            doc.str_list("groups.vip", "inherit"),
            Some(vec!["default".to_owned()])
        );
        let mut tables = doc.tables("groups");
        tables.sort();
        assert_eq!(tables, vec!["default".to_owned(), "vip".to_owned()]);
    }

    #[test]
    fn refuses_broken_input_with_line_numbers() {
        assert_eq!(parse("key =\n"), Err("line 1: missing value".to_owned()));
        assert_eq!(
            parse("key = \"unterminated\n"),
            Err("line 1: string not closed".to_owned())
        );
        assert!(parse("a = 1\na = 2\n")
            .err()
            .unwrap()
            .starts_with("line 2: duplicate key"));
        assert_eq!(
            parse("key = [1, \"two\"\n"),
            Err("line 2: array not closed".to_owned())
        );
    }

    #[test]
    fn arrays_may_span_lines_and_hold_comments() {
        let text = "nodes = [\n  \"a.b\", # first\n  \"c.d\",\n]\n";
        let doc = parse(text).expect("parses");
        assert_eq!(
            doc.str_list("", "nodes"),
            Some(vec!["a.b".to_owned(), "c.d".to_owned()])
        );
    }

    #[test]
    fn escapes_in_basic_strings() {
        let doc = parse("msg = \"quote \\\" and backslash \\\\ done\"\n").expect("parses");
        assert_eq!(doc.str("", "msg"), Some("quote \" and backslash \\ done"));
    }
}
