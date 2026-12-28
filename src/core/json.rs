//! A minimal JSON reader/writer for RuPerms' data files.
//!
//! The persisted model only needs objects, arrays, strings, booleans and
//! integers, so the core stays dependency-free and fully unit-testable without
//! the game SDK. Escaping follows RFC 8259; the parser refuses trailing
//! content and reports the first problem's byte offset.

use std::fmt::Write as _;

/// A JSON value (the subset RuPerms stores).
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// Integers and floats; serialization writes integral values without a
    /// decimal point.
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    /// Insertion-ordered object.
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// Builds an object from pairs.
    pub fn obj<const N: usize>(pairs: [(&str, Json); N]) -> Json {
        Json::Obj(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    /// A string value.
    pub fn s(value: impl Into<String>) -> Json {
        Json::Str(value.into())
    }

    /// An integer value.
    pub fn i(value: i64) -> Json {
        Json::Num(value as f64)
    }

    /// The value as a string, or `None`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The value as a boolean, or `None`.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The value as an integer (integral floats included), or `None`.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Json::Num(n) if n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 => {
                Some(*n as i64)
            }
            _ => None,
        }
    }

    /// The value as an array, or `None`.
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// The object member `key`.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Serializes compactly (no whitespace).
    pub fn to_string_compact(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 {
                    let _ = write!(out, "{}", *n as i64);
                } else {
                    let _ = write!(out, "{}", n);
                }
            }
            Json::Str(s) => write_escaped(out, s),
            Json::Arr(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Json::Obj(pairs) => {
                out.push('{');
                for (index, (key, value)) in pairs.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write_escaped(out, key);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

/// Writes a JSON string with RFC 8259 escapes (control characters, quote,
/// backslash; non-ASCII stays as UTF-8).
fn write_escaped(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Parses a complete JSON document; refuses trailing content.
pub fn parse(text: &str) -> Result<Json, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    skip_ws(&chars, &mut pos);
    let value = parse_value(&chars, &mut pos)?;
    skip_ws(&chars, &mut pos);
    if pos != chars.len() {
        return Err(format!("unexpected content at char {}", pos));
    }
    Ok(value)
}

fn skip_ws(chars: &[char], pos: &mut usize) {
    while let Some(&c) = chars.get(*pos) {
        if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
            *pos += 1;
        } else {
            break;
        }
    }
}

fn parse_value(chars: &[char], pos: &mut usize) -> Result<Json, String> {
    match chars.get(*pos) {
        None => Err("unexpected end of input".to_owned()),
        Some('n') => literal(chars, pos, "null", Json::Null),
        Some('t') => literal(chars, pos, "true", Json::Bool(true)),
        Some('f') => literal(chars, pos, "false", Json::Bool(false)),
        Some('"') => parse_string(chars, pos).map(Json::Str),
        Some('[') => parse_array(chars, pos),
        Some('{') => parse_object(chars, pos),
        Some(&c) if c == '-' || c.is_ascii_digit() => parse_number(chars, pos),
        Some(c) => Err(format!("unexpected character '{}' at char {}", c, pos)),
    }
}

fn literal(chars: &[char], pos: &mut usize, word: &str, value: Json) -> Result<Json, String> {
    let end = *pos + word.chars().count();
    let text: String = chars[*pos..end.min(chars.len())].iter().collect();
    if text == word {
        *pos = end;
        Ok(value)
    } else {
        Err(format!("invalid literal at char {}", pos))
    }
}

fn parse_string(chars: &[char], pos: &mut usize) -> Result<String, String> {
    *pos += 1; // the opening quote
    let mut out = String::new();
    loop {
        match chars.get(*pos) {
            None => return Err("string not closed".to_owned()),
            Some('"') => {
                *pos += 1;
                return Ok(out);
            }
            Some('\\') => {
                *pos += 1;
                match chars.get(*pos) {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('b') => out.push('\u{08}'),
                    Some('f') => out.push('\u{0C}'),
                    Some('u') => {
                        let hex: String =
                            chars[*pos + 1..(*pos + 5).min(chars.len())].iter().collect();
                        if hex.chars().count() != 4 {
                            return Err("bad \\u escape".to_owned());
                        }
                        let code = u32::from_str_radix(&hex, 16)
                            .map_err(|_| "bad \\u escape".to_owned())?;
                        // Surrogate pairs: combine high+low.
                        if (0xD800..0xDC00).contains(&code) {
                            if chars.get(*pos + 5) != Some(&'\\') {
                                return Err("lone surrogate".to_owned());
                            }
                            let hex2: String = chars[*pos + 7..(*pos + 11).min(chars.len())]
                                .iter()
                                .collect();
                            let low = u32::from_str_radix(&hex2, 16)
                                .map_err(|_| "bad \\u escape".to_owned())?;
                            if !(0xDC00..0xE000).contains(&low) {
                                return Err("bad surrogate pair".to_owned());
                            }
                            let combined =
                                0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                            out.push(
                                char::from_u32(combined).ok_or("bad surrogate pair")?,
                            );
                            *pos += 10;
                        } else {
                            out.push(
                                char::from_u32(code).ok_or("bad \\u escape")?,
                            );
                            *pos += 4;
                        }
                    }
                    _ => return Err("bad escape".to_owned()),
                }
                *pos += 1;
            }
            Some(&c) if (c as u32) < 0x20 => {
                return Err("control character in string".to_owned())
            }
            Some(&c) => {
                out.push(c);
                *pos += 1;
            }
        }
    }
}

fn parse_array(chars: &[char], pos: &mut usize) -> Result<Json, String> {
    *pos += 1;
    let mut items = Vec::new();
    skip_ws(chars, pos);
    if chars.get(*pos) == Some(&']') {
        *pos += 1;
        return Ok(Json::Arr(items));
    }
    loop {
        skip_ws(chars, pos);
        items.push(parse_value(chars, pos)?);
        skip_ws(chars, pos);
        match chars.get(*pos) {
            Some(',') => {
                *pos += 1;
            }
            Some(']') => {
                *pos += 1;
                return Ok(Json::Arr(items));
            }
            _ => return Err(format!("expected ',' or ']' at char {}", pos)),
        }
    }
}

fn parse_object(chars: &[char], pos: &mut usize) -> Result<Json, String> {
    *pos += 1;
    let mut pairs = Vec::new();
    skip_ws(chars, pos);
    if chars.get(*pos) == Some(&'}') {
        *pos += 1;
        return Ok(Json::Obj(pairs));
    }
    loop {
        skip_ws(chars, pos);
        if chars.get(*pos) != Some(&'"') {
            return Err(format!("expected object key at char {}", pos));
        }
        let key = parse_string(chars, pos)?;
        skip_ws(chars, pos);
        if chars.get(*pos) != Some(&':') {
            return Err(format!("expected ':' at char {}", pos));
        }
        *pos += 1;
        skip_ws(chars, pos);
        let value = parse_value(chars, pos)?;
        pairs.push((key, value));
        skip_ws(chars, pos);
        match chars.get(*pos) {
            Some(',') => {
                *pos += 1;
            }
            Some('}') => {
                *pos += 1;
                return Ok(Json::Obj(pairs));
            }
            _ => return Err(format!("expected ',' or '}}' at char {}", pos)),
        }
    }
}

fn parse_number(chars: &[char], pos: &mut usize) -> Result<Json, String> {
    let start = *pos;
    if chars.get(*pos) == Some(&'-') {
        *pos += 1;
    }
    while matches!(chars.get(*pos), Some(c) if c.is_ascii_digit()) {
        *pos += 1;
    }
    if chars.get(*pos) == Some(&'.') {
        *pos += 1;
        while matches!(chars.get(*pos), Some(c) if c.is_ascii_digit()) {
            *pos += 1;
        }
    }
    if matches!(chars.get(*pos), Some('e') | Some('E')) {
        *pos += 1;
        if matches!(chars.get(*pos), Some('+') | Some('-')) {
            *pos += 1;
        }
        while matches!(chars.get(*pos), Some(c) if c.is_ascii_digit()) {
            *pos += 1;
        }
    }
    let text: String = chars[start..*pos].iter().collect();
    text.parse::<f64>()
        .map(Json::Num)
        .map_err(|_| format!("bad number '{}' at char {}", text, start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_model_shapes() {
        let value = Json::obj([
            ("version", Json::i(1)),
            ("groups", Json::obj([
                ("default", Json::obj([
                    ("weight", Json::i(0)),
                    ("parent-groups", Json::Arr(vec![])),
                    ("nodes", Json::obj([
                        ("essentials.fly", Json::Bool(true)),
                        ("essentials.*", Json::s("unset")),
                    ])),
                ])),
            ])),
        ]);
        let text = value.to_string_compact();
        let parsed = parse(&text).expect("parses");
        assert_eq!(parsed, value);
    }

    #[test]
    fn escapes_and_unicode() {
        let value = Json::s("quote \" backslash \n tab \u{1F600} cyr б");
        let text = value.to_string_compact();
        let parsed = parse(&text).expect("parses");
        assert_eq!(parsed, value);
    }

    #[test]
    fn surrogate_pairs_round_trip() {
        let text = "\"\\ud83d\\ude00\"";
        let parsed = parse(text).expect("parses");
        assert_eq!(parsed, Json::s("\u{1F600}"));
    }

    #[test]
    fn refuses_broken_input() {
        assert!(parse("{\"a\":1,}").is_err());
        assert!(parse("[1,2").is_err());
        assert!(parse("{\"a\" 1}").is_err());
        assert!(parse("{}x").is_err());
        assert!(parse("nul").is_err());
    }

    #[test]
    fn reads_ints_and_bools() {
        let parsed = parse("{\"n\": 42, \"ok\": true, \"f\": 1.5}").expect("parses");
        assert_eq!(parsed.get("n").and_then(|v| v.as_int()), Some(42));
        assert_eq!(parsed.get("ok").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(parsed.get("f").and_then(|v| v.as_int()), None);
    }
}
