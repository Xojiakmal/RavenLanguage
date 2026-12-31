//! Tipli IR dan C kod: monomorfizatsiya, hisoblash tartibi va xotira hisobi shu yerda.
//!
//! Qoidalar:
//! - har ifoda alohida C o'zgaruvchisiga hisoblanadi, shuning uchun tartib doim chapdan o'ngga;
//! - qiymat yo "egalik" (bo'shatish shart), yo "qarz" (egasi boshqa joyda) bo'ladi;
//! - `frames` hozir tirik egalik qiymatlarini saqlaydi: `return`, `break`, `?` ularni bo'shatadi.

use crate::diag::{Diag, Span, err};
use crate::hoist::{Scan, key};
use crate::tir::*;
use crate::types::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const BASE: &str = include_str!("../../runtime/raven_rt.h");
const LIST: &str = include_str!("../../runtime/list.h");
const MAP: &str = include_str!("../../runtime/map.h");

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
    file: String,
    mangled: HashMap<Type, String>,
    /// Ro'yxatga olingan tiplar, topilish tartibida.
    types: Vec<Type>,
    boxed: HashMap<(Type, usize, usize), bool>,
    ops: HashSet<(&'static str, Type)>,
    op_queue: Vec<(&'static str, Type)>,
    lits: HashMap<String, usize>,
    lit_src: String,
    fns: HashMap<(usize, Vec<Type>), String>,
    fn_queue: Vec<(usize, Vec<Type>)>,
    too_deep: Option<u32>,
    // Joriy funksiya.
    f: &'a TFn,
    targs: Vec<Type>,
    ret: Type,
    out: String,
    frames: Vec<Vec<(String, Type)>>,
    owned_locals: HashSet<usize>,
    loops: Vec<Loop>,
    fast: Vec<Fast>,
    tmp: usize,
    line: u32,
}

pub fn emit(p: &Program, file: &str, debug: bool) -> Result<String, Diag> {
    let mut g = Gen {
        p,
        debug,
        file: c_str(file.as_bytes()),
        mangled: HashMap::new(),
        types: vec![],
        boxed: HashMap::new(),
        ops: HashSet::new(),
        op_queue: vec![],
        lits: HashMap::new(),
        lit_src: String::new(),
        fns: HashMap::new(),
        fn_queue: vec![],
        too_deep: None,
        f: &p.fns[p.main],
        targs: vec![],
        ret: Type::Void,
        out: String::new(),
        frames: vec![],
        owned_locals: HashSet::new(),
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

fn has_ref(e: &TExpr) -> bool {
    e.any(&|e| matches!(e.kind, TKind::Ref(_)))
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
            Type::Map(k, v) => format!("M_{}_{}", self.mangle(k), self.mangle(v)),
            Type::Struct(i, a) => format!("S{i}{}{}", self.p.defs.structs[*i].name, args(self, a)),
            Type::Enum(i, a) => format!("E{i}{}{}", self.p.defs.enums[*i].name, args(self, a)),
            Type::Fn(p, r) => format!("F{}{}_{}", p.len(), args(self, p), self.mangle(r)),
        };
        // Rekursiv tipda ichki chaqiruv uni allaqachon ro'yxatga olgan bo'lishi mumkin.
        if self.mangled.insert(t.clone(), m.clone()).is_some() {
            return m;
        }
        if !matches!(m.as_str(), "int" | "float" | "bool" | "str" | "void") {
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

    fn cty(&mut self, t: &Type) -> String {
        let m = self.mangle(t);
        match t {
            Type::Float => "double".into(),
            Type::Bool => "bool".into(),
            Type::Str => "RvStr*".into(),
            Type::Void => "void".into(),
            Type::List(_) | Type::Map(..) => format!("{m}*"),
            Type::Struct(..) | Type::Enum(..) | Type::Fn(..) => m,
            _ => "int64_t".into(),
        }
    }

    /// Yordamchi funksiyani (`eq`, `show`, ...) talab qiladi va nomini qaytaradi.
    fn op(&mut self, op: &'static str, t: &Type) -> String {
        if matches!(t, Type::List(_) | Type::Map(..) | Type::Struct(..) | Type::Enum(..) | Type::Fn(..))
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
        match t {
            Type::Str | Type::List(_) | Type::Map(..) => true,
            Type::Struct(i, a) => {
                let fs: Vec<Type> = self.p.defs.structs[*i].fields.iter().map(|f| f.1.subst(a)).collect();
                fs.iter().any(|f| self.rc(f))
            }
            Type::Enum(i, a) => (0..self.p.defs.enums[*i].variants.len()).any(|v| {
                let fs = self.p.defs.payload(*i, a, v);
                fs.iter().enumerate().any(|(k, f)| self.is_boxed(t, v, k) || self.rc(f))
            }),
            _ => false,
        }
    }

    /// Enum maydoni shu enumni qiymat sifatida o'z ichiga olsa, u heap'da turadi.
    fn is_boxed(&mut self, t: &Type, variant: usize, k: usize) -> bool {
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

    fn program(&mut self) -> Result<String, Diag> {
        let main = self.fn_name(self.p.main, vec![]);
        let main_ret = self.p.fns[self.p.main].ret.clone();
        let mut bodies = String::new();
        let mut helpers = String::new();
        loop {
            if let Some(line) = self.too_deep {
                let msg = "generik tip cheksiz o'sib ketdi: o'zini kattaroq tip bilan chaqirmoqda";
                return Err(err("E0601", Span { line, col: 1, len: 1 }, msg));
            }
            if let Some((id, targs)) = self.fn_queue.pop() {
                bodies.push_str(&self.function(id, targs));
            } else if let Some((op, t)) = self.op_queue.pop() {
                helpers.push_str(&self.helper(op, &t));
            } else {
                break;
            }
        }
        let mut entry = format!("static void rv_main(void) {{\n    {main}();\n}}\n");
        if main_ret != Type::Void {
            let m = self.mangle(&main_ret);
            entry = format!(
                "static void rv_main(void) {{\n    {m} r = {main}();\n    if (r.tag == 1) {{\n        rv_flush();\n        \
                 RvStr* s = r.u.v1.f0.f0;\n        rv_write_all(2, \"xato: \", 6);\n        \
                 rv_write_all(2, s->data, (size_t)s->len);\n        rv_write_all(2, \"\\n\", 1);\n        \
                 _exit(1);\n    }}\n}}\n"
            );
        }
        let types = self.type_defs();
        let mut protos = String::new();
        for l in helpers.lines().chain(bodies.lines()) {
            if l.starts_with("static ")
                && let Some((sig, _)) = l.split_once(") {")
            {
                w!(protos, "{sig});");
            }
        }
        Ok(format!(
            "#define RV_FILE {}\n{BASE}\n{types}\n{}\n{protos}\n{helpers}\n{bodies}\n{entry}",
            self.file, self.lit_src
        ))
    }

    fn type_defs(&mut self) -> String {
        let types = self.types.clone();
        let mut out = String::new();
        for t in &types {
            let m = self.mangle(t);
            if !matches!(t, Type::Fn(..)) {
                w!(out, "typedef struct {m} {m};");
            }
        }
        for t in &types {
            if let Type::Fn(p, r) = t {
                let (m, r) = (self.mangle(t), self.cty(r));
                let p: Vec<_> = p.iter().map(|t| self.cty(t)).collect();
                let p = if p.is_empty() { "void".into() } else { p.join(", ") };
                w!(out, "typedef {r} (*{m})({p});");
            }
        }
        let mut done = HashSet::new();
        for t in &types {
            self.value_def(t, &mut done, &mut out);
        }
        for t in &types {
            if let Type::Enum(i, a) = t {
                let m = self.mangle(t);
                for v in 0..self.p.defs.enums[*i].variants.len() {
                    for (k, f) in self.p.defs.payload(*i, a, v).iter().enumerate() {
                        if self.is_boxed(t, v, k) {
                            w!(out, "struct Box_{m}_{v}_{k} {{ int64_t rc; {} v; }};", self.cty(f));
                        }
                    }
                }
            }
            if matches!(t, Type::List(_) | Type::Map(..)) {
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
                                let _ = write!(fs, "struct Box_{m}_{v}_{k}* f{k}; ");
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
                            w!(out, "struct Box_{m}_{v}_{k};");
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
        match t {
            Type::List(_) | Type::Map(..) => return self.template(t, op),
            Type::Fn(..) => {
                if op == "core" {
                    w!(s, "static inline {m} retain_{m}({m} f) {{\n    return f;\n}}");
                    w!(s, "static inline void release_{m}({m} f) {{\n}}");
                } else if op == "show" {
                    w!(s, "static void show_{m}(RvStr** b, {m} f, bool quoted) {{\n    rv_puts(b, \"fn\");\n}}");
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
                    "show" => {
                        w!(s, "static void show_{m}(RvStr** b, {m} x, bool quoted) {{");
                        w!(s, "    rv_puts(b, \"{}(\");", info.name);
                        for (k, f) in fs.iter().enumerate() {
                            let sep = if k > 0 { ", " } else { "" };
                            w!(s, "    rv_puts(b, \"{sep}{}: \");", info.fields[k].0);
                            w!(s, "    {}(b, x.f{k}, true);", self.op("show", f));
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
                let inline = if payloads.iter().enumerate().any(|(v, p)| (0..p.len()).any(|k| self.is_boxed(t, v, k))) {
                    ""
                } else {
                    "inline "
                };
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

    fn payload_path(&mut self, base: &str, t: &Type, v: usize, k: usize) -> String {
        let b = if self.is_boxed(t, v, k) { "->v" } else { "" };
        format!("{base}.u.v{v}.f{k}{b}")
    }

    // ---- Funksiyalar ----

    fn fn_name(&mut self, id: usize, targs: Vec<Type>) -> String {
        if targs.iter().any(|t| t.size() > MAX_SIZE) {
            self.too_deep.get_or_insert(self.line);
        }
        let key = (id, targs);
        if let Some(n) = self.fns.get(&key) {
            return n.clone();
        }
        let n = format!("f{}_{}", self.fns.len(), self.p.fns[id].name);
        self.fns.insert(key.clone(), n.clone());
        self.fn_queue.push(key);
        n
    }

    fn function(&mut self, id: usize, targs: Vec<Type>) -> String {
        let name = self.fns[&(id, targs.clone())].clone();
        self.f = &self.p.fns[id];
        self.targs = targs;
        self.ret = self.ty(&self.f.ret);
        self.out = String::new();
        self.frames.clear();
        self.owned_locals.clear();
        self.tmp = 0;
        let mut ps = Vec::new();
        for i in 0..self.f.params {
            let t = self.ty(&self.f.locals[i].ty);
            let star = if self.f.locals[i].inout { "*" } else { "" };
            ps.push(format!("{}{star} {}", self.cty(&t), self.local(i)));
        }
        let ps = if ps.is_empty() { "void".into() } else { ps.join(", ") };
        let ret = self.cty(&self.ret.clone());
        w!(self.out, "static {ret} {name}({ps}) {{");
        let f = self.f;
        self.block(&f.body);
        if self.ret != Type::Void {
            w!(self.out, "__builtin_unreachable();");
        }
        w!(self.out, "}}");
        std::mem::take(&mut self.out)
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
        for s in b {
            self.stmt(s);
        }
        self.pop_frame();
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
                "static struct {{ int64_t rc, len, cap; char data[{}]; }} s{id} = {{RV_IMM, {1}, {1}, {2}}};",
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
                let c = self.fn_name(*id, targs);
                self.cty(&ty);
                self.konst(c, ty)
            }
            TKind::List(items) => {
                let m = self.mangle(&ty);
                if items.is_empty() {
                    return self.konst(format!("(&empty_{m})"), ty);
                }
                let vs = self.exs(&items.iter().collect::<Vec<_>>());
                let t = self.temp(&format!("new_{m}({})", vs.len()), ty);
                let n = vs.len();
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
                let f = self.fn_name(*id, targs);
                let a = self.args(args);
                self.finish(format!("{f}({})", a.join(", ")), ty)
            }
            TKind::CallPtr(f, args) => {
                let f = self.ex(f);
                let f = if args.iter().any(has_ref) { self.stabilize(f) } else { f };
                let a = self.args(args);
                self.finish(format!("{}({})", f.c, a.join(", ")), ty)
            }
            TKind::Builtin(name, args) => self.builtin(name, args, ty, line),
            TKind::Try(x) => {
                let v = self.ex(x);
                let ret = self.ret.clone();
                let rm = self.mangle(&ret);
                w!(self.out, "if ({}.tag == 1) {{", v.c);
                let r = self.fresh();
                if matches!(v.ty, Type::Enum(RESULT, _)) {
                    w!(self.out, "{rm} {r} = mk_{rm}_1(retain_S0Error({}.u.v1.f0));", v.c);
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
    fn args(&mut self, args: &'a [TExpr]) -> Vec<String> {
        enum A {
            V(Val),
            P(Place),
        }
        let any = args.iter().any(has_ref);
        let mut vs = Vec::new();
        for a in args {
            vs.push(match &a.kind {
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

    // ---- O'rnatilgan funksiyalar ----

    fn builtin(&mut self, name: &'static str, args: &'a [TExpr], ty: Type, line: u32) -> Val {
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
        let vs = self.exs(&args.iter().collect::<Vec<_>>());
        let c: Vec<String> = vs.iter().map(|v| v.c.clone()).collect();
        let all = c.join(", ");
        let recv = vs.first().map_or(Type::Void, |v| v.ty.clone());
        let call = match name {
            "print" => {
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
                format!("rv_print({b})")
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
                    w!(self.out, "rv_panic({}.u.v1.f0.f0, {line});\n}}", c[0]);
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
        if matches!(name, "insert" | "swap") || (name == "remove" && matches!(recv, Type::List(_))) {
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
            w!(self.out, "#line {} {}", s.line, self.file);
        }
        self.frames.push(vec![]);
        match &s.kind {
            TStmtKind::Let(None, e) => {
                self.ex(e);
            }
            TStmtKind::Let(Some(l), e) => {
                let v = self.ex(e);
                let ty = v.ty.clone();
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
        let p = self.prep(place, has_ref(rhs));
        let v = self.ex(rhs);
        let ty = self.ty(&place.ty);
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
        if self.rc(&ty) {
            let old = self.fresh();
            w!(self.out, "{} {old} = {lv};\n{lv} = {x};", self.cty(&ty));
            self.release(&old, &ty);
        } else {
            w!(self.out, "{lv} = {x};");
        }
    }
}
