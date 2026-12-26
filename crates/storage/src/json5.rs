use std::collections::BTreeMap;

const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Json5Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json5Value>),
    Object(BTreeMap<String, Json5Value>),
}

impl Json5Value {
    pub fn as_object(&self) -> Option<&BTreeMap<String, Json5Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }
}

pub fn parse(input: &str) -> Result<Json5Value, String> {
    let mut parser = Parser::new(input);
    parser.skip_ws_and_comments()?;
    let value = parser.parse_value(0)?;
    parser.skip_ws_and_comments()?;
    if parser.pos < parser.src.len() {
        return Err(parser.err("unexpected trailing characters"));
    }
    Ok(value)
}

pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn err(&self, msg: &str) -> String {
        let mut line = 1usize;
        let mut col = 1usize;
        for &b in &self.bytes[..self.pos.min(self.bytes.len())] {
            if b == b'\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        format!("JSON5 error at {line}:{col}: {msg}")
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), String> {
        loop {
            while let Some(b) = self.peek() {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            // Skip UTF-8 BOM if present at start of file.
            if self.pos == 0 && self.src.starts_with('\u{feff}') {
                self.pos += '\u{feff}'.len_utf8();
                continue;
            }
            if self.src[self.pos..].starts_with("//") {
                self.pos += 2;
                while let Some(b) = self.peek() {
                    self.pos += 1;
                    if b == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.src[self.pos..].starts_with("/*") {
                self.pos += 2;
                if let Some(end) = self.src[self.pos..].find("*/") {
                    self.pos += end + 2;
                    continue;
                } else {
                    return Err(self.err("unterminated block comment"));
                }
            }
            break;
        }
        Ok(())
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json5Value, String> {
        if depth > MAX_DEPTH {
            return Err(self.err("maximum nesting depth exceeded"));
        }
        self.skip_ws_and_comments()?;
        let Some(b) = self.peek() else {
            return Err(self.err("unexpected end of input"));
        };
        match b {
            b'{' => self.parse_object(depth + 1),
            b'[' => self.parse_array(depth + 1),
            b'"' | b'\'' => self.parse_string().map(Json5Value::String),
            b't' if self.src[self.pos..].starts_with("true") && !self.ident_after(4) => {
                self.pos += 4;
                Ok(Json5Value::Bool(true))
            }
            b'f' if self.src[self.pos..].starts_with("false") && !self.ident_after(5) => {
                self.pos += 5;
                Ok(Json5Value::Bool(false))
            }
            b'n' if self.src[self.pos..].starts_with("null") && !self.ident_after(4) => {
                self.pos += 4;
                Ok(Json5Value::Null)
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => self.parse_number().map(Json5Value::Number),
            _ => Err(self.err("expected JSON5 value")),
        }
    }

    fn ident_after(&self, offset: usize) -> bool {
        self.bytes
            .get(self.pos + offset)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
    }

    fn parse_object(&mut self, depth: usize) -> Result<Json5Value, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws_and_comments()?;
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(Json5Value::Object(map));
            }
            let key = match self.peek() {
                Some(b'"' | b'\'') => self.parse_string()?,
                Some(_) => self.parse_identifier()?,
                None => return Err(self.err("unterminated object")),
            };
            self.skip_ws_and_comments()?;
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':' after object key"));
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            map.insert(key, value);
            self.skip_ws_and_comments()?;
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json5Value::Object(map));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Json5Value, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments()?;
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(Json5Value::Array(items));
            }
            items.push(self.parse_value(depth)?);
            self.skip_ws_and_comments()?;
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json5Value::Array(items));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn parse_identifier(&mut self) -> Result<String, String> {
        let start = self.pos;
        let Some(first) = self.src[self.pos..].chars().next() else {
            return Err(self.err("expected object key"));
        };
        if !(first.is_alphabetic() || first == '_' || first == '$') {
            return Err(self.err("invalid unquoted object key"));
        }
        self.pos += first.len_utf8();
        while let Some(ch) = self.src[self.pos..].chars().next() {
            if ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '-' {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        Ok(self.src[start..self.pos].to_owned())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        let quote = self.bytes[self.pos];
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == quote {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err(self.err("unterminated escape sequence"));
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\'' => out.push('\''),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'v' => out.push('\u{000b}'),
                    b'0' => out.push('\0'),
                    b'\n' => {}
                    b'\r' => {
                        if self.peek() == Some(b'\n') {
                            self.pos += 1;
                        }
                    }
                    b'u' => {
                        if self.pos + 4 > self.bytes.len() {
                            return Err(self.err("incomplete \\u escape"));
                        }
                        let hex = &self.src[self.pos..self.pos + 4];
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| self.err("invalid \\u hex escape"))?;
                        let ch = char::from_u32(code)
                            .ok_or_else(|| self.err("invalid unicode scalar in \\u escape"))?;
                        out.push(ch);
                        self.pos += 4;
                    }
                    other => out.push(other as char),
                }
                continue;
            }
            if b == b'\n' || b == b'\r' {
                return Err(self.err("unescaped newline in string"));
            }
            let ch = self.src[self.pos..]
                .chars()
                .next()
                .ok_or_else(|| self.err("invalid UTF-8"))?;
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        Err(self.err("unterminated string"))
    }

    fn parse_number(&mut self) -> Result<f64, String> {
        let start = self.pos;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        if self.src[self.pos..].starts_with("0x") || self.src[self.pos..].starts_with("0X") {
            let neg = self.bytes[start] == b'-';
            self.pos += 2;
            let hex_start = self.pos;
            while self.peek().is_some_and(|b| b.is_ascii_hexdigit()) {
                self.pos += 1;
            }
            if self.pos == hex_start {
                return Err(self.err("empty hex number"));
            }
            let val = i64::from_str_radix(&self.src[hex_start..self.pos], 16)
                .map_err(|_| self.err("hex integer out of range"))?;
            return Ok(if neg { -(val as f64) } else { val as f64 });
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-') {
                // Stop if '+' or '-' doesn't follow e/E
                if matches!(b, b'+' | b'-')
                    && self.pos > start
                    && !matches!(self.bytes[self.pos - 1], b'e' | b'E')
                {
                    break;
                }
                self.pos += 1;
            } else {
                break;
            }
        }
        let raw = &self.src[start..self.pos];
        let val: f64 = raw.parse().map_err(|_| self.err("invalid number"))?;
        if !val.is_finite() {
            return Err(self.err("non-finite number"));
        }
        Ok(val)
    }
}
