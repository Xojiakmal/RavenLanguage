//! `raven lsp`: muharrirlar uchun til serveri (LSP, stdio orqali).
//! Har o'zgarishda fayl boshidan tekshiriladi: bu bir necha millisekund.

use crate::ast::Decl;
use crate::check::ide::{self, CURSOR, Ide, Kind, Place};
use crate::diag::{Diag, Span};
use crate::json::{Json, map};
use crate::lexer::{self, KEYWORDS, Part, Tok, Token};
use crate::modules::{self, CORE, Loaded, Overlay, STD};
use crate::{emit_c, fmt};
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

const MAX_MESSAGE: usize = 64 << 20;

struct Server {
    /// Ochiq fayllar: URI va matn.
    docs: BTreeMap<String, String>,
    out: std::io::Stdout,
}

struct Analysis {
    loaded: Loaded,
    ide: Ide,
    diags: Vec<Diag>,
}

pub fn serve() -> i32 {
    let mut s = Server { docs: BTreeMap::new(), out: std::io::stdout() };
    let mut input = std::io::stdin().lock();
    let (mut ready, mut down) = (false, false);
    loop {
        let body = match read_message(&mut input) {
            Ok(Some(b)) => b,
            Ok(None) => return 1,
            Err(e) => {
                eprintln!("raven lsp: {e}");
                return 1;
            }
        };
        let Some(msg) = Json::parse(&body) else {
            s.reply(&Json::Null, Err((-32700, "JSON buzilgan")));
            continue;
        };
        let (id, params) = (msg.get("id"), msg.get("params"));
        let Some(method) = msg.get("method").str() else { continue };
        if *id == Json::Null {
            match method {
                "exit" => return !down as i32,
                _ if ready && !down => s.notify(method, params),
                _ => {}
            }
            continue;
        }
        let r = match method {
            _ if down => Err((-32600, "server to'xtatilgan")),
            "initialize" => {
                ready = true;
                Ok(capabilities())
            }
            _ if !ready => Err((-32002, "avval `initialize` kerak")),
            "shutdown" => {
                down = true;
                Ok(Json::Null)
            }
            _ => s.request(method, params),
        };
        s.reply(id, r);
    }
}

fn read_message(r: &mut impl BufRead) -> Result<Option<String>, String> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.by_ref().take(8192).read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let len = len.filter(|n| *n <= MAX_MESSAGE).ok_or("Content-Length noto'g'ri")?;
    let mut b = vec![0; len];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    // Bitta buzuq xabar serverni to'xtatmasin.
    Ok(Some(String::from_utf8_lossy(&b).into_owned()))
}

fn capabilities() -> Json {
    let caps = map([
        ("positionEncoding", "utf-16".into()),
        ("textDocumentSync", 1.into()),
        ("hoverProvider", true.into()),
        ("definitionProvider", true.into()),
        ("documentSymbolProvider", true.into()),
        ("documentFormattingProvider", true.into()),
        ("completionProvider", map([("triggerCharacters", vec![".".into()].into())])),
    ]);
    let info = map([("name", "raven".into()), ("version", env!("CARGO_PKG_VERSION").into())]);
    map([("capabilities", caps), ("serverInfo", info)])
}

// ---- Joylashuv: Raven belgi sanaydi (1 dan), LSP esa UTF-16 birligini (0 dan) ----

fn line_of(text: &str, line: usize) -> &str {
    text.split('\n').nth(line).unwrap_or("").trim_end_matches('\r')
}

fn position(text: &str, line: u32, col: u32) -> Json {
    let l = line.saturating_sub(1) as usize;
    let ch: usize = line_of(text, l).chars().take(col.saturating_sub(1) as usize).map(char::len_utf16).sum();
    map([("line", l.into()), ("character", ch.into())])
}

fn range(text: &str, s: Span) -> Json {
    map([("start", position(text, s.line, s.col)), ("end", position(text, s.line, s.col + s.len))])
}

/// LSP joyi: Raven qatori va ustuni.
fn from_position(text: &str, p: &Json) -> Option<(u32, u32)> {
    let (l, ch) = (p.get("line").num()?, p.get("character").num()?);
    let (mut units, mut col) = (0, 1);
    for c in line_of(text, l).chars() {
        if units >= ch {
            break;
        }
        units += c.len_utf16();
        col += 1;
    }
    Some((l as u32 + 1, col))
}

// ---- URI va yo'l ----

fn to_path(uri: &str) -> PathBuf {
    let Some(p) = uri.strip_prefix("file://") else { return PathBuf::from(uri) };
    let b = &p.as_bytes()[p.find('/').unwrap_or(0)..];
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(h) if b[i] == b'%' => {
                out.push(h);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

fn to_uri(p: &Path) -> String {
    let mut s = String::from("file://");
    for b in p.to_string_lossy().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => s.push(b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// Standart modullar matni ko'rish uchun shu papkaga yoziladi.
fn std_dir() -> Option<PathBuf> {
    let set = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    Some(set("XDG_CACHE_HOME").or_else(|| Some(set("HOME")?.join(".cache")))?.join("raven/std"))
}

fn std_file(name: &str) -> Option<PathBuf> {
    let core = (name == CORE.0).then_some(CORE.1);
    let name = name.strip_prefix("<std>/")?;
    let text = core.or_else(|| Some(STD.iter().find(|s| name.strip_suffix(".rv") == Some(s.0))?.1))?;
    let dir = std_dir()?;
    let path = dir.join(name);
    if std::fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, text).ok()?;
    }
    Some(path)
}

/// Kursor turgan tokenni topadi, satr ichidagi ifodalarni ham ko'radi.
fn find_cursor(toks: &[Token]) -> Option<(&[Token], usize)> {
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::Ident(s) if s == CURSOR => return Some((toks, i)),
            Tok::Str(ps) => {
                let found = ps.iter().find_map(|p| if let Part::Expr(t) = p { find_cursor(t) } else { None });
                if found.is_some() {
                    return found;
                }
            }
            _ => {}
        }
    }
    None
}

fn name_of(d: &Decl) -> Option<(&crate::ast::Name, Kind)> {
    Some(match d {
        Decl::Fn(f) if f.value => (&f.name, Kind::Const),
        Decl::Fn(f) if f.owner.is_none() => (&f.name, Kind::Function),
        Decl::Struct(s) => (&s.name, Kind::Struct),
        Decl::Enum(e) => (&e.name, Kind::Enum),
        Decl::Const(n, ..) => (n, Kind::Const),
        _ => return None,
    })
}

type Reply = Result<Json, (i32, &'static str)>;

impl Server {
    fn send(&mut self, msg: Json) {
        let s = msg.to_string();
        // Muharrir yopilgan bo'lsa, keyingi o'qish ham tugaydi.
        let _ = write!(self.out, "Content-Length: {}\r\n\r\n{s}", s.len()).and_then(|_| self.out.flush());
    }

    fn reply(&mut self, id: &Json, r: Reply) {
        let (key, v) = match r {
            Ok(v) => ("result", v),
            Err((code, msg)) => ("error", map([("code", Json::Num(code as f64)), ("message", msg.into())])),
        };
        self.send(map([("jsonrpc", "2.0".into()), ("id", id.clone()), (key, v)]));
    }

    fn publish(&mut self, uri: &str, diags: Vec<Json>) {
        let params = map([("uri", uri.into()), ("diagnostics", diags.into())]);
        self.send(map([("jsonrpc", "2.0".into()), ("method", "textDocument/publishDiagnostics".into()), ("params", params)]));
    }

    fn notify(&mut self, method: &str, params: &Json) {
        let doc = params.get("textDocument");
        let Some(uri) = doc.get("uri").str().map(str::to_string) else { return };
        match method {
            "textDocument/didOpen" => {
                let Some(t) = doc.get("text").str() else { return };
                self.docs.insert(uri, t.to_string());
            }
            "textDocument/didChange" => {
                let Some(t) = params.get("contentChanges").list().last().and_then(|c| c.get("text").str()) else { return };
                self.docs.insert(uri, t.to_string());
            }
            "textDocument/didClose" => {
                self.docs.remove(&uri);
                self.publish(&uri, vec![]);
            }
            "textDocument/didSave" => {}
            _ => return,
        }
        // Ochiq fayllar bir-birini import qilgan bo'lishi mumkin.
        for uri in self.docs.keys().cloned().collect::<Vec<_>>() {
            let ds = self.diagnostics(&uri);
            self.publish(&uri, ds);
        }
    }

    /// Kompilyator nuqsoni serverni o'chirib qo'ymasin.
    fn analyze(&self, uri: &str, text: &str) -> Option<Analysis> {
        let path = to_path(uri);
        let open: Overlay = self
            .docs
            .iter()
            .filter(|(u, _)| *u != uri)
            .filter_map(|(u, t)| Some((to_path(u).canonicalize().ok()?, t.clone())))
            .collect();
        catch_unwind(AssertUnwindSafe(|| {
            let loaded = modules::load(&path.to_string_lossy(), text.to_string(), Some(&open));
            let (program, found, ide) = ide::inspect(&loaded.decls);
            let mut diags = if loaded.diags.is_empty() { found } else { loaded.diags.clone() };
            if let Some(mut p) = program.filter(|_| diags.is_empty()) {
                p.files = loaded.sources.iter().map(|s| s.name.clone()).collect();
                diags.extend(emit_c::check(&p));
            }
            Analysis { loaded, ide, diags }
        }))
        .ok()
    }

    fn diagnostics(&self, uri: &str) -> Vec<Json> {
        // Standart modul nusxasi faqat o'qish uchun ochiladi.
        if std_dir().is_some_and(|d| to_path(uri).starts_with(d)) {
            return vec![];
        }
        let text = &self.docs[uri];
        let Some(a) = self.analyze(uri, text) else { return vec![] };
        let mut out = Vec::new();
        for d in &a.diags {
            let (span, msg) = if d.span.file == 0 {
                (d.span, d.msg.clone())
            } else {
                let s = &a.loaded.sources[d.span.file as usize];
                let at = a.import_of(d.span.file as usize);
                (at, format!("{}:{}:{}: {}", s.name, d.span.line, d.span.col, d.msg))
            };
            out.push(map([
                ("range", range(text, span)),
                ("severity", 1.into()),
                ("code", d.code.into()),
                ("source", "raven".into()),
                ("message", msg.into()),
            ]));
        }
        out
    }

    fn request(&mut self, method: &str, params: &Json) -> Reply {
        let run: fn(&Self, &str, &str, &Json) -> Option<Json> = match method {
            "textDocument/hover" => Self::hover,
            "textDocument/definition" => Self::definition,
            "textDocument/completion" => Self::completion,
            "textDocument/documentSymbol" => Self::symbols,
            "textDocument/formatting" => Self::formatting,
            _ => return Err((-32601, "bunday so'rov qo'llanmaydi")),
        };
        let Some(uri) = params.get("textDocument").get("uri").str() else { return Err((-32602, "`uri` yo'q")) };
        let Some(text) = self.docs.get(uri) else { return Err((-32602, "fayl ochilmagan")) };
        let r = catch_unwind(AssertUnwindSafe(|| run(self, uri, text, params)));
        r.map(|r| r.unwrap_or(Json::Null)).map_err(|_| (-32603, "ichki xato"))
    }

    fn hover(&self, uri: &str, text: &str, params: &Json) -> Option<Json> {
        let at = from_position(text, params.get("position"))?;
        let a = self.analyze(uri, text)?;
        let (span, code, def) = if let Some((span, m)) = a.mention(at) {
            let name = a.loaded.sources[m].name.clone();
            (span, format!("import {}", Path::new(&name).file_stem()?.to_string_lossy()), Some(Span { file: m as u32, line: 1, col: 1, len: 1 }))
        } else {
            let u = a.find(at)?;
            (u.span, u.text.clone(), u.def)
        };
        let docs = def.map(|d| a.docs(d)).unwrap_or_default();
        let value = format!("```raven\n{code}\n```{}{docs}", if docs.is_empty() { "" } else { "\n\n" });
        let contents = map([("kind", "markdown".into()), ("value", value.into())]);
        Some(map([("contents", contents), ("range", range(text, span))]))
    }

    fn definition(&self, uri: &str, text: &str, params: &Json) -> Option<Json> {
        let at = from_position(text, params.get("position"))?;
        let a = self.analyze(uri, text)?;
        let def = match a.mention(at) {
            Some((_, m)) => Span { file: m as u32, line: 1, col: 1, len: 0 },
            None => a.find(at)?.def?,
        };
        let s = &a.loaded.sources[def.file as usize];
        let target = match def.file {
            0 => uri.to_string(),
            _ if s.name.starts_with("<std>/") => to_uri(&std_file(&s.name)?),
            _ => to_uri(&Path::new(&s.name).canonicalize().ok()?),
        };
        Some(map([("uri", target.into()), ("range", range(&s.text, def))]))
    }

    fn formatting(&self, _: &str, text: &str, _: &Json) -> Option<Json> {
        let new = fmt::format(text).ok()?;
        if new == text {
            return Some(vec![].into());
        }
        let start = map([("line", 0.into()), ("character", 0.into())]);
        let end = map([("line", (text.split('\n').count()).into()), ("character", 0.into())]);
        Some(vec![map([("range", map([("start", start), ("end", end)])), ("newText", new.into())])].into())
    }

    /// Tokenlardan yig'iladi: xatosi bor faylda ham ishlaydi.
    fn symbols(&self, _: &str, text: &str, _: &Json) -> Option<Json> {
        let toks = lexer::lex(text, 0).ok()?;
        let mut out = Vec::new();
        let (mut depth, mut i) = (0, 0);
        while i < toks.len() {
            let start = i;
            // E'lon oxiri: qavslardan tashqaridagi birinchi qator oxiri.
            while i < toks.len() && !(depth == 0 && toks[i].tok == Tok::Newline) {
                match toks[i].tok {
                    Tok::P("(" | "[" | "{") => depth += 1,
                    Tok::P(")" | "]" | "}") => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            let d = &toks[start..i];
            i += 1;
            let (Some(Tok::P(word)), Some(Tok::Ident(first))) = (d.first().map(|t| &t.tok), d.get(1).map(|t| &t.tok)) else {
                continue;
            };
            let (mut kind, mut name, mut at) = (12, first.clone(), d[1].span);
            match *word {
                "fn" => {
                    let paren = d.iter().position(|t| t.tok == Tok::P("(")).unwrap_or(d.len());
                    if let Some(dot) = d[..paren].iter().position(|t| t.tok == Tok::P("."))
                        && let Some(Token { tok: Tok::Ident(m), span }) = d.get(dot + 1)
                    {
                        (kind, name, at) = (6, format!("{first}.{m}"), *span);
                    }
                }
                "struct" => kind = 23,
                "enum" => kind = 10,
                "let" => kind = 14,
                _ => continue,
            }
            let (a, b) = (d[0].span, d[d.len() - 1].span);
            let whole = map([("start", position(text, a.line, a.col)), ("end", position(text, b.line, b.col + b.len))]);
            out.push(map([("name", name.into()), ("kind", kind.into()), ("range", whole), ("selectionRange", range(text, at))]));
        }
        Some(out.into())
    }

    fn completion(&self, uri: &str, text: &str, params: &Json) -> Option<Json> {
        let (line, col) = from_position(text, params.get("position"))?;
        let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let cur: Vec<char> = lines.get(line as usize - 1)?.chars().collect();
        let word = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
        let at = (col as usize - 1).min(cur.len());
        let from = cur[..at].iter().rposition(|c| !word(c)).map_or(0, |i| i + 1);
        let to = cur[at..].iter().position(|c| !word(c)).map_or(cur.len(), |i| at + i);
        if cur.get(from).is_some_and(|c| c.is_ascii_digit() && from < at) {
            return None;
        }
        let (head, tail): (String, String) = (cur[..from].iter().collect(), cur[to..].iter().collect());
        // Yozilayotgan gap ko'pincha chala: davomi bor deb ham sinab ko'riladi.
        let mut best = None;
        let more = ["", " {}", " => 0", " = 0", ")", ") {}", "] = []"];
        for (more, close) in more.iter().map(|m| (m, "")).chain(more.iter().map(|m| (m, "\n}"))) {
            lines[line as usize - 1] = format!("{head}{CURSOR}{more}{tail}");
            let src = lines.join("\n") + close;
            let Ok(toks) = lexer::lex(&src, 0) else { continue };
            // Izoh yoki satr matni ichida taklif kerak emas.
            let (toks, i) = find_cursor(&toks)?;
            let a = self.analyze(uri, &src)?;
            let done = a.ide.place.is_some();
            if done || best.is_none() {
                best = Some(self.items(uri, &a, toks, i));
            }
            if done {
                break;
            }
        }
        Some(best?.into())
    }

    fn items(&self, uri: &str, a: &Analysis, toks: &[Token], i: usize) -> Vec<Json> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut add = |label: &str, kind: usize, detail: &str| {
            if label != CURSOR && seen.insert(label.to_string()) {
                out.push(map([("label", label.into()), ("kind", kind.into()), ("detail", detail.into())]));
            }
        };
        let kind = |k: Kind| match k {
            Kind::Method => 2,
            Kind::Function => 3,
            Kind::Field => 5,
            Kind::Variable => 6,
            Kind::Struct => 22,
            Kind::Enum => 13,
            Kind::Variant => 20,
            Kind::Const => 21,
        };
        let before = |n: usize| i.checked_sub(n).map(|j| &toks[j].tok);
        if before(1) == Some(&Tok::P("import")) {
            STD.iter().for_each(|s| add(s.0, 9, "standart modul"));
            let path = to_path(uri);
            for f in path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()) {
                if f != path && f.extension().is_some_and(|e| e == "rv") {
                    add(&f.file_stem().unwrap_or_default().to_string_lossy(), 9, "modul");
                }
            }
            return out;
        }
        for it in &a.ide.items {
            add(&it.label, kind(it.kind), &it.detail);
        }
        let place = a.ide.place;
        if before(1) == Some(&Tok::P(".")) {
            if place != Some(Place::Member)
                && let Some(Tok::Ident(m)) = before(2)
                && let Some(&m) = a.loaded.imports[0].get(m)
            {
                for (n, k) in a.loaded.decls.iter().filter_map(name_of).filter(|(n, _)| n.span.file as usize == m) {
                    let short = n.s.rsplit('.').next().unwrap_or(&n.s);
                    if !short.starts_with('_') {
                        let l = line_of(&a.loaded.sources[m].text, n.span.line as usize - 1);
                        add(short, kind(k), l.split(" {").next().unwrap_or(l).trim());
                    }
                }
            }
            return out;
        }
        if place == Some(Place::Pattern) || place == Some(Place::Member) {
            return out;
        }
        a.loaded.imports[0].keys().for_each(|m| add(m, 9, "modul"));
        if place == Some(Place::Type) {
            return out;
        }
        if place.is_none() {
            for (n, k) in a.loaded.decls.iter().filter_map(name_of).filter(|(n, _)| n.span.file == 0) {
                add(&n.s, kind(k), "");
            }
        }
        KEYWORDS.iter().for_each(|k| add(k, 14, ""));
        out
    }
}

impl Analysis {
    fn find(&self, (line, col): (u32, u32)) -> Option<&ide::Use> {
        let on = |s: Span| s.line == line && s.col <= col && col <= s.col + s.len;
        // Yonma-yon ikki nomdan kursordan keyin boshlangani, ichma-ichidan qisqasi.
        self.ide.uses.iter().filter(|u| on(u.span)).min_by_key(|u| (col == u.span.col + u.span.len, u.span.len))
    }

    fn mention(&self, (line, col): (u32, u32)) -> Option<(Span, usize)> {
        let on = |s: Span| s.file == 0 && s.line == line && s.col <= col && col < s.col + s.len;
        self.loaded.mentions.iter().find(|m| on(m.0)).copied()
    }

    /// `file` ni (bevosita yoki boshqa modul orqali) olib kirgan import.
    fn import_of(&self, file: usize) -> Span {
        for &(at, m) in self.loaded.mentions.iter().filter(|x| x.0.file == 0) {
            let mut seen = vec![m];
            let mut i = 0;
            while i < seen.len() {
                for &n in self.loaded.imports[seen[i]].values() {
                    if !seen.contains(&n) {
                        seen.push(n);
                    }
                }
                i += 1;
            }
            if seen.contains(&file) {
                return at;
            }
        }
        Span { file: 0, line: 1, col: 1, len: 1 }
    }

    /// E'londan bevosita oldingi izohlar.
    fn docs(&self, def: Span) -> String {
        let lines: Vec<&str> = self.loaded.sources[def.file as usize].text.lines().collect();
        let note = |l: &&&str| l.trim_start().starts_with("//");
        let clean = |l: &&str| l.trim_start().trim_start_matches('/').trim().to_string();
        if def.line == 1 && def.col == 1 {
            // Modulning o'zi: fayl boshidagi izoh.
            return lines.iter().take_while(note).map(clean).collect::<Vec<_>>().join("\n");
        }
        let above = &lines[..(def.line as usize - 1).min(lines.len())];
        let mut v: Vec<String> = above.iter().rev().take_while(note).map(clean).filter(|l| !l.starts_with("--")).collect();
        v.reverse();
        v.join("\n")
    }
}
