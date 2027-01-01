//! Tipli IR dan C kod: monomorfizatsiya, hisoblash tartibi va xotira hisobi shu yerda.
//!
//! Qoidalar:
//! - har ifoda alohida C o'zgaruvchisiga hisoblanadi, shuning uchun tartib doim chapdan o'ngga;
//! - qiymat yo "egalik" (bo'shatish shart), yo "qarz" (egasi boshqa joyda) bo'ladi;
//! - `frames` hozir tirik egalik qiymatlarini saqlaydi: `return`, `break`, `?` ularni bo'shatadi.

use crate::diag::{Diag, LINE_BITS, Span, err};
use crate::hoist::{Scan, key};
use crate::modules::STD_C;
use crate::tir::*;
use crate::types::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const BASE: &str = include_str!("../../runtime/raven_rt.h");
const LIST: &str = include_str!("../../runtime/list.h");
const MAP: &str = include_str!("../../runtime/map.h");
const CHAN: &str = include_str!("../../runtime/chan.h");

macro_rules! w {
    ($dst:expr, $($t:tt)*) => { {
        // Avval matn: argumentlar `self` ni o'zgartirishi mumkin.
        let line = format!($($t)*);
        $dst.push_str(&line);
        $dst.push('\n');
    } };
}

#[derive(Clone)]
struct Val {
    c: String,
    ty: Type,
    /// `c` freymda ro'yxatdan o'tgan vaqtinchalik qiymat.
    owned: bool,
    /// Shu gapdagi keyingi o'zgarishlar bu qiymatga ta'sir qilmaydi.
    stable: bool,
    /// O'zgarmas lokal yoki parametrga tegishli: ko'rinish sohasi davomida tirik.
    long: bool,
}

enum Place {
    Var(String),
    Field(Box<Place>, usize),
    /// Oxirgisi: sikl oldidan tekshirilgan ro'yxat.
    Index(Box<Place>, Type, Val, u32, Option<Fast>),
}

/// Sikl oldidan tekshirilgan ro'yxat ko'rsatkichi: siklning tez nusxasida ishlatiladi.
#[derive(Clone)]
struct Fast {
    key: String,
    c: String,
    /// Shu sikl o'zgaruvchisi bo'yicha indeks doim chegarada.
    range: Option<usize>,
    /// Yozish mumkin: ro'yxat va unga olib boruvchilar yagona egali.
    uniq: bool,
}

struct Loop {
    id: usize,
    depth: usize,
}

struct Gen<'a> {
    p: &'a Program,
    debug: bool,
    tests: bool,
    /// Fayl nomlari, C satr literali sifatida.
    files: Vec<String>,
    mangled: HashMap<Type, String>,
    /// Ro'yxatga olingan tiplar, topilish tartibida.
    types: Vec<Type>,
    boxed: HashMap<(Type, usize, usize), bool>,
    ops: HashSet<(&'static str, Type)>,
    op_queue: Vec<(&'static str, Type)>,
    lits: HashMap<String, usize>,
    lit_src: String,
    /// `spawn` uchun oqim funksiyalari.
    spawns: String,
    spawned: usize,
    /// Funksiya qiymatlari uchun chiqarilgan obyektlar (`o_`) va closure muhitlari (`cap_`).
    objects: HashSet<String>,
    /// Uchinchisi: qaysi `Json` parametrlar o'rniga tayyor matn beriladi (`jsontext`).
    fns: HashMap<(usize, Vec<Type>, u64), String>,
    fn_queue: Vec<(usize, Vec<Type>, u64)>,
    text_params: Vec<u64>,
    too_deep: Option<u32>,
    /// Generik funksiya `Result[void]` ichidagi `void` ni qiymat qilib ishlatgan qator.
    void_value: Option<u32>,
    /// `rc` javoblari.
    counted: HashMap<Type, bool>,
    // Joriy funksiya.
    f: &'a TFn,
    targs: Vec<Type>,
    texts: u64,
    ret: Type,
    out: String,
    frames: Vec<Vec<(String, Type)>>,
    owned_locals: HashSet<usize>,
    /// Shu buyruqdan keyin bu blokda uchramaydigan lokallar (`send` va `spawn` uchun).
    dying: Vec<usize>,
    loops: Vec<Loop>,
    fast: Vec<Fast>,
    tmp: usize,
    line: u32,
}

/// Faqat C chiqarishda topiladigan xato.
pub fn check(p: &Program) -> Option<Diag> {
    let main = p.main.and_then(|_| emit(p, false, false).err());
    main.or_else(|| if p.tests.is_empty() { None } else { emit(p, false, true).err() })
}

/// `tests`: dastur o'rniga testlar, birinchi argument qaysi biri ishlashini aytadi.
pub fn emit(p: &Program, debug: bool, tests: bool) -> Result<String, Diag> {
    let mut g = Gen {
        p,
        debug,
        files: p.files.iter().map(|f| c_str(f.as_bytes())).collect(),
        mangled: HashMap::new(),
        types: vec![],
        boxed: HashMap::new(),
        ops: HashSet::new(),
        op_queue: vec![],
        lits: HashMap::new(),
        lit_src: String::new(),
        spawns: String::new(),
        spawned: 0,
        objects: HashSet::new(),
        fns: HashMap::new(),
        fn_queue: vec![],
        text_params: crate::jsontext::text_params(p),
        too_deep: None,
        void_value: None,
        counted: HashMap::new(),
        f: &p.fns[0],
        tests,
        targs: vec![],
        texts: 0,
        ret: Type::Void,
        out: String::new(),
        frames: vec![],
        owned_locals: HashSet::new(),
        dying: vec![],
        loops: vec![],
        fast: vec![],
        tmp: 0,
        line: 1,
    };
    g.program()
}

fn c_str(b: &[u8]) -> String {
    let mut s = String::from("\"");
    for &c in b {
        match c {
            b' '..=b'~' if !matches!(c, b'"' | b'\\' | b'?') => s.push(c as char),
            _ => {
                let _ = write!(s, "\\{c:03o}");
            }
        }
    }
    s.push('"');
    s
}

/// `json_write_str` bilan bir xil yozuv.
fn json_quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0'..='\x1f' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

/// C'dagi `JsonKey`: nom va uzunligi.
fn json_key(name: &str) -> String {
    format!("{{{}, {}}}", c_str(name.as_bytes()), name.len())
}

/// Shablondan bitta bo'lim: bog'liqliklar va matn.
fn section(tpl: &'static str, name: &str) -> (Vec<&'static str>, &'static str) {
    for part in tpl.split("//# ").skip(1) {
        let (head, body) = part.split_once('\n').unwrap();
        let mut words = head.split_whitespace();
        if words.next() == Some(name) {
            return (words.collect(), body);
        }
    }
    panic!("shablonda `{name}` bo'limi yo'q");
}

/// Modul nomi bilan: `util.Point` -> `util_Point`, bir xil nomli ikkinchi modulda `util#2.Point` -> `util_2_Point`.
fn c_name(n: &str) -> String {
    n.replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

fn is_err(t: &Type, variant: usize) -> bool {
    variant == 1 && matches!(t, Type::Enum(RESULT, _))
}

fn has_ref(e: &TExpr) -> bool {
    e.any(&|e| matches!(e.kind, TKind::Ref(_)))
}

/// Ifoda `root` o'zgaruvchisini `&` orqali o'zgartirishi mumkin.
fn changes(e: &TExpr, root: Option<usize>) -> bool {
    e.any(&|e| matches!(&e.kind, TKind::Ref(x) if x.root() == root))
}

/// `x = x + a + b` dagi `[a, b]`. `x` o'zgaruvchi yoki uning maydoni; qo'shiluvchilar `x` ga tegmaydi.
fn self_append<'a>(place: &TExpr, rhs: &'a TExpr) -> Option<Vec<&'a TExpr>> {
    fn same(a: &TExpr, b: &TExpr) -> bool {
        match (&a.kind, &b.kind) {
            (TKind::Local(i), TKind::Local(j)) => i == j,
            (TKind::Field(a, i), TKind::Field(b, j)) => i == j && same(a, b),
            _ => false,
        }
    }
    let mut adds = Vec::new();
    let mut e = rhs;
    while let TKind::Binary(BinOp::Add, a, b) = &e.kind {
        adds.push(&**b);
        e = a;
    }
    let root = place.root();
    let free = |e: &&TExpr| !e.any(&|e| matches!(e.kind, TKind::Local(i) if Some(i) == root));
    if adds.is_empty() || !same(place, e) || !adds.iter().all(free) {
        return None;
    }
    adds.reverse();
    Some(adds)
}

impl<'a> Gen<'a> {
    // ---- Tiplar ----

    /// Funksiya ichidagi tipni aniq tipga aylantiradi.
    fn ty(&self, t: &Type) -> Type {
        match t {
            Type::Var(v) => self.f.vars[*v].as_ref().map_or(Type::Int, |t| self.ty(t)),
            Type::Param(i) => self.targs[*i].clone(),
            t => t.map(&mut |t| self.ty(t)),
        }
    }

    fn mangle(&mut self, t: &Type) -> String {
        if let Some(m) = self.mangled.get(t) {
            return m.clone();
        }
        if t.size() > MAX_SIZE {
            self.too_deep.get_or_insert(self.line);
            return "int".into();
        }
        let args = |g: &mut Self, a: &[Type]| a.iter().map(|t| format!("_{}", g.mangle(t))).collect::<String>();
        let m = match t {
            Type::Int | Type::Never | Type::Err | Type::Param(_) | Type::Var(_) => "int".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "str".into(),
            Type::Void => "void".into(),
            Type::List(e) => format!("L_{}", self.mangle(e)),
            Type::Chan(e) => format!("C_{}", self.mangle(e)),
            Type::Ptr => "ptr".into(),
            Type::Map(k, v) => format!("M_{}_{}", self.mangle(k), self.mangle(v)),
            Type::Struct(i, a) => format!("S{i}{}{}", c_name(&self.p.defs.structs[*i].name), args(self, a)),
            Type::Enum(i, a) => format!("E{i}{}{}", c_name(&self.p.defs.enums[*i].name), args(self, a)),
            Type::Fn(p, r) => format!("F{}{}_{}", p.len(), args(self, p), self.mangle(r)),
        };
        // `void` faqat `Result[void]` da va funksiya natijasida bo'ladi.
        match t {
            Type::List(e) | Type::Chan(e) => self.no_void(e),
            Type::Map(_, v) => self.no_void(v),
            Type::Struct(_, a) => a.iter().for_each(|t| self.no_void(t)),
            Type::Enum(i, a) if *i != RESULT => a.iter().for_each(|t| self.no_void(t)),
            Type::Fn(p, _) => p.iter().for_each(|t| self.no_void(t)),
            _ => {}
        }
        // Rekursiv tipda ichki chaqiruv uni allaqachon ro'yxatga olgan bo'lishi mumkin.
        if self.mangled.insert(t.clone(), m.clone()).is_some() {
            return m;
        }
        // `too_deep` dan keyin faqat xato chiqadi: qolgan tiplar soni eksponensial bo'lishi mumkin.
        if self.too_deep.is_none() && !matches!(m.as_str(), "int" | "float" | "bool" | "str" | "void" | "ptr") {
            self.types.push(t.clone());
            self.op("core", t);
            // Tarkibidagi tiplar ham kerak bo'ladi.
            match t {
                Type::Struct(i, a) => {
                    for f in self.p.defs.structs[*i].fields.clone() {
                        self.mangle(&f.1.subst(a));
                    }
                }
                Type::Enum(i, a) => {
                    for v in 0..self.p.defs.enums[*i].variants.len() {
                        for f in self.p.defs.payload(*i, a, v) {
                            self.mangle(&f);
                        }
                    }
                }
                _ => {}
            }
        }
        m
    }

    fn no_void(&mut self, t: &Type) {
        if *t == Type::Void {
            self.void_value.get_or_insert(self.line);
        }
    }

    fn cty(&mut self, t: &Type) -> String {
        let m = self.mangle(t);
        match t {
            Type::Float => "double".into(),
            Type::Bool => "bool".into(),
            Type::Str => "RvStr*".into(),
            Type::Void => "void".into(),
            Type::Ptr => "void*".into(),
            Type::List(_) | Type::Map(..) | Type::Chan(_) | Type::Fn(..) => format!("{m}*"),
            Type::Struct(..) | Type::Enum(..) => m,
            _ => "int64_t".into(),
        }
    }

    /// Yordamchi funksiyani (`eq`, `show`, ...) talab qiladi va nomini qaytaradi.
    fn op(&mut self, op: &'static str, t: &Type) -> String {
        self.no_void(t);
        if matches!(t, Type::List(_) | Type::Map(..) | Type::Chan(_) | Type::Struct(..) | Type::Enum(..) | Type::Fn(..))
            && !self.ops.contains(&(op, t.clone()))
        {
            self.ops.insert((op, t.clone()));
            self.op_queue.push((op, t.clone()));
        }
        format!("{op}_{}", self.mangle(t))
    }

    /// Tip hisoblagichli qiymat saqlaydimi?
    fn rc(&mut self, t: &Type) -> bool {
        if t.size() > MAX_SIZE {
            return false; // `mangle` bu haqda xato beradi.
        }
        if let Some(b) = self.counted.get(t) {
            return *b;
        }
        let b = match t {
            Type::Str | Type::List(_) | Type::Map(..) | Type::Chan(_) | Type::Fn(..) => true,
            Type::Struct(i, a) => {
                let fs: Vec<Type> = self.p.defs.structs[*i].fields.iter().map(|f| f.1.subst(a)).collect();
                fs.iter().any(|f| self.rc(f))
            }
            Type::Enum(i, a) => (0..self.p.defs.enums[*i].variants.len()).any(|v| {
                let fs = self.p.defs.payload(*i, a, v);
                fs.iter().enumerate().any(|(k, f)| self.is_boxed(t, v, k) || self.rc(f))
            }),
            _ => false,
        };
        self.counted.insert(t.clone(), b);
        b
    }

    /// Enum maydoni shu enumni qiymat sifatida o'z ichiga olsa, u heap'da turadi.
    /// `Result` xatosi ham: xato kam bo'ladi, `Result[int]` esa ikki registrga sig'ishi kerak.
    fn is_boxed(&mut self, t: &Type, variant: usize, k: usize) -> bool {
        if is_err(t, variant) {
            return true;
        }
        let key = (t.clone(), variant, k);
        if let Some(b) = self.boxed.get(&key) {
            return *b;
        }
        let Type::Enum(i, a) = t else { return false };
        let f = self.p.defs.payload(*i, a, variant)[k].clone();
        let b = self.by_value(&f, t, &mut vec![]);
        self.boxed.insert(key, b);
        b
    }

    /// Xato hamma `Result` da bitta tipda turadi: `?` uni nusxalamay uzatadi.
    fn box_name(&self, t: &Type, variant: usize, k: usize) -> String {
        if is_err(t, variant) { "Box_err".into() } else { format!("Box_{}_{variant}_{k}", self.mangled[t]) }
    }

    fn by_value(&self, from: &Type, target: &Type, seen: &mut Vec<Type>) -> bool {
        if from == target {
            return true;
        }
        if seen.contains(from) || from.size() > MAX_SIZE {
            return false;
        }
        seen.push(from.clone());
        match from {
            Type::Struct(i, a) => {
                self.p.defs.structs[*i].fields.iter().any(|f| self.by_value(&f.1.subst(a), target, seen))
            }
            Type::Enum(i, a) => (0..self.p.defs.enums[*i].variants.len())
                .any(|v| self.p.defs.payload(*i, a, v).iter().any(|f| self.by_value(f, target, seen))),
            _ => false,
        }
    }

    // ---- Butun dastur ----

    /// `main` yoki testni chaqirish.
    fn entry(&mut self, id: usize) -> String {
        let (f, ret) = (self.fn_name(id, vec![]), self.p.fns[id].ret.clone());
        if ret == Type::Void {
            return format!("{f}();");
        }
        let m = self.mangle(&ret);
        format!(
            "{{ {m} r = {f}();\n    if (r.tag == 1) {{\n        rv_flush();\n        \
             RvStr* s = r.u.v1.f0->v.f0;\n        rv_write_all(2, \"xato: \", 6);\n        \
             rv_write_all(2, s->data, (size_t)s->len);\n        rv_write_all(2, \"\\n\", 1);\n        \
             rv_exit(1);\n    }} }}"
        )
    }

    fn program(&mut self) -> Result<String, Diag> {
        let roots: Vec<usize> =
            if self.tests { self.p.tests.iter().map(|t| t.0).collect() } else { self.p.main.into_iter().collect() };
        let roots: Vec<String> = roots.into_iter().map(|id| self.entry(id)).collect();
        // `json.h` ularni dastur o'zi ishlatmasa ham chaqiradi.
        if let Some(i) = self.p.json {
            let j = Type::Enum(i, vec![]);
            self.op("core", &list(j.clone()));
            self.op("core", &Type::Map(Box::new(Type::Str), Box::new(j)));
        }
        let mut bodies = String::new();
        let mut helpers = String::new();
        loop {
            if let Some(line) = self.too_deep {
                let msg = "generik tip cheksiz o'sib ketdi: o'zini kattaroq tip bilan chaqirmoqda";
                return Err(err("E0601", Span::from_loc(line), msg));
            }
            if let Some(line) = self.void_value {
                let msg = "generik funksiya `Result[void]` bilan chaqirilgan, lekin bu yerda ichidagi qiymatni ishlatadi: `void` qiymat emas";
                return Err(err("E0211", Span::from_loc(line), msg));
            }
            if let Some((id, targs, texts)) = self.fn_queue.pop() {
                bodies.push_str(&self.function(id, targs, texts));
            } else if let Some((op, t)) = self.op_queue.pop() {
                helpers.push_str(&self.helper(op, &t));
            } else {
                break;
            }
        }
        let body = if self.tests {
            // Fayl paydo bo'lsa, test oxirigacha borgan: `os.exit(0)` uni o'tgan qilib ko'rsatmaydi.
            let cases: Vec<String> = roots.iter().enumerate().map(|(i, r)| format!("case {i}: {r} break;")).collect();
            format!(
                "int n = atoi(rv_argv[1]); rv_argc = 1;\n    switch (n) {{\n    {}\n    }}\n    \
                 FILE* f = fopen(rv_argv[2], \"w\");\n    if (f) fclose(f);",
                cases.join("\n    ")
            )
        } else {
            roots.concat()
        };
        let entry = format!("static void rv_main(void) {{\n    {body}\n}}\n");
        let (top, std) = self.headers();
        let types = self.type_defs();
        let mut protos = String::new();
        for l in helpers.lines().chain(bodies.lines()).chain(self.spawns.lines()) {
            if l.starts_with("static ")
                && let Some((sig, _)) = l.split_once(") {")
            {
                w!(protos, "{sig});");
            }
        }
        Ok(format!(
            "{top}{BASE}\n{types}\n{}\n{protos}\n{std}\n{helpers}\n{}\n{bodies}\n{entry}",
            self.lit_src, self.spawns
        ))
    }

    fn type_defs(&mut self) -> String {
        let types = self.types.clone();
        let mut out = String::new();
        for t in &types {
            let m = self.mangle(t);
            w!(out, "typedef struct {m} {m};");
        }
        for t in &types {
            if let Type::Fn(p, r) = t {
                let (m, r) = (self.mangle(t), self.cty(r));
                let p: String = p.iter().map(|t| format!(", {}", self.cty(t))).collect();
                // `drop` bo'sh bo'lsa, obyekt statik va o'zgarmas: hamma oqimga umumiy.
                w!(out, "struct {m} {{\n    int64_t rc;\n    {r} (*call)({m}*{p});\n    void (*drop)({m}*);\n    {m}* (*dup)({m}*);\n}};");
            }
        }
        let mut done = HashSet::new();
        for t in &types {
            self.value_def(t, &mut done, &mut out);
        }
        let mut err_box = false;
        for t in &types {
            if let Type::Enum(i, a) = t {
                for v in 0..self.p.defs.enums[*i].variants.len() {
                    for (k, f) in self.p.defs.payload(*i, a, v).iter().enumerate() {
                        if self.is_boxed(t, v, k) && !(is_err(t, v) && std::mem::replace(&mut err_box, true)) {
                            w!(out, "struct {} {{ int64_t rc; {} v; }};", self.box_name(t, v, k), self.cty(f));
                        }
                    }
                }
            }
            if matches!(t, Type::List(_) | Type::Map(..) | Type::Chan(_)) {
                out.push_str(&self.template(t, "type"));
            }
        }
        out
    }

    /// Struct va enumlar qiymat bo'yicha bog'liqlik tartibida chiqadi.
    fn value_def(&mut self, t: &Type, done: &mut HashSet<Type>, out: &mut String) {
        if !matches!(t, Type::Struct(..) | Type::Enum(..)) || !done.insert(t.clone()) {
            return;
        }
        let m = self.mangle(t);
        let mut s = String::new();
        match t {
            Type::Struct(i, a) => {
                w!(s, "struct {m} {{");
                for (k, f) in self.p.defs.structs[*i].fields.clone().iter().enumerate() {
                    let f = f.1.subst(a);
                    self.value_def(&f, done, out);
                    w!(s, "    {} f{k};", self.cty(&f));
                }
                w!(s, "}};");
            }
            Type::Enum(i, a) => {
                w!(s, "struct {m} {{\n    int32_t tag;");
                let n = self.p.defs.enums[*i].variants.len();
                let payloads: Vec<_> = (0..n).map(|v| self.p.defs.payload(*i, a, v)).collect();
                if payloads.iter().any(|p| !p.is_empty()) {
                    w!(s, "    union {{");
                    for (v, p) in payloads.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
                        let mut fs = String::new();
                        for (k, f) in p.iter().enumerate() {
                            if self.is_boxed(t, v, k) {
                                let _ = write!(fs, "struct {}* f{k}; ", self.box_name(t, v, k));
                            } else {
                                self.value_def(f, done, out);
                                let _ = write!(fs, "{} f{k}; ", self.cty(f));
                            }
                        }
                        w!(s, "        struct {{ {fs}}} v{v};");
                    }
                    w!(s, "    }} u;");
                }
                w!(s, "}};");
                // Union ichidagi struct Box_... ko'rsatkichlari fayl darajasida ko'rinishi uchun.
                for (v, p) in payloads.iter().enumerate() {
                    for k in 0..p.len() {
                        if self.is_boxed(t, v, k) {
                            w!(out, "struct {};", self.box_name(t, v, k));
                        }
                    }
                }
            }
            _ => {}
        }
        out.push_str(&s);
    }

    fn template(&mut self, t: &Type, name: &str) -> String {
        let (tpl, vars): (_, Vec<(&str, Type)>) = match t {
            Type::List(e) => {
                let e = (**e).clone();
                let by = Type::Fn(vec![e.clone(), e.clone()], Box::new(Type::Bool));
                (LIST, vec![("@E", e.clone()), ("@O", option(e)), ("@F", by)])
            }
            Type::Map(k, v) => {
                let (k, v) = ((**k).clone(), (**v).clone());
                let more = [("@LK", list(k.clone())), ("@LV", list(v.clone())), ("@O", option(v.clone()))];
                (MAP, more.into_iter().chain([("@K", k), ("@V", v)]).collect())
            }
            Type::Chan(e) => (CHAN, vec![("@E", (**e).clone()), ("@O", option((**e).clone())), ("@C", t.clone())]),
            _ => unreachable!(),
        };
        let (deps, body) = section(tpl, name);
        for d in deps {
            let (who, op) = d.split_once('.').unwrap();
            let ty = vars.iter().find(|v| v.0 == who).unwrap().1.clone();
            self.op(op, &ty);
        }
        let mut s = body.replace("@SORT\n", if body.contains("@SORT") { section(LIST, "sort_body").1 } else { "" });
        let m = self.mangle(t);
        match t {
            Type::List(e) => {
                s = s.replace("@T", &self.cty(e)).replace("@L", &m);
            }
            Type::Chan(e) => {
                s = s.replace("@T", &self.cty(e)).replace("@C", &m);
            }
            Type::Map(k, v) => {
                s = s.replace("@KT", &self.cty(k)).replace("@VT", &self.cty(v)).replace("@M", &m);
            }
            _ => {}
        }
        for (n, ty) in vars {
            if s.contains(n) {
                s = s.replace(n, &self.mangle(&ty));
            }
        }
        s
    }

    /// Tip uchun yordamchi funksiya matni.
    fn helper(&mut self, op: &'static str, t: &Type) -> String {
        let m = self.mangle(t);
        let mut s = String::new();
        match op {
            "json" | "unjson" => self.json_helper(op, t, &m, &mut s),
            "jsonw" => self.json_writer(t, &m, &mut s),
            "toc" | "ofc" => self.c_converter(op, t, &m, &mut s),
            "read" => self.json_reader(t, &m, &mut s),
            "give" if matches!(t, Type::Struct(..) | Type::Enum(..) | Type::Fn(..)) => self.giver(t, &m, &mut s),
            // Umumiy qism uchun.
            "give" => _ = self.op("dup", t),
            _ => {}
        }
        if !s.is_empty() {
            return s;
        }
        match t {
            Type::List(_) | Type::Map(..) | Type::Chan(_) => return self.template(t, op),
            Type::Fn(..) => {
                if op == "core" {
                    w!(s, "static inline {m}* retain_{m}({m}* f) {{\n    if (f->drop) f->rc++;\n    return f;\n}}");
                    w!(s, "static inline void release_{m}({m}* f) {{\n    if (f->drop && --f->rc == 0) f->drop(f);\n}}");
                } else if op == "show" {
                    w!(s, "static void show_{m}(RvStr** b, {m}* f, bool quoted) {{\n    rv_puts(b, \"fn\");\n}}");
                } else if op == "dup" {
                    w!(s, "static inline {m}* dup_{m}({m}* f) {{\n    return f->dup ? f->dup(f) : f;\n}}");
                }
            }
            Type::Struct(i, a) => {
                let info = self.p.defs.structs[*i].clone();
                let fs: Vec<Type> = info.fields.iter().map(|f| f.1.subst(a)).collect();
                match op {
                    "core" => {
                        w!(s, "static inline {m} retain_{m}({m} x) {{");
                        for (k, f) in fs.iter().enumerate() {
                            if self.rc(f) {
                                w!(s, "    retain_{}(x.f{k});", self.mangle(f));
                            }
                        }
                        w!(s, "    return x;\n}}\nstatic inline void release_{m}({m} x) {{");
                        for (k, f) in fs.iter().enumerate() {
                            if self.rc(f) {
                                w!(s, "    release_{}(x.f{k});", self.mangle(f));
                            }
                        }
                        w!(s, "}}");
                    }
                    "eq" => {
                        w!(s, "static bool eq_{m}({m} a, {m} b) {{");
                        for (k, f) in fs.iter().enumerate() {
                            w!(s, "    if (!{}(a.f{k}, b.f{k})) return false;", self.op("eq", f));
                        }
                        w!(s, "    return true;\n}}");
                    }
                    "hash" => {
                        w!(s, "static uint64_t hash_{m}({m} x) {{\n    uint64_t h = RV_K2;");
                        for (k, f) in fs.iter().enumerate() {
                            w!(s, "    h = rv_mix(h ^ {}(x.f{k}), RV_K1);", self.op("hash", f));
                        }
                        w!(s, "    return h;\n}}");
                    }
                    "dup" => {
                        w!(s, "static {m} dup_{m}({m} x) {{");
                        for (k, f) in fs.iter().enumerate() {
                            if self.rc(f) {
                                w!(s, "    x.f{k} = {}(x.f{k});", self.op("dup", f));
                            }
                        }
                        w!(s, "    return x;\n}}");
                    }
                    "show" => {
                        w!(s, "static void show_{m}(RvStr** b, {m} x, bool quoted) {{");
                        w!(s, "    rv_puts(b, \"{}(\");", info.name.rsplit('.').next().unwrap());
                        for (k, f) in fs.iter().enumerate() {
                            let sep = if k > 0 { ", " } else { "" };
                            let when = if (*i, k) == (ERROR, ERROR_CODE) { format!("if (x.f{k}) ") } else { String::new() };
                            w!(s, "    {when}rv_puts(b, \"{sep}{}: \");", info.fields[k].0);
                            w!(s, "    {when}{}(b, x.f{k}, true);", self.op("show", f));
                        }
                        w!(s, "    rv_putc(b, ')');\n}}");
                    }
                    _ => unreachable!("{op}"),
                }
            }
            Type::Enum(i, a) => self.enum_helper(op, t, *i, a, &m, &mut s),
            _ => {}
        }
        s
    }

    fn enum_helper(&mut self, op: &'static str, t: &Type, id: usize, a: &[Type], m: &str, s: &mut String) {
        let names: Vec<String> = self.p.defs.enums[id].variants.iter().map(|v| v.0.clone()).collect();
        let payloads: Vec<Vec<Type>> = (0..names.len()).map(|v| self.p.defs.payload(id, a, v)).collect();
        // Har variant uchun `case`.
        let cases = |g: &mut Self, s: &mut String, f: &mut dyn FnMut(&mut Self, &mut String, usize)| {
            for v in 0..names.len() {
                w!(s, "    case {v}:");
                f(g, s, v);
                w!(s, "        break;");
            }
        };
        match op {
            "core" => {
                for (v, p) in payloads.iter().enumerate() {
                    let ps: Vec<_> = p.iter().enumerate().map(|(k, f)| format!("{} p{k}", self.cty(f))).collect();
                    let ps = if ps.is_empty() { "void".into() } else { ps.join(", ") };
                    w!(s, "static inline {m} mk_{m}_{v}({ps}) {{\n    {m} x;\n    x.tag = {v};");
                    for k in 0..p.len() {
                        if self.is_boxed(t, v, k) {
                            w!(s, "    x.u.v{v}.f{k} = rv_alloc(sizeof *x.u.v{v}.f{k});");
                            w!(s, "    x.u.v{v}.f{k}->rc = 1;\n    x.u.v{v}.f{k}->v = p{k};");
                        } else {
                            w!(s, "    x.u.v{v}.f{k} = p{k};");
                        }
                    }
                    w!(s, "    return x;\n}}");
                }
                let rc = self.rc(t);
                w!(s, "static inline {m} retain_{m}({m} x) {{");
                if rc {
                    w!(s, "    switch (x.tag) {{");
                    cases(self, s, &mut |g, s, v| {
                        for (k, f) in payloads[v].iter().enumerate() {
                            if g.is_boxed(t, v, k) {
                                w!(s, "        x.u.v{v}.f{k}->rc++;");
                            } else if g.rc(f) {
                                w!(s, "        retain_{}(x.u.v{v}.f{k});", g.mangle(f));
                            }
                        }
                    });
                    w!(s, "    }}");
                }
                let deep = |g: &mut Self, v, k| g.is_boxed(t, v, k) && !is_err(t, v);
                let deep = payloads.iter().enumerate().any(|(v, p)| (0..p.len()).any(|k| deep(self, v, k)));
                let inline = if deep { "" } else { "inline " };
                w!(s, "    return x;\n}}\nstatic {inline}void release_{m}({m} x) {{");
                if rc {
                    w!(s, "    switch (x.tag) {{");
                    cases(self, s, &mut |g, s, v| {
                        for (k, f) in payloads[v].iter().enumerate() {
                            if g.is_boxed(t, v, k) {
                                w!(s, "        if (--x.u.v{v}.f{k}->rc == 0) {{");
                                w!(s, "            release_{}(x.u.v{v}.f{k}->v);", g.mangle(f));
                                w!(s, "            free(x.u.v{v}.f{k});\n        }}");
                            } else if g.rc(f) {
                                w!(s, "        release_{}(x.u.v{v}.f{k});", g.mangle(f));
                            }
                        }
                    });
                    w!(s, "    }}");
                }
                w!(s, "}}");
            }
            "eq" => {
                w!(s, "static bool eq_{m}({m} a, {m} b) {{\n    if (a.tag != b.tag) return false;\n    switch (a.tag) {{");
                cases(self, s, &mut |g, s, v| {
                    for (k, f) in payloads[v].iter().enumerate() {
                        let p = g.payload_path("", t, v, k);
                        w!(s, "        if (!{}(a{p}, b{p})) return false;", g.op("eq", f));
                    }
                });
                w!(s, "    }}\n    return true;\n}}");
            }
            "hash" => {
                w!(s, "static uint64_t hash_{m}({m} x) {{\n    uint64_t h = rv_mix((uint64_t)x.tag ^ RV_K2, RV_K1);");
                w!(s, "    switch (x.tag) {{");
                cases(self, s, &mut |g, s, v| {
                    for (k, f) in payloads[v].iter().enumerate() {
                        let p = g.payload_path("x", t, v, k);
                        w!(s, "        h = rv_mix(h ^ {}({p}), RV_K1);", g.op("hash", f));
                    }
                });
                w!(s, "    }}\n    return h;\n}}");
            }
            "dup" => {
                w!(s, "static {m} dup_{m}({m} x) {{\n    switch (x.tag) {{");
                cases(self, s, &mut |g, s, v| {
                    let ps: Vec<String> = payloads[v]
                        .iter()
                        .enumerate()
                        .map(|(k, f)| {
                            let p = g.payload_path("x", t, v, k);
                            if g.rc(f) { format!("{}({p})", g.op("dup", f)) } else { p }
                        })
                        .collect();
                    w!(s, "        return mk_{m}_{v}({});", ps.join(", "));
                });
                w!(s, "    }}\n    return x;\n}}");
            }
            // Json o'zi JSON matni bo'lib chiqadi.
            "show" if Some(id) == self.p.json => {
                w!(s, "static void show_{m}(RvStr** b, {m} x, bool quoted) {{\n    json_write(b, x);\n}}");
            }
            "show" => {
                w!(s, "static void show_{m}(RvStr** b, {m} x, bool quoted) {{\n    switch (x.tag) {{");
                cases(self, s, &mut |g, s, v| {
                    let n = &g.p.defs.enums[id].variants[v].0;
                    w!(s, "        rv_puts(b, \"{n}\");");
                    for (k, f) in payloads[v].iter().enumerate() {
                        w!(s, "        rv_puts(b, \"{}\");", if k == 0 { "(" } else { ", " });
                        let p = g.payload_path("x", t, v, k);
                        w!(s, "        {}(b, {p}, true);", g.op("show", f));
                    }
                    if !payloads[v].is_empty() {
                        w!(s, "        rv_putc(b, ')');");
                    }
                });
                w!(s, "    }}\n}}");
            }
            _ => unreachable!("{op}"),
        }
    }

    /// `T` dan `Json` ga va `Json` dan `T` ga o'tish.
    fn json_helper(&mut self, op: &'static str, t: &Type, m: &str, s: &mut String) {
        let jt = Type::Enum(self.p.json.unwrap(), vec![]);
        let j = self.mangle(&jt);
        let c = self.cty(t);
        let (jl, jm) = (self.mangle(&list(jt.clone())), self.mangle(&Type::Map(Box::new(Type::Str), Box::new(jt.clone()))));
        let to = op == "json";
        if to {
            w!(s, "static {j} json_{m}({c} x) {{");
        } else {
            w!(s, "static bool unjson_{m}({j} j, {c}* out, RvJsonErr* e) {{");
        }
        match t {
            _ if *t == jt => {
                w!(s, "    {}", if to { format!("return retain_{j}(x);") } else { format!("*out = retain_{j}(j);\n    return true;") });
            }
            Type::List(e) => {
                let (f, ec) = (self.op(op, e), self.cty(e));
                if to {
                    w!(s, "    {jl}* r = new_{jl}(x->len);");
                    w!(s, "    for (int64_t i = 0; i < x->len; i++) r->data[r->len++] = {f}(x->data[i]);");
                    w!(s, "    return mk_{j}_5(r);");
                } else {
                    w!(s, "    if (j.tag == 4 && json_row_open(&j)) {{\n        int row = json_row;\n        json_row = 2;\n        bool ok = unjson_{m}(j, out, e);\n        json_row = row;\n        release_{j}(j);\n        return ok;\n    }}");
                    // Formada bitta belgilangan qiymat ro'yxat emas, oddiy matn bo'lib keladi.
                    w!(s, "    if (j.tag != 5 && json_soft && j.tag == 4) {{\n        {ec} v;\n        if (!{f}(j, &v, e)) return false;");
                    w!(s, "        *out = new_{m}(1);\n        (*out)->data[(*out)->len++] = v;\n        return true;\n    }}");
                    w!(s, "    if (j.tag != 5) return rv_json_want(e, j, \"ro'yxat\");\n    {jl}* a = j.u.v5.f0;");
                    w!(s, "    {m}* r = new_{m}(a->len);\n    for (int64_t i = 0; i < a->len; i++) {{\n        {ec} v;");
                    w!(s, "        if (!{f}(a->data[i], &v, e)) {{\n            release_{m}(r);");
                    w!(s, "            return rv_json_at(e, NULL, i);\n        }}\n        r->data[r->len++] = v;\n    }}");
                    w!(s, "    *out = r;\n    return true;");
                }
            }
            Type::Map(_, v) => {
                let (f, vc) = (self.op(op, v), self.cty(v));
                if to {
                    w!(s, "    {jm}* r = retain_{jm}(&empty_{jm});\n    for (int64_t i = 0; i < x->used; i++)");
                    w!(s, "        if (x->ents[i].h) set_{jm}(&r, x->ents[i].k, {f}(x->ents[i].v));\n    return mk_{j}_6(r);");
                } else {
                    w!(s, "    if (j.tag == 4 && json_row_open(&j)) {{\n        int row = json_row;\n        json_row = 2;\n        bool ok = unjson_{m}(j, out, e);\n        json_row = row;\n        release_{j}(j);\n        return ok;\n    }}");
                    w!(s, "    if (j.tag != 6) return rv_json_want(e, j, \"obyekt\");\n    {jm}* a = j.u.v6.f0;");
                    w!(s, "    {m}* r = retain_{m}(&empty_{m});\n    for (int64_t i = 0; i < a->used; i++) {{\n        {vc} v;");
                    w!(s, "        if (!a->ents[i].h) continue;\n        if (!{f}(a->ents[i].v, &v, e)) {{");
                    w!(s, "            release_{m}(r);\n            return rv_json_at(e, a->ents[i].k->data, 0);\n        }}");
                    w!(s, "        set_{m}(&r, a->ents[i].k, v);\n    }}\n    *out = r;\n    return true;");
                }
            }
            Type::Enum(OPTION, a) => {
                let (f, vc) = (self.op(op, &a[0]), self.cty(&a[0]));
                if to {
                    let p = self.payload_path("x", t, 0, 0);
                    w!(s, "    return x.tag == 0 ? {f}({p}) : mk_{j}_0();");
                } else {
                    let blank = if a[0] == Type::Str { "" } else { " || (json_soft && j.tag == 4 && j.u.v4.f0->len == 0)" };
                    w!(s, "    if (j.tag == 0{blank}) {{\n        *out = mk_{m}_1();\n        return true;\n    }}\n    {vc} v;");
                    w!(s, "    if (!{f}(j, &v, e)) return false;\n    *out = mk_{m}_0(v);\n    return true;");
                }
            }
            Type::Enum(i, _) => {
                let names: Vec<String> = self.p.defs.enums[*i].variants.iter().map(|v| c_str(v.0.as_bytes())).collect();
                w!(s, "    static const char* const names[] = {{{}}};", names.join(", "));
                if to {
                    w!(s, "    return mk_{j}_4(rv_str_of(names[x.tag], (int64_t)strlen(names[x.tag])));");
                } else {
                    w!(s, "    if (j.tag != 4) return rv_json_want(e, j, \"satr\");\n    for (int i = 0; i < {}; i++)", names.len());
                    w!(s, "        if (strcmp(names[i], j.u.v4.f0->data) == 0) {{\n            out->tag = i;\n            return true;\n        }}");
                    w!(s, "    return rv_json_variant(e, j.u.v4.f0);");
                }
            }
            Type::Struct(i, a) => {
                let info = self.p.defs.structs[*i].clone();
                let fs: Vec<Type> = info.fields.iter().map(|f| f.1.subst(a)).collect();
                if to {
                    w!(s, "    {jm}* r = retain_{jm}(&empty_{jm});");
                } else {
                    w!(s, "    if (j.tag == 4 && json_row_open(&j)) {{\n        int row = json_row;\n        json_row = 2;\n        bool ok = unjson_{m}(j, out, e);\n        json_row = row;\n        release_{j}(j);\n        return ok;\n    }}");
                    w!(s, "    if (j.tag != 6) return rv_json_want(e, j, \"obyekt\");\n    {jm}* a = j.u.v6.f0;\n    {j}* v;\n    int n = 0;");
                }
                for (k, f) in fs.iter().enumerate() {
                    let (key, g) = (self.lit(&info.fields[k].0), self.op(op, f));
                    let code = (*i, k) == (ERROR, ERROR_CODE);
                    if to {
                        let when = if code { format!("if (x.f{k}) ") } else { String::new() };
                        w!(s, "    {when}set_{jm}(&r, {key}, {g}(x.f{k}));");
                        continue;
                    }
                    w!(s, "    v = json_field(a, {key});");
                    let default = self.p.defaults.get(&(*i, k)).map(|&id| self.fn_name(id, a.clone()));
                    if let (Type::Enum(OPTION, _), None) = (f, &default) {
                        w!(s, "    if (!v) out->f{k} = mk_{}_1();\n    else", self.mangle(f));
                    } else if code {
                        w!(s, "    if (!v) out->f{k} = 0;\n    else");
                    } else {
                        let soft = match f {
                            Type::Bool => Some("false".to_string()),
                            Type::List(_) => Some(format!("new_{}(0)", self.mangle(f))),
                            _ => None,
                        };
                        if let Some(v) = &soft {
                            w!(s, "    if (!v && json_soft) out->f{k} = {v};\n    else");
                        }
                        if let (Type::Enum(OPTION, _), Some(_)) = (f, &default) {
                            w!(s, "    if (!v && json_row == 1) out->f{k} = mk_{}_1();\n    else", self.mangle(f));
                        }
                        if let Some(d) = &default {
                            w!(s, "    if (!v && json_row != 1) out->f{k} = {d}();\n    else");
                        }
                        w!(s, "    if (!v) {{\n        rv_json_missing(e);\n        goto bad;\n    }}");
                        if soft.is_some() || default.is_some() {
                            w!(s, "    else");
                        }
                    }
                    w!(s, "    if (!{g}(*v, &out->f{k}, e)) goto bad;\n    n++;");
                }
                if to {
                    w!(s, "    return mk_{j}_6(r);");
                } else {
                    w!(s, "    return true;\nbad:;\n    static const char* const names[] = {{{}}};", info.fields.iter().map(|f| c_str(f.0.as_bytes())).chain(["0".into()]).collect::<Vec<_>>().join(", "));
                    w!(s, "    switch (n) {{");
                    for k in (1..fs.len()).rev() {
                        w!(s, "    case {k}:");
                        if self.rc(&fs[k - 1]) {
                            w!(s, "        release_{}(out->f{});", self.mangle(&fs[k - 1]), k - 1);
                        }
                    }
                    w!(s, "    }}\n    return rv_json_at(e, names[n], 0);");
                }
            }
            _ => unreachable!("{t:?}"),
        }
        w!(s, "}}");
    }

    /// Egaligi bilan berilgan qiymatni boshqa oqimga tayyorlaydi (`list.h` dagi `give` kabi).
    fn giver(&mut self, t: &Type, m: &str, s: &mut String) {
        let c = self.cty(t);
        w!(s, "static {c} give_{m}({c} x) {{");
        match t {
            Type::Struct(i, a) => {
                let fs: Vec<Type> = self.p.defs.structs[*i].fields.iter().map(|f| f.1.subst(a)).collect();
                for (k, f) in fs.iter().enumerate() {
                    if self.rc(f) {
                        w!(s, "    x.f{k} = {}(x.f{k});", self.op("give", f));
                    }
                }
            }
            Type::Enum(i, a) => {
                let dup = self.op("dup", t);
                let vs: Vec<Vec<Type>> = (0..self.p.defs.enums[*i].variants.len()).map(|v| self.p.defs.payload(*i, a, v)).collect();
                w!(s, "    switch (x.tag) {{");
                for (v, fs) in vs.iter().enumerate() {
                    w!(s, "    case {v}:");
                    for k in 0..fs.len() {
                        if self.is_boxed(t, v, k) {
                            w!(s, "        if (x.u.v{v}.f{k}->rc != 1) goto copy;");
                        }
                    }
                    for (k, f) in fs.iter().enumerate() {
                        if self.rc(f) {
                            let p = self.payload_path("x", t, v, k);
                            w!(s, "        {p} = {}({p});", self.op("give", f));
                        }
                    }
                    w!(s, "        return x;");
                }
                w!(s, "    }}\n    return x;\ncopy:;\n    {c} r = {dup}(x);\n    release_{m}(x);\n    return r;\n}}");
                return;
            }
            // Ushlangan qiymatlarning egalari tashqaridan ko'rinmaydi.
            _ => {
                let dup = self.op("dup", t);
                w!(s, "    {c} r = {dup}(x);\n    release_{m}(x);\n    return r;\n}}");
                return;
            }
        }
        w!(s, "    return x;\n}}");
    }

    /// Qiymatni oraliq `Json` siz matnga yozadi. Natija `json_write(json_T(x))` bilan bayt-bayt bir xil.
    fn json_writer(&mut self, t: &Type, m: &str, s: &mut String) {
        w!(s, "static void jsonw_{m}(RvStr** b, {} x) {{", self.cty(t));
        match t {
            Type::Enum(i, _) if Some(*i) == self.p.json => w!(s, "    json_write(b, x);"),
            Type::List(e) => {
                let f = self.op("jsonw", e);
                w!(s, "    rv_putc(b, '[');\n    for (int64_t i = 0; i < x->len; i++) {{\n        if (i) rv_putc(b, ',');");
                w!(s, "        {f}(b, x->data[i]);\n    }}\n    rv_putc(b, ']');");
            }
            Type::Map(_, v) => {
                let f = self.op("jsonw", v);
                w!(s, "    bool any = false;\n    rv_putc(b, '{{');\n    for (int64_t i = 0; i < x->used; i++) {{");
                w!(s, "        if (!x->ents[i].h) continue;\n        if (any) rv_putc(b, ',');\n        any = true;");
                w!(s, "        json_write_str(b, x->ents[i].k);\n        rv_putc(b, ':');\n        {f}(b, x->ents[i].v);\n    }}\n    rv_putc(b, '}}');");
            }
            Type::Enum(OPTION, a) => {
                let (f, p) = (self.op("jsonw", &a[0]), self.payload_path("x", t, 0, 0));
                w!(s, "    if (x.tag == 0) {f}(b, {p});\n    else rv_put(b, \"null\", 4);");
            }
            Type::Enum(i, _) => {
                let names: Vec<String> = self.p.defs.enums[*i].variants.iter().map(|v| c_str(format!("\"{}\"", v.0).as_bytes())).collect();
                w!(s, "    static const char* const names[] = {{{}}};\n    rv_puts(b, names[x.tag]);", names.join(", "));
            }
            Type::Struct(i, a) => {
                let fields = self.p.defs.structs[*i].fields.clone();
                let mut text = String::from("{");
                for (k, (name, ft, ..)) in fields.iter().enumerate() {
                    let f = self.op("jsonw", &ft.subst(a));
                    let key = format!("{}\"{name}\":", if k > 0 { "," } else { "" });
                    if (*i, k) == (ERROR, ERROR_CODE) {
                        w!(s, "    rv_put(b, {}, {});", c_str(text.as_bytes()), text.len());
                        text.clear();
                        w!(s, "    if (x.f{k}) {{\n        rv_put(b, {}, {});\n        {f}(b, x.f{k});\n    }}", c_str(key.as_bytes()), key.len());
                        continue;
                    }
                    text += &key;
                    w!(s, "    rv_put(b, {}, {});\n    {f}(b, x.f{k});", c_str(text.as_bytes()), text.len());
                    text.clear();
                }
                text.push('}');
                w!(s, "    rv_put(b, {}, {});", c_str(text.as_bytes()), text.len());
            }
            _ => unreachable!("{t:?}"),
        }
        w!(s, "}}");
    }

    /// JSON matnidan to'g'ridan-to'g'ri `T` ga. Har qanday nomuvofiqlikda `false`: xato matnini `unjson_` yo'li tuzadi.
    fn json_reader(&mut self, t: &Type, m: &str, s: &mut String) {
        w!(s, "static bool read_{m}(JsonIn* in, {}* out) {{", self.cty(t));
        match t {
            Type::Enum(i, _) if Some(*i) == self.p.json => w!(s, "    return json_value(in, out);"),
            Type::List(e) => {
                let (f, ec) = (self.op("read", e), self.cty(e));
                w!(s, "    if (!json_open(in, '[')) return false;\n    {m}* r = new_{m}(0);\n    int c = json_empty(in, ']');");
                w!(s, "    while (c > 0) {{\n        {ec} v;\n        if (!{f}(in, &v)) break;\n        push_{m}(&r, v);\n        c = json_next(in, ']');\n    }}");
                w!(s, "    if (c == 0) {{\n        in->depth--;\n        *out = r;\n        return true;\n    }}\n    release_{m}(r);\n    return false;");
            }
            Type::Map(_, v) => {
                let (f, vc) = (self.op("read", v), self.cty(v));
                w!(s, "    if (!json_open(in, '{{')) return false;\n    {m}* r = retain_{m}(&empty_{m});\n    int c = json_empty(in, '}}');");
                w!(s, "    while (c > 0) {{\n        RvStr* k = json_map_key(in);\n        if (!k) break;\n        {vc} v;\n        bool ok = {f}(in, &v);");
                w!(s, "        if (ok) set_{m}(&r, k, v);\n        release_str(k);\n        if (!ok) break;\n        c = json_next(in, '}}');\n    }}");
                w!(s, "    if (c == 0) {{\n        in->depth--;\n        *out = r;\n        return true;\n    }}\n    release_{m}(r);\n    return false;");
            }
            Type::Enum(OPTION, a) => {
                let (f, vc) = (self.op("read", &a[0]), self.cty(&a[0]));
                w!(s, "    json_ws(in);\n    if (in->p < in->end && *in->p == 'n') {{\n        *out = mk_{m}_1();\n        return json_word(in, \"null\");\n    }}");
                w!(s, "    {vc} v;\n    if (!{f}(in, &v)) return false;\n    *out = mk_{m}_0(v);\n    return true;");
            }
            Type::Enum(i, _) => {
                let names: Vec<String> = self.p.defs.enums[*i].variants.iter().map(|v| json_key(&v.0)).collect();
                w!(s, "    static const JsonKey names[] = {{{}}};\n    int k = json_name(in, names, {}, 0);", names.join(", "), names.len());
                w!(s, "    if (k < 0) return false;\n    out->tag = k;\n    return true;");
            }
            Type::Struct(i, a) => {
                let fields = self.p.defs.structs[*i].fields.clone();
                let fs: Vec<Type> = fields.iter().map(|f| f.1.subst(a)).collect();
                if fs.is_empty() {
                    w!(s, "    return false;\n}}");
                    return;
                }
                let j = self.mangle(&Type::Enum(self.p.json.unwrap(), vec![]));
                let keys: Vec<String> = fields.iter().map(|f| json_key(&f.0)).collect();
                w!(s, "    static const JsonKey keys[] = {{{}}};", keys.join(", "));
                w!(s, "    if (!json_open(in, '{{')) return false;\n    uint64_t seen[{}] = {{0}};\n    int at = 0, c = json_empty(in, '}}');", fs.len().div_ceil(64));
                w!(s, "    while (c > 0) {{\n        int k = json_name(in, keys, {}, at);\n        if (k == -2 || !json_colon(in)) goto bad;", fs.len());
                w!(s, "        if (k < 0) {{\n            {j} v;\n            if (!json_value(in, &v)) goto bad;\n            release_{j}(v);\n        }} else {{");
                w!(s, "            if (seen[k >> 6] >> (k & 63) & 1) goto bad;\n            switch (k) {{");
                for (k, f) in fs.iter().enumerate() {
                    w!(s, "            case {k}:\n                if (!{}(in, &out->f{k})) goto bad;\n                break;", self.op("read", f));
                }
                w!(s, "            }}\n            seen[k >> 6] |= (uint64_t)1 << (k & 63);\n            at = k + 1;\n        }}\n        c = json_next(in, '}}');\n    }}");
                let (mut need, mut fill) = (vec![0u64; fs.len().div_ceil(64)], String::new());
                for (k, f) in fs.iter().enumerate() {
                    let v = if let Some(&id) = self.p.defaults.get(&(*i, k)) {
                        format!("{}()", self.fn_name(id, a.clone()))
                    } else if let Type::Enum(OPTION, _) = f {
                        format!("mk_{}_1()", self.mangle(f))
                    } else if (*i, k) == (ERROR, ERROR_CODE) {
                        "0".into()
                    } else {
                        need[k >> 6] |= 1 << (k & 63);
                        continue;
                    };
                    w!(fill, "    if (!(seen[{}] >> {} & 1)) out->f{k} = {v};", k >> 6, k & 63);
                }
                let lost: String = need.iter().enumerate().filter(|n| *n.1 != 0).map(|(w, n)| format!(" || (seen[{w}] & {n}u) != {n}u")).collect();
                w!(s, "    if (c < 0{lost}) goto bad;\n{fill}    in->depth--;\n    return true;\nbad:;");
                for (k, f) in fs.iter().enumerate() {
                    if self.rc(f) {
                        w!(s, "    if (seen[{}] >> {} & 1) release_{}(out->f{k});", k >> 6, k & 63, self.mangle(f));
                    }
                }
                w!(s, "    return false;");
            }
            _ => unreachable!("{t:?}"),
        }
        w!(s, "}}");
    }

    /// Tip tavsifi JSON matnida, `json.rv` dagi `_type` o'qiydi. O'z ichida takrorlangan struct faqat nomi bilan.
    fn shape(&self, t: &Type, open: &mut Vec<Type>) -> String {
        let defs = &self.p.defs;
        match t {
            Type::List(e) => format!("[\"list\",{}]", self.shape(e, open)),
            Type::Map(_, v) => format!("[\"map\",{}]", self.shape(v, open)),
            Type::Enum(OPTION, a) => format!("[\"option\",{}]", self.shape(&a[0], open)),
            Type::Enum(i, _) if Some(*i) == self.p.json => "[\"json\"]".into(),
            Type::Enum(i, _) => {
                let names: Vec<_> = defs.enums[*i].variants.iter().map(|v| format!("\"{}\"", v.0)).collect();
                format!("[\"choice\",[{}]]", names.join(","))
            }
            Type::Struct(i, a) => {
                let name = defs.show(t, &[]);
                if open.contains(t) {
                    return format!("[\"ref\",\"{name}\"]");
                }
                open.push(t.clone());
                let fs: Vec<_> = defs.structs[*i].fields.iter().map(|f| format!("[\"{}\",{}]", f.0, self.shape(&f.1.subst(a), open))).collect();
                open.pop();
                format!("[\"object\",\"{name}\",[{}]]", fs.join(","))
            }
            _ => format!("[\"{}\"]", defs.show(t, &[])),
        }
    }

    fn payload_path(&mut self, base: &str, t: &Type, v: usize, k: usize) -> String {
        let b = if self.is_boxed(t, v, k) { "->v" } else { "" };
        format!("{base}.u.v{v}.f{k}{b}")
    }

    // ---- Funksiyalar ----

    fn fn_name(&mut self, id: usize, targs: Vec<Type>) -> String {
        self.fn_variant(id, targs, 0)
    }

    fn fn_variant(&mut self, id: usize, targs: Vec<Type>, texts: u64) -> String {
        if targs.iter().any(|t| t.size() > MAX_SIZE) {
            self.too_deep.get_or_insert(self.line);
        }
        let key = (id, targs, texts);
        if let Some(n) = self.fns.get(&key) {
            return n.clone();
        }
        let f = &self.p.fns[id];
        // `fs._read` C tomonda `fs_read` deb ataladi.
        let n = match f.ext {
            Some(Abi::Raven) => f.name.replace('.', ""),
            _ => format!("f{}_{}", self.fns.len(), c_name(&f.name)),
        };
        self.fns.insert(key.clone(), n.clone());
        self.fn_queue.push(key);
        n
    }

    fn function(&mut self, id: usize, targs: Vec<Type>, texts: u64) -> String {
        let name = self.fns[&(id, targs.clone(), texts)].clone();
        self.f = &self.p.fns[id];
        self.targs = targs;
        self.texts = texts;
        self.ret = self.ty(&self.f.ret);
        match self.f.ext {
            Some(Abi::C) => return self.c_wrapper(&name),
            Some(Abi::Raven) => return String::new(),
            None => {}
        }
        self.out = String::new();
        self.frames.clear();
        self.owned_locals.clear();
        self.tmp = 0;
        let (mut ps, mut calls) = (Vec::new(), String::new());
        for i in 0..self.f.params {
            let t = if self.is_text(i) { Type::Str } else { self.ty(&self.f.locals[i].ty) };
            let star = if self.f.locals[i].inout { "*" } else { "" };
            let l = self.local(i);
            ps.push(format!("{}{star} {l}", self.cty(&t)));
            if self.fn_param(i) {
                w!(calls, "__typeof__({l}->call) call_{i} = {l}->call;");
            }
        }
        let f = self.f;
        if f.captures.is_some() {
            let tys = (0..f.params).map(|i| self.ty(&f.locals[i].ty)).collect();
            let m = self.mangle(&Type::Fn(tys, Box::new(self.ret.clone())));
            ps.insert(0, format!("{m}* env"));
        }
        let ps = if ps.is_empty() { "void".into() } else { ps.join(", ") };
        let ret = self.cty(&self.ret.clone());
        // Funksiya oladigan funksiya chaqirilgan joyga qo'yilsa, berilgan closure ham sikl ichiga kiradi.
        let inline = match calls.is_empty() {
            true => "",
            false if self.p.core.contains(&id) => "inline __attribute__((always_inline)) ",
            false => "inline ",
        };
        w!(self.out, "static {inline}{ret} {name}({ps}) {{\n{calls}");
        // Muhit chaqiruv davomida tirik: ushlanganlar qarzga olinadi.
        for (k, &i) in f.captures.iter().flatten().enumerate() {
            let t = self.ty(&f.locals[i].ty);
            w!(self.out, "{} {} = ((struct cap_{name}*)env)->c{k};", self.cty(&t), self.local(i));
        }
        self.block(&f.body);
        if self.ret != Type::Void {
            w!(self.out, "__builtin_unreachable();");
        }
        w!(self.out, "}}");
        std::mem::take(&mut self.out)
    }

    /// Parametrdagi funksiya: manzili `call_N` ga bir marta o'qiladi.
    fn fn_param(&self, i: usize) -> bool {
        let l = &self.f.locals[i];
        i < self.f.params && !l.inout && matches!(self.ty(&l.ty), Type::Fn(..))
    }

    /// Raven qiymatini `cty` tipidagi C qiymatiga aylantiradigan ifoda. Sig'magan son panic beradi.
    /// `what` tip sarlavhaga mos kelmagandagi xabar uchun: `Color.r`.
    fn c_from(&mut self, t: &Type, cty: &str, what: &str, v: &str) -> String {
        match t {
            Type::Int => format!("RV_INT_TO_C({cty}, \"`{what}`\", {v})"),
            Type::Float => format!("RV_FLOAT_TO_C({cty}, \"`{what}`\", {v})"),
            Type::Struct(..) => format!("{}({v})", self.op("toc", t)),
            _ => v.to_string(),
        }
    }

    fn c_into(&mut self, t: &Type, what: &str, v: &str) -> String {
        match t {
            Type::Int => format!("RV_INT_OF_C(\"`{what}`\", {v})"),
            Type::Float => format!("RV_FLOAT_OF_C(\"`{what}`\", {v})"),
            Type::Bool => format!("({v}) != 0"),
            Type::Struct(..) => format!("{}({v})", self.op("ofc", t)),
            _ => format!("(void*)({v})"),
        }
    }

    /// C struct'ining nomi.
    fn c_struct(&self, t: &Type) -> Option<String> {
        if let Type::Struct(i, _) = t { self.p.defs.structs[*i].cname.clone() } else { None }
    }

    /// Raven struct'i va sarlavhadagi C struct'i orasidagi aylantirish.
    fn c_converter(&mut self, op: &str, t: &Type, m: &str, s: &mut String) {
        let Type::Struct(i, _) = t else { return };
        let info = self.p.defs.structs[*i].clone();
        let c = info.cname.unwrap();
        let (from, to) = if op == "toc" { (m, &*c) } else { (&*c, m) };
        w!(s, "static {to} {op}_{m}({from} x) {{");
        // Yozilmagan maydon C'ga nol bo'lib borardi: oradagi bo'sh joy tekislashdan oshmasin.
        let mut end = String::from("0");
        let mut whole = Vec::new();
        for (f, _) in &info.fields {
            whole.push(format!("RV_NEXT_TO({end}, __builtin_offsetof({c}, {f}), _Alignof(__typeof__((({c}*)0)->{f})))"));
            end = format!("__builtin_offsetof({c}, {f}) + sizeof((({c}*)0)->{f})");
        }
        whole.push(format!("RV_NEXT_TO({end}, sizeof({c}), _Alignof({c}))"));
        let msg = format!("`{}`: C struct'ining hamma maydonini sarlavhadagi tartibda yozing", info.name);
        w!(s, "    _Static_assert({}, {});\n    {to} r;", whole.join(" && "), c_str(msg.as_bytes()));
        if op == "toc" {
            w!(s, "    memset(&r, 0, sizeof r);");
        }
        for (k, (f, ft)) in info.fields.iter().enumerate() {
            let cty = self.c_struct(ft).unwrap_or(format!("__typeof__((({c}*)0)->{f})"));
            let what = format!("{}.{f}", info.name);
            let (left, v) = match op {
                "toc" => (f.clone(), self.c_from(ft, &cty, &what, &format!("x.f{k}"))),
                _ => (format!("f{k}"), self.c_into(ft, &what, &format!("x.{f}"))),
            };
            w!(s, "    r.{left} = {v};");
        }
        w!(s, "    return r;\n}}");
    }

    /// Foydalanuvchining `extern "C"` funksiyasi uchun o'ram: qiymatlar C tiplariga aylanadi.
    fn c_wrapper(&mut self, name: &str) -> String {
        let f = self.f;
        let cname = f.name.rsplit('.').next().unwrap();
        let (mut ps, mut args, mut tys) = (Vec::new(), Vec::new(), Vec::new());
        // Chaqiruvdan oldingi va keyingi qism.
        let (mut before, mut after) = (String::new(), String::new());
        for (i, l) in f.locals.iter().enumerate().take(f.params) {
            let (t, a) = (&l.ty, format!("a{i}"));
            let star = if l.inout { "*" } else { "" };
            ps.push(format!("{}{star} {a}", self.cty(t)));
            let given = f.ctys[i].clone();
            let what = format!("{}({})", f.name, l.name);
            if let Type::List(e) = t {
                let c = given.or(self.c_struct(e)).unwrap();
                let list = if l.inout { format!("(*{a})") } else { a.clone() };
                let v = self.c_from(e, &c, &what, &format!("{list}->data[i]"));
                w!(before, "    {c}* c{i} = rv_alloc(rv_size(1, {list}->len, sizeof({c})));");
                w!(before, "    for (int64_t i = 0; i < {list}->len; i++) c{i}[i] = {v};");
                if l.inout {
                    let (v, m) = (self.c_into(e, &what, &format!("c{i}[i]")), self.mangle(t));
                    w!(after, "    uniq_{m}({a});\n    for (int64_t i = 0; i < {list}->len; i++) {list}->data[i] = {v};");
                }
                w!(after, "    free(c{i});");
                args.push(format!("c{i}"));
                tys.push(format!("{c}*"));
            } else if l.inout {
                let c = given.or(self.c_struct(t)).unwrap();
                let (to, of) = (self.c_from(t, &c, &what, &format!("*{a}")), self.c_into(t, &what, &format!("c{i}")));
                w!(before, "    {c} c{i} = {to};");
                w!(after, "    *{a} = {of};");
                args.push(format!("&c{i}"));
                tys.push(format!("{c}*"));
            } else {
                let c = given.or(self.c_struct(t));
                args.push(match &c {
                    Some(c) => self.c_from(t, c, &what, &a),
                    None if *t == Type::Str => format!("{a}->data"),
                    None => a,
                });
                tys.push(c.unwrap_or_else(|| if *t == Type::Str { "const char*".into() } else { self.cty(t) }));
            }
        }
        let void = |v: Vec<String>| if v.is_empty() { "void".into() } else { v.join(", ") };
        let ret = self.cty(&f.ret);
        let mut s = String::new();
        // Sarlavha berilmagan: prototip Raven tiplaridan olinadi va hech narsa bilan to'qnashmaydi.
        let bare = self.p.links[f.link].header.is_none();
        let target = if bare {
            let cret = self.c_struct(&f.ret).unwrap_or(if f.ret == Type::Str { "const char*".into() } else { ret.clone() });
            w!(s, "extern {cret} c_{name}({}) __asm__({});", void(tys), c_str(cname.as_bytes()));
            format!("c_{name}")
        } else {
            cname.to_string()
        };
        let call = if f.value { target } else { format!("{target}({})", args.join(", ")) };
        w!(s, "static {ret} {name}({}) {{\n{before}", void(ps));
        if f.ret == Type::Void {
            w!(s, "    {call};\n{after}}}");
            return s;
        }
        w!(s, "    __auto_type r = {call};");
        if f.ret == Type::Int && !bare && !f.value {
            let msg = format!("`{}`: C tipi kasr son, `float` deb yozing", f.name);
            w!(s, "    _Static_assert(!RV_IS_FLOAT(__typeof__(r)), {});", c_str(msg.as_bytes()));
        }
        let r = match f.ret {
            Type::Str => "r ? rv_from_bytes(r, (int64_t)strlen(r)) : retain_str(RV_EMPTY)".into(),
            Type::Struct(..) => self.c_into(&f.ret, &f.name, "r"),
            // Funksiya natijasi C qoidasi bilan o'tadi: `(size_t)-1` ko'pincha xato belgisi.
            Type::Int if f.value => self.c_into(&f.ret, &f.name, "r"),
            _ => "r".into(),
        };
        w!(s, "    {ret} out = {r};\n{after}    return out;\n}}");
        s
    }

    /// Fayl boshidagi ta'riflar va standart kutubxonaning C qismi.
    fn headers(&mut self) -> (String, String) {
        let mut top = String::from("#define _GNU_SOURCE\n");
        let mut std = String::new();
        let mut seen = HashSet::new();
        for l in &self.p.links {
            let Some(h) = l.header.as_ref().filter(|h| seen.insert(h.as_str())) else { continue };
            if l.abi == Abi::Raven {
                continue;
            } else if h.starts_with('/') {
                // `#include` da `\ooo` ochilmaydi, yo'l o'z holicha yoziladi.
                w!(top, "#include \"{h}\"");
            } else {
                w!(top, "#include <{h}>");
            }
        }
        // `sqlite.h` `json.h` funksiyalarini chaqiradi: import tartibi emas, jadval tartibi muhim.
        for (_, text) in STD_C.iter().filter(|s| seen.contains(s.0)) {
            std.push_str(text);
        }
        if let Some(i) = self.p.json {
            let j = Type::Enum(i, vec![]);
            let (l, m) = (list(j.clone()), Type::Map(Box::new(Type::Str), Box::new(j.clone())));
            std = std.replace("@JL", &self.mangle(&l)).replace("@JM", &self.mangle(&m)).replace("@J", &self.mangle(&j));
        }
        let files = self.files.join(", ");
        w!(top, "#define RV_FILES {{{files}}}\n#define RV_LINE_BITS {LINE_BITS}");
        if self.spawned > 0 {
            w!(top, "#define RV_THREADS");
        }
        (top, std)
    }

    /// Argumentlar shu oqimda hisoblanadi va to'liq nusxalanadi: oqimlar xotirani bo'lishmaydi.
    fn spawn(&mut self, e: &'a TExpr, line: u32) {
        let TKind::Call(id, targs, args) = &e.kind else { unreachable!() };
        let targs = targs.iter().map(|t| self.ty(t)).collect();
        let f = self.fn_name(*id, targs);
        let dying = std::mem::take(&mut self.dying);
        let vs = self.exs(&args.iter().collect::<Vec<_>>());
        let tys: Vec<Type> = vs.iter().map(|v| v.ty.clone()).collect();
        let vs = self.give(vs, &dying);
        self.spawned += 1;
        let n = self.spawned;
        let (mut s, mut call, mut free) = (String::new(), Vec::new(), String::new());
        w!(s, "struct sp{n} {{\n    char unused;");
        w!(self.out, "struct sp{n}* sp{n} = rv_alloc(sizeof *sp{n});");
        for (i, v) in vs.iter().enumerate() {
            w!(s, "    {} a{i};", self.cty(&tys[i]));
            call.push(format!("a.a{i}"));
            w!(self.out, "sp{n}->a{i} = {v};");
            if self.rc(&tys[i]) {
                w!(free, "    release_{}(a.a{i});", self.mangle(&tys[i]));
            }
        }
        w!(self.out, "rv_spawn(run_sp{n}, sp{n}, {line});");
        w!(s, "}};\nstatic void run_sp{n}(void* p) {{\n    struct sp{n} a = *(struct sp{n}*)p;\n    free(p);");
        w!(s, "    {f}({});\n{free}}}", call.join(", "));
        self.spawns.push_str(&s);
    }

    fn local(&self, i: usize) -> String {
        format!("l{i}_{}", self.f.locals[i].name)
    }

    fn fresh(&mut self) -> String {
        self.tmp += 1;
        format!("t{}", self.tmp)
    }

    fn release(&mut self, c: &str, t: &Type) {
        if self.rc(t) {
            let m = self.op("core", t).replacen("core_", "release_", 1);
            w!(self.out, "{m}({c});");
        }
    }

    /// `depth` dan yuqoridagi freymlardagi hamma narsani bo'shatadi, freymlar o'zi qoladi.
    fn release_from(&mut self, depth: usize, except: Option<&str>) {
        for f in self.frames[depth..].to_vec().iter().rev() {
            for (c, t) in f.iter().rev() {
                if Some(c.as_str()) != except {
                    self.release(c, t);
                }
            }
        }
    }

    fn pop_frame(&mut self) {
        self.release_from(self.frames.len() - 1, None);
        self.frames.pop();
    }

    fn block(&mut self, b: &'a [TStmt]) {
        self.frames.push(vec![]);
        for (i, s) in b.iter().enumerate() {
            self.dying = self.last_uses(b, i);
            self.stmt(s);
        }
        self.pop_frame();
    }

    /// `b[i]` qiymatni boshqa oqimga bersa: shu blokda ochilgan va oxirgi marta shu qiymat ichida
    /// ishlatilgan lokallar. Ularni oldinroq qo'yib yuborish nusxadan qutqaradi.
    fn last_uses(&self, b: &'a [TStmt], i: usize) -> Vec<usize> {
        let (chan, vals) = match &b[i].kind {
            TStmtKind::Spawn(TExpr { kind: TKind::Call(_, _, v), .. }) => (None, &v[..]),
            TStmtKind::Expr(TExpr { kind: TKind::Builtin("send", v), .. }) => (Some(&v[0]), &v[1..]),
            _ => return vec![],
        };
        let has = |e: &TExpr, l: usize| e.any(&|e| matches!(e.kind, TKind::Local(k) if k == l));
        let own = b[..i].iter().filter_map(|s| if let TStmtKind::Let(l, _) = s.kind { l } else { None });
        own.filter(|&l| {
            // O'zgarmas lokaldan olingan `let` uning xotirasini retainsiz ko'rsatishi mumkin.
            let alias = || !self.f.locals[l].mutable && b[..i].iter().any(|s| matches!(&s.kind, TStmtKind::Let(_, e) if has(e, l)));
            vals.iter().any(|e| has(e, l)) && !chan.is_some_and(|c| has(c, l)) && !mentions(&b[i + 1..], l) && !alias()
        })
        .collect()
    }

    /// Boshqa oqimga beriladigan qiymatlar: nusxalanadi yoki yakka egali bo'lsa ko'chiriladi.
    fn give(&mut self, vs: Vec<Val>, dying: &[usize]) -> Vec<String> {
        let tys: Vec<Type> = vs.iter().map(|v| v.ty.clone()).collect();
        let mut out = Vec::new();
        for v in vs {
            let (ty, c) = (v.ty.clone(), self.take(v));
            let t = self.fresh();
            w!(self.out, "{} {t} = {c};", self.cty(&ty));
            out.push(t);
        }
        for &l in dying {
            let name = self.local(l);
            for k in 0..self.frames.len() {
                if let Some(at) = self.frames[k].iter().position(|x| x.0 == name) {
                    let (c, ty) = self.frames[k].remove(at);
                    self.release(&c, &ty);
                }
            }
        }
        for (c, ty) in out.iter_mut().zip(&tys) {
            if self.rc(ty) {
                *c = format!("{}({c})", self.op("give", ty));
            }
        }
        out
    }

    // ---- Qiymatlar ----

    /// Yangi egalik (yoki oddiy) vaqtinchalik qiymat.
    fn temp(&mut self, c: &str, ty: Type) -> Val {
        let t = self.fresh();
        w!(self.out, "{} {t} = {c};", self.cty(&ty));
        self.own(t, ty)
    }

    fn own(&mut self, c: String, ty: Type) -> Val {
        let owned = self.rc(&ty);
        if owned {
            self.frames.last_mut().unwrap().push((c.clone(), ty.clone()));
        }
        Val { c, ty, owned, stable: true, long: false }
    }

    /// Ishlatish uchun nusxa: qarz bo'lsa retain qiladi, egalik bo'lsa ko'chiradi.
    fn take(&mut self, v: Val) -> String {
        if v.owned {
            let f = self.frames.iter_mut().rev().find(|f| f.iter().any(|x| x.0 == v.c)).unwrap();
            f.retain(|x| x.0 != v.c);
            v.c
        } else if self.rc(&v.ty) {
            format!("retain_{}({})", self.mangle(&v.ty), v.c)
        } else {
            v.c
        }
    }

    fn stabilize(&mut self, v: Val) -> Val {
        if v.stable {
            return v;
        }
        let ty = v.ty.clone();
        let c = self.take(v);
        self.temp(&c, ty)
    }

    fn exs(&mut self, es: &[&'a TExpr]) -> Vec<Val> {
        let mut out = Vec::new();
        for (i, e) in es.iter().enumerate() {
            let v = self.ex(e);
            self.no_void(&v.ty);
            let later = es[i + 1..].iter().any(|e| has_ref(e));
            out.push(if later { self.stabilize(v) } else { v });
        }
        out
    }

    fn lit(&mut self, s: &str) -> String {
        if s.is_empty() {
            return "RV_EMPTY".into();
        }
        let n = self.lits.len();
        let id = *self.lits.entry(s.to_string()).or_insert(n);
        if id == n {
            w!(
                self.lit_src,
                "static RV_TLS struct {{ int64_t rc, len, cap; char data[{}]; }} s{id} = {{RV_IMM, {1}, {1}, {2}}};",
                s.len() + 1,
                s.len(),
                c_str(s.as_bytes())
            );
        }
        format!("((RvStr*)&s{id})")
    }

    fn konst(&self, c: String, ty: Type) -> Val {
        Val { c, ty, owned: false, stable: true, long: true }
    }

    fn void(&self) -> Val {
        self.konst("0".into(), Type::Void)
    }

    /// Ro'yxat yoki Map ichidagi element: kichik qiymat o'qiladi, kattasiga ko'rsatkich olinadi.
    fn load(&mut self, ptr: &str, ty: Type, stable: bool, long: bool) -> Val {
        let t = self.fresh();
        if matches!(ty, Type::Struct(..) | Type::Enum(..)) {
            w!(self.out, "{}* {t} = {ptr};", self.cty(&ty));
            return Val { c: format!("(*{t})"), ty, owned: false, stable, long };
        }
        w!(self.out, "{} {t} = *{ptr};", self.cty(&ty));
        let plain = !self.rc(&ty);
        Val { c: t, ty, owned: false, stable: stable || plain, long }
    }

    fn ex(&mut self, e: &'a TExpr) -> Val {
        let ty = self.ty(&e.ty);
        let line = e.line;
        self.line = line;
        match &e.kind {
            TKind::Int(v) if *v == i64::MIN => self.konst("INT64_MIN".into(), ty),
            TKind::Int(v) => self.konst(format!("INT64_C({v})"), ty),
            TKind::Float(v) if v.is_infinite() => self.konst("INFINITY".into(), ty),
            TKind::Float(v) => self.konst(format!("{v:e}"), ty),
            TKind::Bool(v) => self.konst(v.to_string(), ty),
            TKind::Str(s) => {
                let c = self.lit(s);
                self.konst(c, ty)
            }
            TKind::Interp(parts) => {
                let vs = self.exs(&parts.iter().collect::<Vec<_>>());
                if vs.len() == 1 && vs[0].ty == Type::Str {
                    return vs.into_iter().next().unwrap();
                }
                let t = self.temp("rv_str_new(32)", Type::Str);
                for v in vs {
                    let f = self.op("show", &v.ty);
                    w!(self.out, "{f}(&{}, {}, false);", t.c, v.c);
                }
                t
            }
            TKind::Local(i) => {
                let l = &self.f.locals[*i];
                let c = if l.inout { format!("(*{})", self.local(*i)) } else { self.local(*i) };
                Val { c, ty, owned: false, stable: !l.mutable, long: !l.mutable }
            }
            TKind::FnRef(id, targs) => {
                let targs = targs.iter().map(|t| self.ty(t)).collect();
                let f = self.fn_name(*id, targs);
                self.fn_object(&f, &ty, true)
            }
            TKind::Closure(id, from) => {
                let f = self.fn_name(*id, self.targs.clone());
                if from.is_empty() {
                    return self.fn_object(&f, &ty, false);
                }
                let vs = self.exs(&from.iter().collect::<Vec<_>>());
                let m = self.mangle(&ty);
                self.environment(&f, &m, &vs);
                let t = self.fresh();
                w!(self.out, "struct cap_{f}* {t} = rv_alloc(sizeof *{t});");
                w!(self.out, "{t}->f = ({m}){{1, {f}, drop_{f}, dup_{f}}};");
                for (k, v) in vs.into_iter().enumerate() {
                    let c = self.take(v);
                    w!(self.out, "{t}->c{k} = {c};");
                }
                self.temp(&format!("&{t}->f"), ty)
            }
            TKind::List(items) => {
                let m = self.mangle(&ty);
                if items.is_empty() {
                    return self.konst(format!("(&empty_{m})"), ty);
                }
                let n = items.len();
                if n >= 32 && items.iter().all(|e| matches!(e.kind, TKind::Int(_) | TKind::Float(_) | TKind::Bool(_))) {
                    // Minglab alohida yozuvni gcc -O2 kvadrat vaqtda kompilyatsiya qiladi.
                    let vs: Vec<_> = items.iter().map(|e| self.ex(e).c).collect();
                    let k = self.fresh();
                    let el = self.cty(&self.ty(&items[0].ty));
                    w!(self.out, "static const {el} {k}[] = {{{}}};", vs.join(", "));
                    let t = self.temp(&format!("new_{m}({n})"), ty);
                    w!(self.out, "memcpy({0}->data, {k}, sizeof {k});\n{0}->len = {n};", t.c);
                    return t;
                }
                let vs = self.exs(&items.iter().collect::<Vec<_>>());
                let t = self.temp(&format!("new_{m}({n})"), ty);
                for (i, v) in vs.into_iter().enumerate() {
                    let c = self.take(v);
                    w!(self.out, "{}->data[{i}] = {c};", t.c);
                }
                w!(self.out, "{}->len = {n};", t.c);
                t
            }
            TKind::Map(items) => {
                let m = self.mangle(&ty);
                if items.is_empty() {
                    return self.konst(format!("(&empty_{m})"), ty);
                }
                let vs = self.exs(&items.iter().flat_map(|(k, v)| [k, v]).collect::<Vec<_>>());
                let t = self.temp(&format!("&empty_{m}"), ty);
                let mut it = vs.into_iter();
                while let (Some(k), Some(v)) = (it.next(), it.next()) {
                    let v = self.take(v);
                    w!(self.out, "set_{m}(&{}, {}, {v});", t.c, k.c);
                }
                t
            }
            TKind::Struct(fields) => {
                let vs = self.exs(&fields.iter().map(|f| &f.1).collect::<Vec<_>>());
                let mut init = Vec::new();
                for ((k, _), v) in fields.iter().zip(vs) {
                    let c = self.take(v);
                    init.push(format!(".f{k} = {c}"));
                }
                let c = format!("({}){{{}}}", self.cty(&ty), init.join(", "));
                self.temp(&c, ty)
            }
            TKind::Variant(v, args) => {
                let vs = self.exs(&args.iter().collect::<Vec<_>>());
                let a: Vec<_> = vs.into_iter().map(|v| self.take(v)).collect();
                let c = format!("mk_{}_{v}({})", self.mangle(&ty), a.join(", "));
                self.temp(&c, ty)
            }
            TKind::Field(b, k) => {
                let b = self.ex(b);
                Val { c: format!("{}.f{k}", b.c), ty, owned: false, stable: b.stable, long: b.long }
            }
            TKind::Len(b) => {
                let b = self.ex(b);
                self.temp(&format!("{}->len", b.c), ty)
            }
            TKind::Index(b, i) if let Some(f) = self.fast_for(b, i, false) => {
                let i = self.ex(i);
                self.load(&format!("&{}->data[{}]", f.c, i.c), ty, false, false)
            }
            TKind::Index(b, i) => {
                let vs = self.exs(&[&**b, &**i]);
                let m = self.mangle(&vs[0].ty);
                let ptr = format!("at_{m}({}, {}, {line})", vs[0].c, vs[1].c);
                self.load(&ptr, ty, vs[0].stable, vs[0].long)
            }
            TKind::Unary(op, x) => {
                let x = self.ex(x);
                let c = match (op, &ty) {
                    (UnOp::Not, _) => format!("!{}", x.c),
                    (UnOp::BitNot, _) => format!("~{}", x.c),
                    (UnOp::Neg, Type::Float) => format!("-({})", x.c),
                    (UnOp::Neg, _) => format!("rv_sub(0, {}, {line})", x.c),
                };
                self.temp(&c, ty)
            }
            TKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let a = self.ex(a);
                let t = self.temp(&a.c, ty);
                w!(self.out, "if ({}{}) {{", if *op == BinOp::And { "" } else { "!" }, t.c);
                self.frames.push(vec![]);
                let b = self.ex(b);
                w!(self.out, "{} = {};", t.c, b.c);
                self.pop_frame();
                w!(self.out, "}}");
                t
            }
            TKind::Binary(op, a, b) => {
                let mut vs = self.exs(&[&**a, &**b]).into_iter();
                let (a, b) = (vs.next().unwrap(), vs.next().unwrap());
                self.binary(*op, a, b, ty, line)
            }
            TKind::Call(id, targs, args) => {
                let targs = targs.iter().map(|t| self.ty(t)).collect();
                let mut texts = 0;
                for (k, a) in args.iter().enumerate().take(64) {
                    let ready = matches!(a.kind, TKind::Local(i) if self.is_text(i)) || matches!(a.kind, TKind::Builtin("to_json", _) | TKind::Variant(..));
                    if ready && self.text_params[*id] >> k & 1 == 1 {
                        texts |= 1 << k;
                    }
                }
                if texts != 0 && self.p.fns[*id].ext.is_some() {
                    return self.json_text(&args[0]);
                }
                let f = self.fn_variant(*id, targs, texts);
                let a = self.args(args, texts);
                // Yadro metodidagi panic o'sha fayl emas, chaqirilgan qatorni ko'rsatadi. Faqat satr metodlari panic qiladi.
                let inside = self.p.core.clone().any(|i| std::ptr::eq(self.f, &self.p.fns[i]));
                if self.p.core.contains(id) && !inside && args.first().is_some_and(|a| a.ty == Type::Str) {
                    w!(self.out, "rv_user = {line};");
                }
                // C tipiga sig'magan son shu qatorni ko'rsatadi.
                if self.p.fns[*id].ext == Some(Abi::C) {
                    w!(self.out, "rv_user = {line};");
                }
                self.finish(format!("{f}({})", a.join(", ")), ty)
            }
            TKind::CallPtr(f, args) => {
                let call = match f.kind {
                    TKind::Local(i) if self.fn_param(i) => Some(format!("call_{i}")),
                    _ => None,
                };
                let f = self.ex(f);
                let f = if args.iter().any(has_ref) { self.stabilize(f) } else { f };
                let a = self.args(args, 0);
                let a: String = a.iter().map(|a| format!(", {a}")).collect();
                let call = call.unwrap_or_else(|| format!("{}->call", f.c));
                self.finish(format!("{call}({}{a})", f.c), ty)
            }
            TKind::Builtin(name, args) => self.builtin(name, args, ty, line),
            TKind::Try(x) => {
                let v = self.ex(x);
                let ret = self.ret.clone();
                let rm = self.mangle(&ret);
                w!(self.out, "if ({}.tag == 1) {{", v.c);
                let r = self.fresh();
                if matches!(v.ty, Type::Enum(RESULT, _)) {
                    w!(self.out, "{rm} {r} = {{.tag = 1, .u.v1.f0 = {}.u.v1.f0}};\n{r}.u.v1.f0->rc++;", v.c);
                } else {
                    w!(self.out, "{rm} {r} = mk_{rm}_1();");
                }
                self.release_from(0, None);
                w!(self.out, "return {r};\n}}");
                if ty == Type::Void {
                    return self.void();
                }
                let vt = v.ty.clone();
                let path = self.payload_path(&v.c, &vt, 0, 0);
                if v.owned && !self.is_boxed(&vt, 0, 0) {
                    // Egalik butun qiymatdan uning ichidagi maydonga o'tadi.
                    self.take(v);
                    return self.temp(&path, ty);
                }
                Val { c: path, ty, owned: false, stable: v.stable, long: v.long }
            }
            TKind::If(c, a, b) => {
                let c = self.ex(c);
                let res = self.result_var(&ty);
                w!(self.out, "if ({}) {{", c.c);
                self.branch(a, &res);
                w!(self.out, "}} else {{");
                self.branch(b, &res);
                w!(self.out, "}}");
                self.own_result(res, ty)
            }
            TKind::Match(x, arms) => {
                let v = self.scrutinee(x);
                let res = self.result_var(&ty);
                self.match_arms(&v, arms, |g, e| g.branch(e, &res));
                self.own_result(res, ty)
            }
            TKind::Ref(_) | TKind::Bad => unreachable!("Ref faqat argument bo'ladi"),
        }
    }

    /// Hech narsa ushlamagan funksiya qiymati: statik obyekt. Oddiy funksiyaga `env` siz o'ram kerak.
    fn fn_object(&mut self, f: &str, ty: &Type, wrap: bool) -> Val {
        let Type::Fn(ps, r) = ty else { unreachable!() };
        let m = self.mangle(ty);
        if self.objects.insert(format!("o_{f}")) {
            let mut s = String::new();
            let call = if wrap {
                let decl: String = ps.iter().enumerate().map(|(i, t)| format!(", {} a{i}", self.cty(t))).collect();
                let args: Vec<_> = (0..ps.len()).map(|i| format!("a{i}")).collect();
                let ret = if **r == Type::Void { "" } else { "return " };
                w!(s, "static {} w_{f}({m}* env{decl}) {{\n    {ret}{f}({});\n}}", self.cty(r), args.join(", "));
                format!("w_{f}")
            } else {
                f.to_string()
            };
            w!(s, "static const {m} o_{f} = {{1, {call}, NULL, NULL}};");
            self.spawns.push_str(&s);
        }
        self.konst(format!("(({m}*)&o_{f})"), ty.clone())
    }

    /// Closure muhiti: ushlangan qiymatlar, ularni bo'shatish va boshqa oqim uchun to'liq nusxalash.
    fn environment(&mut self, f: &str, m: &str, vs: &[Val]) {
        if !self.objects.insert(format!("cap_{f}")) {
            return;
        }
        let (mut s, mut free, mut copy) = (String::new(), String::new(), String::new());
        w!(s, "struct cap_{f} {{\n    {m} f;");
        for (k, v) in vs.iter().enumerate() {
            w!(s, "    {} c{k};", self.cty(&v.ty));
            if self.rc(&v.ty) {
                w!(free, "    release_{}(c->c{k});", self.mangle(&v.ty));
                w!(copy, "    r->c{k} = {}(c->c{k});", self.op("dup", &v.ty));
            }
        }
        w!(s, "}};\nstatic void drop_{f}({m}* p) {{\n    struct cap_{f}* c = (struct cap_{f}*)p;\n{free}    free(c);\n}}");
        w!(s, "static {m}* dup_{f}({m}* p) {{\n    struct cap_{f}* c = (struct cap_{f}*)p;");
        w!(s, "    struct cap_{f}* r = rv_alloc(sizeof *r);\n    *r = *c;\n    r->f.rc = 1;\n{copy}    return &r->f;\n}}");
        self.spawns.push_str(&s);
    }

    fn finish(&mut self, call: String, ty: Type) -> Val {
        if matches!(ty, Type::Void | Type::Never) {
            w!(self.out, "{call};");
            return self.void();
        }
        self.temp(&call, ty)
    }

    fn result_var(&mut self, ty: &Type) -> Option<String> {
        if matches!(ty, Type::Void | Type::Never) {
            return None;
        }
        let t = self.fresh();
        w!(self.out, "{} {t};", self.cty(ty));
        Some(t)
    }

    fn own_result(&mut self, res: Option<String>, ty: Type) -> Val {
        match res {
            Some(t) => self.own(t, ty),
            None => self.void(),
        }
    }

    /// Shartli hisoblanadigan ifoda: natija `res` ga egalik bilan yoziladi.
    fn branch(&mut self, e: &'a TExpr, res: &Option<String>) {
        self.frames.push(vec![]);
        let v = self.ex(e);
        if let Some(r) = res
            && !matches!(self.ty(&e.ty), Type::Never)
        {
            let c = self.take(v);
            w!(self.out, "{r} = {c};");
        }
        self.pop_frame();
    }

    fn binary(&mut self, op: BinOp, a: Val, b: Val, ty: Type, line: u32) -> Val {
        let t = a.ty.clone();
        let (x, y) = (a.c.clone(), b.c.clone());
        let c = match (op, &t) {
            (BinOp::Add, Type::Str | Type::List(_)) => {
                let (cat, app) = if t == Type::Str {
                    ("rv_str_cat".to_string(), "rv_str_append".to_string())
                } else {
                    (self.op("cat", &t), self.op("append", &t))
                };
                if a.owned {
                    // Vaqtinchalik qiymatga joyida qo'shiladi: a + b + c bitta xotirada.
                    w!(self.out, "{app}(&{x}, {y});");
                    return a;
                }
                format!("{cat}({x}, {y})")
            }
            (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div, Type::Float) => {
                let s = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    _ => "/",
                };
                format!("{x} {s} {y}")
            }
            (BinOp::BitAnd, _) => format!("{x} & {y}"),
            (BinOp::BitOr, _) => format!("{x} | {y}"),
            (BinOp::BitXor, _) => format!("{x} ^ {y}"),
            (BinOp::Eq, _) => format!("{}({x}, {y})", self.op("eq", &t)),
            (BinOp::Ne, _) => format!("!{}({x}, {y})", self.op("eq", &t)),
            (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, Type::Str) => match op {
                BinOp::Lt => format!("lt_str({x}, {y})"),
                BinOp::Gt => format!("lt_str({y}, {x})"),
                BinOp::Le => format!("!lt_str({y}, {x})"),
                _ => format!("!lt_str({x}, {y})"),
            },
            (BinOp::Lt, _) => format!("{x} < {y}"),
            (BinOp::Le, _) => format!("{x} <= {y}"),
            (BinOp::Gt, _) => format!("{x} > {y}"),
            (BinOp::Ge, _) => format!("{x} >= {y}"),
            _ => {
                let f = match op {
                    BinOp::Add => "add",
                    BinOp::Sub => "sub",
                    BinOp::Mul => "mul",
                    BinOp::Div => "div",
                    BinOp::Rem => "rem",
                    BinOp::Shl => "shl",
                    _ => "shr",
                };
                format!("rv_{f}({x}, {y}, {line})")
            }
        };
        self.temp(&c, ty)
    }

    // ---- Joylar ----

    /// Indekslarni hisoblaydi, lekin xotiraga hali tegmaydi.
    fn prep(&mut self, e: &'a TExpr, stable: bool) -> Place {
        match &e.kind {
            TKind::Local(i) => {
                let l = self.local(*i);
                Place::Var(if self.f.locals[*i].inout { format!("(*{l})") } else { l })
            }
            TKind::Field(b, k) => Place::Field(Box::new(self.prep(b, stable)), *k),
            TKind::Index(b, i) => {
                let p = self.prep(b, stable || has_ref(i));
                let v = self.ex(i);
                let v = if stable { self.stabilize(v) } else { v };
                let t = self.ty(&b.ty);
                let fast = self.fast_for(b, i, true);
                Place::Index(Box::new(p), t, v, e.line, fast)
            }
            _ => unreachable!("joy emas"),
        }
    }

    /// Yozish mumkin bo'lgan C ifodasi: yo'ldagi umumiy qiymatlar shu yerda ajratiladi.
    fn lvalue(&mut self, p: &Place) -> String {
        match p {
            Place::Var(c) => c.clone(),
            Place::Field(b, k) => format!("{}.f{k}", self.lvalue(b)),
            Place::Index(b, t, i, line, fast) => {
                let m = self.mangle(t);
                let elem = match t {
                    Type::List(e) => (**e).clone(),
                    Type::Map(_, v) => (**v).clone(),
                    _ => unreachable!(),
                };
                let r = self.fresh();
                let at = match fast {
                    Some(f) if f.range.is_some() => format!("&{}->data[{}]", f.c, i.c),
                    Some(f) => format!("at_{m}({}, {}, {line})", f.c, i.c),
                    None => {
                        let b = self.lvalue(b);
                        format!("mat_{m}(&{b}, {}, {line})", i.c)
                    }
                };
                w!(self.out, "{}* {r} = {at};", self.cty(&elem));
                format!("(*{r})")
            }
        }
    }

    /// Chaqiruv argumentlari. `&joy` bor bo'lsa, qolganlari oldindan nusxalanadi.
    fn args(&mut self, args: &'a [TExpr], texts: u64) -> Vec<String> {
        enum A {
            V(Val),
            P(Place),
        }
        let any = args.iter().any(has_ref);
        let mut vs = Vec::new();
        for (k, a) in args.iter().enumerate() {
            vs.push(match &a.kind {
                _ if k < 64 && texts >> k & 1 == 1 => A::V(self.json_text(a)),
                TKind::Ref(p) => A::P(self.prep(p, true)),
                _ => {
                    let v = self.ex(a);
                    A::V(if any { self.stabilize(v) } else { v })
                }
            });
        }
        vs.iter()
            .map(|a| match a {
                A::V(v) => v.c.clone(),
                A::P(p) => format!("&{}", self.lvalue(p)),
            })
            .collect()
    }

    /// Bu parametrda `Json` emas, uning tayyor matni turibdi.
    fn is_text(&self, i: usize) -> bool {
        i < 64 && self.texts >> i & 1 == 1
    }

    /// `Json` ga o'tadigan ifodaning matni: oraliq `Map` va `List` yasalmaydi.
    fn json_text(&mut self, e: &'a TExpr) -> Val {
        if let TKind::Local(i) = e.kind {
            return self.konst(self.local(i), Type::Str);
        }
        let b = self.temp("rv_str_new(64)", Type::Str);
        let mut text = String::new();
        self.json_put(e, &b.c, &mut text);
        self.json_flush(&b.c, &mut text);
        b
    }

    fn json_flush(&mut self, b: &str, text: &mut String) {
        if !text.is_empty() {
            w!(self.out, "rv_put(&{b}, {}, {});", c_str(text.as_bytes()), text.len());
            text.clear();
        }
    }

    /// `text`: hali yozilmagan o'zgarmas bo'lak. Qiymatlar hisoblangan zahoti yoziladi, tartib saqlanadi.
    fn json_put(&mut self, e: &'a TExpr, b: &str, text: &mut String) {
        match &e.kind {
            TKind::Builtin("to_json", x) => return self.json_put(&x[0], b, text),
            // `Json.map({...})`, literalning o'zi ham shunday keladi.
            TKind::Variant(_, x) if matches!(e.ty, Type::Enum(i, _) if Some(i) == self.p.json) => {
                return match x.first() {
                    Some(x) => self.json_put(x, b, text),
                    None => text.push_str("null"),
                };
            }
            TKind::Str(s) => return json_quote(text, s),
            TKind::Int(n) => return text.push_str(&n.to_string()),
            TKind::Bool(v) => return text.push_str(if *v { "true" } else { "false" }),
            TKind::List(xs) if xs.len() <= 32 => {
                text.push('[');
                for (i, x) in xs.iter().enumerate() {
                    text.push_str(if i > 0 { "," } else { "" });
                    self.json_put(x, b, text);
                }
                return text.push(']');
            }
            TKind::Map(xs) if xs.len() <= 64 => {
                let keys: HashSet<_> = xs.iter().filter_map(|(k, _)| if let TKind::Str(s) = &k.kind { Some(s) } else { None }).collect();
                if keys.len() == xs.len() {
                    text.push('{');
                    for (i, (k, x)) in xs.iter().enumerate() {
                        text.push_str(if i > 0 { "," } else { "" });
                        self.json_put(k, b, text);
                        text.push(':');
                        self.json_put(x, b, text);
                    }
                    return text.push('}');
                }
            }
            _ => {}
        }
        self.json_flush(b, text);
        let v = self.ex(e);
        self.no_void(&v.ty);
        let f = self.op("jsonw", &v.ty);
        w!(self.out, "{f}(&{b}, {});", v.c);
    }

    // ---- O'rnatilgan funksiyalar ----

    fn builtin(&mut self, name: &'static str, args: &'a [TExpr], ty: Type, line: u32) -> Val {
        if let ("assert", [e]) = (name, args) {
            if let TKind::Binary(op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b) = &e.kind {
                let vs: Vec<Val> = self.exs(&[&**a, &**b]).into_iter().map(|v| self.stabilize(v)).collect();
                let (x, y, show) = (vs[0].c.clone(), vs[1].c.clone(), self.op("show", &vs[0].ty));
                let mut vs = vs.into_iter();
                let ok = self.binary(*op, vs.next().unwrap(), vs.next().unwrap(), Type::Bool, line);
                w!(self.out, "if (rv_unlikely(!({}))) {{", ok.c);
                w!(self.out, "RvStr *l = rv_str_new(64), *r = rv_str_new(64);");
                w!(self.out, "{show}(&l, {x}, true); {show}(&r, {y}, true);");
                w!(self.out, "rv_assert_cmp(\"{}\", l, r, {line});\n}}", crate::check::op_text(*op));
            } else {
                let v = self.ex(e);
                w!(self.out, "if (rv_unlikely(!({}))) rv_panic_c(\"assert: shart bajarilmadi\", {line});", v.c);
            }
            return self.void();
        }
        if name == "panic" {
            let v = self.ex(&args[0]);
            w!(self.out, "rv_panic({}, {line});", v.c);
            // Qiymat kutilgan joyda ishlatilishi mumkin, lekin bu yerga yetib kelinmaydi.
            return match self.result_var(&ty) {
                Some(c) => Val { c, ty, owned: false, stable: true, long: false },
                None => self.void(),
            };
        }
        if let Some(TKind::Ref(place)) = args.first().map(|a| &a.kind) {
            return self.mutating(name, place, &args[1..], ty, line);
        }
        let dying = std::mem::take(&mut self.dying);
        let mut vs = self.exs(&args.iter().collect::<Vec<_>>());
        if name == "send" {
            let v = vs.pop().unwrap();
            let chan = self.stabilize(vs.pop().unwrap());
            let v = self.give(vec![v], &dying);
            let f = self.op("send", &chan.ty);
            w!(self.out, "{f}({}, {}, {line});", chan.c, v[0]);
            return self.void();
        }
        let c: Vec<String> = vs.iter().map(|v| v.c.clone()).collect();
        let all = c.join(", ");
        let recv = vs.first().map_or(Type::Void, |v| v.ty.clone());
        let call = match name {
            "print" | "eprint" => {
                let b = if let ([v], [Type::Str]) = (&vs[..], std::slice::from_ref(&recv)) {
                    v.c.clone()
                } else {
                    let b = self.temp("rv_str_new(64)", Type::Str);
                    for (i, v) in vs.iter().enumerate() {
                        if i > 0 {
                            w!(self.out, "rv_putc(&{}, ' ');", b.c);
                        }
                        let f = self.op("show", &v.ty);
                        w!(self.out, "{f}(&{}, {}, false);", b.c, v.c);
                    }
                    b.c
                };
                format!("rv_{name}({b})")
            }
            "input" => {
                let t = self.fresh();
                w!(self.out, "RvStr* {t} = rv_input();");
                let m = self.mangle(&ty);
                format!("{t} ? mk_{m}_0({t}) : mk_{m}_1()")
            }
            "args" | "chars" | "split" => {
                let f = self.op(name, &ty);
                format!("{f}({all}{})", if name == "split" { format!(", {line}") } else { String::new() })
            }
            "assert" => format!("rv_assert({all}, {line})"),
            "sqrt" | "floor" | "ceil" | "sin" | "cos" | "pow" => format!("{name}({all})"),
            "wrap_add" | "wrap_mul" => format!("rv_{name}({all})"),
            "float" => format!("(double){all}"),
            "int" => format!("rv_f2i({all}, {line})"),
            "abs" if recv == Type::Float => format!("fabs({all})"),
            "abs" => format!("{0} < 0 ? rv_sub(0, {0}, {line}) : {0}", c[0]),
            "min" => format!("{1} < {0} ? {1} : {0}", c[0], c[1]),
            "max" => format!("{1} > {0} ? {1} : {0}", c[0], c[1]),
            "filled" => {
                let f = self.op("filled", &ty);
                let v = vs.into_iter().nth(1).unwrap();
                let v = self.take(v);
                format!("{f}({}, {v}, {line})", c[0])
            }
            "to_int" | "to_float" => {
                let t = self.fresh();
                let (num, m) = (if name == "to_int" { "int64_t" } else { "double" }, self.mangle(&ty));
                w!(self.out, "{num} {t} = 0;");
                format!("rv_{name}({all}, &{t}) ? mk_{m}_0({t}) : mk_{m}_1()")
            }
            "find" | "index_of" => {
                let t = self.fresh();
                let m = self.mangle(&ty);
                let f = if name == "find" {
                    format!("rv_find({all}, 0)")
                } else {
                    format!("{}({all})", self.op("index", &recv))
                };
                w!(self.out, "int64_t {t} = {f};");
                format!("{t} >= 0 ? mk_{m}_0({t}) : mk_{m}_1()")
            }
            "is_first" => format!("{}.tag == 0", c[0]),
            "is_second" => format!("{}.tag == 1", c[0]),
            "or_else" => {
                let path = self.payload_path(&c[0], &recv, 0, 0);
                if self.rc(&ty) {
                    let m = self.mangle(&ty);
                    format!("{}.tag == 0 ? retain_{m}({path}) : retain_{m}({})", c[0], c[1])
                } else {
                    format!("{}.tag == 0 ? {path} : {}", c[0], c[1])
                }
            }
            "unwrap" | "unwrap_ok" => {
                w!(self.out, "if (rv_unlikely({}.tag != 0)) {{", c[0]);
                if name == "unwrap" {
                    w!(self.out, "rv_panic_c(\"`none` ustida `unwrap()`\", {line});\n}}");
                } else {
                    w!(self.out, "rv_panic({}.u.v1.f0->v.f0, {line});\n}}", c[0]);
                }
                if ty == Type::Void {
                    return self.void();
                }
                let path = self.payload_path(&c[0], &recv, 0, 0);
                let v = vs.into_iter().next().unwrap();
                if v.owned && !self.is_boxed(&recv, 0, 0) {
                    self.take(v);
                    return self.temp(&path, ty);
                }
                return Val { c: path, ty, owned: false, stable: v.stable, long: v.long };
            }
            "to_json" => {
                self.mangle(&ty);
                format!("{}({all})", self.op("json", &recv))
            }
            "__unjson" => {
                let Type::Enum(RESULT, a) = &ty else { unreachable!() };
                let (t, e) = (self.fresh(), self.fresh());
                w!(self.out, "{} {t};\nRvJsonErr {e} = {{0}};", self.cty(&a[0]));
                let f = self.op("unjson", &a[0]);
                let (m, em) = (self.mangle(&ty), self.mangle(&Type::Struct(ERROR, vec![])));
                format!("{f}({all}, &{t}, &{e}) ? mk_{m}_0({t}) : mk_{m}_1(({em}){{rv_json_err(&{e})}})")
            }
            "__read" => {
                let Type::Enum(OPTION, a) = &ty else { unreachable!() };
                let (t, ok, input) = (self.fresh(), self.fresh(), self.fresh());
                let (f, tm) = (self.op("read", &a[0]), self.mangle(&a[0]));
                w!(self.out, "{} {t};\nJsonIn {input} = json_in({all});\nbool {ok} = {f}(&{input}, &{t});", self.cty(&a[0]));
                let free = if self.rc(&a[0]) { format!("release_{tm}({t});") } else { String::new() };
                w!(self.out, "if ({ok} && !json_end(&{input})) {{ {ok} = false; {free} }}");
                let m = self.mangle(&ty);
                format!("{ok} ? mk_{m}_0({t}) : mk_{m}_1()")
            }
            "__cpus" => "rv_cpus()".into(),
            "__shape" => {
                let Type::Enum(OPTION, a) = &recv else { unreachable!() };
                let s = self.shape(&a[0], &mut vec![]);
                let c = self.lit(&s);
                return self.konst(c, ty);
            }
            "__names" => {
                let Type::Enum(OPTION, a) = &recv else { unreachable!() };
                let names: Vec<_> = match &a[0] {
                    Type::Struct(i, _) => self.p.defs.structs[*i].fields.iter().map(|f| format!("\"{}\"", f.0)).collect(),
                    _ => vec![],
                };
                let c = self.lit(&names.join(","));
                return self.konst(c, ty);
            }
            "__kinds" => {
                let Type::Enum(OPTION, a) = &recv else { unreachable!() };
                let mut all = String::new();
                if let Type::Struct(i, a) = &a[0] {
                    for (name, t, ..) in &self.p.defs.structs[*i].fields {
                        let t = match t.subst(a) {
                            Type::Enum(OPTION, a) => a[0].clone(),
                            t => t,
                        };
                        let kind = match &t {
                            Type::Int | Type::Float | Type::Bool | Type::Str => self.p.defs.show(&t, &[]),
                            Type::Enum(i, _) if *i != OPTION && Some(*i) != self.p.json => "str".into(),
                            _ => "json".into(),
                        };
                        all += &format!("\"{name}\":{kind},");
                    }
                }
                let c = self.lit(&all);
                return self.konst(c, ty);
            }
            "channel" => format!("new_{}({all}, {line})", self.mangle(&ty)),
            "is_null" => format!("{all} == NULL"),
            _ if matches!(recv, Type::Chan(_)) => {
                let f = self.op(name, &recv);
                format!("{f}({all}, {line})")
            }
            _ if recv == Type::Str => match name {
                "contains" => format!("rv_find({all}, 0) >= 0"),
                "starts_with" => format!("rv_starts({all})"),
                "ends_with" => format!("rv_ends({all})"),
                "upper" | "lower" | "trim" => format!("rv_{name}({all})"),
                _ => format!("rv_{name}({all}, {line})"),
            },
            "contains" => format!("{}({all}) >= 0", self.op("index", &recv)),
            "slice" => format!("{}({all}, {line})", self.op("slice", &recv)),
            "sorted" => {
                let v = vs.into_iter().next().unwrap();
                let v = self.take(v);
                let t = self.temp(&v, ty);
                let f = self.op("sort", &recv);
                w!(self.out, "{f}(&{});", t.c);
                return t;
            }
            "has" => format!("has_{}({all})", self.mangle(&recv)),
            "get" | "get_or" | "keys" | "values" | "join" => format!("{}({all})", self.op(name, &recv)),
            _ => unreachable!("{name}"),
        };
        self.mangle(&ty);
        self.finish(call, ty)
    }

    /// Qabul qiluvchini o'zgartiradigan metodlar.
    fn mutating(&mut self, name: &'static str, place: &'a TExpr, args: &'a [TExpr], ty: Type, line: u32) -> Val {
        let recv = self.ty(&place.ty);
        let p = self.prep(place, args.iter().any(has_ref));
        let mut c = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let v = self.ex(a);
            // push va insert qiymatga egalik qiladi.
            if (name == "push" && i == 0) || (name == "insert" && i == 1) {
                let t = v.ty.clone();
                let own = self.take(v);
                let x = self.fresh();
                w!(self.out, "{} {x} = {own};", self.cty(&t));
                c.push(x);
            } else {
                c.push(self.stabilize(v).c);
            }
        }
        let lv = self.lvalue(&p);
        let f = if name == "push" { format!("push_{}", self.mangle(&recv)) } else { self.op(name, &recv) };
        let mut a = vec![format!("&{lv}")];
        a.extend(c);
        if matches!(name, "insert" | "swap" | "add") || (name == "remove" && matches!(recv, Type::List(_))) {
            a.push(line.to_string());
        }
        self.finish(format!("{f}({})", a.join(", ")), ty)
    }

    // ---- match ----

    /// Shoxlar ichida o'zgarishi mumkin bo'lgan qiymat saqlab qo'yiladi.
    fn scrutinee(&mut self, e: &'a TExpr) -> Val {
        let v = self.ex(e);
        self.stabilize(v)
    }

    fn match_arms<B>(&mut self, v: &Val, arms: &'a [(TPat, B)], mut body: impl FnMut(&mut Self, &'a B)) {
        for (i, (p, b)) in arms.iter().enumerate() {
            let (mut tests, mut binds) = (Vec::new(), Vec::new());
            self.pattern(p, v.c.clone(), &v.ty, &mut tests, &mut binds);
            if i > 0 {
                w!(self.out, "else");
            }
            // To'liqlik tekshirilgan, demak oxirgi shoxda shart kerak emas.
            if i + 1 < arms.len() && !tests.is_empty() {
                w!(self.out, "if ({})", tests.join(" && "));
            }
            w!(self.out, "{{");
            for (l, path, ty) in binds {
                w!(self.out, "{} {} = {path};", self.cty(&ty), self.local(l));
            }
            body(self, b);
            w!(self.out, "}}");
        }
    }

    fn pattern(&mut self, p: &TPat, path: String, ty: &Type, tests: &mut Vec<String>, binds: &mut Vec<(usize, String, Type)>) {
        match p {
            TPat::Wild => {}
            TPat::Bind(l) => binds.push((*l, path, ty.clone())),
            TPat::Int(v) if *v == i64::MIN => tests.push(format!("{path} == INT64_MIN")),
            TPat::Int(v) => tests.push(format!("{path} == INT64_C({v})")),
            TPat::Bool(v) => tests.push(format!("{path} == {v}")),
            TPat::Str(s) => {
                let l = self.lit(s);
                tests.push(format!("eq_str({path}, {l})"));
            }
            TPat::Variant(v, ps) => {
                tests.push(format!("{path}.tag == {v}"));
                let Type::Enum(id, a) = ty else { unreachable!() };
                let tys = self.p.defs.payload(*id, a, *v);
                for (k, (q, t)) in ps.iter().zip(&tys).enumerate() {
                    let sub = self.payload_path(&path, ty, *v, k);
                    self.pattern(q, sub, t, tests, binds);
                }
            }
        }
    }

    // ---- Gaplar ----

    fn cond(&mut self, e: &'a TExpr) -> String {
        self.frames.push(vec![]);
        let v = self.ex(e);
        let t = self.fresh();
        w!(self.out, "bool {t} = {};", v.c);
        self.pop_frame();
        t
    }

    fn loop_body(&mut self, b: &'a [TStmt]) -> usize {
        self.tmp += 1;
        let id = self.tmp;
        self.loops.push(Loop { id, depth: self.frames.len() });
        self.block(b);
        self.loops.pop();
        w!(self.out, "cont_{id}:;");
        id
    }

    /// Eng ichki siklni kerak bo'lsa ikki nusxada chiqaradi: ro'yxatlar sikldan oldin bir marta
    /// tekshirilgan tez nusxa va odatdagi nusxa (`hoist.rs`). `own`: siklning o'z o'zgaruvchilari.
    fn versioned(&mut self, own: &[usize], cond: Option<&'a TExpr>, body: &'a [TStmt], range: Option<(usize, &str, &str, bool)>, emit: impl Fn(&mut Self)) {
        let fast = self.hoist(own, cond, body, range);
        if fast.is_empty() {
            return emit(self);
        }
        let all: Vec<_> = fast.iter().map(|f| f.c.clone()).collect();
        w!(self.out, "if ({}) {{", all.join(" && "));
        self.fast = fast;
        emit(self);
        self.fast.clear();
        w!(self.out, "}} else {{");
        emit(self);
        w!(self.out, "}}");
    }

    fn hoist(&mut self, own: &[usize], cond: Option<&'a TExpr>, body: &'a [TStmt], range: Option<(usize, &str, &str, bool)>) -> Vec<Fast> {
        let mut s = Scan::default();
        s.bound.extend(own);
        let mut rc = |t: &Type| {
            let t = self.ty(t);
            self.rc(&t)
        };
        if let Some(c) = cond {
            s.expr(c, &mut rc);
        }
        s.stmts(body, &mut rc);
        let mut out: Vec<Fast> = Vec::new();
        if s.nested {
            return out;
        }
        for chain in std::mem::take(&mut s.chains) {
            // Eng uzun o'zgarmas yo'l: undan keyingi indeks har qadamda o'zgarishi mumkin.
            let mut e = chain;
            let (list, idx) = loop {
                match &e.kind {
                    TKind::Index(b, i) if matches!(b.ty, Type::List(_)) && s.fixed(b) => break (&**b, &**i),
                    TKind::Index(b, _) | TKind::Field(b, _) => e = b,
                    _ => break (e, e),
                }
            };
            let (Some(root), Some(key)) = (list.root(), key(list)) else { continue };
            let l = &self.f.locals[root];
            if std::ptr::eq(list, idx) || ((l.mutable || l.inout) && s.bare.contains(&root)) {
                continue;
            }
            let uniq = s.written.contains(&root);
            let by = range.filter(|r| matches!(idx.kind, TKind::Local(l) if l == r.0) && !s.written.contains(&r.0));
            // Diapazonsiz faqat yozish foyda beradi: o'qishni C kompilyatori o'zi sikldan chiqaradi.
            let known = out.iter().any(|f| f.key == key && f.range == by.map(|r| r.0));
            if known || (by.is_none() && !uniq) || out.len() >= 8 {
                continue;
            }
            let mut tests = Vec::new();
            let path = self.fast_path(list, uniq, &mut tests);
            if let Some((_, from, to, inclusive)) = by {
                tests.push(format!("{from} >= 0 && {to} {} {path}->len", if inclusive { "<" } else { "<=" }));
            }
            let c = self.fresh();
            let t = self.ty(&list.ty);
            w!(self.out, "{} {c} = {} ? {path} : NULL;", self.cty(&t), tests.join(" && "));
            out.push(Fast { key, c, range: by.map(|r| r.0), uniq });
        }
        out
    }

    /// Tekshirilgan yo'lning C ifodasi. Shartlar tartib bilan `tests` ga tushadi.
    fn fast_path(&mut self, e: &TExpr, uniq: bool, tests: &mut Vec<String>) -> String {
        let c = match &e.kind {
            TKind::Local(l) if self.f.locals[*l].inout => format!("(*{})", self.local(*l)),
            TKind::Local(l) => self.local(*l),
            TKind::Field(b, k) => format!("{}.f{k}", self.fast_path(b, uniq, tests)),
            TKind::Index(b, i) => {
                let b = self.fast_path(b, uniq, tests);
                let i = self.ex_simple(i);
                tests.push(format!("(uint64_t){i} < (uint64_t){b}->len"));
                format!("{b}->data[{i}]")
            }
            _ => unreachable!(),
        };
        if uniq && matches!(self.ty(&e.ty), Type::List(_)) {
            tests.push(format!("{c}->rc == 1"));
        }
        c
    }

    fn ex_simple(&self, i: &TExpr) -> String {
        match &i.kind {
            TKind::Local(l) if self.f.locals[*l].inout => format!("(*{})", self.local(*l)),
            TKind::Local(l) => self.local(*l),
            TKind::Int(i64::MIN) => "INT64_MIN".into(),
            TKind::Int(n) => format!("INT64_C({n})"),
            _ => unreachable!(),
        }
    }

    fn fast_for(&self, base: &TExpr, idx: &TExpr, write: bool) -> Option<Fast> {
        if self.fast.is_empty() {
            return None;
        }
        let k = key(base)?;
        let ranged = |f: &&Fast| f.range.is_some_and(|r| matches!(idx.kind, TKind::Local(l) if l == r));
        let ok = |f: &&Fast| f.key == k && (f.uniq || !write);
        let mut found = self.fast.iter().rev().filter(ok).find(ranged);
        if found.is_none() && write {
            found = self.fast.iter().rev().filter(ok).find(|f| f.range.is_none());
        }
        found.cloned()
    }

    fn stmt(&mut self, s: &'a TStmt) {
        self.line = s.line;
        if self.debug {
            let at = Span::from_loc(s.line);
            w!(self.out, "#line {} {}", at.line, self.files[at.file as usize]);
        }
        self.frames.push(vec![]);
        match &s.kind {
            TStmtKind::Let(None, e) => {
                self.ex(e);
            }
            TStmtKind::Let(Some(l), e) => {
                let v = self.ex(e);
                let ty = v.ty.clone();
                self.no_void(&ty);
                let name = self.local(*l);
                let borrow = !v.owned && v.long && !self.f.locals[*l].mutable;
                let c = if borrow { v.c } else { self.take(v) };
                w!(self.out, "{} {name} = {c};", self.cty(&ty));
                self.pop_frame();
                if !borrow && self.rc(&ty) {
                    self.owned_locals.insert(*l);
                    self.frames.last_mut().unwrap().push((name, ty));
                }
                return;
            }
            TStmtKind::Assign(place, op, rhs) => self.assign(place, *op, rhs, s.line),
            TStmtKind::Expr(e) => {
                self.ex(e);
            }
            TStmtKind::If(c, a, b) => {
                let c = self.cond(c);
                w!(self.out, "if ({c}) {{");
                self.block(a);
                if !b.is_empty() {
                    w!(self.out, "}} else {{");
                    self.block(b);
                }
                w!(self.out, "}}");
            }
            TStmtKind::While(c, b) => self.versioned(&[], Some(c), b, None, |g| {
                w!(g.out, "for (;;) {{");
                let c = g.cond(c);
                w!(g.out, "if (!{c}) break;");
                let id = g.loop_body(b);
                w!(g.out, "}}\nbrk_{id}:;");
            }),
            TStmtKind::ForRange(l, a, b, inclusive, body) => {
                let vs = self.exs(&[a, b]);
                let (x, y) = (self.fresh(), self.fresh());
                w!(self.out, "int64_t {x} = {}, {y} = {};", vs[0].c, vs[1].c);
                self.versioned(&[*l], None, body, Some((*l, &x, &y, *inclusive)), |g| {
                    let l = g.local(*l);
                    if *inclusive {
                        // Hisoblagich ishorasiz: 0..=INT64_MAX ham to'lib ketmaydi.
                        let n = g.fresh();
                        w!(g.out, "uint64_t {n} = {x} <= {y} ? (uint64_t){y} - (uint64_t){x} + 1 : 0;");
                        w!(g.out, "for (int64_t {l} = {x}; {n} > 0; {n}--, {l} = (int64_t)((uint64_t){l} + 1)) {{");
                    } else {
                        w!(g.out, "for (int64_t {l} = {x}; {l} < {y}; {l}++) {{");
                    }
                    let id = g.loop_body(body);
                    w!(g.out, "}}\nbrk_{id}:;");
                });
            }
            TStmtKind::ForIn(first, second, it, body) => {
                let v = self.ex(it);
                // Sikl davomida asl ro'yxat o'zgarsa ham aylanayotgan nusxa o'zgarmaydi.
                let v = if v.owned || v.long { v } else { let t = v.ty.clone(); let c = self.take(v); self.temp(&c, t) };
                let own: Vec<_> = [*first].into_iter().chain(*second).collect();
                self.versioned(&own, None, body, None, |g| {
                    let i = g.fresh();
                    let (a, b) = (g.local(*first), second.map(|l| g.local(l)));
                    match v.ty.clone() {
                        Type::List(e) => {
                            w!(g.out, "for (int64_t {i} = 0; {i} < {}->len; {i}++) {{", v.c);
                            let e = g.cty(&e);
                            match b {
                                None => w!(g.out, "{e} {a} = {}->data[{i}];", v.c),
                                Some(b) => w!(g.out, "int64_t {a} = {i};\n{e} {b} = {}->data[{i}];", v.c),
                            }
                        }
                        Type::Map(k, e) => {
                            w!(g.out, "for (int64_t {i} = 0; {i} < {}->used; {i}++) {{", v.c);
                            w!(g.out, "if (!{}->ents[{i}].h) continue;", v.c);
                            w!(g.out, "{} {a} = {}->ents[{i}].k;", g.cty(&k), v.c);
                            if let Some(b) = b {
                                w!(g.out, "{} {b} = {}->ents[{i}].v;", g.cty(&e), v.c);
                            }
                        }
                        _ => unreachable!(),
                    }
                    let id = g.loop_body(body);
                    w!(g.out, "}}\nbrk_{id}:;");
                });
            }
            TStmtKind::Match(e, arms) => {
                let v = self.scrutinee(e);
                self.match_arms(&v, arms, |g, b| g.block(b));
            }
            TStmtKind::Return(e) => {
                let ret = self.ret.clone();
                match e {
                    None => {
                        self.release_from(0, None);
                        w!(self.out, "return;");
                    }
                    Some(TExpr { kind: TKind::Local(l), .. }) if self.owned_locals.contains(l) => {
                        let l = self.local(*l);
                        self.release_from(0, Some(&l));
                        w!(self.out, "return {l};");
                    }
                    Some(e) => {
                        let v = self.ex(e);
                        let c = self.take(v);
                        let r = self.fresh();
                        w!(self.out, "{} {r} = {c};", self.cty(&ret));
                        self.release_from(0, None);
                        w!(self.out, "return {r};");
                    }
                }
            }
            TStmtKind::Spawn(e) => self.spawn(e, s.line),
            TStmtKind::Break | TStmtKind::Continue => {
                let l = self.loops.last().unwrap();
                let (id, depth) = (l.id, l.depth);
                self.release_from(depth, None);
                let to = if matches!(s.kind, TStmtKind::Break) { "brk" } else { "cont" };
                w!(self.out, "goto {to}_{id};");
            }
            TStmtKind::Block(b) => {
                w!(self.out, "{{");
                self.block(b);
                w!(self.out, "}}");
            }
        }
        self.pop_frame();
    }

    fn assign(&mut self, place: &'a TExpr, op: Option<BinOp>, rhs: &'a TExpr, line: u32) {
        let ty = self.ty(&place.ty);
        if op.is_none()
            && matches!(ty, Type::Str | Type::List(_))
            && let Some(adds) = self_append(place, rhs)
        {
            // `x = x + a + b`: nusxasiz, `x += a; x += b` kabi. Qiymatlar avval hisoblanadi: ichida `?` bo'lishi mumkin.
            return self.append(place, &adds, &ty);
        }
        if op == Some(BinOp::Add)
            && ty == Type::Str
            && matches!(rhs.kind, TKind::Interp(_))
            && !rhs.any(&|e| matches!(e.kind, TKind::Local(i) if Some(i) == place.root()) || has_ref(e))
        {
            return self.append(place, &[rhs], &ty);
        }
        let p = self.prep(place, has_ref(rhs));
        // `x += f(&x)`: `x` ning eski qiymati olinadi, `x = x + f(&x)` dagidek.
        let old = (op.is_some() && changes(rhs, place.root())).then(|| {
            let lv = self.lvalue(&p);
            self.stabilize(Val { c: lv, ty: ty.clone(), owned: false, stable: false, long: false })
        });
        let v = self.ex(rhs);
        if let (Some(op), Some(old)) = (op, old) {
            let v = self.stabilize(v);
            let r = self.binary(op, old, v, ty.clone(), line);
            let own = self.take(r);
            let x = self.fresh();
            w!(self.out, "{} {x} = {own};", self.cty(&ty));
            let lv = self.lvalue(&p);
            self.store(&lv, &x, &ty);
            return;
        }
        if let Some(op) = op {
            if matches!(ty, Type::Str | Type::List(_)) {
                let v = if v.owned || v.long { v } else { let t = v.ty.clone(); let c = self.take(v); self.temp(&c, t) };
                let f = if ty == Type::Str { "rv_str_append".into() } else { self.op("append", &ty) };
                let lv = self.lvalue(&p);
                w!(self.out, "{f}(&{lv}, {});", v.c);
                return;
            }
            let v = self.stabilize(v);
            let lv = self.lvalue(&p);
            let old = Val { c: lv.clone(), ty: ty.clone(), owned: false, stable: false, long: false };
            let r = self.binary(op, old, v, ty, line);
            w!(self.out, "{lv} = {};", r.c);
            return;
        }
        let own = self.take(v);
        let x = self.fresh();
        w!(self.out, "{} {x} = {own};", self.cty(&ty));
        if let Place::Index(b, t @ Type::Map(..), k, ..) = &p {
            // m[k] = v: kalit bo'lmasa qo'shiladi.
            let b = self.lvalue(b);
            w!(self.out, "set_{}(&{b}, {}, {x});", self.mangle(t), k.c);
            return;
        }
        let lv = self.lvalue(&p);
        self.store(&lv, &x, &ty);
    }

    /// Joyiga qo'shish. Qo'shiluvchilar joyning o'ziga tegmaydi; `"x{i}"` oraliq satrsiz yoziladi.
    fn append(&mut self, place: &'a TExpr, adds: &[&'a TExpr], ty: &Type) {
        let p = self.prep(place, adds.iter().any(|e| has_ref(e)));
        let parts: Vec<&'a TExpr> = adds
            .iter()
            .flat_map(|e| match &e.kind {
                TKind::Interp(ps) => ps.iter().collect(),
                _ => vec![*e],
            })
            .collect();
        let vs: Vec<_> = self
            .exs(&parts)
            .into_iter()
            .map(|v| {
                if v.owned || v.long || !self.rc(&v.ty) {
                    return v;
                }
                let t = v.ty.clone();
                let c = self.take(v);
                self.temp(&c, t)
            })
            .collect();
        let lv = self.lvalue(&p);
        for v in vs {
            if v.ty == *ty {
                let f = if *ty == Type::Str { "rv_str_append".into() } else { self.op("append", ty) };
                w!(self.out, "{f}(&{lv}, {});", v.c);
            } else {
                let f = self.op("show", &v.ty);
                w!(self.out, "{f}(&{lv}, {}, false);", v.c);
            }
        }
    }

    /// Joyga yangi qiymat qo'yib, eskisini ozod qiladi.
    fn store(&mut self, lv: &str, x: &str, ty: &Type) {
        if self.rc(ty) {
            let old = self.fresh();
            w!(self.out, "{} {old} = {lv};\n{lv} = {x};", self.cty(ty));
            self.release(&old, ty);
        } else {
            w!(self.out, "{lv} = {x};");
        }
    }
}
