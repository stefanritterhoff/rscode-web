//! The smallest JSON reader the two configuration files need, and the escaper that writes them.
//!
//! VS Code's `settings.json` and `keybindings.json` are JSONC: `base/common/json.ts` skips `//`
//! and `/* */` comments and tolerates a trailing comma, because a user's file has both. This
//! reader does the same and nothing else - there is no schema here, no `$ref` resolution and no
//! range tracking, because nothing in the spike edits a file in place and reports an error on a
//! character: `settings.rs` reads the values it knows and `keybindings.rs` the bindings it can
//! resolve, and both ignore the rest the way the workbench ignores a setting no extension
//! registered.
//!
//! Written by hand rather than with `serde_json` because the spike has no JSON dependency at all:
//! `fs.rs` keeps the whole boundary to strings, and the two files below are the first thing that
//! has to be understood rather than passed through.

/// One JSON value. Numbers keep `f64`, which is what the parser reads; a setting that wants a
/// whole number asks for one with [`Value::as_i64`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// One member of an object. The last duplicate wins, as `JSON.parse` and VS Code's own
    /// parser both do.
    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members
                .iter()
                .rev()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|value| value.round() as i64)
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(values) => Some(values),
            _ => None,
        }
    }

    /// The value as it stands in the file, for `settings.json`'s own text.
    pub(crate) fn to_json(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Bool(value) => value.to_string(),
            Value::Number(value) => {
                // A whole number is written whole: `"editor.tabSize": 2`, not `2.0`, which is what
                // a user's file holds and what VS Code's formatter writes back.
                if value.fract() == 0.0 && value.abs() < 1e15 {
                    format!("{}", value.trunc() as i64)
                } else {
                    format!("{value}")
                }
            }
            Value::String(value) => quoted(value),
            Value::Array(values) => {
                let listed: Vec<String> = values.iter().map(Value::to_json).collect();
                format!("[{}]", listed.join(", "))
            }
            Value::Object(members) => {
                let listed: Vec<String> = members
                    .iter()
                    .map(|(name, value)| format!("{}: {}", quoted(name), value.to_json()))
                    .collect();
                format!("{{{}}}", listed.join(", "))
            }
        }
    }
}

/// `value` as a JSON string, quotes and escapes included.
pub(crate) fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", control as u32)),
            plain => out.push(plain),
        }
    }
    out.push('"');
    out
}

/// The file's value, or `None` when it is not JSON at all - a file a user left half-written is
/// not a reason to lose the settings already in memory, so the caller keeps its defaults.
pub(crate) fn parse(text: &str) -> Option<Value> {
    let mut parser = Parser { text, bytes: text.as_bytes(), at: 0 };
    parser.trivia();
    let value = parser.value()?;
    parser.trivia();
    Some(value)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    /// Whitespace, `//` to the end of the line and `/* */` - the three things `base/common/json.ts`
    /// skips before every token.
    fn trivia(&mut self) {
        loop {
            while let Some(byte) = self.peek() {
                if byte.is_ascii_whitespace() {
                    self.at += 1;
                } else {
                    break;
                }
            }
            if self.peek() == Some(b'/') {
                match self.bytes.get(self.at + 1) {
                    Some(b'/') => {
                        while let Some(byte) = self.peek() {
                            self.at += 1;
                            if byte == b'\n' {
                                break;
                            }
                        }
                    }
                    Some(b'*') => {
                        self.at += 2;
                        while self.at < self.bytes.len() {
                            if self.peek() == Some(b'*') && self.bytes.get(self.at + 1) == Some(&b'/') {
                                self.at += 2;
                                break;
                            }
                            self.at += 1;
                        }
                    }
                    _ => return,
                }
                continue;
            }
            return;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn value(&mut self) -> Option<Value> {
        self.trivia();
        match self.peek()? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string().map(Value::String),
            b't' => self.literal("true", Value::Bool(true)),
            b'f' => self.literal("false", Value::Bool(false)),
            b'n' => self.literal("null", Value::Null),
            _ => self.number(),
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Option<Value> {
        if self.text.get(self.at..)?.starts_with(word) {
            self.at += word.len();
            Some(value)
        } else {
            None
        }
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.at += 1;
            } else {
                break;
            }
        }
        self.text.get(start..self.at)?.parse::<f64>().ok().map(Value::Number)
    }

    fn string(&mut self) -> Option<String> {
        if self.peek() != Some(b'"') {
            return None;
        }
        self.at += 1;
        let mut out = String::new();
        loop {
            let byte = self.peek()?;
            self.at += 1;
            match byte {
                b'"' => return Some(out),
                b'\\' => {
                    let escape = self.peek()?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let digits = self.text.get(self.at..self.at + 4)?;
                            self.at += 4;
                            out.push(char::from_u32(u32::from_str_radix(digits, 16).ok()?)?);
                        }
                        _ => return None,
                    }
                }
                // A multi-byte character: `at` is past its first byte, so the rest is copied from
                // the text itself rather than byte by byte.
                _ if byte >= 0x80 => {
                    let rest = self.text.get(self.at - 1..)?;
                    let character = rest.chars().next()?;
                    out.push(character);
                    self.at += character.len_utf8() - 1;
                }
                plain => out.push(plain as char),
            }
        }
    }

    fn array(&mut self) -> Option<Value> {
        self.at += 1;
        let mut values = Vec::new();
        loop {
            self.trivia();
            match self.peek()? {
                b']' => {
                    self.at += 1;
                    return Some(Value::Array(values));
                }
                _ => {
                    values.push(self.value()?);
                    self.trivia();
                    match self.peek()? {
                        b',' => self.at += 1,
                        b']' => {}
                        _ => return None,
                    }
                }
            }
        }
    }

    fn object(&mut self) -> Option<Value> {
        self.at += 1;
        let mut members = Vec::new();
        loop {
            self.trivia();
            match self.peek()? {
                b'}' => {
                    self.at += 1;
                    return Some(Value::Object(members));
                }
                b'"' => {
                    let name = self.string()?;
                    self.trivia();
                    if self.peek()? != b':' {
                        return None;
                    }
                    self.at += 1;
                    let value = self.value()?;
                    members.push((name, value));
                    self.trivia();
                    match self.peek()? {
                        b',' => self.at += 1,
                        b'}' => {}
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    }
}
