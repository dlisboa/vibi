//! A small JSON value, parser and printer, for the LSP messages.
//!
//! `Json::Obj` keeps the key order of the input, so a printed message
//! matches what a test wrote. Integers that fit in an `i64` stay exact
//! (`Json::Int`); other numbers are `Json::Num`. The parser rejects input
//! nested deeper than `MAX_DEPTH`, so a bad server cannot overflow the
//! stack.
//!
//! Build values with `obj!`:
//!
//! ```
//! use vibi::obj;
//! let v = obj! { "id" => 1, "method" => "initialize" };
//! assert_eq!(v.to_string(), r#"{"id":1,"method":"initialize"}"#);
//! ```

use std::fmt;

/// The deepest nesting of arrays and objects that `parse` accepts.
pub const MAX_DEPTH: usize = 128;

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// `null`
    Null,
    /// `true` or `false`
    Bool(bool),
    /// A number without a fraction or exponent that fits in an `i64`.
    Int(i64),
    /// Any other number.
    Num(f64),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<Json>),
    /// An object, in input order.
    Obj(Vec<(String, Json)>),
}

/// A parse error: the byte offset and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    /// The byte offset in the input.
    pub offset: usize,
    /// What is wrong.
    pub msg: &'static str,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JSON error at byte {}: {}", self.offset, self.msg)
    }
}

impl std::error::Error for JsonError {}

/// Build a `Json::Obj`: `obj! { "a" => 1, "b" => "x" }`. Each value is
/// converted with `Json::from`.
#[macro_export]
macro_rules! obj {
    () => { $crate::lsp::json::Json::Obj(Vec::new()) };
    ($($key:expr => $value:expr),+ $(,)?) => {
        $crate::lsp::json::Json::Obj(vec![
            $(($key.to_string(), $crate::lsp::json::Json::from($value))),+
        ])
    };
}

impl Json {
    /// The value of `key` in an object.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value at a path of keys: `path(&["result", "capabilities"])`.
    pub fn path(&self, keys: &[&str]) -> Option<&Json> {
        keys.iter().try_fold(self, |value, key| value.get(key))
    }

    /// The string, if this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The number as an `i64`, if it is an integer.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Json::Int(n) => Some(n),
            #[expect(
                clippy::cast_possible_truncation,
                reason = "checked: no fraction, in range"
            )]
            Json::Num(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => Some(n as i64),
            _ => None,
        }
    }

    /// The number as a `u64`, if it is a non-negative integer.
    pub fn as_u64(&self) -> Option<u64> {
        self.as_i64().and_then(|n| u64::try_from(n).ok())
    }

    /// The number as a `usize`, if it is a non-negative integer.
    pub fn as_usize(&self) -> Option<usize> {
        self.as_i64().and_then(|n| usize::try_from(n).ok())
    }

    /// The items, if this is an array.
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// The string at `key` in an object.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_str()
    }

    /// The items of the array at `key` in an object. Empty if there is no
    /// array at `key`.
    pub fn get_items(&self, key: &str) -> &[Json] {
        self.get(key).and_then(Json::as_arr).unwrap_or_default()
    }

    /// Set `key` in an object: replace its value, or add it at the end.
    /// Does nothing if this is not an object.
    pub fn set(&mut self, key: &str, value: impl Into<Json>) {
        if let Json::Obj(fields) = self {
            let value = value.into();
            match fields.iter_mut().find(|(k, _)| k == key) {
                Some((_, v)) => *v = value,
                None => fields.push((key.to_string(), value)),
            }
        }
    }
}

macro_rules! from_small_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Json {
            fn from(n: $t) -> Self {
                Json::Int(i64::from(n))
            }
        }
    )*};
}
from_small_int!(i32, u32, i64);

macro_rules! from_large_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Json {
            #[expect(clippy::cast_precision_loss, reason = "only past i64::MAX")]
            fn from(n: $t) -> Self {
                i64::try_from(n).map_or(Json::Num(n as f64), Json::Int)
            }
        }
    )*};
}
from_large_int!(u64, usize);

impl From<f64> for Json {
    fn from(n: f64) -> Self {
        Json::Num(n)
    }
}

impl From<bool> for Json {
    fn from(b: bool) -> Self {
        Json::Bool(b)
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Self {
        Json::Str(s.to_string())
    }
}

impl From<String> for Json {
    fn from(s: String) -> Self {
        Json::Str(s)
    }
}

impl From<&String> for Json {
    fn from(s: &String) -> Self {
        Json::Str(s.clone())
    }
}

impl<T: Into<Json>> From<Vec<T>> for Json {
    fn from(items: Vec<T>) -> Self {
        Json::Arr(items.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(value: Option<T>) -> Self {
        value.map_or(Json::Null, Into::into)
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Json::Bool(b) => write!(f, "{b}"),
            Json::Int(n) => write!(f, "{n}"),
            Json::Num(n) if n.is_finite() => write!(f, "{n}"),
            // JSON has no NaN or infinity.
            Json::Null | Json::Num(_) => f.write_str("null"),
            Json::Str(s) => write_str(f, s),
            Json::Arr(items) => write_seq(f, '[', ']', items.iter(), |f, v| write!(f, "{v}")),
            Json::Obj(fields) => write_seq(f, '{', '}', fields.iter(), |f, (k, v)| {
                write_str(f, k)?;
                write!(f, ":{v}")
            }),
        }
    }
}

/// Write the items between `open` and `close`, separated by commas.
fn write_seq<T>(
    f: &mut fmt::Formatter<'_>,
    open: char,
    close: char,
    items: impl Iterator<Item = T>,
    mut each: impl FnMut(&mut fmt::Formatter<'_>, T) -> fmt::Result,
) -> fmt::Result {
    write!(f, "{open}")?;
    for (i, item) in items.enumerate() {
        if i > 0 {
            f.write_str(",")?;
        }
        each(f, item)?;
    }
    write!(f, "{close}")
}

/// Write `s` as a JSON string with escapes.
fn write_str(f: &mut fmt::Formatter<'_>, s: &str) -> fmt::Result {
    f.write_str("\"")?;
    for c in s.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            c if u32::from(c) < 0x20 => write!(f, "\\u{:04x}", u32::from(c))?,
            c => write!(f, "{c}")?,
        }
    }
    f.write_str("\"")
}

/// Parse one JSON value. Only white space may follow it.
///
/// # Errors
///
/// Returns the offset and reason of the first error.
pub fn parse(input: &str) -> Result<Json, JsonError> {
    let mut p = Parser {
        bytes: input.as_bytes(),
        at: 0,
        depth: 0,
    };
    let value = p.value()?;
    p.skip_ws();
    if p.at < p.bytes.len() {
        return Err(p.error("trailing characters"));
    }
    Ok(value)
}

/// The parser state: the input and the byte offset.
struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: usize,
}

impl Parser<'_> {
    fn error(&self, msg: &'static str) -> JsonError {
        JsonError {
            offset: self.at,
            msg,
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// Consume `word` (`true`, `null` …) and return `value`.
    fn literal(&mut self, word: &str, value: Json) -> Result<Json, JsonError> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("unknown literal"))
        }
    }

    fn value(&mut self) -> Result<Json, JsonError> {
        self.skip_ws();
        match self.peek() {
            None => Err(self.error("unexpected end")),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'"') => self.string().map(Json::Str),
            Some(b'[') => self.nested(Self::array),
            Some(b'{') => self.nested(Self::object),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("unexpected character")),
        }
    }

    /// Run `f` one level deeper. Fail past `MAX_DEPTH`.
    fn nested(&mut self, f: fn(&mut Self) -> Result<Json, JsonError>) -> Result<Json, JsonError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("nested too deep"));
        }
        let value = f(self);
        self.depth -= 1;
        value
    }

    fn array(&mut self) -> Result<Json, JsonError> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            if self.separator(b']')? {
                return Ok(Json::Arr(items));
            }
        }
    }

    fn object(&mut self) -> Result<Json, JsonError> {
        self.at += 1;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a key"));
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.error("expected ':'"));
            }
            self.at += 1;
            fields.push((key, self.value()?));
            if self.separator(b'}')? {
                return Ok(Json::Obj(fields));
            }
        }
    }

    /// After an item: `,` (more items: false) or `close` (done: true).
    fn separator(&mut self, close: u8) -> Result<bool, JsonError> {
        self.skip_ws();
        match self.peek() {
            Some(b',') => {
                self.at += 1;
                Ok(false)
            }
            Some(c) if c == close => {
                self.at += 1;
                Ok(true)
            }
            _ => Err(self.error("expected ',' or a closing bracket")),
        }
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        let start = self.at;
        let is_num = |b: u8| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E');
        while self.peek().is_some_and(is_num) {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or("");
        let integral = !text.contains(['.', 'e', 'E']);
        if integral && let Ok(n) = text.parse::<i64>() {
            return Ok(Json::Int(n));
        }
        text.parse::<f64>().map(Json::Num).map_err(|_| JsonError {
            offset: start,
            msg: "bad number",
        })
    }

    /// A string; `self.at` is at the opening quote.
    fn string(&mut self) -> Result<String, JsonError> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let run = self.at;
            while self
                .peek()
                .is_some_and(|b| b != b'"' && b != b'\\' && b >= 0x20)
            {
                self.at += 1;
            }
            out.push_str(std::str::from_utf8(&self.bytes[run..self.at]).unwrap_or(""));
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => out.push(self.escape()?),
                Some(_) => return Err(self.error("control character in string")),
                None => return Err(self.error("unterminated string")),
            }
        }
    }

    /// One escape; `self.at` is at the backslash.
    fn escape(&mut self) -> Result<char, JsonError> {
        self.at += 2;
        Ok(match self.bytes.get(self.at - 1) {
            Some(b'"') => '"',
            Some(b'\\') => '\\',
            Some(b'/') => '/',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => return self.unicode(),
            _ => return Err(self.error("bad escape")),
        })
    }

    /// `\uXXXX`, with a surrogate pair. A lone surrogate becomes U+FFFD.
    fn unicode(&mut self) -> Result<char, JsonError> {
        let high = self.hex4()?;
        if !(0xD800..0xDC00).contains(&high) {
            return Ok(char::from_u32(high).unwrap_or('\u{FFFD}'));
        }
        if !self.bytes[self.at..].starts_with(b"\\u") {
            return Ok('\u{FFFD}');
        }
        self.at += 2;
        let low = self.hex4()?;
        if !(0xDC00..0xE000).contains(&low) {
            return Ok('\u{FFFD}');
        }
        let code = 0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00);
        Ok(char::from_u32(code).unwrap_or('\u{FFFD}'))
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .ok_or_else(|| self.error("short \\u"))?;
        let text = std::str::from_utf8(digits).map_err(|_| self.error("bad \\u"))?;
        let value = u32::from_str_radix(text, 16).map_err(|_| self.error("bad \\u"))?;
        self.at += 4;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_roundtrip_nested() {
        let text = r#"{"a":[1,2.5,{"b":null}],"c":"x\ny","d":true,"e":{}}"#;
        let value = parse(text).expect("valid");
        assert_eq!(value.to_string(), text);
        assert_eq!(
            value.path(&["a"]).and_then(Json::as_arr).map(<[Json]>::len),
            Some(3)
        );
        assert_eq!(parse(" [ ] ").expect("valid"), Json::Arr(vec![]));
    }

    #[test]
    fn get_str_and_get_items_ignore_other_types() {
        let value = parse(r#"{"s":"x","list":[1,2],"n":null}"#).expect("valid");
        assert_eq!(value.get_str("s"), Some("x"));
        assert_eq!(value.get_str("list"), None);
        assert_eq!(value.get_str("missing"), None);
        assert_eq!(value.get_items("list"), [Json::Int(1), Json::Int(2)]);
        assert_eq!(value.get_items("n"), []);
        assert_eq!(value.get_items("missing"), []);
        assert_eq!(Json::Null.get_items("list"), []);
    }

    #[test]
    fn unicode_escapes_and_surrogates() {
        let value = parse(r#""é😀\t\"""#).expect("valid");
        assert_eq!(value, Json::Str("é😀\t\"".into()));
        assert_eq!(
            parse(r#""\ud83d""#).expect("valid"),
            Json::Str("\u{FFFD}".into())
        );
        assert_eq!(Json::from("a\u{1}").to_string(), r#""a\u0001""#);
        assert_eq!(parse("\"日本\"").expect("valid"), Json::Str("日本".into()));
    }

    #[test]
    fn rejects_trailing_garbage() {
        assert_eq!(parse("1 x").map_err(|e| e.msg), Err("trailing characters"));
        assert!(parse("[1,]").is_err());
        assert!(parse("{\"a\" 1}").is_err());
        assert!(parse("\"abc").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn depth_limit() {
        let ok = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
        assert!(parse(&ok).is_ok());
        let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
        assert_eq!(parse(&deep).map_err(|e| e.msg), Err("nested too deep"));
    }

    #[test]
    fn numbers_edge() {
        assert_eq!(parse("-0").expect("ok"), Json::Int(0));
        assert_eq!(parse("1e-3").expect("ok"), Json::Num(0.001));
        assert_eq!(
            parse("9007199254740993").expect("ok"),
            Json::Int(9_007_199_254_740_993)
        );
        assert_eq!(parse("1.0").expect("ok").as_i64(), Some(1));
        assert!(matches!(
            parse("99999999999999999999").expect("ok"),
            Json::Num(_)
        ));
        assert!(parse("-").is_err());
    }

    #[test]
    fn builder_and_set() {
        let mut v = crate::obj! { "a" => 1, "b" => vec!["x"], "c" => Option::<i64>::None };
        v.set("a", 2);
        v.set("d", false);
        assert_eq!(v.to_string(), r#"{"a":2,"b":["x"],"c":null,"d":false}"#);
    }
}
