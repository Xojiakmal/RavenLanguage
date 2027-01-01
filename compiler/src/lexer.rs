//! Matnni tokenlarga ajratadi. Satr ichidagi `{ifoda}` shu yerda ichma-ich tokenlarga aylanadi.

use crate::diag::{Diag, Span, err};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    Float(f64),
    Str(Vec<Part>),
    /// Kalit so'z yoki belgi.
    P(&'static str),
    Newline,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Lit(String),
    Expr(Vec<Token>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

/// Formatter uchun: token yoki izoh (`tok` yo'q) va manbadagi o'rni.
pub struct Raw {
    pub tok: Option<Tok>,
    /// Belgilar tartib raqami: `start..end`.
    pub start: usize,
    pub end: usize,
    pub span: Span,
}

pub const KEYWORDS: &[&str] = &[
    "fn", "struct", "enum", "let", "var", "if", "else", "while", "for", "in", "match", "return", "break", "continue",
    "and", "or", "not", "true", "false", "inout", "import", "extern", "spawn",
];

/// Uzunlari oldin turadi.
const PUNCT: &[&str] = &[
    "..=", "->", "=>", "==", "!=", "<=", ">=", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "..", "(", ")", "[", "]", "{",
    "}", ",", ":", ".", "=", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "~", "?",
];

/// Qator shu belgi bilan tugasa, gap keyingi qatorda davom etadi.
const CONTINUES: &[&str] = &[
    "->", "=>", "==", "!=", "<=", ">=", "<<", ">>", "+=", "-=", "*=", "/=", "%=", ",", "=", "<", ">", "+", "-", "*",
    "/", "%", "&", "|", "^", "and", "or", "not",
];

const MAX_NEST: usize = 64;

pub struct Lexer {
    s: Vec<char>,
    i: usize,
    file: u32,
    line: u32,
    col: u32,
    nest: usize,
    raw: Vec<Raw>,
}

pub fn lex(src: &str, file: u32) -> Result<Vec<Token>, Diag> {
    scan(src, file).0
}

/// Tokenlar, ularning xom ko'rinishi (xatogacha bo'lgani) va izohlar.
pub fn scan(src: &str, file: u32) -> (Result<Vec<Token>, Diag>, Vec<Raw>) {
    // Windows muharrirlari fayl boshiga BOM qo'yadi.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut lx = Lexer { s: src.chars().collect(), i: 0, file, line: 1, col: 1, nest: 0, raw: Vec::new() };
    let r = lx.run(false);
    (r, lx.raw)
}

impl Lexer {
    fn peek(&self, n: usize) -> char {
        self.s.get(self.i + n).copied().unwrap_or('\0')
    }

    fn end(&self) -> bool {
        self.i >= self.s.len()
    }

    fn bump(&mut self) -> char {
        let c = self.peek(0);
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        c
    }

    fn here(&self) -> Span {
        Span { file: self.file, line: self.line, col: self.col, len: 1 }
    }

    fn since(&self, start: Span) -> Span {
        let len = if self.line == start.line { self.col - start.col } else { 1 };
        Span { len: len.max(1), ..start }
    }

    /// Keyingi mazmunli belgi `.` (lekin `..` emas) bo'lsa, gap davom etadi.
    fn next_line_is_method(&self) -> bool {
        let mut j = self.i;
        loop {
            while j < self.s.len() && self.s[j].is_whitespace() {
                j += 1;
            }
            if self.s.get(j) == Some(&'/') && self.s.get(j + 1) == Some(&'/') {
                while j < self.s.len() && self.s[j] != '\n' {
                    j += 1;
                }
                continue;
            }
            return self.s.get(j) == Some(&'.') && self.s.get(j + 1) != Some(&'.');
        }
    }

    /// `inner` bo'lsa, satr ichidagi ifoda: yopuvchi `}` gacha o'qiydi.
    fn run(&mut self, inner: bool) -> Result<Vec<Token>, Diag> {
        let mut out: Vec<Token> = Vec::new();
        let mut open: Vec<(&'static str, Span)> = Vec::new();
        let (mut done, mut at) = (0, 0);
        loop {
            // Oxirgi aylanishda qo'shilgan token.
            if !inner && out.len() > done {
                done = out.len();
                let t = &out[done - 1];
                let end = if t.tok == Tok::Newline { at } else { self.i };
                self.raw.push(Raw { tok: Some(t.tok.clone()), start: at, end, span: t.span });
            }
            at = self.i;
            let start = self.here();
            if self.end() {
                if inner {
                    return Err(err("E0102", start, "satr ichidagi `{` yopilmagan"));
                }
                if let Some((p, sp)) = open.last() {
                    return Err(err("E0105", *sp, format!("`{p}` yopilmagan")));
                }
                out.push(Token { tok: Tok::Newline, span: start });
                out.push(Token { tok: Tok::Eof, span: start });
                for t in &out[done..] {
                    self.raw.push(Raw { tok: Some(t.tok.clone()), start: at, end: at, span: t.span });
                }
                return Ok(out);
            }
            let c = self.peek(0);
            if c == '\n' {
                if inner {
                    return Err(err("E0102", start, "satr ichidagi ifoda bir qatorda bo'lishi kerak"));
                }
                self.bump();
                let grouped = matches!(open.last(), Some(("(" | "[", _)));
                let cont = match out.last().map(|t| &t.tok) {
                    None | Some(Tok::Newline) => true,
                    Some(Tok::P(p)) => CONTINUES.contains(p),
                    _ => false,
                };
                if !grouped && !cont && !self.next_line_is_method() {
                    out.push(Token { tok: Tok::Newline, span: start });
                }
                continue;
            }
            if c.is_whitespace() {
                self.bump();
                continue;
            }
            // Fayl boshidagi `#!/usr/bin/env raven` ham izoh.
            if (c == '/' && self.peek(1) == '/') || (at == 0 && !inner && c == '#' && self.peek(1) == '!') {
                while !self.end() && self.peek(0) != '\n' {
                    self.bump();
                }
                if !inner {
                    self.raw.push(Raw { tok: None, start: at, end: self.i, span: start });
                }
                continue;
            }
            if c.is_ascii_alphabetic() || c == '_' {
                let mut w = String::new();
                while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == '_' {
                    w.push(self.bump());
                }
                let tok = match KEYWORDS.iter().find(|k| **k == w) {
                    Some(k) => Tok::P(k),
                    None => Tok::Ident(w),
                };
                out.push(Token { tok, span: self.since(start) });
                continue;
            }
            if c.is_ascii_digit() {
                let tok = self.number(start)?;
                out.push(Token { tok, span: self.since(start) });
                continue;
            }
            if c == '"' {
                let raw = self.peek(1) == '"' && self.peek(2) == '"';
                let tok = if raw { self.raw_string(start, inner)? } else { self.string(start)? };
                out.push(Token { tok, span: self.since(start) });
                continue;
            }
            let Some(p) = PUNCT.iter().find(|p| p.chars().enumerate().all(|(k, ch)| self.peek(k) == ch)) else {
                let hint = match c {
                    ';' => " (Raven'da nuqta-vergul kerak emas)",
                    '#' => " (izoh `//` bilan yoziladi)",
                    '`' => " (satr `\"` bilan, ko'p qatorlisi `\"\"\"` bilan yoziladi)",
                    '!' => " (inkor uchun `not` yoziladi)",
                    '\'' => " (satr uchun `\"` ishlatiladi)",
                    _ => "",
                };
                let shown = if c.is_control() { c.escape_debug().to_string() } else { c.to_string() };
                return Err(err("E0101", start, format!("kutilmagan belgi `{shown}`{hint}")));
            };
            if inner && *p == "}" && open.is_empty() {
                return Ok(out);
            }
            for _ in 0..p.len() {
                self.bump();
            }
            let span = self.since(start);
            match *p {
                "(" | "[" | "{" => open.push((p, span)),
                ")" | "]" | "}" => {
                    let want = match *p {
                        ")" => "(",
                        "]" => "[",
                        _ => "{",
                    };
                    match open.pop() {
                        Some((o, _)) if o == want => {}
                        Some((o, _)) => {
                            return Err(err("E0105", span, format!("`{p}` ochilgan `{o}` ga mos emas")));
                        }
                        None => return Err(err("E0105", span, format!("ortiqcha `{p}`"))),
                    }
                }
                _ => {}
            }
            out.push(Token { tok: Tok::P(p), span });
        }
    }

    fn number(&mut self, start: Span) -> Result<Tok, Diag> {
        let radix = match (self.peek(0), self.peek(1)) {
            ('0', 'x') => 16,
            ('0', 'b') => 2,
            _ => 10,
        };
        let mut text = String::new();
        let mut float = false;
        if radix != 10 {
            self.bump();
            self.bump();
            while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == '_' {
                text.push(self.bump());
            }
        } else {
            let digits = |lx: &mut Self, text: &mut String| {
                while lx.peek(0).is_ascii_digit() || lx.peek(0) == '_' {
                    text.push(lx.bump());
                }
            };
            digits(self, &mut text);
            if self.peek(0) == '.' && self.peek(1).is_ascii_digit() {
                float = true;
                text.push(self.bump());
                digits(self, &mut text);
            }
            if matches!(self.peek(0), 'e' | 'E') {
                let sign = matches!(self.peek(1), '+' | '-') as usize;
                if self.peek(1 + sign).is_ascii_digit() {
                    float = true;
                    for _ in 0..=sign {
                        text.push(self.bump());
                    }
                    digits(self, &mut text);
                }
            }
            if self.peek(0).is_ascii_alphabetic() {
                return Err(err("E0103", self.since(start), "son noto'g'ri yozilgan"));
            }
        }
        text.retain(|c| c != '_');
        let span = self.since(start);
        if float {
            let v: f64 = text.parse().map_err(|_| err("E0103", span, "son noto'g'ri yozilgan"))?;
            if v.is_infinite() {
                return Err(err("E0103", span, "son `float` ga sig'maydi"));
            }
            return Ok(Tok::Float(v));
        }
        // Faqat `-` dan keyin yoziladi, buni parser tekshiradi.
        if text == "9223372036854775808" && radix == 10 {
            return Ok(Tok::Int(i64::MIN));
        }
        match i64::from_str_radix(&text, radix) {
            Ok(v) => Ok(Tok::Int(v)),
            Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => {
                Err(err("E0103", span, "son 64-bitli `int` ga sig'maydi"))
            }
            Err(_) => Err(err("E0103", span, "son noto'g'ri yozilgan")),
        }
    }

    /// `"""..."""`: qochirish belgilari va `{}` yo'q, umumiy chekinish olib tashlanadi.
    fn raw_string(&mut self, start: Span, inner: bool) -> Result<Tok, Diag> {
        for _ in 0..3 {
            self.bump();
        }
        let mut text = String::new();
        loop {
            if self.end() {
                return Err(err("E0102", start, "`\"\"\"` bilan ochilgan satr yopilmagan"));
            }
            if inner && self.peek(0) == '\n' {
                return Err(err("E0102", start, "satr ichidagi ifoda bir qatorda bo'lishi kerak"));
            }
            // Uchtadan ko'p qo'shtirnoqda oxirgi uchtasi yopadi.
            if (0..3).all(|k| self.peek(k) == '"') && self.peek(3) != '"' {
                break;
            }
            text.push(self.bump());
        }
        for _ in 0..3 {
            self.bump();
        }
        Ok(Tok::Str(vec![Part::Lit(dedent(&text.replace("\r\n", "\n")))]))
    }

    fn string(&mut self, start: Span) -> Result<Tok, Diag> {
        self.bump();
        let mut parts = Vec::new();
        let mut lit = String::new();
        loop {
            if self.end() || self.peek(0) == '\n' {
                return Err(err("E0102", start, "satr yopilmagan"));
            }
            let at = self.here();
            match self.bump() {
                '"' => break,
                '\\' => match self.bump() {
                    'n' => lit.push('\n'),
                    't' => lit.push('\t'),
                    'r' => lit.push('\r'),
                    c @ ('\\' | '"' | '{' | '}') => lit.push(c),
                    'u' if self.peek(0) == '{' => {
                        self.bump();
                        let mut hex = String::new();
                        while self.peek(0).is_ascii_hexdigit() {
                            hex.push(self.bump());
                        }
                        let ch = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                        match ch {
                            Some(ch) if self.peek(0) == '}' => {
                                self.bump();
                                lit.push(ch);
                            }
                            _ => return Err(err("E0104", self.since(at), "`\\u{...}` noto'g'ri yozilgan")),
                        }
                    }
                    _ => return Err(err("E0104", self.since(at), "noma'lum qochirish belgisi")),
                },
                '{' => {
                    if self.nest >= MAX_NEST {
                        return Err(err("E0106", at, "ichma-ichlik juda chuqur"));
                    }
                    self.nest += 1;
                    let mut toks = self.run(true)?;
                    self.nest -= 1;
                    let close = self.here();
                    self.bump();
                    if toks.is_empty() {
                        return Err(err("E0102", at, "bo'sh `{}`: belgining o'zi uchun `\\{` va `\\}` yozing"));
                    }
                    toks.push(Token { tok: Tok::Eof, span: close });
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(Part::Expr(toks));
                }
                '}' => return Err(err("E0102", at, "yakka `}`: belgining o'zi uchun `\\}` yozing")),
                c => lit.push(c),
            }
        }
        if !lit.is_empty() || parts.is_empty() {
            parts.push(Part::Lit(lit));
        }
        Ok(Tok::Str(parts))
    }
}

/// Ochuvchi qo'shtirnoqdan keyingi bo'sh qator, yopuvchisi turgan bo'sh qator va umumiy chekinishsiz matn.
fn dedent(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.len() == 1 {
        return text.to_string();
    }
    let blank = |l: &str| l.trim().is_empty();
    // Qo'shtirnoq bilan bir qatorda boshlangan matnning chekinishi yo'q.
    let first = usize::from(!blank(lines[0]));
    if first == 0 {
        lines.remove(0);
    }
    if lines.len() > 1 && blank(lines[lines.len() - 1]) {
        lines.pop();
    }
    let lead = |l: &str| l.len() - l.trim_start().len();
    let mut common: Option<&str> = None;
    for l in lines[first..].iter().filter(|l| !blank(l)) {
        let own = &l[..lead(l)];
        common = Some(match common {
            None => own,
            Some(c) => &c[..c.char_indices().zip(own.chars()).take_while(|((_, a), b)| a == b).map(|((i, a), _)| i + a.len_utf8()).last().unwrap_or(0)],
        });
    }
    let cut = common.map_or(0, str::len);
    let strip = |(i, l): (usize, &&str)| match (blank(l), i < first) {
        (true, _) => String::new(),
        (_, true) => l.to_string(),
        _ => l[cut..].to_string(),
    };
    lines.iter().enumerate().map(strip).collect::<Vec<_>>().join("\n")
}
