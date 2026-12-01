//! A small, dependency-free JSON value type.
//!
//! # Why this exists
//!
//! Every crate added by the platform rewrite (`forgebrain-permissions`,
//! `forgebrain-powers`, `forgebrain-operator`, `forgebrain-game`,
//! `forgebrain-protocol`, `forgebrain-aiweb`) must build and unit-test in a
//! sandbox with no access to crates.io, and must compile to `wasm32` for the
//! browser client. `serde` is excellent but cannot be fetched in that
//! environment, and a derive-macro dependency in the *shared* crates would put
//! a build-time network requirement in front of the wasm build as well.
//!
//! So the shared crates speak this type. The server converts at its HTTP/WS
//! boundary (`forgebrain_json::Value` ⇄ `serde_json::Value` through
//! [`Value::to_string`] / [`Value::parse`]) — one conversion per request, and
//! the protocol shape is literally the same bytes.
//!
//! # What it guarantees
//!
//! * Parsing never panics; every failure is a [`JsonError`] with a byte offset.
//! * Numbers are `i64` or `f64`, so scores and ratios both round-trip.
//! * `to_string` escapes control characters and produces valid UTF-8 output.
//! * [`Value::canonical`] serialises object keys in sorted order, which is what
//!   the approval digest binds to.
//! * Nesting depth is capped, so a hostile payload cannot blow the stack.

#![deny(missing_docs)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Maximum nesting depth accepted by the parser.
pub const MAX_DEPTH: usize = 128;

/// A JSON value.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    /// `null` — also the `Default`, so a missing field is JSON `null` rather
    /// than a special "absent" state every caller has to remember.
    #[default]
    Null,
    /// `true` / `false`
    Bool(bool),
    /// Integer number.
    Int(i64),
    /// Floating point number.
    Float(f64),
    /// String.
    String(String),
    /// Array.
    Array(Vec<Value>),
    /// Object with sorted keys (deterministic, so digests are stable).
    Object(BTreeMap<String, Value>),
}

impl Value {
    /// Build an object from pairs. Later keys win, like a JSON parser would.
    pub fn object<I, K>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        Value::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// Build an array.
    pub fn array<I>(items: I) -> Self
    where
        I: IntoIterator<Item = Value>,
    {
        Value::Array(items.into_iter().collect())
    }

    /// `null`
    pub const fn null() -> Self {
        Value::Null
    }

    /// Borrow as a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// Integer view. `Float` values with no fractional part are accepted.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(number) => Some(*number),
            Value::Float(number) if number.fract() == 0.0 && number.is_finite() => {
                Some(*number as i64)
            }
            _ => None,
        }
    }

    /// Unsigned integer view.
    pub fn as_u64(&self) -> Option<u64> {
        self.as_i64().and_then(|value| u64::try_from(value).ok())
    }

    /// Non-negative integer view, for lengths and indexes.
    pub fn as_usize(&self) -> Option<usize> {
        self.as_u64().and_then(|value| usize::try_from(value).ok())
    }

    /// Float view.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(number) => Some(*number),
            Value::Int(number) => Some(*number as f64),
            _ => None,
        }
    }

    /// Boolean view. Only a real boolean counts — `1` is not `true`.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(flag) => Some(*flag),
            _ => None,
        }
    }

    /// Array view.
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    /// True when this is an object.
    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// True when this is an array.
    pub fn is_array(&self) -> bool {
        matches!(self, Value::Array(_))
    }

    /// True when this is a string.
    pub fn is_string(&self) -> bool {
        matches!(self, Value::String(_))
    }

    /// Object view.
    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    /// Look up an object key; `Null` when absent or not an object.
    pub fn get(&self, key: &str) -> &Value {
        const NULL: &Value = &Value::Null;
        self.as_object()
            .and_then(|map| map.get(key))
            .unwrap_or(NULL)
    }

    /// Insert or replace an object key; no-op when this is not an object.
    pub fn set(&mut self, key: &str, value: Value) {
        if let Value::Object(map) = self {
            map.insert(key.to_string(), value);
        }
    }

    /// Index an array; `Null` when out of range or not an array.
    pub fn at(&self, index: usize) -> &Value {
        const NULL: &Value = &Value::Null;
        self.as_array()
            .and_then(|items| items.get(index))
            .unwrap_or(NULL)
    }

    /// True when this is `Null`.
    pub const fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Type name, for error messages.
    pub const fn kind(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) | Value::Float(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    /// Compact JSON.
    ///
    /// Call sites read `value.to_string()`, so this stays inherent and
    /// [`Display`](std::fmt::Display) forwards to it.
    #[allow(clippy::inherent_to_string_shadow_display)]
    pub fn to_string(&self) -> String {
        let mut out = String::with_capacity(64);
        write_value(&mut out, self, false);
        out
    }

    /// JSON with sorted keys and no insignificant whitespace.
    ///
    /// Because [`Value::Object`] is a `BTreeMap`, `to_string` is already
    /// canonical; this entry point exists so call sites read as intent.
    pub fn canonical(&self) -> String {
        self.to_string()
    }

    /// Pretty JSON (two-space indent), for the operator's diff panel.
    pub fn to_pretty(&self) -> String {
        let mut out = String::with_capacity(256);
        write_value(&mut out, self, true);
        out
    }

    /// Parse a JSON document.
    pub fn parse(text: &str) -> Result<Value, JsonError> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            pos: 0,
            depth: 0,
        };
        parser.skip_ws();
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(JsonError::new(parser.pos, "trailing characters"));
        }
        Ok(value)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::String(text.to_string())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::String(text)
    }
}

impl From<bool> for Value {
    fn from(flag: bool) -> Self {
        Value::Bool(flag)
    }
}

impl From<i64> for Value {
    fn from(number: i64) -> Self {
        Value::Int(number)
    }
}

impl From<u32> for Value {
    fn from(number: u32) -> Self {
        Value::Int(i64::from(number))
    }
}

impl From<u64> for Value {
    fn from(number: u64) -> Self {
        Value::Int(number.min(i64::MAX as u64) as i64)
    }
}

impl From<i32> for Value {
    fn from(number: i32) -> Self {
        Value::Int(i64::from(number))
    }
}

impl From<u8> for Value {
    fn from(number: u8) -> Self {
        Value::Int(i64::from(number))
    }
}

impl From<i8> for Value {
    fn from(number: i8) -> Self {
        Value::Int(i64::from(number))
    }
}

impl From<u16> for Value {
    fn from(number: u16) -> Self {
        Value::Int(i64::from(number))
    }
}

impl From<usize> for Value {
    fn from(number: usize) -> Self {
        Value::Int(number.min(i64::MAX as usize) as i64)
    }
}

impl From<f64> for Value {
    fn from(number: f64) -> Self {
        Value::Float(number)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Value::Null, Into::into)
    }
}

impl From<&String> for Value {
    fn from(text: &String) -> Self {
        Value::String(text.clone())
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Self {
        Value::Array(items)
    }
}

impl From<&[&str]> for Value {
    fn from(items: &[&str]) -> Self {
        Value::Array(
            items
                .iter()
                .map(|item| Value::String((*item).to_string()))
                .collect(),
        )
    }
}

/// Convenience for building objects in expressions:
///
/// ```
/// use forgebrain_json::{obj, Value};
/// let payload = obj! { "ok" => true, "score" => 42 };
/// assert_eq!(payload.get("score").as_i64(), Some(42));
/// ```
#[macro_export]
macro_rules! obj {
    () => { $crate::Value::object(std::iter::empty::<(String, $crate::Value)>()) };
    ($($key:expr => $value:expr),+ $(,)?) => {
        $crate::Value::object(vec![
            $(($key.to_string(), $crate::Value::from($value))),+
        ])
    };
}

/// Build an array from values that convert into [`Value`].
#[macro_export]
macro_rules! arr {
    () => { $crate::Value::Array(Vec::new()) };
    ($($value:expr),+ $(,)?) => {
        $crate::Value::Array(vec![$($crate::Value::from($value)),+])
    };
}

fn write_value(out: &mut String, value: &Value, pretty: bool) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(number) => {
            let _ = write!(out, "{number}");
        }
        Value::Float(number) => write_float(out, *number),
        Value::String(text) => write_escaped(out, text),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    indent(out, 1);
                }
                write_value(out, item, pretty);
            }
            if pretty {
                out.push('\n');
            }
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    indent(out, 1);
                }
                write_escaped(out, key);
                out.push(':');
                if pretty {
                    out.push(' ');
                }
                write_value(out, item, pretty);
            }
            if pretty {
                out.push('\n');
            }
            out.push('}');
        }
    }
}

fn indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn write_float(out: &mut String, number: f64) {
    if !number.is_finite() {
        // JSON has no NaN/Infinity; the closest legal value is null.
        out.push_str("null");
        return;
    }
    if number.fract() == 0.0 && number.abs() < 1e15 {
        let _ = write!(out, "{number:.1}");
    } else {
        let _ = write!(out, "{number}");
    }
}

fn write_escaped(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ch if (ch as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

impl std::fmt::Display for Value {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_string())
    }
}

/// Parse failure with a byte offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    /// Byte offset in the input where parsing stopped.
    pub offset: usize,
    /// What was wrong.
    pub message: &'static str,
}

impl JsonError {
    const fn new(offset: usize, message: &'static str) -> Self {
        Self { offset, message }
    }
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "json error at {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for JsonError {}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Some(byte)
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if matches!(byte, b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect(&mut self, expected: u8) -> Result<(), JsonError> {
        match self.bump() {
            Some(byte) if byte == expected => Ok(()),
            _ => Err(JsonError::new(self.pos, "unexpected character")),
        }
    }

    fn value(&mut self) -> Result<Value, JsonError> {
        if self.depth > MAX_DEPTH {
            return Err(JsonError::new(self.pos, "nesting too deep"));
        }
        self.skip_ws();
        match self.peek() {
            None => Err(JsonError::new(self.pos, "unexpected end of input")),
            Some(b'n') => {
                self.literal("null")?;
                Ok(Value::Null)
            }
            Some(b't') => {
                self.literal("true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.literal("false")?;
                Ok(Value::Bool(false))
            }
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b'[') => self.array(),
            Some(b'{') => self.object(),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.number(),
            Some(_) => Err(JsonError::new(self.pos, "unexpected character")),
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), JsonError> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(JsonError::new(self.pos, "invalid literal"))
        }
    }

    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut digits = 0;
        // JSON forbids leading zeros: `01` is two numbers, not one.
        let leading_zero = self.peek() == Some(b'0');
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() {
                self.pos += 1;
                digits += 1;
            } else {
                break;
            }
        }
        if digits == 0 || (leading_zero && digits > 1) {
            return Err(JsonError::new(start, "invalid number"));
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            let mut fraction = 0;
            while let Some(byte) = self.peek() {
                if byte.is_ascii_digit() {
                    self.pos += 1;
                    fraction += 1;
                } else {
                    break;
                }
            }
            if fraction == 0 {
                return Err(JsonError::new(self.pos, "invalid fraction"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exponent = 0;
            while let Some(byte) = self.peek() {
                if byte.is_ascii_digit() {
                    self.pos += 1;
                    exponent += 1;
                } else {
                    break;
                }
            }
            if exponent == 0 {
                return Err(JsonError::new(self.pos, "invalid exponent"));
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| JsonError::new(start, "invalid utf-8"))?;
        if is_float {
            text.parse::<f64>()
                .map(Value::Float)
                .map_err(|_| JsonError::new(start, "invalid number"))
        } else {
            match text.parse::<i64>() {
                Ok(number) => Ok(Value::Int(number)),
                // Out of i64 range: keep the value as a float rather than fail.
                Err(_) => text
                    .parse::<f64>()
                    .map(Value::Float)
                    .map_err(|_| JsonError::new(start, "invalid number")),
            }
        }
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let Some(byte) = self.bump() else {
                return Err(JsonError::new(self.pos, "unterminated string"));
            };
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(escape) = self.bump() else {
                        return Err(JsonError::new(self.pos, "unterminated escape"));
                    };
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            if (0xD800..0xDC00).contains(&code) {
                                // High surrogate: require the matching low one.
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err(JsonError::new(self.pos, "lone surrogate"));
                                }
                                let low = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return Err(JsonError::new(self.pos, "lone surrogate"));
                                }
                                let combined = 0x1_0000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                out.push(
                                    char::from_u32(combined)
                                        .ok_or(JsonError::new(self.pos, "bad code point"))?,
                                );
                            } else {
                                out.push(
                                    char::from_u32(code)
                                        .ok_or(JsonError::new(self.pos, "bad code point"))?,
                                );
                            }
                        }
                        _ => return Err(JsonError::new(self.pos, "unknown escape")),
                    }
                }
                // Multi-byte UTF-8: copy the remaining continuation bytes.
                byte if byte < 0x80 => out.push(byte as char),
                byte => {
                    let len = match byte {
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF7 => 4,
                        _ => return Err(JsonError::new(self.pos, "invalid utf-8")),
                    };
                    let start = self.pos - 1;
                    if self.pos + len - 1 > self.bytes.len() {
                        return Err(JsonError::new(start, "truncated utf-8"));
                    }
                    self.pos += len - 1;
                    let slice = &self.bytes[start..self.pos];
                    let text = std::str::from_utf8(slice)
                        .map_err(|_| JsonError::new(start, "invalid utf-8"))?;
                    out.push_str(text);
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let mut value = 0u32;
        for _ in 0..4 {
            let Some(byte) = self.bump() else {
                return Err(JsonError::new(self.pos, "truncated \\u escape"));
            };
            let digit = match byte {
                b'0'..=b'9' => u32::from(byte - b'0'),
                b'a'..=b'f' => u32::from(byte - b'a') + 10,
                b'A'..=b'F' => u32::from(byte - b'A') + 10,
                _ => return Err(JsonError::new(self.pos, "invalid hex digit")),
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn array(&mut self) -> Result<Value, JsonError> {
        self.expect(b'[')?;
        self.depth += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err(JsonError::new(self.pos, "expected , or ]")),
            }
        }
        self.depth -= 1;
        Ok(Value::Array(items))
    }

    fn object(&mut self) -> Result<Value, JsonError> {
        self.expect(b'{')?;
        self.depth += 1;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            let value = self.value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(JsonError::new(self.pos, "expected , or }")),
            }
        }
        self.depth -= 1;
        Ok(Value::Object(map))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_round_trip() {
        for text in ["null", "true", "false", "0", "-17", "3.5", "1e3", "\"hi\""] {
            let value = Value::parse(text).expect("valid json");
            // Emitted text may normalise (`1e3` becomes `1000.0`); what matters
            // is that it re-parses to the same value.
            let reparsed = Value::parse(&value.to_string()).expect("valid output");
            assert_eq!(reparsed, value, "round trip for {text}");
        }
        for text in ["null", "true", "false", "-17", "3.5"] {
            assert_eq!(Value::parse(text).expect("valid json").to_string(), text);
        }
    }

    #[test]
    fn objects_and_arrays_round_trip() {
        let text = r#"{"a":[1,2,{"b":null}],"c":{"d":"e"}}"#;
        let value = Value::parse(text).expect("valid json");
        assert_eq!(value.to_string(), text);
        assert_eq!(value.get("a").at(2).get("b"), &Value::Null);
        assert_eq!(value.get("c").get("d").as_str(), Some("e"));
    }

    #[test]
    fn keys_are_sorted_so_the_digest_is_stable() {
        let one = Value::parse(r#"{"b":1,"a":2}"#).expect("json");
        let two = Value::parse(r#"{"a":2,"b":1}"#).expect("json");
        assert_eq!(one.canonical(), two.canonical());
        assert_eq!(one.to_string(), r#"{"a":2,"b":1}"#);
    }

    #[test]
    fn strings_escape_and_unescape() {
        let value = Value::String("line\nquote\"back\\slash\tü".into());
        let encoded = value.to_string();
        assert!(encoded.contains("\\n"));
        assert!(encoded.contains("\\\""));
        assert_eq!(Value::parse(&encoded).expect("json"), value);
    }

    #[test]
    fn unicode_escapes_including_surrogate_pairs() {
        let value = Value::parse(r#""\u00e4\u20ac\ud83d\ude00""#).expect("json");
        assert_eq!(value.as_str(), Some("ä€😀"));
    }

    #[test]
    fn non_ascii_input_is_preserved() {
        let value = Value::parse("\"Привет, мир\"").expect("json");
        assert_eq!(value.as_str(), Some("Привет, мир"));
    }

    #[test]
    fn numbers_keep_type_and_precision() {
        assert_eq!(
            Value::parse("9007199254740993").expect("json").as_i64(),
            Some(9007199254740993)
        );
        let float = Value::parse("0.5").expect("json");
        assert_eq!(float.as_f64(), Some(0.5));
        assert_eq!(float.as_i64(), None);
        assert_eq!(Value::parse("4.0").expect("json").as_i64(), Some(4));
    }

    #[test]
    fn malformed_input_is_rejected_with_an_offset() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\"}",
            "tru",
            "1 2",
            "\"unterminated",
            "{\"a\":1,}",
            "01",
            "-",
        ] {
            let error = Value::parse(bad).expect_err(bad);
            assert!(error.offset <= bad.len() + 1, "{bad}: {error}");
        }
    }

    #[test]
    fn deep_nesting_is_rejected_instead_of_overflowing() {
        let deep = "[".repeat(MAX_DEPTH + 10) + &"]".repeat(MAX_DEPTH + 10);
        assert!(Value::parse(&deep).is_err());
    }

    #[test]
    fn json_functions_of_missing_keys_are_total() {
        let value = Value::parse(r#"{"a":1}"#).expect("json");
        assert_eq!(value.get("missing").as_str(), None);
        assert_eq!(value.get("a").at(0).as_i64(), None);
        assert_eq!(value.at(5), &Value::Null);
        assert!(Value::Null.is_null());
        assert_eq!(Value::Null.kind(), "null");
    }

    #[test]
    fn bool_is_not_a_number_and_one_is_not_true() {
        assert_eq!(Value::Int(1).as_bool(), None);
        assert_eq!(Value::Bool(true).as_i64(), None);
    }

    #[test]
    fn pretty_output_is_parseable() {
        let value = obj! {
            "ok" => true,
            "list" => Value::Array(vec![Value::Int(1), Value::String("x".into())])
        };
        let pretty = value.to_pretty();
        assert!(pretty.contains("\n  \"ok\""));
        assert_eq!(Value::parse(&pretty).expect("json"), value);
    }

    #[test]
    fn macros_build_payloads() {
        let payload = obj! { "ok" => true, "score" => 42i64 };
        assert_eq!(payload.get("score").as_i64(), Some(42));
        let list = arr!["a", "b"];
        assert_eq!(list.as_array().map(Vec::len), Some(2));
        assert!(obj!().as_object().map(BTreeMap::is_empty).unwrap_or(false));
        assert!(arr![].as_array().map(Vec::is_empty).unwrap_or(false));
    }

    #[test]
    fn non_finite_floats_serialise_as_null() {
        assert_eq!(Value::Float(f64::NAN).to_string(), "null");
        assert_eq!(Value::Float(f64::INFINITY).to_string(), "null");
    }
}
