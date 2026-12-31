//! Til serveri uchun kichik JSON.

use std::fmt::{self, Write};

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

const NULL: Json = Json::Null;
const MAX_DEPTH: usize = 200;

pub fn map<const N: usize>(kv: [(&str, Json); N]) -> Json {
    Json::Map(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

impl From<&str> for Json {
    fn from(s: &str) -> Json {
        Json::Str(s.to_string())
    }
}

impl From<String> for Json {
    fn from(s: String) -> Json {
        Json::Str(s)
    }
}

impl From<usize> for Json {
    fn from(n: usize) -> Json {
        Json::Num(n as f64)
    }
}

impl From<bool> for Json {
    fn from(b: bool) -> Json {
        Json::Bool(b)
    }
}

impl From<Vec<Json>> for Json {
    fn from(v: Vec<Json>) -> Json {
        Json::List(v)
    }
}

impl Json {
    /// Yo'q kalit `Null` beradi.
    pub fn get(&self, key: &str) -> &Json {
        match self {
            Json::Map(kv) => kv.iter().find(|p| p.0 == key).map_or(&NULL, |p| &p.1),
            _ => &NULL,
        }
    }

    pub fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }

    pub fn num(&self) -> Option<usize> {
        if let Json::Num(n) = self { Some(*n as usize) } else { None }
    }

    pub fn list(&self) -> &[Json] {
        if let Json::List(v) = self { v } else { &[] }
    }

    pub fn parse(s: &str) -> Option<Json> {
        let mut p = Parser { s, i: 0 };
        let v = p.value(0)?;
        p.space();
        (p.i == s.len()).then_some(v)
    }
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> u8 {
        self.s.as_bytes().get(self.i).copied().unwrap_or(0)
    }

    fn space(&mut self) {
        while matches!(self.peek(), b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let ok = self.peek() == c;
        self.i += ok as usize;
        ok
    }

    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.s[self.i..].starts_with(w).then(|| {
            self.i += w.len();
            v
        })
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.space();
        match self.peek() {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => self.string().map(Json::Str),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.eat(b']') {
                    return Some(Json::List(v));
                }
                loop {
                    v.push(self.value(depth + 1)?);
                    if self.eat(b']') {
                        return Some(Json::List(v));
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.eat(b'}') {
                    return Some(Json::Map(v));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    self.eat(b':').then_some(())?;
                    v.push((k, self.value(depth + 1)?));
                    if self.eat(b'}') {
                        return Some(Json::Map(v));
                    }
                    self.eat(b',').then_some(())?;
                }
            }
            _ => {
                let start = self.i;
                while matches!(self.peek(), b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                    self.i += 1;
                }
                self.s[start..self.i].parse().ok().map(Json::Num)
            }
        }
    }

    fn hex(&mut self) -> Option<u32> {
        let h = self.s.get(self.i..self.i + 4)?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }

    fn string(&mut self) -> Option<String> {
        if self.peek() != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let c = self.s[self.i..].chars().next()?;
            self.i += c.len_utf8();
            match c {
                '"' => return Some(out),
                '\\' => {
                    let c = self.peek();
                    self.i += 1;
                    out.push(match c {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'"' | b'\\' | b'/' => c as char,
                        b'u' => {
                            let mut u = self.hex()?;
                            // Ikki bo'lakli belgi: 😀 kabi.
                            if (0xD800..0xDC00).contains(&u) && self.s[self.i..].starts_with("\\u") {
                                let back = self.i;
                                self.i += 2;
                                match self.hex()? {
                                    low @ 0xDC00..0xE000 => u = 0x10000 + ((u - 0xD800) << 10) + (low - 0xDC00),
                                    _ => self.i = back,
                                }
                            }
                            char::from_u32(u).unwrap_or('\u{FFFD}')
                        }
                        _ => return None,
                    });
                }
                c => out.push(c),
            }
        }
    }
}

fn quote(f: &mut fmt::Formatter, s: &str) -> fmt::Result {
    f.write_char('"')?;
    for c in s.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            c if c < ' ' => write!(f, "\\u{:04x}", c as u32)?,
            c => f.write_char(c)?,
        }
    }
    f.write_char('"')
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Num(n) => write!(f, "{n}"),
            Json::Str(s) => quote(f, s),
            Json::List(v) => {
                f.write_char('[')?;
                for (i, x) in v.iter().enumerate() {
                    write!(f, "{}{x}", if i > 0 { "," } else { "" })?;
                }
                f.write_char(']')
            }
            Json::Map(kv) => {
                f.write_char('{')?;
                for (i, (k, x)) in kv.iter().enumerate() {
                    f.write_str(if i > 0 { "," } else { "" })?;
                    quote(f, k)?;
                    write!(f, ":{x}")?;
                }
                f.write_char('}')
            }
        }
    }
}

#[test]
fn round_trip() {
    let s = r#"{"a":[1,-2.5,true,null,"x\"\\\n\u0001ў😀"],"b":{},"c":[]}"#;
    assert_eq!(Json::parse(s).unwrap().to_string(), s);
    assert_eq!(Json::parse(r#" "\ud83d\ude00\ud83d" "#), Some("😀\u{FFFD}".into()));
    for bad in ["", "[1,]", "{\"a\"}", "1 2", "\"\\u12", "\"\\uўў\"", "\"x", "nul", &"[".repeat(100_000)] {
        assert_eq!(Json::parse(bad), None, "{bad}");
    }
}
