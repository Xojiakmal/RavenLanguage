//! Recursive descent parser, ifodalar uchun Pratt usuli.

use crate::ast::*;
use crate::hints;
use crate::diag::{Diag, Span, err};
use crate::lexer::{Part, Tok, Token};

type R<T> = Result<T, Diag>;

const MAX_DEPTH: usize = 256;

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
    depth: usize,
}

/// Butun faylni o'qiydi. Xatodan keyin navbatdagi yuqori darajali e'londan davom etadi.
pub fn parse(toks: Vec<Token>) -> (Vec<Decl>, Vec<Diag>) {
    let mut p = Parser { toks, i: 0, depth: 0 };
    let (mut decls, mut diags) = (Vec::new(), Vec::new());
    loop {
        p.skip_nl();
        if *p.peek() == Tok::Eof {
            return (decls, diags);
        }
        let start = p.i;
        p.depth = 0;
        if p.eat("extern") {
            match p.extern_block(&mut decls) {
                Ok(()) => continue,
                Err(d) => diags.push(d),
            }
            p.recover(start);
            continue;
        }
        match p.decl() {
            Ok(d) => decls.push(d),
            Err(d) => {
                diags.push(d);
                p.recover(start);
            }
        }
    }
}

fn binop(t: &Tok) -> Option<(BinOp, u8)> {
    let Tok::P(p) = t else { return None };
    Some(match *p {
        "or" => (BinOp::Or, 1),
        "and" => (BinOp::And, 2),
        "==" => (BinOp::Eq, 3),
        "!=" => (BinOp::Ne, 3),
        "<" => (BinOp::Lt, 3),
        "<=" => (BinOp::Le, 3),
        ">" => (BinOp::Gt, 3),
        ">=" => (BinOp::Ge, 3),
        "|" => (BinOp::BitOr, 4),
        "^" => (BinOp::BitXor, 5),
        "&" => (BinOp::BitAnd, 6),
        "<<" => (BinOp::Shl, 7),
        ">>" => (BinOp::Shr, 7),
        "+" => (BinOp::Add, 8),
        "-" => (BinOp::Sub, 8),
        "*" => (BinOp::Mul, 9),
        "/" => (BinOp::Div, 9),
        "%" => (BinOp::Rem, 9),
        _ => return None,
    })
}

/// Lexer `9223372036854775808` ni `i64::MIN` qilib beradi: oldida `-` bo'lmasa, sig'maydi.
fn fits(v: i64, span: Span) -> R<i64> {
    if v == i64::MIN { Err(err("E0103", span, "son 64-bitli `int` ga sig'maydi")) } else { Ok(v) }
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Ident(s) => format!("`{s}`"),
        Tok::Int(v) => format!("`{}`", v.unsigned_abs()),
        Tok::Float(v) => format!("`{v:?}`"),
        Tok::Str(_) => "satr".into(),
        Tok::P(p) => format!("`{p}`"),
        Tok::Newline => "qator oxiri".into(),
        Tok::Eof => "fayl yoki ifoda oxiri".into(),
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.i].span
    }

    fn next(&mut self) -> Token {
        let t = self.toks[self.i].clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }

    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(q) if *q == p)
    }

    fn eat(&mut self, p: &str) -> bool {
        let ok = self.is(p);
        if ok {
            self.next();
        }
        ok
    }

    fn unexpected<T>(&self, want: &str) -> R<T> {
        let d = err("E0107", self.span(), format!("{want} kutilgan edi, {} topildi", show(self.peek())));
        let (at, h) = self.habit(want).map_or((d.span, None), |(at, h)| (at, Some(h)));
        Err(d.hint(at, h))
    }

    /// Boshqa til sintaksisi bo'lsa, Raven'da qanday yozilishi.
    fn habit(&self, want: &str) -> Option<(Span, hints::Hint)> {
        let back = |n: usize| self.i.checked_sub(n).map(|i| &self.toks[i]);
        for t in [Some(&self.toks[self.i]), back(1)].into_iter().flatten() {
            if let Tok::Ident(w) = &t.tok
                && let Some(h) = hints::word(w)
            {
                return Some((t.span, h));
            }
        }
        let prev = back(1).map_or(&Tok::Newline, |t| &t.tok);
        let text = match (self.peek(), prev) {
            (Tok::P("+"), Tok::P("+")) => "`x += 1` yozing",
            (Tok::P("-"), Tok::P("-")) => "`x -= 1` yozing",
            (Tok::P("="), Tok::P("==" | "!=")) => "`==` va `!=` yetarli",
            (Tok::P("*"), Tok::P("*")) => "daraja uchun `pow(x, 2.0)`",
            (Tok::P("=>"), _) | (Tok::P("|"), Tok::P("=" | "(" | ",")) => "nomsiz funksiya `fn(x) => x + 1` deb yoziladi",
            (Tok::P(":"), Tok::P(")")) => "natija tipi `->` bilan yoziladi: `fn f() -> int`",
            (Tok::P(":"), Tok::Ident(_)) if want == "gap oxiri" => "yangi o'zgaruvchi `let x = 1` yoki `var x = 1` bilan ochiladi",
            (Tok::P(":"), _) if want == "`]`" => "bo'lak `xs.slice(0, 2)` bilan olinadi",
            (Tok::P("<"), Tok::Ident(w)) if w.starts_with(|c: char| c.is_ascii_uppercase()) => "tip parametri kvadrat qavsda: `List[int]`",
            (Tok::Str(_), Tok::Ident(w)) if w == "f" => "`f` kerak emas: `\"{x}\"` ning o'zi yetarli",
            (_, Tok::P("?")) if want == "gap oxiri" || want == "`)`" => "`if shart { a } else { b }` yoki `x.or_else(qiymat)` yozing",
            (Tok::P("("), Tok::P("for")) => "qavs kerak emas: `for i in 0..10 { ... }`",
            (Tok::Str(_), _) if want == "modul nomi" => "qo'shtirnoq kerak emas: `import os`",
            (Tok::Ident(_) | Tok::P("if" | "for" | "while" | "match"), _) if want.starts_with("`import`") => {
                "buyruqlar `fn main() { ... }` ichida yoziladi"
            }
            (Tok::P("&"), _) if want == "parametr nomi" => "o'zgartiriladigan parametr `inout x: int` yoki `inout self` deb yoziladi",
            (Tok::P("return" | "break" | "continue" | "let" | "var" | "for" | "while"), _) if want == "ifoda" => {
                "qiymat beradigan `if` va `match` shoxi bitta ifoda bo'ladi, `return` kabi gapni undan oldin alohida yozing"
            }
            _ if want == "`{`" => "tana doim `{ ... }` ichida yoziladi",
            _ => return None,
        };
        Some((self.span(), (text.into(), None)))
    }

    fn expect(&mut self, p: &str) -> R<Span> {
        let sp = self.span();
        if self.eat(p) { Ok(sp) } else { self.unexpected(&format!("`{p}`")) }
    }

    fn skip_nl(&mut self) {
        while *self.peek() == Tok::Newline {
            self.next();
        }
    }

    fn at_decl(&self) -> bool {
        ["fn", "struct", "enum", "let", "import", "extern"].iter().any(|k| self.is(k)) || self.at_test()
    }

    fn at_test(&self) -> bool {
        *self.peek() == Tok::Ident("test".into()) && matches!(self.peek_at(1), Tok::Str(_))
    }

    /// `test "nom" { ... }`: `Result[void]` qaytaradigan funksiya, `return ok()` ni `check` qo'shadi.
    fn test(&mut self) -> R<FnDecl> {
        self.next();
        let mut name = self.plain_str("test nomi")?;
        if name.s.trim().is_empty() || name.s.contains(|c: char| c.is_control()) {
            return Err(err("E0107", name.span, "test nomi bo'sh bo'lmaydi va bitta qatorda yoziladi"));
        }
        name.s.insert_str(0, "test ");
        let span = name.span;
        let ty = |n: &str, args| TypeExpr { kind: TypeKind::Name(n.into(), args), span };
        let ret = Some(ty("Result", vec![ty("void", vec![])]));
        let body = self.block()?;
        Ok(FnDecl { name, module: String::new(), owner: None, tparams: vec![], owner_tparams: 0, params: vec![], ret, body, ext: None, test: true, value: false })
    }

    fn ident(&mut self, what: &str) -> R<Name> {
        let span = self.span();
        match self.peek() {
            Tok::Ident(s) if s != "self" => {
                let s = s.clone();
                self.next();
                Ok(Name { s, span })
            }
            _ => self.unexpected(what),
        }
    }

    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.depth >= MAX_DEPTH {
            return Err(err("E0106", self.span(), "ichma-ichlik juda chuqur"));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn recover(&mut self, start: usize) {
        self.i = self.i.max(start + 1).min(self.toks.len() - 1);
        while *self.peek() != Tok::Eof && !(self.span().col == 1 && self.at_decl()) {
            self.i += 1;
        }
    }

    // ---- E'lonlar ----

    fn plain_str(&mut self, what: &str) -> R<Name> {
        let span = self.span();
        if let Tok::Str(parts) = self.peek() {
            let s = match &parts[..] {
                [] => String::new(),
                [Part::Lit(s)] => s.clone(),
                _ => return Err(err("E0107", span, format!("{what}: satrda `{{ifoda}}` bo'lmaydi"))),
            };
            self.next();
            return Ok(Name { s, span });
        }
        self.unexpected(what)
    }

    /// `extern "C" "zlib.h" link "z" { fn ... }`
    fn extern_block(&mut self, out: &mut Vec<Decl>) -> R<()> {
        let abi = self.plain_str("`\"C\"`")?;
        let ext = match abi.s.as_str() {
            "C" => Abi::C,
            "Raven" => Abi::Raven,
            _ => return Err(err("E0114", abi.span, format!("noma'lum ABI `{}`: faqat `\"C\"` bor", abi.s))),
        };
        let header = if matches!(self.peek(), Tok::Str(_)) { Some(self.plain_str("sarlavha fayli")?) } else { None };
        let mut libs = Vec::new();
        if *self.peek() == Tok::Ident("link".into()) {
            self.next();
            libs.push(self.plain_str("kutubxona nomi")?);
            while self.eat(",") {
                libs.push(self.plain_str("kutubxona nomi")?);
            }
        }
        let bare = header.is_none() || ext == Abi::Raven;
        out.push(Decl::Link { header, libs });
        let all = self.members(|p| {
            let at = p.span();
            if bare && (p.is("struct") || p.is("let")) {
                return Err(err("E0114", at, "C struct'i va konstantasi uchun sarlavha kerak: `extern \"C\" \"nom.h\" {`"));
            }
            if p.eat("struct") {
                let s = p.struct_decl(true)?;
                return match s.tparams.first() {
                    Some(t) => Err(err("E0114", t.name.span, "C struct'ida tip parametri bo'lmaydi")),
                    None => Ok(Decl::Struct(s)),
                };
            }
            if p.eat("let") {
                let name = p.ident("konstanta nomi")?;
                p.expect(":")?;
                let ret = Some(p.type_expr()?);
                let f = FnDecl {
                    name,
                    module: String::new(),
                    owner: None,
                    tparams: vec![],
                    owner_tparams: 0,
                    params: vec![],
                    ret,
                    body: vec![],
                    ext: Some(ext),
                    test: false,
                    value: true,
                };
                return Ok(Decl::Fn(f));
            }
            if !p.eat("fn") {
                return p.unexpected("`fn`, `struct` yoki `let`");
            }
            let f = p.fn_decl(Some(ext))?;
            match (&f.owner, f.tparams.first(), f.params.iter().find(|a| a.inout && ext == Abi::Raven)) {
                (Some(n), _, _) => Err(err("E0114", n.span, "`extern` funksiya metod bo'la olmaydi")),
                (_, Some(t), _) => Err(err("E0114", t.name.span, "`extern` funksiyada tip parametri bo'lmaydi")),
                (_, _, Some(a)) => Err(err("E0114", a.name.span, "`extern` funksiyada `inout` bo'lmaydi")),
                _ => Ok(Decl::Fn(f)),
            }
        })?;
        out.extend(all);
        Ok(())
    }

    /// `"unsigned char"`: C kodga o'zgarishsiz tushadi.
    fn c_type(&mut self) -> R<Name> {
        let n = self.plain_str("C tipi")?;
        if n.s.trim().is_empty() || !n.s.chars().all(|c| c.is_ascii_alphanumeric() || "_ *".contains(c)) {
            return Err(err("E0114", n.span, format!("`{}` C tipi emas", n.s)));
        }
        Ok(n)
    }

    /// `struct` so'zidan keyin. C struct'ining boshqa nomi: `struct Tm "struct tm" { ... }`.
    fn struct_decl(&mut self, c: bool) -> R<StructDecl> {
        let name = self.type_name()?;
        let tparams = self.tparams()?;
        let cname = match self.peek() {
            Tok::Str(_) if c => Some(self.c_type()?),
            _ => c.then(|| name.clone()),
        };
        let fields = self.members(|p| {
            let n = p.ident("maydon nomi")?;
            p.expect(":")?;
            let ty = p.type_expr()?;
            let default = if p.eat("=") { Some(p.expr()?) } else { None };
            Ok((n, ty, default))
        })?;
        Ok(StructDecl { name, tparams, fields, cname })
    }

    fn decl(&mut self) -> R<Decl> {
        if self.eat("struct") {
            return Ok(Decl::Struct(self.struct_decl(false)?));
        }
        if self.eat("enum") {
            let name = self.type_name()?;
            let tparams = self.tparams()?;
            let variants = self.members(|p| {
                let n = p.ident("variant nomi")?;
                let mut tys = Vec::new();
                if p.eat("(") {
                    tys = p.comma_list(")", |p| p.type_expr())?;
                }
                Ok((n, tys))
            })?;
            return Ok(Decl::Enum(EnumDecl { name, tparams, variants }));
        }
        if self.eat("let") {
            let name = self.ident("konstanta nomi")?;
            let ty = if self.eat(":") { Some(self.type_expr()?) } else { None };
            self.expect("=")?;
            let e = self.expr()?;
            self.end_stmt()?;
            return Ok(Decl::Const(name, ty, e));
        }
        if self.eat("import") {
            let mut path = vec![self.ident("modul nomi")?];
            while self.eat("/") {
                path.push(self.ident("modul nomi")?);
            }
            let mut name = path[path.len() - 1].clone();
            if *self.peek() == Tok::Ident("as".into()) {
                self.next();
                name = self.ident("modul uchun nom")?;
            }
            self.end_stmt()?;
            return Ok(Decl::Import(path, name));
        }
        if self.is("var") {
            return Err(err("E0109", self.span(), "global `var` yo'q: `let` konstanta yoki funksiya ichida `var` yozing"));
        }
        if self.eat("fn") {
            return Ok(Decl::Fn(self.fn_decl(None)?));
        }
        if self.at_test() {
            return Ok(Decl::Fn(self.test()?));
        }
        self.unexpected("`import`, `extern`, `fn`, `struct`, `enum`, `let` yoki `test \"nom\"`")
    }

    fn type_name(&mut self) -> R<Name> {
        let n = self.ident("tip nomi")?;
        if !n.s.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Err(err("E0110", n.span, format!("tip nomi katta harf bilan boshlanadi: `{}`", n.s)));
        }
        Ok(n)
    }

    fn members<T>(&mut self, mut f: impl FnMut(&mut Self) -> R<T>) -> R<Vec<T>> {
        self.expect("{")?;
        let mut out = Vec::new();
        loop {
            self.skip_nl();
            if self.eat("}") {
                return Ok(out);
            }
            out.push(f(self)?);
            if !self.eat(",") && !self.is("}") && *self.peek() != Tok::Newline {
                return self.unexpected("`,` yoki yangi qator");
            }
        }
    }

    fn comma_list<T>(&mut self, close: &str, mut f: impl FnMut(&mut Self) -> R<T>) -> R<Vec<T>> {
        let mut out = Vec::new();
        loop {
            if self.eat(close) {
                return Ok(out);
            }
            out.push(f(self)?);
            if !self.eat(",") {
                self.expect(close)?;
                return Ok(out);
            }
        }
    }

    fn tparams(&mut self) -> R<Vec<TParam>> {
        if !self.eat("[") {
            return Ok(Vec::new());
        }
        self.comma_list("]", |p| {
            let name = p.type_name()?;
            let bound = if p.eat(":") { Some(p.ident("cheklov nomi")?) } else { None };
            Ok(TParam { name, bound })
        })
    }

    fn fn_decl(&mut self, ext: Option<Abi>) -> R<FnDecl> {
        let mut name = self.ident("funksiya nomi")?;
        let mut tparams = self.tparams()?;
        let mut owner = None;
        let mut owner_tparams = 0;
        if self.eat(".") {
            owner_tparams = tparams.len();
            let method = self.ident("metod nomi")?;
            owner = Some(std::mem::replace(&mut name, method));
            tparams.extend(self.tparams()?);
        }
        self.expect("(")?;
        let mut first = true;
        let has_owner = owner.is_some();
        let params = self.comma_list(")", |p| {
            let inout = p.eat("inout");
            let is_self = *p.peek() == Tok::Ident("self".into());
            let name = if is_self {
                Name { s: "self".into(), span: p.next().span }
            } else {
                p.ident("parametr nomi")?
            };
            if is_self != (first && has_owner) {
                let msg = if is_self {
                    "`self` faqat metodning birinchi parametri bo'ladi"
                } else {
                    "metodning birinchi parametri `self` bo'lishi kerak"
                };
                return Err(err("E0111", name.span, msg));
            }
            first = false;
            let ty = if is_self {
                None
            } else {
                p.expect(":")?;
                Some(p.type_expr()?)
            };
            let cty = if ext == Some(Abi::C) && matches!(p.peek(), Tok::Str(_)) { Some(p.c_type()?) } else { None };
            Ok(Param { name, ty, inout, cty })
        })?;
        if has_owner && params.is_empty() {
            return Err(err("E0111", name.span, "metodning birinchi parametri `self` bo'lishi kerak"));
        }
        let ret = if self.eat("->") { Some(self.type_expr()?) } else { None };
        let body = if ext.is_some() { Vec::new() } else { self.block()? };
        Ok(FnDecl { name, module: String::new(), owner, tparams, owner_tparams, params, ret, body, ext, test: false, value: false })
    }

    fn type_expr(&mut self) -> R<TypeExpr> {
        self.deeper(|p| {
            let mut span = p.span();
            if p.eat("fn") {
                p.expect("(")?;
                let ps = p.comma_list(")", |p| p.type_expr())?;
                let ret = if p.eat("->") {
                    p.type_expr()?
                } else {
                    TypeExpr { kind: TypeKind::Name("void".into(), vec![]), span }
                };
                return Ok(TypeExpr { kind: TypeKind::Fn(ps, Box::new(ret)), span });
            }
            let mut n = p.ident("tip")?;
            if p.eat(".") {
                let t = p.ident("tip nomi")?;
                n.s = format!("{}.{}", n.s, t.s);
                if t.span.line == span.line {
                    span.len = t.span.col + t.span.len - span.col;
                }
            }
            let args = if p.eat("[") { p.comma_list("]", |p| p.type_expr())? } else { Vec::new() };
            Ok(TypeExpr { kind: TypeKind::Name(n.s, args), span })
        })
    }

    // ---- Gaplar ----

    fn end_stmt(&mut self) -> R<()> {
        if self.is("}") || *self.peek() == Tok::Eof {
            return Ok(());
        }
        if *self.peek() == Tok::Newline {
            self.next();
            return Ok(());
        }
        self.unexpected("gap oxiri")
    }

    fn block(&mut self) -> R<Vec<Stmt>> {
        self.expect("{")?;
        self.deeper(|p| {
            let mut out = Vec::new();
            loop {
                p.skip_nl();
                if p.eat("}") {
                    return Ok(out);
                }
                if *p.peek() == Tok::Eof {
                    return p.unexpected("`}`");
                }
                out.push(p.stmt()?);
                p.end_stmt()?;
            }
        })
    }

    fn stmt(&mut self) -> R<Stmt> {
        let span = self.span();
        let kind = self.stmt_kind()?;
        Ok(Stmt { kind, span })
    }

    fn stmt_kind(&mut self) -> R<StmtKind> {
        let mutable = self.is("var");
        if mutable || self.is("let") {
            self.next();
            let name = self.ident("o'zgaruvchi nomi")?;
            let ty = if self.eat(":") { Some(self.type_expr()?) } else { None };
            if !self.is("=") {
                return self.unexpected("boshlang'ich qiymat uchun `=`");
            }
            self.next();
            let init = self.expr()?;
            return Ok(StmtKind::Let { name, mutable, ty, init });
        }
        if self.is("if") {
            return self.if_stmt();
        }
        if self.eat("while") {
            let Some(pat) = self.let_pattern() else {
                let c = self.expr()?;
                return Ok(StmtKind::While(c, self.block()?));
            };
            // `while some(x) = e { ... }`: cheksiz sikl ichida `match`, boshqa holda `break`.
            let span = pat.span;
            let e = self.expr()?;
            let stop = vec![Stmt { kind: StmtKind::Break, span }];
            let arms = vec![(pat, self.block()?), (Pat { kind: PatKind::Wild, span }, stop)];
            let body = vec![Stmt { kind: StmtKind::Match(e, arms), span }];
            return Ok(StmtKind::While(Expr { kind: ExprKind::Bool(true), span }, body));
        }
        if self.eat("for") {
            let first = self.ident("o'zgaruvchi nomi")?;
            let second = if self.eat(",") { Some(self.ident("o'zgaruvchi nomi")?) } else { None };
            self.expect("in")?;
            let iter = self.expr()?;
            let inclusive = self.is("..=");
            if inclusive || self.is("..") {
                let sp = self.span();
                self.next();
                let to = self.expr()?;
                if second.is_some() {
                    return Err(err("E0107", sp, "oraliq bo'yicha `for` bitta o'zgaruvchi oladi"));
                }
                return Ok(StmtKind::ForRange { var: first, from: iter, to, inclusive, body: self.block()? });
            }
            return Ok(StmtKind::ForIn { first, second, iter, body: self.block()? });
        }
        if self.eat("match") {
            let e = self.expr()?;
            let arms = self.arms(|p| {
                if p.is("{") {
                    return p.block();
                }
                Ok(vec![p.deeper(|p| p.stmt())?])
            })?;
            return Ok(StmtKind::Match(e, arms));
        }
        if self.eat("return") {
            let none = self.is("}") || matches!(self.peek(), Tok::Newline | Tok::Eof);
            return Ok(StmtKind::Return(if none { None } else { Some(self.expr()?) }));
        }
        if self.eat("spawn") {
            return Ok(StmtKind::Spawn(self.expr()?));
        }
        if self.eat("break") {
            return Ok(StmtKind::Break);
        }
        if self.eat("continue") {
            return Ok(StmtKind::Continue);
        }
        if self.is("{") {
            return Ok(StmtKind::Block(self.block()?));
        }
        if self.is("fn") {
            let msg = "funksiya ichida nomli funksiya yozilmaydi: `let f = fn(...) { ... }` deb yozing";
            return Err(err("E0109", self.span(), msg));
        }
        if self.is("struct") || self.is("enum") {
            return Err(err("E0109", self.span(), "bu e'lon faqat faylning yuqori darajasida yoziladi"));
        }
        let e = self.expr()?;
        let op = match self.peek() {
            Tok::P("=") => None,
            Tok::P("+=") => Some(BinOp::Add),
            Tok::P("-=") => Some(BinOp::Sub),
            Tok::P("*=") => Some(BinOp::Mul),
            Tok::P("/=") => Some(BinOp::Div),
            Tok::P("%=") => Some(BinOp::Rem),
            _ => return Ok(StmtKind::Expr(e)),
        };
        self.next();
        Ok(StmtKind::Assign(e, op, self.expr()?))
    }

    /// `if` va `while` dagi `some(x) =`. Boshqa narsa bo'lsa, o'rnida qoladi.
    fn let_pattern(&mut self) -> Option<Pat> {
        let at = self.i;
        if matches!(self.peek(), Tok::Ident(_)) && *self.peek_at(1) == Tok::P("(") {
            if let Ok(pat) = self.pattern()
                && self.eat("=")
            {
                return Some(pat);
            }
            self.i = at;
        }
        None
    }

    fn if_stmt(&mut self) -> R<StmtKind> {
        self.expect("if")?;
        let pat = self.let_pattern();
        let c = self.expr()?;
        let then = self.block()?;
        let mut k = 0;
        while *self.peek_at(k) == Tok::Newline {
            k += 1;
        }
        let mut other = Vec::new();
        if *self.peek_at(k) == Tok::P("else") {
            self.i += k + 1;
            if self.is("if") {
                let span = self.span();
                let kind = self.deeper(|p| p.if_stmt())?;
                other.push(Stmt { kind, span });
            } else {
                other = self.block()?;
            }
        }
        Ok(match pat {
            Some(pat) => {
                let rest = Pat { kind: PatKind::Wild, span: pat.span };
                StmtKind::Match(c, vec![(pat, then), (rest, other)])
            }
            None => StmtKind::If(c, then, other),
        })
    }

    fn arms<T>(&mut self, mut body: impl FnMut(&mut Self) -> R<T>) -> R<Vec<(Pat, T)>> {
        self.expect("{")?;
        let mut out = Vec::new();
        loop {
            self.skip_nl();
            if self.eat("}") {
                return Ok(out);
            }
            let pat = self.pattern()?;
            self.expect("=>")?;
            out.push((pat, body(self)?));
            self.end_stmt()?;
        }
    }

    fn pattern(&mut self) -> R<Pat> {
        self.deeper(|p| {
            let Token { tok, span } = p.next();
            let kind = match tok {
                Tok::Ident(s) if s == "_" => PatKind::Wild,
                Tok::Ident(s) if s != "self" => {
                    if p.eat("(") {
                        PatKind::Variant(s, p.comma_list(")", |p| p.pattern())?)
                    } else {
                        PatKind::Name(s)
                    }
                }
                Tok::Int(v) => PatKind::Int(fits(v, span)?),
                Tok::P("-") => match p.next().tok {
                    Tok::Int(v) => PatKind::Int(v.wrapping_neg()),
                    _ => return Err(err("E0112", span, "`-` dan keyin butun son kutilgan edi")),
                },
                Tok::P("true") => PatKind::Bool(true),
                Tok::P("false") => PatKind::Bool(false),
                Tok::Str(parts) => match <[Part; 1]>::try_from(parts) {
                    Ok([Part::Lit(s)]) => PatKind::Str(s),
                    _ => return Err(err("E0112", span, "namunadagi satrda `{ifoda}` bo'lmaydi")),
                },
                Tok::Float(_) => return Err(err("E0112", span, "`float` namuna bo'la olmaydi")),
                t => return Err(err("E0112", span, format!("namuna kutilgan edi, {} topildi", show(&t)))),
            };
            Ok(Pat { kind, span })
        })
    }

    // ---- Ifodalar ----

    pub fn expr(&mut self) -> R<Expr> {
        self.deeper(|p| p.binary(1))
    }

    fn binary(&mut self, min: u8) -> R<Expr> {
        let mut bare_not = self.is("not");
        let mut lhs = self.unary()?;
        let mut last = 0;
        let mut chain = 0;
        while let Some((op, prec)) = binop(self.peek()) {
            if prec < min {
                break;
            }
            let span = self.span();
            if prec == 3 && last == 3 {
                return Err(err("E0108", span, "solishtirish zanjirlanmaydi: `a < b and b < c` deb yozing"));
            }
            if bare_not && prec >= 3 {
                return Err(err("E0108", span, "`not` bilan qavs kerak: `not (a == b)`"));
            }
            chain += 1;
            if chain > 4 * MAX_DEPTH {
                return Err(err("E0106", span, "ifoda juda uzun"));
            }
            self.next();
            let rhs = self.deeper(|p| p.binary(prec + 1))?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), span };
            last = prec;
            bare_not = false;
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> R<Expr> {
        let span = self.span();
        let op = match self.peek() {
            Tok::P("-") => UnOp::Neg,
            Tok::P("not") => UnOp::Not,
            Tok::P("~") => UnOp::BitNot,
            _ => return self.postfix(),
        };
        self.next();
        if op == UnOp::Neg && *self.peek() == Tok::Int(i64::MIN) {
            self.next();
            return Ok(Expr { kind: ExprKind::Int(i64::MIN), span });
        }
        let e = self.deeper(|p| p.unary())?;
        Ok(match (op, e.kind) {
            (UnOp::Neg, ExprKind::Int(v)) if v != i64::MIN => Expr { kind: ExprKind::Int(-v), span },
            (UnOp::Neg, ExprKind::Float(v)) => Expr { kind: ExprKind::Float(-v), span },
            (op, kind) => Expr { kind: ExprKind::Unary(op, Box::new(Expr { kind, span: e.span })), span },
        })
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        let mut chain = 0;
        loop {
            chain += 1;
            if chain > 4 * MAX_DEPTH {
                return Err(err("E0106", self.span(), "ifoda juda uzun"));
            }
            let span = self.span();
            if self.eat(".") {
                let n = self.ident("maydon yoki metod nomi")?;
                e = Expr { span: n.span, kind: ExprKind::Field(Box::new(e), n) };
            } else if self.eat("[") {
                let i = self.expr()?;
                self.expect("]")?;
                e = Expr { span, kind: ExprKind::Index(Box::new(e), Box::new(i)) };
            } else if self.eat("(") {
                let args = self.comma_list(")", |p| {
                    let amp = p.eat("&");
                    let mut name = None;
                    if !amp && *p.peek_at(1) == Tok::P(":") {
                        name = Some(p.ident("maydon nomi")?);
                        p.expect(":")?;
                    }
                    Ok(Arg { name, amp, expr: p.expr()? })
                })?;
                e = Expr { span: e.span, kind: ExprKind::Call(Box::new(e), args) };
            } else if self.eat("?") {
                e = Expr { span, kind: ExprKind::Try(Box::new(e)) };
            } else {
                return Ok(e);
            }
        }
    }

    fn primary(&mut self) -> R<Expr> {
        let span = self.span();
        let kind = match self.peek().clone() {
            Tok::Int(v) => {
                self.next();
                ExprKind::Int(fits(v, span)?)
            }
            Tok::Float(v) => {
                self.next();
                ExprKind::Float(v)
            }
            Tok::Str(parts) => {
                self.next();
                ExprKind::Str(self.str_parts(parts)?)
            }
            Tok::Ident(s) => {
                self.next();
                ExprKind::Name(s)
            }
            Tok::P("true") => {
                self.next();
                ExprKind::Bool(true)
            }
            Tok::P("false") => {
                self.next();
                ExprKind::Bool(false)
            }
            Tok::P("(") => {
                self.next();
                let e = self.expr()?;
                self.expect(")")?;
                return Ok(e);
            }
            Tok::P("[") => {
                self.next();
                ExprKind::List(self.comma_list("]", |p| p.expr())?)
            }
            Tok::P("{") => {
                self.next();
                let mut items = Vec::new();
                loop {
                    self.skip_nl();
                    if self.eat("}") {
                        break;
                    }
                    let k = self.expr()?;
                    self.expect(":")?;
                    items.push((k, self.expr()?));
                    self.skip_nl();
                    if !self.eat(",") && !self.is("}") {
                        return self.unexpected("`,` yoki `}`");
                    }
                }
                ExprKind::Map(items)
            }
            Tok::P("if") => return self.if_expr(),
            Tok::P("fn") => {
                self.next();
                if let Tok::Ident(n) = self.peek() {
                    let msg = format!("funksiya ichida nomli funksiya yozilmaydi: `let {n} = fn(...) {{ ... }}` deb yozing");
                    return Err(err("E0107", self.span(), msg));
                }
                self.expect("(")?;
                let params = self.comma_list(")", |p| {
                    if p.is("inout") {
                        return Err(err("E0311", p.span(), "nomsiz funksiyada `inout` parametr bo'lmaydi"));
                    }
                    let name = p.ident("parametr nomi")?;
                    let ty = if p.eat(":") { Some(p.type_expr()?) } else { None };
                    Ok(Param { name, ty, inout: false, cty: None })
                })?;
                let ret = if self.eat("->") { Some(self.type_expr()?) } else { None };
                let arrow = self.eat("=>");
                let body = if arrow { self.arrow_body()? } else { self.block()? };
                ExprKind::Closure(Box::new(Closure { params, ret, body, arrow }))
            }
            Tok::P("match") => {
                self.next();
                let e = self.expr()?;
                ExprKind::Match(Box::new(e), self.arms(|p| p.expr())?)
            }
            _ => return self.unexpected("ifoda"),
        };
        Ok(Expr { kind, span })
    }

    /// `fn(x) => ifoda` ning tanasi.
    fn arrow_body(&mut self) -> R<Vec<Stmt>> {
        let span = self.span();
        let brace = self.is("{");
        match self.deeper(|p| p.expr()) {
            Ok(e) => Ok(vec![Stmt { kind: StmtKind::Return(Some(e)), span }]),
            Err(d) if d.code == "E0107" && brace => {
                let msg = "`=>` dan keyin bitta ifoda yoziladi. Bir nechta gap uchun `=>` siz yozing: `fn(x) { ... }`";
                Err(err("E0107", span, msg))
            }
            Err(d) => Err(d),
        }
    }

    fn if_expr(&mut self) -> R<Expr> {
        let span = self.expect("if")?;
        let pat = self.let_pattern();
        let c = self.expr()?;
        let a = self.braced()?;
        self.skip_nl();
        if !self.is("else") {
            return self.unexpected("`if` ifodasida `else`");
        }
        self.next();
        let b = if self.is("if") { self.deeper(|p| p.if_expr())? } else { self.braced()? };
        let kind = match pat {
            Some(pat) => {
                let rest = Pat { kind: PatKind::Wild, span: pat.span };
                ExprKind::Match(Box::new(c), vec![(pat, a), (rest, b)])
            }
            None => ExprKind::If(Box::new(c), Box::new(a), Box::new(b)),
        };
        Ok(Expr { kind, span })
    }

    fn braced(&mut self) -> R<Expr> {
        self.expect("{")?;
        self.skip_nl();
        let e = self.expr()?;
        self.skip_nl();
        self.expect("}")?;
        Ok(e)
    }

    fn str_parts(&mut self, parts: Vec<Part>) -> R<Vec<StrPart>> {
        let mut out = Vec::new();
        for part in parts {
            out.push(match part {
                Part::Lit(s) => StrPart::Lit(s),
                Part::Expr(toks) => {
                    let mut sub = Parser { toks, i: 0, depth: self.depth };
                    let e = sub.expr()?;
                    if *sub.peek() != Tok::Eof {
                        return sub.unexpected("`}`");
                    }
                    StrPart::Expr(e)
                }
            });
        }
        Ok(out)
    }
}
