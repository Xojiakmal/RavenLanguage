//! `raven fmt`: chekinish, bo'shliq va bo'sh qatorlarni bir xil ko'rinishga keltiradi.
//! Qator bo'linishlari, izohlar, son va satr yozuvi muallifnikicha qoladi.

use crate::diag::{Diag, Span, err};
use crate::lexer::{self, KEYWORDS, Part, Raw, Tok, Token};
use crate::parser;

/// Ochiq qavs: ochilgan qatorning chekinishi va `{` map literalimi.
struct Open {
    indent: usize,
    map: bool,
    brace: bool,
}

/// Natija dasturning ma'nosini o'zgartirmaydi: tokenlar qayta solishtiriladi.
pub fn format(src: &str) -> Result<String, Vec<Diag>> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    // Oxirgi qator ham boshqalari kabi tugasin.
    let src = &if src.ends_with('\n') { src.to_string() } else { format!("{src}\n") };
    let (toks, raw) = lexer::scan(src, 0);
    let toks = toks.map_err(|d| vec![d])?;
    let ds = parser::parse(toks.clone()).1;
    if !ds.is_empty() {
        return Err(ds);
    }
    let out = layout(src, &raw);
    match lexer::lex(&out, 0) {
        Ok(new) if same(&toks, &new) => Ok(out),
        _ => Err(vec![err("E0115", Span { file: 0, line: 1, col: 1, len: 1 }, "formatter dasturni o'zgartirib qo'yardi, fayl o'zgarmadi (bu Raven nuqsoni)")]),
    }
}

fn same(a: &[Token], b: &[Token]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| match (&a.tok, &b.tok) {
            (Tok::Str(a), Tok::Str(b)) => {
                a.len() == b.len()
                    && a.iter().zip(b).all(|p| match p {
                        (Part::Expr(a), Part::Expr(b)) => same(a, b),
                        (a, b) => a == b,
                    })
            }
            (a, b) => a == b,
        })
}

fn is(r: &Raw, p: &str) -> bool {
    matches!(r.tok, Some(Tok::P(q)) if q == p)
}

fn one_of(r: &Raw, ps: &[&str]) -> bool {
    ps.iter().any(|p| is(r, p))
}

/// Shu tokendan keyin qiymat tugaganmi (demak `-` ikki o'rinli, `[` esa indeks)?
fn ends_value(r: &Raw) -> bool {
    match r.tok {
        Some(Tok::P(p)) => matches!(p, ")" | "]" | "}" | "?" | "true" | "false"),
        Some(Tok::Newline | Tok::Eof) | None => false,
        _ => true,
    }
}

/// `{` map literalimi? `code[i]` shu qavs.
fn is_map(code: &[&Raw], i: usize) -> bool {
    let Some(prev) = i.checked_sub(1).map(|j| code[j]) else { return false };
    if one_of(prev, &["(", "[", ",", ":", "=", "return", "in", "=="]) {
        return true;
    }
    if !one_of(prev, &["=>", "{"]) {
        return false;
    }
    // Blokmi yoki map: birinchi ifodadan keyin `:` keladimi?
    let mut depth = 0;
    for r in &code[i + 1..] {
        match r.tok {
            Some(Tok::P("(" | "[" | "{")) => depth += 1,
            Some(Tok::P(")" | "]" | "}")) if depth == 0 => return false,
            Some(Tok::P(")" | "]" | "}")) => depth -= 1,
            Some(Tok::P(":")) if depth == 0 => return true,
            Some(Tok::P("let" | "var" | "=" | "=>")) if depth == 0 => return false,
            _ => {}
        }
    }
    false
}

fn layout(src: &str, raw: &[Raw]) -> String {
    let text: Vec<char> = src.chars().collect();
    let code: Vec<&Raw> = raw.iter().filter(|r| r.tok.is_some() && r.tok != Some(Tok::Newline)).collect();
    // Har qator: matni, chekinishi, izohi va izohning manbadagi ustuni.
    struct Line {
        indent: usize,
        code: String,
        note: Option<(String, u32)>,
        blank_before: bool,
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut k = 0; // `code` dagi o'rin
    let mut i = 0;
    let mut last_line = 0; // manbadagi oxirgi yozilgan qator
    let mut newline = true; // gap tugaganmi
    let mut import = false;
    while i < raw.len() {
        let r = &raw[i];
        match &r.tok {
            Some(Tok::Eof) => break,
            Some(Tok::Newline) => {
                newline = true;
                import = false;
                i += 1;
                continue;
            }
            _ => {}
        }
        let own_line = r.span.line != last_line;
        if own_line {
            let next = code[k];
            let closes = one_of(next, &[")", "]", "}"]) && r.tok.is_some();
            let mut indent = match open.last() {
                Some(o) if closes => o.indent,
                Some(o) => o.indent + 1,
                None => 0,
            };
            // Gapning davomi bir pog'ona ichkarida.
            let block = open.last().is_none_or(|o| o.brace);
            let after = k.checked_sub(1).map(|j| code[j]);
            let ahead = r.tok.is_some() || !one_of(next, &[")", "]", "}"]) && next.tok != Some(Tok::Eof);
            if block && !closes && !newline && ahead && after.is_some_and(|p| !one_of(p, &["{", ","])) {
                indent += 1;
            }
            let gap = r.span.line > last_line + 1;
            let opened = after.is_some_and(|p| one_of(p, &["(", "[", "{"])) && lines.last().is_some_and(|l| !l.code.is_empty());
            let blank_before = gap && !lines.is_empty() && !closes && !opened;
            lines.push(Line { indent, code: String::new(), note: None, blank_before });
        }
        let line = lines.last_mut().unwrap();
        let word: String = text[r.start..r.end].iter().collect();
        // Ko'p qatorli satr boshqa qatorda tugaydi.
        last_line = r.span.line + word.matches('\n').count() as u32;
        i += 1;
        let Some(tok) = &r.tok else {
            line.note = Some((word.trim_end().to_string(), r.span.col));
            continue;
        };
        if is(r, "import") && newline {
            import = true;
        }
        if !own_line && space(&code, k, &open, import) {
            line.code.push(' ');
        }
        line.code.push_str(&word);
        match tok {
            Tok::P(p @ ("(" | "[" | "{")) => {
                open.push(Open { indent: line.indent, map: *p == "{" && is_map(&code, k), brace: *p == "{" })
            }
            Tok::P(")" | "]" | "}") => drop(open.pop()),
            _ => {}
        }
        newline = false;
        k += 1;
    }
    // Ustma-ust turgan izohlar ustuni saqlanadi, yakkasi bitta bo'shliq bilan yoziladi.
    let width = |l: &Line| match l.code.rsplit_once('\n') {
        Some((_, end)) => end.chars().count(),
        None => 4 * l.indent + l.code.chars().count(),
    };
    let trailing = |l: &Line| if l.code.is_empty() { None } else { l.note.as_ref().map(|n| n.1) };
    let mut out = String::new();
    let mut j = 0;
    while j < lines.len() {
        let mut end = j + 1;
        if let Some(col) = trailing(&lines[j]) {
            while end < lines.len() && !lines[end].blank_before && trailing(&lines[end]) == Some(col) {
                end += 1;
            }
        }
        let col = lines[j..end].iter().map(width).max().unwrap_or(0) + 1;
        for l in &lines[j..end] {
            if l.blank_before {
                out.push('\n');
            }
            out.push_str(&"    ".repeat(l.indent));
            out.push_str(&l.code);
            if let Some((n, _)) = &l.note {
                if !l.code.is_empty() {
                    out.push_str(&" ".repeat(col - width(l)));
                }
                out.push_str(n);
            }
            out.push('\n');
        }
        j = end;
    }
    out
}

/// `code[k]` dan oldin bo'shliq kerakmi?
fn space(code: &[&Raw], k: usize, open: &[Open], import: bool) -> bool {
    let Some(prev) = k.checked_sub(1).map(|j| code[j]) else { return false };
    let r = code[k];
    let map = open.last().is_some_and(|o| o.map);
    if import && (is(r, "/") || is(prev, "/")) {
        return false;
    }
    if is(r, "}") {
        return !is(prev, "{") && !map;
    }
    if is(prev, "{") {
        return !map;
    }
    if one_of(r, &[")", "]", ",", ":", ".", "?", "..", "..="]) || one_of(prev, &["(", "[", ".", "..", "..=", "~"]) {
        return false;
    }
    let keyword = matches!(prev.tok, Some(Tok::P(p)) if KEYWORDS.contains(&p) && p != "true" && p != "false");
    if one_of(r, &["(", "["]) {
        return !(ends_value(prev) || is(prev, "fn"));
    }
    if keyword {
        return true;
    }
    // Bir o'rinli `-x` va `&x`.
    if one_of(prev, &["-", "&"]) {
        return k >= 2 && ends_value(code[k - 2]);
    }
    true
}
