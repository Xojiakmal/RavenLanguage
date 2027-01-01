//! Nomlar, tiplar, o'zgaruvchanlik va oqimni tekshiradi, natijada tipli IR beradi.

use crate::ast::*;
use crate::hints;
use crate::diag::{Diag, Span, err};
use crate::exhaust;
use crate::modules::CORE_PREFIX;
use crate::tir::*;
use crate::types::*;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

#[path = "ide.rs"]
pub mod ide;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Head {
    Struct(usize),
    Enum(usize),
    List,
    Str,
}

struct Sig {
    name: String,
    tparams: Vec<TParamInfo>,
    params: Vec<(String, Type, bool)>,
    ret: Type,
    file: u32,
    method: bool,
    /// C konstantasi.
    value: bool,
}

/// O'rnatilgan metod imzosi.
struct BSig {
    params: Vec<Type>,
    ret: Type,
    mutates: bool,
    bounds: Vec<(Type, Bound)>,
}

/// Joriy funksiya holati.
#[derive(Default)]
struct FnState {
    tparams: Vec<TParamInfo>,
    ret: Option<Type>,
    locals: Vec<Local>,
    /// `locals` e'lon qilingan joylar.
    spans: Vec<Span>,
    scopes: Vec<HashMap<String, usize>>,
    vars: Vec<Option<Type>>,
    new_vars: Vec<(usize, Span)>,
    bounds: Vec<(Type, Bound, Span)>,
    /// Gap oxirida `void` chiqmasligi kerak bo'lgan tiplar.
    values: Vec<(Type, Span)>,
    /// `min`/`max`/`abs`: tipi keyin aniqlanadigan chaqiruvlar.
    numbers: Vec<(Type, &'static str, Span)>,
    /// `MAX_SIZE` dan katta tip olgan o'zgaruvchi.
    too_big: Option<usize>,
    loops: usize,
    params: usize,
    /// Closure tanasida: o'rab turgan funksiya va undan ushlanganlar (u yerdagi, bu yerdagi lokal).
    outer: Option<Box<FnState>>,
    captures: Vec<(usize, usize)>,
}

impl FnState {
    fn resolve(&self, t: &Type) -> Type {
        let mut t = t.clone();
        while let Type::Var(v) = t {
            match &self.vars[v] {
                Some(u) => t = u.clone(),
                None => break,
            }
        }
        t
    }

    fn zonk(&self, t: &Type) -> Type {
        self.resolve(t).map(&mut |t| self.zonk(t))
    }

    fn has(&self, n: &str) -> bool {
        self.scopes.iter().any(|s| s.contains_key(n)) || self.outer.as_ref().is_some_and(|f| f.has(n))
    }

    /// Lokal o'zgaruvchi. Tashqi funksiyadagisi shu yerda ushlanadi: nusxasi o'zgarmas lokal bo'ladi.
    fn find(&mut self, n: &str) -> Option<usize> {
        if let Some(id) = self.scopes.iter().rev().find_map(|s| s.get(n).copied()) {
            return Some(id);
        }
        let f = self.outer.as_mut()?;
        let from = f.find(n)?;
        let id = self.locals.len();
        self.locals.push(Local { name: n.to_string(), ty: f.zonk(&f.locals[from].ty), mutable: false, inout: false });
        self.spans.push(f.spans[from]);
        self.captures.push((from, id));
        self.scopes[0].insert(n.to_string(), id);
        Some(id)
    }
}

struct Checker {
    /// C qismi bor standart modullarning fayllari: ular bir-birining ichki nomlarini ko'radi.
    std: HashSet<u32>,
    defs: Defs,
    types: HashMap<String, Head>,
    sigs: Vec<Sig>,
    fns: HashMap<String, usize>,
    methods: HashMap<(Head, String), usize>,
    consts: HashMap<String, (TKind, Type)>,
    diags: Vec<Diag>,
    /// `json.Json`, agar `json` moduli yuklangan bo'lsa.
    json: Option<usize>,
    /// Tekshirilayotgan funksiyaning moduli: `nom.` yoki bo'sh.
    prefix: String,
    f: FnState,
    /// Closure tanalari: `sigs` dan keyingi raqamlar.
    closures: Vec<TFn>,
    /// `Program::defaults`.
    defaults: HashMap<(usize, usize), usize>,
    /// `Program::core`.
    core: std::ops::Range<usize>,
    ide: Option<ide::Ide>,
}

pub const BUILTIN_FNS: &[&str] = &[
    "print", "eprint", "input", "args", "panic", "assert", "abs", "min", "max", "sqrt", "pow", "floor", "ceil", "sin", "cos",
    "wrap_add", "wrap_mul", "int", "float", "str", "some", "none", "ok", "err",
    "channel", "__unjson", "__read", "__cpus", "__shape", "__names", "__kinds",
];
pub const BUILTIN_TYPES: &[&str] = &["List", "Map", "Option", "Result", "Error", "Channel", "Ptr"];

pub fn check(decls: &[Decl]) -> Result<Program, Vec<Diag>> {
    let (p, ds, _) = run(decls, None);
    p.ok_or(ds)
}

pub fn no_main() -> Diag {
    err("E0201", Span { file: 0, line: 1, col: 1, len: 1 }, "`fn main()` topilmadi")
}

fn run(decls: &[Decl], ide: Option<ide::Ide>) -> (Option<Program>, Vec<Diag>, Option<ide::Ide>) {
    let mut c = Checker {
        defs: Defs::new(),
        types: HashMap::from([
            ("Error".to_string(), Head::Struct(ERROR)),
            ("Option".to_string(), Head::Enum(OPTION)),
            ("Result".to_string(), Head::Enum(RESULT)),
        ]),
        sigs: vec![],
        fns: HashMap::new(),
        methods: HashMap::new(),
        consts: HashMap::new(),
        diags: vec![],
        json: None,
        prefix: String::new(),
        f: FnState::default(),
        closures: vec![],
        defaults: HashMap::new(),
        core: 0..0,
        std: decls
            .iter()
            .filter_map(|d| if let Decl::Link { header: Some(h), .. } = d { Some(h) } else { None })
            .filter(|h| h.s.starts_with("raven/"))
            .map(|h| h.span.file)
            .collect(),
        ide,
    };
    c.declare(decls);
    c.see_decls(decls);
    let mut fns = Vec::new();
    let bodies: Vec<&FnDecl> = decls.iter().filter_map(|d| if let Decl::Fn(f) = d { Some(f) } else { None }).collect();
    if c.sigs.len() == bodies.len() {
        for (i, f) in bodies.iter().enumerate() {
            fns.push(c.function(i, f));
        }
    }
    let main = c.fns.get("main").copied();
    let tests: Vec<(usize, String)> = bodies
        .iter()
        .enumerate()
        .filter(|(_, f)| f.test && f.name.span.file == 0)
        .map(|(i, f)| (i, f.name.s["test ".len()..].to_string()))
        .collect();
    match main {
        None if tests.is_empty() && c.diags.is_empty() && c.ide.is_none() => {
            c.diags.push(no_main())
        }
        Some(m) => {
            let s = &c.sigs[m];
            if bodies[m].ext.is_some() || !s.params.is_empty() || !s.tparams.is_empty() || !(s.ret == Type::Void || s.ret == result(Type::Void)) {
                let msg = "`main` parametrsiz bo'ladi va hech narsa yoki `Result[void]` qaytaradi";
                c.diags.push(err("E0202", bodies[m].name.span, msg));
            }
        }
        _ => {}
    }
    if (main.is_some() || !tests.is_empty()) && c.diags.is_empty() {
        let mut links = Vec::new();
        let mut k = 0;
        for d in decls {
            if let Decl::Fn(_) = d {
                fns[k].link = links.len().max(1) - 1;
                k += 1;
            }
            if let Decl::Link { header, libs } = d {
                let abi = if header.as_ref().is_some_and(|h| h.s.starts_with("raven/")) { Abi::Raven } else { Abi::C };
                links.push(Link {
                    abi,
                    header: header.as_ref().map(|h| h.s.clone()),
                    libs: libs.iter().map(|l| l.s.clone()).collect(),
                });
            }
        }
        fns.append(&mut c.closures);
        (Some(Program { defs: c.defs, defaults: c.defaults, core: c.core, fns, main, tests, links, json: c.json, files: vec![] }), vec![], c.ide)
    } else {
        c.diags.sort_by_key(|d| (d.span.file, d.span.line, d.span.col));
        (None, c.diags, c.ide)
    }
}

impl Checker {
    fn error(&mut self, code: &'static str, span: Span, msg: impl Into<String>) {
        self.diags.push(err(code, span, msg));
    }

    fn show(&self, t: &Type) -> String {
        self.defs.show(&self.zonk(t), &self.f.tparams)
    }

    // ---- E'lonlar ----

    fn declare(&mut self, decls: &[Decl]) {
        for d in decls {
            let (name, head) = match d {
                Decl::Struct(s) => {
                    let id = self.defs.structs.len();
                    self.defs.structs.push(StructInfo {
                        name: s.name.s.clone(),
                        tparams: vec![],
                        fields: vec![],
                        file: s.name.span.file,
                        cname: s.cname.as_ref().map(|c| c.s.clone()),
                    });
                    (&s.name, Head::Struct(id))
                }
                Decl::Enum(e) => {
                    let id = self.defs.enums.len();
                    self.defs.enums.push(EnumInfo { name: e.name.s.clone(), tparams: vec![], variants: vec![] });
                    (&e.name, Head::Enum(id))
                }
                _ => continue,
            };
            if self.types.insert(name.s.clone(), head).is_some() || BUILTIN_TYPES.contains(&name.s.as_str()) {
                self.error("E0203", name.span, format!("`{}` tipi allaqachon bor", name.s));
                return;
            }
        }
        if let Some(Head::Enum(i)) = self.types.get("json.Json") {
            self.json = Some(*i);
        }
        let (mut si, mut ei) = (1, 2);
        // Avval cheklovlar: maydon tiplari boshqa struct cheklovlariga tayanadi.
        for d in decls {
            match d {
                Decl::Struct(s) => {
                    self.defs.structs[si].tparams = self.tparam_infos(&s.tparams);
                    si += 1;
                }
                Decl::Enum(e) => {
                    self.defs.enums[ei].tparams = self.tparam_infos(&e.tparams);
                    ei += 1;
                }
                _ => {}
            }
        }
        (si, ei) = (1, 2);
        let mut checks = Vec::new();
        for d in decls {
            match d {
                Decl::Struct(s) => {
                    self.f.tparams = self.defs.structs[si].tparams.clone();
                    let mut fields: Vec<(String, Type)> = Vec::new();
                    for (n, t, _) in &s.fields {
                        if fields.iter().any(|f| f.0 == n.s) {
                            self.error("E0203", n.span, format!("`{}` maydoni takrorlangan", n.s));
                        }
                        let ty = self.value_type(t);
                        if s.cname.is_some() && !matches!(ty, Type::Int | Type::Float | Type::Bool | Type::Ptr | Type::Err) && !self.is_c_struct(&ty) {
                            self.error("E0217", t.span, "C struct'ining maydoni `int`, `float`, `bool`, `Ptr` yoki boshqa C struct'i bo'ladi");
                        }
                        checks.push((ty.clone(), t.span, self.f.tparams.clone()));
                        fields.push((n.s.clone(), ty));
                    }
                    self.defs.structs[si].fields = fields;
                    si += 1;
                }
                Decl::Enum(e) => {
                    self.f.tparams = self.defs.enums[ei].tparams.clone();
                    let mut variants: Vec<(String, Vec<Type>)> = Vec::new();
                    for (n, ts) in &e.variants {
                        if variants.iter().any(|v| v.0 == n.s) {
                            self.error("E0203", n.span, format!("`{}` varianti takrorlangan", n.s));
                        }
                        let mut tys = Vec::new();
                        for t in ts {
                            let ty = self.value_type(t);
                            checks.push((ty.clone(), t.span, self.f.tparams.clone()));
                            tys.push(ty);
                        }
                        variants.push((n.s.clone(), tys));
                    }
                    if variants.is_empty() {
                        self.error("E0204", e.name.span, "enum'da kamida bitta variant bo'lishi kerak");
                    }
                    self.defs.enums[ei].variants = variants;
                    ei += 1;
                }
                _ => {}
            }
        }
        si = 1;
        for d in decls {
            if let Decl::Struct(s) = d {
                let params = (0..self.defs.structs[si].tparams.len()).map(Type::Param).collect();
                if self.contains_itself(&Type::Struct(si, params), &mut vec![], &mut HashSet::new()) {
                    let msg = format!("`{0}` o'zini o'z ichiga oladi: `Option[{0}]` yoki `List[{0}]` ishlating", s.name.s);
                    self.error("E0205", s.name.span, msg);
                }
                si += 1;
            }
        }
        for (ty, span, tparams) in checks {
            self.f.tparams = tparams;
            self.well_formed(&ty, span);
        }
        for d in decls {
            match d {
                Decl::Const(n, t, e) => self.constant(n, t.as_ref(), e),
                Decl::Fn(f) => self.signature(f),
                _ => {}
            }
        }
        si = 1;
        for d in decls {
            if let Decl::Struct(s) = d {
                for (k, f) in s.fields.iter().enumerate() {
                    if let Some(e) = &f.2 {
                        self.default_value(&s.name.s, si, k, e);
                    }
                }
                si += 1;
            }
        }
    }

    /// Maydonning boshlang'ich qiymati har safar yangidan quriladi: parametrsiz funksiya bo'lib saqlanadi.
    fn default_value(&mut self, name: &str, si: usize, k: usize, e: &Expr) {
        self.prefix = name.rsplit_once('.').map(|(m, _)| format!("{m}.")).unwrap_or_default();
        let ret = self.defs.structs[si].fields[k].1.clone();
        self.f = FnState {
            tparams: self.defs.structs[si].tparams.clone(),
            ret: Some(ret.clone()),
            scopes: vec![HashMap::new()],
            ..Default::default()
        };
        if !self.is_constant(e) {
            let msg = "boshlang'ich qiymat konstanta bo'ladi: literal, `none`, variant, `[]` yoki `{}`";
            self.error("E0207", e.span, msg);
        }
        let v = self.want(e, &ret);
        self.flush();
        self.settle();
        let st = std::mem::take(&mut self.f);
        self.defaults.insert((si, k), self.sigs.len() + self.closures.len());
        self.closures.push(TFn {
            name: "default".into(),
            params: 0,
            ret,
            locals: st.locals,
            body: vec![TStmt { kind: TStmtKind::Return(Some(v)), line: e.span.loc() }],
            vars: st.vars,
            ext: None,
            link: 0,
            ctys: vec![],
            value: false,
            captures: None,
        });
    }

    /// Hisoblanmaydigan qiymat: har joyda bir xil va xato bera olmaydi.
    fn is_constant(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) => true,
            ExprKind::Str(p) => p.iter().all(|p| matches!(p, StrPart::Lit(_))),
            ExprKind::Name(n) => n == "none" || self.consts.contains_key(&*self.global(n)) || self.c_const(&self.global(n)).is_some(),
            ExprKind::Unary(UnOp::Neg, a) => matches!(a.kind, ExprKind::Int(_) | ExprKind::Float(_)),
            ExprKind::List(v) => v.iter().all(|e| self.is_constant(e)),
            ExprKind::Map(v) => v.iter().all(|(a, b)| self.is_constant(a) && self.is_constant(b)),
            ExprKind::Field(b, _) => self.enum_name(b).is_some(),
            ExprKind::Call(f, a) => {
                matches!(&f.kind, ExprKind::Name(n) if n == "some") && a.iter().all(|a| !a.amp && self.is_constant(&a.expr))
            }
            _ => false,
        }
    }

    /// Struct'ning maydonlari orqali (enum va kolleksiyasiz) o'ziga qaytishi.
    fn contains_itself(&self, t: &Type, path: &mut Vec<Type>, clean: &mut HashSet<Type>) -> bool {
        let Type::Struct(i, a) = t else { return false };
        if clean.contains(t) {
            return false;
        }
        if path.contains(t) || t.size() > MAX_SIZE {
            return true;
        }
        path.push(t.clone());
        let found = self.defs.structs[*i].fields.iter().any(|f| self.contains_itself(&f.1.subst(a), path, clean));
        path.pop();
        if !found {
            clean.insert(t.clone());
        }
        found
    }

    fn tparam_infos(&mut self, tps: &[TParam]) -> Vec<TParamInfo> {
        let mut out: Vec<TParamInfo> = Vec::new();
        for tp in tps {
            // Asosiy fayl tiplari prefikssiz turadi, boshqa moduldagi `T` ga xalaqit bermasin.
            let own = tp.name.span.file == 0 || BUILTIN_TYPES.contains(&tp.name.s.as_str());
            if out.iter().any(|o| o.name == tp.name.s) || own && self.types.contains_key(&tp.name.s) {
                self.error("E0203", tp.name.span, format!("`{}` nomi band", tp.name.s));
            }
            let bound = match tp.bound.as_ref().map(|b| (b.s.as_str(), b.span)) {
                None => Bound::None,
                Some(("Eq", _)) => Bound::Eq,
                Some(("Ord", _)) => Bound::Ord,
                Some(("Hash", _)) => Bound::Hash,
                Some(("Json", _)) if self.json.is_some() => Bound::Json,
                Some((other, span)) => {
                    self.error("E0206", span, format!("noma'lum cheklov `{other}`: `Eq`, `Ord` yoki `Hash` bo'ladi"));
                    Bound::None
                }
            };
            out.push(TParamInfo { name: tp.name.s.clone(), bound });
        }
        out
    }

    fn constant(&mut self, n: &Name, t: Option<&TypeExpr>, e: &Expr) {
        let (kind, ty) = match &e.kind {
            ExprKind::Int(v) => (TKind::Int(*v), Type::Int),
            ExprKind::Float(v) => (TKind::Float(*v), Type::Float),
            ExprKind::Bool(v) => (TKind::Bool(*v), Type::Bool),
            ExprKind::Str(p) if matches!(p[..], [StrPart::Lit(_)]) => {
                let StrPart::Lit(s) = &p[0] else { unreachable!() };
                (TKind::Str(s.clone()), Type::Str)
            }
            _ => {
                self.error("E0207", e.span, "global `let` qiymati faqat literal bo'ladi");
                (TKind::Bad, Type::Err)
            }
        };
        self.f.tparams.clear();
        if let Some(t) = t {
            let want = self.value_type(t);
            self.unify_at(&want, &ty, e.span);
        }
        if self.global_taken(&n.s) {
            self.error("E0203", n.span, format!("`{}` nomi band", n.s));
        }
        self.consts.insert(n.s.clone(), (kind, ty));
    }

    fn global_taken(&self, n: &str) -> bool {
        self.consts.contains_key(n) || self.fns.contains_key(n) || BUILTIN_FNS.contains(&n) || n == "Error"
    }

    fn signature(&mut self, f: &FnDecl) {
        let id = self.sigs.len();
        let mut tparams = self.tparam_infos(&f.tparams);
        let mut self_ty = Type::Err;
        let core = f.module == CORE_PREFIX;
        if core {
            let start = if self.core.is_empty() { id } else { self.core.start };
            self.core = start..id + 1;
        }
        if let Some(owner) = &f.owner {
            let head = match owner.s.as_str() {
                "List" if core => Some(Head::List),
                "str" if core => Some(Head::Str),
                n => self.types.get(n).copied(),
            };
            let builtin = [Head::Struct(ERROR), Head::Enum(OPTION), Head::Enum(RESULT)];
            match head {
                Some(h) if core || !builtin.contains(&h) => {
                    let (want, members): (Vec<TParamInfo>, Vec<String>) = match h {
                        Head::Struct(i) => {
                            let s = &self.defs.structs[i];
                            (s.tparams.clone(), s.fields.iter().map(|f| f.0.clone()).collect())
                        }
                        Head::Enum(i) => (self.defs.enums[i].tparams.clone(), vec![]),
                        Head::List => (vec![TParamInfo { name: "T".into(), bound: Bound::None }], vec![]),
                        Head::Str => (vec![], vec![]),
                    };
                    if want.len() != f.owner_tparams {
                        let msg = format!("`{}` tipida {} ta tip parametri bor", owner.s, want.len());
                        self.error("E0208", owner.span, msg);
                    }
                    // Tipning o'z cheklovi metodda ham amal qiladi.
                    for (tp, w) in tparams.iter_mut().zip(&want) {
                        if tp.bound == Bound::None {
                            tp.bound = w.bound;
                        }
                    }
                    let args: Vec<Type> = (0..want.len()).map(Type::Param).collect();
                    self_ty = match h {
                        Head::Struct(i) => Type::Struct(i, args),
                        Head::Enum(i) => Type::Enum(i, args),
                        Head::List => list(Type::Param(0)),
                        Head::Str => Type::Str,
                    };
                    if members.contains(&f.name.s)
                        || self.methods.insert((h, f.name.s.clone()), id).is_some()
                    {
                        let msg = format!("`{}` tipida `{}` allaqachon bor", owner.s, f.name.s);
                        self.error("E0203", f.name.span, msg);
                    }
                }
                _ => self.error("E0209", owner.span, format!("`{}` tipiga metod qo'shib bo'lmaydi", owner.s)),
            }
        } else {
            if self.global_taken(&f.name.s) {
                self.error("E0203", f.name.span, format!("`{}` nomi band", f.name.s));
            }
            self.fns.insert(f.name.s.clone(), id);
        }
        self.f.tparams = tparams.clone();
        let mut params: Vec<(String, Type, bool)> = Vec::new();
        for p in &f.params {
            let ty = match &p.ty {
                None => self_ty.clone(),
                Some(t) => {
                    let ty = self.value_type(t);
                    self.well_formed(&ty, t.span);
                    ty
                }
            };
            if params.iter().any(|q| q.0 == p.name.s) {
                self.error("E0203", p.name.span, format!("`{}` parametri takrorlangan", p.name.s));
            }
            params.push((p.name.s.clone(), ty, p.inout));
        }
        let ret = match &f.ret {
            None => Type::Void,
            Some(t) => {
                let ty = self.type_of(t);
                self.well_formed(&ty, t.span);
                ty
            }
        };
        if f.ext == Some(Abi::C) {
            for (p, t) in f.params.iter().zip(&params) {
                if let Some(msg) = self.c_param(&t.1, p) {
                    self.error("E0217", p.name.span, msg);
                }
            }
            let plain = matches!(ret, Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr | Type::Err);
            if !plain && (ret != Type::Void || f.value) && !self.is_c_struct(&ret) {
                let msg = if f.value { "C konstantasi" } else { "C funksiya natijasi" };
                let msg = format!("{msg} faqat `int`, `float`, `bool`, `str`, `Ptr` yoki C struct'i bo'ladi");
                self.error("E0217", f.name.span, msg);
            }
        }
        let method = f.owner.is_some();
        self.sigs.push(Sig { name: f.name.s.clone(), tparams, params, ret, file: f.name.span.file, method, value: f.value });
    }

    fn is_c_struct(&self, t: &Type) -> bool {
        matches!(t, Type::Struct(i, _) if self.defs.structs[*i].cname.is_some())
    }

    fn c_const(&self, n: &str) -> Option<usize> {
        self.fns.get(n).copied().filter(|&id| self.sigs[id].value)
    }

    fn c_param(&self, t: &Type, p: &Param) -> Option<&'static str> {
        let number = |t: &Type| matches!(t, Type::Int | Type::Float);
        Some(match t {
            Type::List(e) if number(e) || self.is_c_struct(e) => match &p.cty {
                None if number(e) => "massiv elementining C tipini yozing: `List[float] \"float\"`",
                Some(c) if !number(e) => return self.c_param(e, p).filter(|_| !c.s.is_empty()),
                _ => return None,
            },
            Type::Int | Type::Float | Type::Bool | Type::Ptr if p.inout && p.cty.is_none() => {
                "`inout` C'ga ko'rsatkich bo'lib beriladi, tipini yozing: `inout n: int \"int\"`"
            }
            Type::Str if p.inout => "`str` C'ga `inout` bo'lib berilmaydi",
            Type::Str | Type::Bool | Type::Ptr if p.cty.is_some() && !p.inout => "C tipi faqat son, ro'yxat va `inout` uchun yoziladi",
            Type::Int | Type::Float | Type::Bool | Type::Str | Type::Ptr | Type::Err => return None,
            t if self.is_c_struct(t) && p.cty.is_none() => return None,
            t if self.is_c_struct(t) => "C tipi struct'ning o'zida yoziladi: `struct Tm \"struct tm\" { ... }`",
            _ => "C funksiyaga faqat `int`, `float`, `bool`, `str`, `Ptr`, C struct'i va ularning `List` i uzatiladi",
        })
    }

    // ---- Tiplar ----

    fn type_of(&mut self, t: &TypeExpr) -> Type {
        let (name, args) = match &t.kind {
            TypeKind::Fn(ps, r) => {
                let ps = ps.iter().map(|p| self.value_type(p)).collect();
                return Type::Fn(ps, Box::new(self.type_of(r)));
            }
            TypeKind::Name(n, a) => (n.as_str(), a),
        };
        self.complete_type(name);
        if let Some(&h) = self.types.get(name)
            && !self.f.tparams.iter().any(|p| p.name == name)
        {
            self.see_head(t.span, h);
        }
        let want = match name {
            "int" | "float" | "bool" | "str" | "void" | "Ptr" => 0,
            "List" | "Channel" => 1,
            "Map" => 2,
            _ => {
                if let Some(i) = self.f.tparams.iter().position(|p| p.name == name) {
                    if !args.is_empty() {
                        self.error("E0208", t.span, format!("`{name}` tip argumenti olmaydi"));
                    }
                    return Type::Param(i);
                }
                match self.types.get(name) {
                    Some(Head::Struct(i)) => self.defs.structs[*i].tparams.len(),
                    Some(Head::Enum(i)) => self.defs.enums[*i].tparams.len(),
                    _ => {
                        let mut known: Vec<&str> = BUILTIN_TYPES.to_vec();
                        known.extend(self.types.keys().filter_map(|k| k.strip_prefix(&self.prefix)));
                        let h = hints::ty(name, &known);
                        self.diags.push(err("E0210", t.span, format!("`{name}` tipi topilmadi")).hint(t.span, h));
                        return Type::Err;
                    }
                }
            }
        };
        if args.len() != want {
            self.error("E0208", t.span, format!("`{name}` {want} ta tip argumenti oladi, {} ta berilgan", args.len()));
            return Type::Err;
        }
        let mut a: Vec<Type> = args
            .iter()
            .map(|t| if name == "Result" { self.type_of(t) } else { self.value_type(t) })
            .collect();
        match name {
            "int" => Type::Int,
            "float" => Type::Float,
            "bool" => Type::Bool,
            "str" => Type::Str,
            "void" => Type::Void,
            "Ptr" => Type::Ptr,
            "List" => list(a.remove(0)),
            "Channel" => Type::Chan(Box::new(a.remove(0))),
            "Map" => {
                let k = a.remove(0);
                Type::Map(Box::new(k), Box::new(a.remove(0)))
            }
            _ => match self.types[name] {
                Head::Struct(i) => Type::Struct(i, a),
                Head::Enum(i) => Type::Enum(i, a),
                Head::List | Head::Str => unreachable!(),
            },
        }
    }

    fn value_type(&mut self, t: &TypeExpr) -> Type {
        let ty = self.type_of(t);
        if ty == Type::Void {
            self.error("E0211", t.span, "`void` qiymat tipi bo'la olmaydi");
            return Type::Err;
        }
        ty
    }

    /// Tip argumentlari cheklovlarga mosligini tekshiradi.
    fn well_formed(&mut self, t: &Type, span: Span) {
        let (args, bounds): (Vec<Type>, Vec<Bound>) = match t {
            Type::List(a) | Type::Chan(a) => (vec![(**a).clone()], vec![Bound::None]),
            Type::Map(k, v) => (vec![(**k).clone(), (**v).clone()], vec![Bound::Hash, Bound::None]),
            Type::Struct(i, a) => (a.clone(), self.defs.structs[*i].tparams.iter().map(|p| p.bound).collect()),
            Type::Enum(i, a) => (a.clone(), self.defs.enums[*i].tparams.iter().map(|p| p.bound).collect()),
            Type::Fn(p, r) => {
                let all: Vec<Type> = p.iter().cloned().chain([(**r).clone()]).collect();
                let n = all.len();
                (all, vec![Bound::None; n])
            }
            _ => return,
        };
        for (a, b) in args.iter().zip(bounds) {
            self.well_formed(a, span);
            self.require(a, b, span);
        }
    }

    fn require(&mut self, t: &Type, b: Bound, span: Span) {
        let t = self.zonk(t);
        if !self.satisfies(&t, b, &mut vec![]) {
            let what = match b {
                Bound::Eq => "`==` bilan solishtirib bo'lmaydi",
                Bound::Ord => "tartiblab bo'lmaydi (`Ord`)",
                Bound::Json => "`Json` ga o'girib bo'lmaydi",
                _ => "`Map` kaliti yoki `Hash` bo'la olmaydi",
            };
            self.error("E0302", span, format!("`{}` tipini {what}", self.show(&t)));
        }
    }

    fn satisfies(&self, t: &Type, b: Bound, seen: &mut Vec<Type>) -> bool {
        if b == Bound::None || seen.contains(t) || seen.len() > 10 * MAX_SIZE || t.size() > MAX_SIZE {
            return true;
        }
        match t {
            Type::Err | Type::Never | Type::Var(_) => true,
            Type::Ptr => b == Bound::Eq,
            Type::Chan(_) => false,
            Type::Int | Type::Float | Type::Bool | Type::Str if b == Bound::Json => true,
            Type::List(t) if b == Bound::Json => self.satisfies(t, b, seen),
            Type::Map(k, v) if b == Bound::Json => {
                matches!(**k, Type::Str | Type::Err | Type::Var(_)) && self.satisfies(v, b, seen)
            }
            Type::Enum(OPTION, a) if b == Bound::Json => self.satisfies(&a[0], b, seen),
            Type::Enum(i, _) if b == Bound::Json => {
                Some(*i) == self.json || self.defs.enums[*i].variants.iter().all(|v| v.1.is_empty())
            }
            Type::Int | Type::Str => true,
            Type::Float => b != Bound::Hash,
            Type::Bool => b != Bound::Ord,
            Type::Param(i) => {
                let have = self.f.tparams.get(*i).map_or(Bound::None, |p| p.bound);
                have == b || (b == Bound::Eq && matches!(have, Bound::Ord | Bound::Hash))
            }
            Type::List(t) => b == Bound::Eq && self.satisfies(t, b, seen),
            Type::Map(_, v) => b == Bound::Eq && self.satisfies(v, b, seen),
            Type::Struct(i, a) => {
                seen.push(t.clone());
                let s = &self.defs.structs[*i];
                // `bytes.Bytes` ning ichi matn emas.
                let raw = s.name == "bytes.Bytes" && s.fields.iter().any(|f| f.0 == "_raw");
                b != Bound::Ord
                    && !(raw && b == Bound::Json)
                    && s.fields.iter().all(|f| self.satisfies(&f.1.subst(a), b, seen))
            }
            Type::Enum(i, a) => {
                seen.push(t.clone());
                b != Bound::Ord
                    && self.defs.enums[*i]
                        .variants
                        .iter()
                        .all(|v| v.1.iter().all(|f| self.satisfies(&f.subst(a), b, seen)))
            }
            // `Result[void]` ichida.
            Type::Void => b != Bound::Ord,
            Type::Fn(..) => false,
        }
    }

    // ---- Unifikatsiya ----

    fn fresh(&mut self, span: Span) -> Type {
        self.f.vars.push(None);
        let v = self.f.vars.len() - 1;
        self.f.new_vars.push((v, span));
        Type::Var(v)
    }

    fn resolve(&self, t: &Type) -> Type {
        self.f.resolve(t)
    }

    fn zonk(&self, t: &Type) -> Type {
        self.f.zonk(t)
    }

    fn unify(&mut self, a: &Type, b: &Type) -> bool {
        let (a, b) = (self.resolve(a), self.resolve(b));
        match (&a, &b) {
            (Type::Err, _) | (_, Type::Err) => true,
            (Type::Var(x), Type::Var(y)) if x == y => true,
            (Type::Var(x), t) | (t, Type::Var(x)) => {
                let t = self.zonk(t);
                if t.any(&|u| *u == Type::Var(*x)) {
                    return false;
                }
                if t.size() > MAX_SIZE {
                    // Har gapda ikki barobar o'ssa, xotira yetmay qoladi.
                    self.f.too_big = Some(*x);
                    self.f.vars[*x] = Some(Type::Err);
                    return true;
                }
                self.f.vars[*x] = Some(t);
                true
            }
            (Type::List(x), Type::List(y)) | (Type::Chan(x), Type::Chan(y)) => self.unify(x, y),
            (Type::Map(k, v), Type::Map(l, w)) => self.unify(k, l) && self.unify(v, w),
            (Type::Struct(i, x), Type::Struct(j, y)) | (Type::Enum(i, x), Type::Enum(j, y)) => {
                i == j && x.iter().zip(y).all(|(x, y)| self.unify(x, y))
            }
            (Type::Fn(p, r), Type::Fn(q, s)) => {
                p.len() == q.len() && p.iter().zip(q).all(|(x, y)| self.unify(x, y)) && self.unify(r, s)
            }
            _ => a == b,
        }
    }

    fn unify_at(&mut self, want: &Type, got: &Type, span: Span) -> bool {
        if self.resolve(got) == Type::Never || self.unify(want, got) {
            return true;
        }
        let (w, g) = (self.show(want), self.show(got));
        let hint = match (w.as_str(), g.as_str()) {
            ("float", "int") => ". `float(x)` yoki `1.0` ko'rinishini ishlating",
            ("int", "float") => ". `int(x)` ishlating",
            ("str", _) => ". `str(x)` ishlating",
            _ => "",
        };
        self.error("E0301", span, format!("`{w}` kutilgan edi, `{g}` berilgan{hint}"));
        false
    }

    /// Gap oxirida: tiplar aniqlangan va cheklovlar bajarilgan bo'lishi kerak.
    fn flush(&mut self) {
        for (v, span) in std::mem::take(&mut self.f.new_vars) {
            if self.f.too_big == Some(v) {
                self.error("E0601", span, "bu yerda tip juda katta bo'lib ketdi");
            }
            if matches!(self.resolve(&Type::Var(v)), Type::Var(_)) {
                // Shu gapdagi xato tufayli aniqlanmagan bo'lsa, takror aytilmaydi.
                if !self.diags.iter().any(|d| d.span.loc() == span.loc()) {
                    let msg = match self.f.outer {
                        Some(_) => "tip aniqlanmadi: uni yozib ko'rsating, masalan `var xs: List[int] = []` yoki `fn(x) -> Option[int]`",
                        None => "tip aniqlanmadi: uni yozib ko'rsating, masalan `var xs: List[int] = []`",
                    };
                    self.error("E0303", span, msg);
                }
                self.f.vars[v] = Some(Type::Err);
            }
        }
        for (t, b, span) in std::mem::take(&mut self.f.bounds) {
            self.require(&t, b, span);
        }
        for (t, span) in std::mem::take(&mut self.f.values) {
            if self.resolve(&t) == Type::Void {
                self.error("E0211", span, "bu yerda tip parametri `void` bo'lib qoldi, u qiymat tipi bo'la olmaydi");
                if let Type::Var(v) = t {
                    self.f.vars[v] = Some(Type::Err);
                }
            }
        }
        for (t, n, span) in std::mem::take(&mut self.f.numbers) {
            self.number(&t, n, span);
        }
    }

    // ---- Funksiyalar ----

    fn function(&mut self, id: usize, f: &FnDecl) -> TFn {
        self.prefix.clone_from(&f.module);
        let s = &self.sigs[id];
        self.f = FnState { tparams: s.tparams.clone(), ret: Some(s.ret.clone()), params: f.params.len(), ..Default::default() };
        let mut scope = HashMap::new();
        for (i, (n, ty, inout)) in s.params.iter().enumerate() {
            self.f.locals.push(Local { name: n.clone(), ty: ty.clone(), mutable: *inout, inout: *inout });
            self.f.spans.push(f.params[i].name.span);
            scope.insert(n.clone(), i);
        }
        self.f.scopes.push(scope);
        for (i, p) in f.params.iter().enumerate() {
            self.see_local(p.name.span, i);
        }
        let mut body = self.block(&f.body);
        if f.test {
            let (ty, line) = (result(Type::Void), f.name.span.loc());
            let ok = TExpr { kind: TKind::Variant(0, vec![]), ty, line };
            body.push(TStmt { kind: TStmtKind::Return(Some(ok)), line });
        }
        self.settle();
        let (name, ret) = (self.sigs[id].name.clone(), self.sigs[id].ret.clone());
        if f.ext.is_none() && ret != Type::Void && ret != Type::Err && !diverges(&body) {
            self.error("E0501", f.name.span, format!("`{name}` ning har bir yo'li `return` bilan tugashi kerak"));
        }
        let st = std::mem::take(&mut self.f);
        TFn {
            name,
            params: f.params.len(),
            ret,
            locals: st.locals,
            body,
            vars: st.vars,
            ext: f.ext,
            link: 0,
            ctys: f.params.iter().map(|p| p.cty.as_ref().map(|c| c.s.clone())).collect(),
            value: f.value,
            captures: None,
        }
    }

    /// Tanasi alohida funksiya bo'lib tekshiriladi, tashqi nomlar `FnState::find` da ushlanadi.
    /// Yozilmagan tiplar `expected` dan olinadi. Natija u yerda ham noma'lum bo'lsa, `=>` ifodasidan
    /// yoki birinchi `return` dan.
    fn closure(&mut self, c: &Closure, sp: Span, expected: Option<&Type>) -> TExpr {
        let (want, want_ret) = match expected.map(|t| self.zonk(t)) {
            Some(Type::Fn(ps, r)) => (Some(ps), Some(*r)),
            _ => (None, None),
        };
        let known = |t: &Type| !t.any(&|t| matches!(t, Type::Var(_)));
        let mut tys = Vec::new();
        for (i, p) in c.params.iter().enumerate() {
            let guess = want.as_ref().and_then(|w| w.get(i));
            tys.push(match (&p.ty, guess) {
                (Some(t), _) => {
                    let ty = self.value_type(t);
                    self.well_formed(&ty, t.span);
                    ty
                }
                (None, Some(t)) if known(t) => t.clone(),
                // Parametrlar soni mos emas: buni tiplarni solishtirish aytadi.
                (None, None) if want.is_some() => Type::Err,
                _ => {
                    let msg = format!("`{0}` ning tipi bu yerda noma'lum: `fn({0}: int)` kabi yozib ko'rsating", p.name.s);
                    self.error("E0303", p.name.span, msg);
                    Type::Err
                }
            });
        }
        let ret = match (&c.ret, want_ret) {
            (Some(t), _) => {
                let ty = self.type_of(t);
                self.well_formed(&ty, t.span);
                Some(ty)
            }
            (None, Some(t)) if known(&t) => Some(t),
            _ => None,
        };
        let inner = FnState {
            tparams: self.f.tparams.clone(),
            ret: ret.clone(),
            params: tys.len(),
            // Ushlanganlar va parametrlar.
            scopes: vec![HashMap::new(), HashMap::new()],
            ..Default::default()
        };
        let outer = std::mem::replace(&mut self.f, inner);
        self.f.outer = Some(Box::new(outer));
        let mut pending = Vec::new();
        self.swap_pending(&mut pending);
        for (p, ty) in c.params.iter().zip(&tys) {
            self.bind(&p.name, ty.clone(), false);
        }
        let (body, ret) = match (ret, &c.body[..]) {
            (Some(r), [Stmt { kind: StmtKind::Return(Some(e)), span }]) if c.arrow && r == Type::Void => {
                (self.block(&[Stmt { kind: StmtKind::Expr(e.clone()), span: *span }]), r)
            }
            (None, b) if c.arrow => self.arrow_body(b),
            (_, b) => {
                let b = self.block(b);
                (b, self.f.ret.take().unwrap_or(Type::Void))
            }
        };
        self.settle();
        if ret != Type::Void && ret != Type::Err && !diverges(&body) {
            self.error("E0501", sp, "bu funksiyaning har bir yo'li `return` bilan tugashi kerak");
        }
        self.swap_pending(&mut pending);
        let mut st = std::mem::take(&mut self.f);
        self.f = *st.outer.take().unwrap();
        let line = sp.loc();
        let mut from = Vec::new();
        for (out, _) in &st.captures {
            from.push(TExpr { kind: TKind::Local(*out), ty: self.f.locals[*out].ty.clone(), line });
        }
        let id = self.sigs.len() + self.closures.len();
        self.closures.push(TFn {
            name: "closure".into(),
            params: tys.len(),
            ret: ret.clone(),
            locals: st.locals,
            body,
            vars: st.vars,
            ext: None,
            link: 0,
            ctys: vec![],
            value: false,
            captures: Some(st.captures.iter().map(|c| c.1).collect()),
        });
        TExpr { kind: TKind::Closure(id, from), ty: Type::Fn(tys, Box::new(ret)), line }
    }

    /// `fn(x) => ifoda`, natija tipi ifodaning o'zidan.
    fn arrow_body(&mut self, b: &[Stmt]) -> (Vec<TStmt>, Type) {
        let [Stmt { kind: StmtKind::Return(Some(e)), span }] = b else { unreachable!() };
        let v = self.scoped(|c| c.expr(e));
        self.flush();
        let line = span.loc();
        match self.zonk(&v.ty) {
            Type::Void | Type::Never => (vec![TStmt { kind: TStmtKind::Expr(v), line }], Type::Void),
            t => (vec![TStmt { kind: TStmtKind::Return(Some(v)), line }], t),
        }
    }

    fn bind(&mut self, n: &Name, ty: Type, mutable: bool) -> usize {
        let id = self.f.locals.len();
        self.f.locals.push(Local { name: n.s.clone(), ty, mutable, inout: false });
        self.f.spans.push(n.span);
        self.see_local(n.span, id);
        if n.s != "_" && self.f.scopes.last_mut().unwrap().insert(n.s.clone(), id).is_some() {
            self.error("E0203", n.span, format!("`{}` shu blokda allaqachon e'lon qilingan", n.s));
        }
        id
    }

    fn scoped<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.f.scopes.push(HashMap::new());
        let r = f(self);
        self.f.scopes.pop();
        r
    }

    fn block(&mut self, b: &[Stmt]) -> Vec<TStmt> {
        self.scoped(|c| b.iter().map(|s| c.stmt(s)).collect())
    }

    fn cond(&mut self, e: &Expr) -> TExpr {
        let c = self.want(e, &Type::Bool);
        self.flush();
        c
    }

    fn stmt(&mut self, s: &Stmt) -> TStmt {
        let kind = match &s.kind {
            StmtKind::Let { name, mutable, ty, init } => {
                let e = match ty {
                    Some(t) => {
                        let ty = self.value_type(t);
                        self.well_formed(&ty, t.span);
                        let mut e = self.want(init, &ty);
                        e.ty = ty;
                        e
                    }
                    None => self.expr(init),
                };
                self.flush();
                let ty = self.zonk(&e.ty);
                if matches!(ty, Type::Void | Type::Never) {
                    self.error("E0304", init.span, "bu ifoda qiymat bermaydi");
                }
                if name.s == "_" {
                    TStmtKind::Let(None, e)
                } else {
                    TStmtKind::Let(Some(self.bind(name, ty, *mutable)), e)
                }
            }
            StmtKind::Assign(place, op, rhs) => {
                let p = self.expr(place);
                self.need_mutable(&p, place.span);
                let r = if let Some(op) = op {
                    let r = self.expr(rhs);
                    self.arith(*op, &p.ty, &r.ty, rhs.span);
                    r
                } else {
                    self.want(rhs, &p.ty)
                };
                self.flush();
                TStmtKind::Assign(p, *op, r)
            }
            StmtKind::Expr(e) => {
                let t = self.expr(e);
                self.flush();
                match (&e.kind, self.zonk(&t.ty)) {
                    (_, Type::Enum(RESULT, _)) => {
                        self.error("E0305", e.span, "`Result` tekshirilmadi: `?`, `match` yoki `let _ =` ishlating")
                    }
                    (ExprKind::Call(..) | ExprKind::Try(_) | ExprKind::Match(..) | ExprKind::If(..), _) => {}
                    (_, Type::Err) => {}
                    _ => self.error("E0306", e.span, "bu ifoda natijasi ishlatilmayapti"),
                }
                TStmtKind::Expr(t)
            }
            StmtKind::If(c, a, b) => {
                let c = self.cond(c);
                TStmtKind::If(c, self.block(a), self.block(b))
            }
            StmtKind::While(c, b) => {
                let c = self.cond(c);
                TStmtKind::While(c, self.loop_body(|s| s.block(b)))
            }
            StmtKind::ForRange { var, from, to, inclusive, body } => {
                let a = self.want(from, &Type::Int);
                let b = self.want(to, &Type::Int);
                self.flush();
                let (v, body) = self.loop_body(|c| {
                    c.scoped(|c| {
                        let v = c.bind(var, Type::Int, false);
                        (v, c.block(body))
                    })
                });
                TStmtKind::ForRange(v, a, b, *inclusive, body)
            }
            StmtKind::ForIn { first, second, iter, body } => {
                let it = self.expr(iter);
                self.flush();
                let (one, two) = match self.zonk(&it.ty) {
                    Type::List(t) if second.is_some() => (Type::Int, *t),
                    Type::List(t) => (*t, Type::Err),
                    Type::Map(k, v) => (*k, *v),
                    Type::Err => (Type::Err, Type::Err),
                    t => {
                        let hint = match t {
                            Type::Str => ": `s.chars()` ishlating",
                            Type::Int => ": `0..n` ishlating",
                            _ => "",
                        };
                        self.error("E0307", iter.span, format!("`{}` bo'yicha aylanib bo'lmaydi{hint}", self.show(&t)));
                        (Type::Err, Type::Err)
                    }
                };
                let (a, b, body) = self.loop_body(|c| {
                    c.scoped(|c| {
                        let a = c.bind(first, one, false);
                        let b = second.as_ref().map(|n| c.bind(n, two, false));
                        (a, b, c.block(body))
                    })
                });
                TStmtKind::ForIn(a, b, it, body)
            }
            StmtKind::Match(e, arms) => {
                let t = self.expr(e);
                self.flush();
                let arms = self.arms(&t.ty.clone(), arms, e.span, |c, b| c.block(b));
                TStmtKind::Match(t, arms)
            }
            StmtKind::Return(e) => {
                let line = s.span.loc();
                let ret = match (self.f.ret.clone(), e) {
                    (Some(r), _) => r,
                    (None, None) => Type::Void,
                    // Natijasi yozilmagan closure'da birinchi `return`.
                    (None, Some(e)) => {
                        let v = self.expr(e);
                        self.flush();
                        let t = self.zonk(&v.ty);
                        if t == Type::Never {
                            return TStmt { kind: TStmtKind::Expr(v), line };
                        }
                        if t != Type::Void {
                            self.f.ret = Some(t);
                            return TStmt { kind: TStmtKind::Return(Some(v)), line };
                        }
                        t
                    }
                };
                self.f.ret.get_or_insert(ret.clone());
                let e = match e {
                    None => {
                        if ret != Type::Void {
                            self.error("E0301", s.span, format!("`{}` qaytarish kerak", self.show(&ret)));
                        }
                        None
                    }
                    Some(e) if ret == Type::Void => {
                        self.error("E0301", e.span, "bu funksiya qiymat qaytarmaydi");
                        None
                    }
                    Some(e) => Some(self.want(e, &ret)),
                };
                self.flush();
                TStmtKind::Return(e)
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.f.loops == 0 {
                    self.error("E0502", s.span, "`break` va `continue` faqat sikl ichida yoziladi");
                }
                if matches!(s.kind, StmtKind::Break) { TStmtKind::Break } else { TStmtKind::Continue }
            }
            StmtKind::Block(b) => TStmtKind::Block(self.block(b)),
            StmtKind::Spawn(e) => {
                let t = self.expr(e);
                self.flush();
                let bad = match &t.kind {
                    TKind::Bad => None,
                    TKind::Call(_, _, a) if a.iter().any(|a| matches!(a.kind, TKind::Ref(_))) => {
                        Some("`spawn` qiymatlarni nusxalaydi, `inout` parametr bo'lmaydi")
                    }
                    TKind::Call(..) if t.ty == Type::Void => None,
                    TKind::Call(..) => Some("`spawn` faqat qiymat qaytarmaydigan funksiyani ishga tushiradi: natijani `Channel` orqali bering"),
                    _ => Some("`spawn` dan keyin funksiya chaqiruvi yoziladi: `spawn f(x)`"),
                };
                if let Some(msg) = bad {
                    self.error("E0508", e.span, msg);
                }
                TStmtKind::Spawn(t)
            }
        };
        TStmt { kind, line: s.span.loc() }
    }

    fn loop_body<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.f.loops += 1;
        let r = f(self);
        self.f.loops -= 1;
        r
    }

    fn need_mutable(&mut self, p: &TExpr, span: Span) {
        if matches!(p.kind, TKind::Bad) {
            return;
        }
        match p.root() {
            None => self.error("E0402", span, "bu ifodani o'zgartirib bo'lmaydi: u o'zgaruvchi emas"),
            Some(r) => {
                let l = &self.f.locals[r];
                if !l.mutable {
                    let hint = if r < self.f.params {
                        "parametr `inout` emas"
                    } else if self.f.captures.iter().any(|c| c.1 == r) {
                        "nomsiz funksiya tashqi o'zgaruvchining nusxasini ushlaydi"
                    } else {
                        "u `var` bilan e'lon qilinmagan"
                    };
                    let msg = format!("`{}` ni o'zgartirib bo'lmaydi: {hint}", l.name);
                    self.error("E0401", span, msg);
                }
            }
        }
    }

    // ---- match ----

    fn arms<B, T>(
        &mut self,
        ty: &Type,
        arms: &[(Pat, B)],
        span: Span,
        mut body: impl FnMut(&mut Self, &B) -> T,
    ) -> Vec<(TPat, T)> {
        let ty = self.zonk(ty);
        if matches!(ty, Type::Float | Type::Void | Type::Never | Type::Fn(..)) {
            self.error("E0503", span, format!("`{}` bo'yicha `match` qilib bo'lmaydi", self.show(&ty)));
        }
        let before = self.diags.len();
        let mut out = Vec::new();
        let mut rows: Vec<Vec<TPat>> = Vec::new();
        let mut pats_ok = true;
        for (p, b) in arms {
            let n = self.diags.len();
            let r = self.scoped(|c| {
                let tp = c.pattern(p, &ty, true);
                let good = c.diags.len() == n;
                (tp, good, body(c, b))
            });
            pats_ok &= r.1;
            if pats_ok && before == self.diags.len() || r.1 {
                let row = vec![r.0.clone()];
                if pats_ok && ty != Type::Err && !exhaust::useful(&self.defs, &rows, &row, std::slice::from_ref(&ty)) {
                    // `if some(x) =` ning yashirin `_` shoxi namuna bilan bir joyda turadi.
                    let hidden = matches!(p.kind, PatKind::Wild) && arms.iter().any(|a| !std::ptr::eq(&a.0, p) && a.0.span == p.span);
                    let msg = match hidden {
                        true => "bu namuna har doim mos keladi, shart emas: `match` yozing",
                        false => "bu shox hech qachon ishlamaydi: oldingilari hammasini qamragan",
                    };
                    self.error("E0505", p.span, msg);
                }
                rows.push(row);
            }
            out.push((r.0, r.2));
        }
        if pats_ok
            && ty != Type::Err
            && let Some(w) = exhaust::missing(&self.defs, &rows, std::slice::from_ref(&ty))
        {
            self.error("E0504", span, format!("`match` to'liq emas: `{}` holati yo'q", w[0]));
        }
        out
    }

    fn pattern(&mut self, p: &Pat, ty: &Type, top: bool) -> TPat {
        let ty = self.zonk(ty);
        let lit = |c: &mut Self, want: Type, out: TPat| {
            c.unify_at(&ty, &want, p.span);
            out
        };
        match &p.kind {
            PatKind::Wild => TPat::Wild,
            PatKind::Int(v) => lit(self, Type::Int, TPat::Int(*v)),
            PatKind::Bool(v) => lit(self, Type::Bool, TPat::Bool(*v)),
            PatKind::Str(v) => lit(self, Type::Str, TPat::Str(v.clone())),
            PatKind::Name(n) => {
                if let Type::Enum(id, _) = &ty {
                    self.complete_variant(n, *id, ide::Place::Pattern);
                    if self.defs.enums[*id].variants.iter().any(|v| v.0 == *n) {
                        return self.variant_pat(p, n, &[], &ty);
                    }
                    if top {
                        let msg = format!("`{}` da `{n}` varianti yo'q", self.show(&ty));
                        self.error("E0506", p.span, msg);
                        return TPat::Wild;
                    }
                }
                TPat::Bind(self.bind(&Name { s: n.clone(), span: p.span }, ty, false))
            }
            PatKind::Variant(n, ps) => self.variant_pat(p, n, ps, &ty),
        }
    }

    fn variant_pat(&mut self, p: &Pat, n: &str, ps: &[Pat], ty: &Type) -> TPat {
        let found = match ty {
            Type::Enum(id, a) => self.defs.enums[*id].variants.iter().position(|v| v.0 == n).map(|i| (*id, a, i)),
            _ => None,
        };
        if let Type::Enum(id, _) = ty {
            self.complete_variant(n, *id, ide::Place::Pattern);
        }
        let Some((id, args, i)) = found else {
            if *ty != Type::Err {
                self.error("E0506", p.span, format!("`{}` da `{n}` varianti yo'q", self.show(ty)));
            }
            for q in ps {
                self.pattern(q, &Type::Err, false);
            }
            return TPat::Wild;
        };
        self.see_variant(p.span, id, i);
        let tys = self.defs.payload(id, args, i);
        if tys.len() != ps.len() {
            // `ok()` faqat `Result[void]` da qiymatsiz, boshqa bo'sh variant qavssiz yoziladi.
            let tail = match tys.len() {
                0 if n == "ok" => "()".to_string(),
                0 => String::new(),
                k => format!("({})", vec!["_"; k].join(", ")),
            };
            let msg = format!("`{n}` varianti {} ta qiymat oladi, {} ta yozilgan", tys.len(), ps.len());
            self.diags.push(err("E0507", p.span, msg).hint(p.span, Some((format!("`{n}{tail}` yozing"), None))));
            for q in ps {
                self.pattern(q, &Type::Err, false);
            }
            return TPat::Wild;
        }
        TPat::Variant(i, ps.iter().zip(&tys).map(|(q, t)| self.pattern(q, t, false)).collect())
    }

    // ---- Ifodalar ----

    fn want(&mut self, e: &Expr, ty: &Type) -> TExpr {
        if let Some(t) = self.expected(e, ty) {
            return t;
        }
        let mut t = match &e.kind {
            ExprKind::Closure(c) => self.closure(c, e.span, Some(ty)),
            _ => self.expr(e),
        };
        self.fit(ty, &mut t, e.span);
        t
    }

    /// Argument va maydon qiymati: `void` bo'lmaydi.
    fn value_for(&mut self, e: &Expr, ty: &Type) -> TExpr {
        if let Some(t) = self.expected(e, ty) {
            return t;
        }
        if let ExprKind::Closure(_) = e.kind {
            return self.want(e, ty);
        }
        let mut t = self.value(e);
        self.fit(ty, &mut t, e.span);
        t
    }

    fn is_json(&self, t: &Type) -> bool {
        matches!(self.resolve(t), Type::Enum(i, _) if Some(i) == self.json)
    }

    /// `Json`, funksiya yoki `Nom[T]` kutilgan joy: kutilgan tip ifodaning ichigacha yetkaziladi.
    /// `Json` da elementlar har xil tipda bo'lishi mumkin, closure esa parametr tiplarini shundan oladi.
    fn expected(&mut self, e: &Expr, ty: &Type) -> Option<TExpr> {
        let ty = self.zonk(ty);
        let json = self.json.map_or(Type::Err, |i| Type::Enum(i, vec![]));
        let deep = |t: &Type| match t {
            Type::Fn(..) => true,
            Type::Struct(_, a) => !a.is_empty(),
            Type::Enum(i, _) => Some(*i) == self.json,
            _ => false,
        };
        if !ty.any(&deep) {
            return None;
        }
        let line = e.span.loc();
        match (&e.kind, &ty) {
            (ExprKind::List(_) | ExprKind::Map(_), t) if *t == json => {
                let (name, inner) = match &e.kind {
                    ExprKind::List(_) => ("list", list(json.clone())),
                    _ => ("map", Type::Map(Box::new(Type::Str), Box::new(json.clone()))),
                };
                let v = self.expected(e, &inner)?;
                let i = self.defs.enums[self.json?].variants.iter().position(|v| v.0 == name)?;
                Some(TExpr { kind: TKind::Variant(i, vec![v]), ty: json, line })
            }
            (ExprKind::List(es), Type::List(t)) => {
                let v = es.iter().map(|e| self.value_for(e, t)).collect();
                Some(TExpr { kind: TKind::List(v), ty, line })
            }
            (ExprKind::Map(kv), Type::Map(k, v)) => {
                let kv = kv.iter().map(|(a, b)| (self.value_for(a, k), self.value_for(b, v))).collect();
                Some(TExpr { kind: TKind::Map(kv), ty, line })
            }
            (ExprKind::If(c, a, b), _) => {
                let c = self.want(c, &Type::Bool);
                let (a, b) = (self.want(a, &ty), self.want(b, &ty));
                Some(TExpr { kind: TKind::If(Box::new(c), Box::new(a), Box::new(b)), ty, line })
            }
            (ExprKind::Match(e, arms), _) => {
                let t = self.expr(e);
                let arms = self.arms(&t.ty.clone(), arms, e.span, |c, b| c.want(b, &ty));
                Some(TExpr { kind: TKind::Match(Box::new(t), arms), ty, line })
            }
            (ExprKind::Call(f, args), Type::Struct(id, a)) => match &f.kind {
                ExprKind::Name(n) if !self.f.has(n) => {
                    let n = self.global(n);
                    let same = matches!(self.types.get(&*n), Some(Head::Struct(i)) if i == id) && !self.fns.contains_key(&*n);
                    same.then(|| self.struct_lit(*id, args, e.span, Some(a)))
                }
                _ => None,
            },
            (ExprKind::Call(f, args), Type::Enum(id @ (OPTION | RESULT), a)) => {
                let name = if *id == OPTION { "some" } else { "ok" };
                match (&f.kind, &args[..]) {
                    (ExprKind::Name(n), [Arg { name: None, amp: false, expr }]) if n == name && !self.f.has(n) => {
                        let v = self.value_for(expr, &a[0]);
                        Some(TExpr { kind: TKind::Variant(0, vec![v]), ty, line })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Boshqa moduldagi `_nom` ga murojaat.
    fn private(&mut self, n: &Name, file: u32) {
        if n.s.starts_with('_') && n.span.file != file && !(self.std.contains(&file) && self.std.contains(&n.span.file)) {
            self.error("E0216", n.span, format!("`{}` boshqa modulning ichki nomi", n.s));
        }
    }

    /// `e` ning tipini `ty` ga moslaydi. `panic(..)` har qanday tip o'rniga turadi.
    fn fit(&mut self, ty: &Type, e: &mut TExpr, span: Span) -> bool {
        if self.resolve(&e.ty) == Type::Never {
            e.ty = ty.clone();
            return true;
        }
        if self.is_json(ty) && !self.is_json(&e.ty) && !matches!(self.resolve(&e.ty), Type::Var(_) | Type::Err | Type::Void) {
            // `none` yoki `[]` ichidagi noma'lum tip ham `Json`.
            let from = self.zonk(&e.ty);
            for v in from.vars() {
                self.unify(&Type::Var(v), ty);
            }
            self.f.bounds.push((from, Bound::Json, span));
            let v = std::mem::replace(e, self.bad(span));
            *e = TExpr { line: v.line, kind: TKind::Builtin("to_json", vec![v]), ty: ty.clone() };
            return true;
        }
        self.unify_at(ty, &e.ty, span)
    }

    fn bad(&self, span: Span) -> TExpr {
        TExpr { kind: TKind::Bad, ty: Type::Err, line: span.loc() }
    }

    fn fail(&mut self, code: &'static str, span: Span, msg: impl Into<String>) -> TExpr {
        self.error(code, span, msg);
        self.bad(span)
    }

    fn expr(&mut self, e: &Expr) -> TExpr {
        let sp = e.span;
        let mk = |kind, ty| TExpr { kind, ty, line: sp.loc() };
        match &e.kind {
            ExprKind::Int(v) => mk(TKind::Int(*v), Type::Int),
            ExprKind::Float(v) => mk(TKind::Float(*v), Type::Float),
            ExprKind::Bool(v) => mk(TKind::Bool(*v), Type::Bool),
            ExprKind::Str(parts) => {
                if let [StrPart::Lit(s)] = &parts[..] {
                    return mk(TKind::Str(s.clone()), Type::Str);
                }
                let mut out = Vec::new();
                for p in parts {
                    out.push(match p {
                        StrPart::Lit(s) => mk(TKind::Str(s.clone()), Type::Str),
                        StrPart::Expr(e) => {
                            let mut v = self.value(e);
                            if self.resolve(&v.ty) == Type::Never {
                                v.ty = Type::Str;
                            }
                            v
                        }
                    });
                }
                mk(TKind::Interp(out), Type::Str)
            }
            ExprKind::Name(n) => self.name(n, sp),
            ExprKind::Closure(c) => self.closure(c, sp, None),
            ExprKind::List(items) => {
                let t = self.fresh(sp);
                let items = items
                    .iter()
                    .map(|e| {
                        let mut v = self.value(e);
                        self.fit(&t, &mut v, e.span);
                        v
                    })
                    .collect();
                mk(TKind::List(items), list(t))
            }
            ExprKind::Map(items) => {
                let (k, v) = (self.fresh(sp), self.fresh(sp));
                self.f.bounds.push((k.clone(), Bound::Hash, sp));
                let mut out = Vec::new();
                for (a, b) in items {
                    let mut x = self.value(a);
                    self.fit(&k, &mut x, a.span);
                    let mut y = self.value(b);
                    self.fit(&v, &mut y, b.span);
                    out.push((x, y));
                }
                mk(TKind::Map(out), Type::Map(Box::new(k), Box::new(v)))
            }
            ExprKind::Field(base, n) => self.field(base, n),
            ExprKind::Index(base, i) => {
                let b = self.expr(base);
                match self.resolve(&b.ty) {
                    Type::List(t) => {
                        let i = self.want(i, &Type::Int);
                        mk(TKind::Index(Box::new(b), Box::new(i)), *t)
                    }
                    Type::Map(k, v) => {
                        let i = self.want(i, &k);
                        mk(TKind::Index(Box::new(b), Box::new(i)), *v)
                    }
                    t => {
                        self.expr(i);
                        if t == Type::Err {
                            return self.bad(sp);
                        }
                        let hint = if t == Type::Str { ": `s.byte(i)` yoki `s.slice(a, b)` ishlating" } else { "" };
                        self.fail("E0308", sp, format!("`{}` ni indekslab bo'lmaydi{hint}", self.show(&t)))
                    }
                }
            }
            ExprKind::Call(f, args) => self.call(f, args, sp),
            ExprKind::Try(e) => {
                let t = self.expr(e);
                let Some(ret) = self.f.ret.clone() else {
                    let n = if matches!(self.resolve(&t.ty), Type::Enum(OPTION, _)) { "Option" } else { "Result" };
                    return self.fail("E0309", sp, format!("`?` uchun funksiyaning natija tipini yozing: `fn(x) -> {n}[int]`"));
                };
                match (self.resolve(&t.ty), &ret) {
                    (Type::Enum(id @ (OPTION | RESULT), a), Type::Enum(r, _)) if id == *r => {
                        mk(TKind::Try(Box::new(t)), a[0].clone())
                    }
                    (Type::Enum(id @ (OPTION | RESULT), _), r) if *r != Type::Err => {
                        let n = &self.defs.enums[id].name;
                        let msg = format!("`?` uchun funksiya `{n}` qaytarishi kerak, u `{}` qaytaradi", self.show(r));
                        self.fail("E0309", sp, msg)
                    }
                    (Type::Err, _) | (_, Type::Err) => self.bad(sp),
                    (t, _) => {
                        self.fail("E0309", sp, format!("`?` `Option` yoki `Result` kutadi, `{}` berilgan", self.show(&t)))
                    }
                }
            }
            ExprKind::Unary(op, e) => {
                let t = match op {
                    UnOp::Not => self.want(e, &Type::Bool),
                    UnOp::BitNot => self.want(e, &Type::Int),
                    UnOp::Neg => {
                        let t = self.expr(e);
                        if !matches!(self.resolve(&t.ty), Type::Int | Type::Float | Type::Err) {
                            return self.fail("E0310", sp, format!("`-` ni `{}` ga qo'llab bo'lmaydi", self.show(&t.ty)));
                        }
                        t
                    }
                };
                let ty = t.ty.clone();
                mk(TKind::Unary(*op, Box::new(t)), ty)
            }
            ExprKind::Binary(op, a, b) => {
                let mut x = self.expr(a);
                let mut y = self.expr(b);
                let ty = match op {
                    BinOp::And | BinOp::Or => {
                        self.fit(&Type::Bool, &mut x, a.span);
                        self.fit(&Type::Bool, &mut y, b.span);
                        Type::Bool
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        if self.resolve(&x.ty) == Type::Void {
                            self.error("E0304", a.span, "bu ifoda qiymat bermaydi");
                        } else if self.fit(&x.ty.clone(), &mut y, b.span) {
                            let bound = if matches!(op, BinOp::Eq | BinOp::Ne) { Bound::Eq } else { Bound::Ord };
                            self.f.bounds.push((x.ty.clone(), bound, sp));
                        }
                        Type::Bool
                    }
                    _ => self.arith(*op, &x.ty, &y.ty, sp),
                };
                mk(TKind::Binary(*op, Box::new(x), Box::new(y)), ty)
            }
            ExprKind::If(c, a, b) => {
                let c = self.want(c, &Type::Bool);
                let x = self.expr(a);
                let y = self.expr(b);
                let ty = if self.resolve(&x.ty) == Type::Never {
                    y.ty.clone()
                } else {
                    self.unify_at(&x.ty, &y.ty, b.span);
                    x.ty.clone()
                };
                mk(TKind::If(Box::new(c), Box::new(x), Box::new(y)), ty)
            }
            ExprKind::Match(e, arms) => {
                let t = self.expr(e);
                let mut ty = Type::Never;
                let arms = self.arms(&t.ty.clone(), arms, e.span, |c, b| {
                    let v = c.expr(b);
                    if ty == Type::Never {
                        ty = c.resolve(&v.ty);
                    } else {
                        c.unify_at(&ty, &v.ty, b.span);
                    }
                    v
                });
                mk(TKind::Match(Box::new(t), arms), ty)
            }
        }
    }

    /// `void` bo'lmagan ifoda.
    fn value(&mut self, e: &Expr) -> TExpr {
        let t = self.expr(e);
        if matches!(self.resolve(&t.ty), Type::Void) {
            return self.fail("E0304", e.span, "bu ifoda qiymat bermaydi");
        }
        t
    }

    fn arith(&mut self, op: BinOp, a: &Type, b: &Type, span: Span) -> Type {
        if self.resolve(a) == Type::Err || self.resolve(b) == Type::Err {
            return Type::Err;
        }
        let same = self.unify(a, b);
        let t = self.resolve(a);
        let ok = same
            && match op {
                BinOp::Add => matches!(t, Type::Int | Type::Float | Type::Str | Type::List(_)),
                BinOp::Sub | BinOp::Mul | BinOp::Div => matches!(t, Type::Int | Type::Float),
                _ => t == Type::Int,
            };
        if ok {
            return t;
        }
        let (x, y) = (self.show(a), self.show(b));
        let hint = match (x.as_str(), y.as_str()) {
            ("int", "float") | ("float", "int") => ": `float(x)` bilan bir xil tipga keltiring",
            ("str", _) | (_, "str") if op == BinOp::Add => ": `\"{x}\"` yoki `str(x)` ishlating",
            _ => "",
        };
        self.error("E0310", span, format!("`{x}` va `{y}` ustida `{}` amali yo'q{hint}", op_text(op)));
        Type::Err
    }

    fn name(&mut self, n: &str, sp: Span) -> TExpr {
        let n = &*self.global(n);
        self.complete_name(n);
        if let Some(id) = self.f.find(n) {
            if self.f.captures.iter().any(|c| c.1 == id) && self.f.locals[id].ty.any(&|t| matches!(t, Type::Var(_))) {
                self.error("E0303", sp, format!("`{n}` ning tipi hali aniqlanmagan: uni avval `let` bilan saqlang"));
                self.f.locals[id].ty = Type::Err;
            }
            self.see_local(sp, id);
            return TExpr { kind: TKind::Local(id), ty: self.f.locals[id].ty.clone(), line: sp.loc() };
        }
        if let Some((k, t)) = self.consts.get(n).cloned() {
            self.see_const(sp, n, &t);
            return TExpr { kind: k, ty: t, line: sp.loc() };
        }
        if n == "none" {
            self.see_builtin(sp, n);
            let t = self.fresh(sp);
            return TExpr { kind: TKind::Variant(1, vec![]), ty: option(t), line: sp.loc() };
        }
        if let Some(&id) = self.fns.get(n) {
            self.see_fn(sp, id);
            let s = &self.sigs[id];
            if s.value {
                return TExpr { kind: TKind::Call(id, vec![], vec![]), ty: s.ret.clone(), line: sp.loc() };
            }
            if s.params.iter().any(|p| p.2) {
                return self.fail("E0311", sp, "`inout` parametrli funksiyani qiymat sifatida berib bo'lmaydi");
            }
            let ty = Type::Fn(s.params.iter().map(|p| p.1.clone()).collect(), Box::new(s.ret.clone()));
            let targs = self.instantiate(id, sp);
            return TExpr { kind: TKind::FnRef(id, targs.clone()), ty: ty.subst(&targs), line: sp.loc() };
        }
        if BUILTIN_FNS.contains(&n) {
            return self.fail("E0311", sp, format!("`{n}` ni faqat chaqirish mumkin"));
        }
        if self.types.contains_key(n) || BUILTIN_TYPES.contains(&n) {
            return self.fail("E0212", sp, format!("`{n}` tip, qiymat emas"));
        }
        let mut known: Vec<&str> = BUILTIN_FNS.to_vec();
        let mut f = Some(&self.f);
        while let Some(s) = f {
            known.extend(s.scopes.iter().flat_map(|s| s.keys()).map(|k| k.as_str()));
            f = s.outer.as_deref();
        }
        known.extend(self.fns.keys().chain(self.consts.keys()).filter_map(|k| k.strip_prefix(&self.prefix)));
        let h = hints::value(n, &known);
        self.diags.push(err("E0212", sp, format!("`{n}` topilmadi")).hint(sp, h));
        self.bad(sp)
    }

    /// Shu tipdagi qiymatda bor maydon va metodlar.
    fn members(&self, ty: &Type, fields: bool) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let head = match ty {
            Type::Struct(i, _) => {
                if fields {
                    out.extend(self.defs.structs[*i].fields.iter().map(|f| f.0.as_str()));
                }
                Some(Head::Struct(*i))
            }
            Type::Enum(i, _) => Some(Head::Enum(*i)),
            Type::List(_) => Some(Head::List),
            Type::Str => Some(Head::Str),
            _ => None,
        };
        if matches!(ty, Type::Str | Type::List(_) | Type::Map(..)) {
            out.push("len");
        }
        out.extend(self.methods.keys().filter(|(h, _)| Some(*h) == head).map(|(_, n)| n.as_str()));
        out.extend(ide::METHODS.iter().filter(|n| builtin_method(ty, n).is_some()));
        out
    }

    fn instantiate(&mut self, id: usize, sp: Span) -> Vec<Type> {
        let s = &self.sigs[id];
        let all = || s.params.iter().map(|p| &p.1).chain([&s.ret]);
        let tps: Vec<(Bound, bool)> =
            s.tparams.iter().enumerate().map(|(i, p)| (p.bound, all().any(|t| needs_value(t, i)))).collect();
        tps.into_iter()
            .map(|(b, value)| {
                let v = self.fresh(sp);
                self.f.bounds.push((v.clone(), b, sp));
                if value {
                    self.f.values.push((v.clone(), sp));
                }
                v
            })
            .collect()
    }

    /// `Shape.circle` dagi `Shape`, agar u o'zgaruvchi emas, enum bo'lsa.
    fn enum_name(&self, e: &Expr) -> Option<usize> {
        match &e.kind {
            ExprKind::Name(n) if !self.f.has(n) => match self.types.get(&*self.global(n)) {
                Some(Head::Enum(i)) => Some(*i),
                _ => None,
            },
            _ => None,
        }
    }

    fn field(&mut self, base: &Expr, n: &Name) -> TExpr {
        if let Some(id) = self.enum_name(base) {
            self.see_head(base.span, Head::Enum(id));
            return self.variant(id, n, &[], false);
        }
        let b = self.expr(base);
        self.complete_member(&n.s, &b.ty);
        let line = n.span.loc();
        match self.resolve(&b.ty) {
            Type::Struct(i, args) => {
                if let Some(k) = self.defs.structs[i].fields.iter().position(|f| f.0 == n.s) {
                    self.private(n, self.defs.structs[i].file);
                    let ty = self.defs.structs[i].fields[k].1.subst(&args);
                    self.see_field(n.span, i, k, &ty);
                    return TExpr { kind: TKind::Field(Box::new(b), k), ty, line };
                }
            }
            Type::Str | Type::List(_) | Type::Map(..) if n.s == "len" => {
                self.see_value(n.span, || "len: ".into(), &Type::Int, None);
                return TExpr { kind: TKind::Len(Box::new(b)), ty: Type::Int, line };
            }
            Type::Err => return self.bad(n.span),
            Type::Var(_) => return self.fail("E0303", n.span, "bu yerda tip hali ma'lum emas: uni yozib ko'rsating"),
            _ => {}
        }
        let (t, ty) = (self.show(&b.ty), self.resolve(&b.ty));
        let known = self.members(&ty, true);
        let h = match n.s.as_str() {
            "length" | "size" | "count" if known.contains(&"len") => Some(("`len` demoqchimisiz?".into(), Some("len".into()))),
            w if self.members(&ty, false).contains(&w) => Some((format!("bu metod, `{w}()` deb chaqiriladi"), None)),
            w => hints::member(w, &known),
        };
        self.diags.push(err("E0213", n.span, format!("`{t}` da `{}` maydoni yo'q", n.s)).hint(n.span, h));
        self.bad(n.span)
    }

    fn variant(&mut self, id: usize, n: &Name, args: &[Arg], called: bool) -> TExpr {
        let Some(i) = self.defs.enums[id].variants.iter().position(|v| v.0 == n.s) else {
            let msg = format!("`{}` da `{}` varianti yo'q", self.defs.enums[id].name, n.s);
            let h = hints::nearest(&n.s, &self.defs.enums[id].variants.iter().map(|v| v.0.as_str()).collect::<Vec<_>>());
            self.complete_variant(&n.s, id, ide::Place::Member);
            self.diags.push(err("E0506", n.span, msg).hint(n.span, h));
            return self.bad(n.span);
        };
        self.see_variant(n.span, id, i);
        let bounds: Vec<Bound> = self.defs.enums[id].tparams.iter().map(|p| p.bound).collect();
        let targs: Vec<Type> = bounds
            .iter()
            .map(|b| {
                let v = self.fresh(n.span);
                self.f.bounds.push((v.clone(), *b, n.span));
                self.f.values.push((v.clone(), n.span));
                v
            })
            .collect();
        let tys: Vec<Type> = self.defs.enums[id].variants[i].1.iter().map(|t| t.subst(&targs)).collect();
        if called && tys.is_empty() {
            return self.fail("E0507", n.span, format!("`{}` variantiga qavs kerak emas", n.s));
        }
        let a = self.args(&n.s, args, &tys, n.span);
        TExpr { kind: TKind::Variant(i, a), ty: Type::Enum(id, targs), line: n.span.loc() }
    }

    /// Oddiy (inout'siz, nomsiz) argumentlar.
    fn args(&mut self, what: &str, args: &[Arg], tys: &[Type], span: Span) -> Vec<TExpr> {
        let flags: Vec<(Type, bool)> = tys.iter().map(|t| (t.clone(), false)).collect();
        self.args_inout(what, args, &flags, span)
    }

    fn args_inout(&mut self, what: &str, args: &[Arg], tys: &[(Type, bool)], span: Span) -> Vec<TExpr> {
        if args.len() != tys.len() {
            let msg = format!("`{what}` {} ta argument oladi, {} ta berilgan", tys.len(), args.len());
            self.error("E0312", span, msg);
            for a in args {
                self.expr(&a.expr);
            }
            return vec![];
        }
        let mut out = Vec::new();
        for (a, (ty, inout)) in args.iter().zip(tys) {
            if let Some(n) = &a.name {
                self.error("E0313", n.span, "nomli argument faqat struct qurishda yoziladi");
            }
            let mut v = if a.amp {
                let v = self.value(&a.expr);
                self.unify_at(ty, &v.ty, a.expr.span);
                v
            } else {
                self.value_for(&a.expr, ty)
            };
            if *inout != a.amp {
                let msg = if *inout { "`inout` parametr uchun `&` yozing" } else { "bu parametr `inout` emas, `&` ortiqcha" };
                self.error("E0403", a.expr.span, msg);
            } else if *inout {
                self.need_mutable(&v, a.expr.span);
                let (ty, line) = (v.ty.clone(), v.line);
                v = TExpr { kind: TKind::Ref(Box::new(v)), ty, line };
            }
            out.push(v);
        }
        out
    }

    /// Bitta o'zgaruvchi ikki marta `inout` bo'lib berilmasin.
    fn exclusive(&mut self, args: &[TExpr], span: Span) {
        let mut seen = Vec::new();
        for a in args {
            if let TKind::Ref(p) = &a.kind
                && let Some(r) = p.root()
            {
                if seen.contains(&r) {
                    let n = self.f.locals[r].name.clone();
                    self.error("E0404", span, format!("`{n}` bitta chaqiruvda ikki marta `inout` bo'lib berilgan"));
                }
                seen.push(r);
            }
        }
    }

    /// `some(dot)` dagi `dot` o'zgaruvchi emas, variant bo'lib chiqsa, `modules.rs` prefiks qo'ymagan nom modulniki.
    fn global<'n>(&self, n: &'n str) -> Cow<'n, str> {
        if !self.prefix.is_empty() && !self.f.has(n) {
            let full = format!("{}{n}", self.prefix);
            if self.fns.contains_key(&full) || self.consts.contains_key(&full) || self.types.contains_key(&full) {
                return full.into();
            }
        }
        n.into()
    }

    fn call(&mut self, f: &Expr, args: &[Arg], sp: Span) -> TExpr {
        let line = sp.loc();
        match &f.kind {
            ExprKind::Name(n) if !self.f.has(n) => {
                let n = &*self.global(n);
                if let Some(&id) = self.fns.get(n).filter(|&&id| !self.sigs[id].value) {
                    self.see_fn(sp, id);
                    return self.call_fn(id, None, args, sp);
                }
                if let Some(Head::Struct(id)) = self.types.get(n).copied() {
                    return self.struct_lit(id, args, sp, None);
                }
                if BUILTIN_FNS.contains(&n) {
                    self.see_builtin(sp, n);
                    return self.builtin_fn(n, args, sp);
                }
            }
            ExprKind::Field(base, n) => {
                if let Some(id) = self.enum_name(base) {
                    self.see_head(base.span, Head::Enum(id));
                    return self.variant(id, n, args, true);
                }
                if matches!(&base.kind, ExprKind::Name(l) if l == "List" && !self.f.has(l)) {
                    if n.s != "filled" {
                        return self.fail("E0214", n.span, format!("`List.{}` yo'q", n.s));
                    }
                    let t = self.fresh(sp);
                    let a = self.args("filled", args, &[Type::Int, t.clone()], n.span);
                    return TExpr { kind: TKind::Builtin("filled", a), ty: list(t), line };
                }
                return self.method(base, n, args);
            }
            _ => {}
        }
        let callee = self.expr(f);
        match self.resolve(&callee.ty) {
            Type::Fn(ps, r) => {
                let a = self.args("funksiya", args, &ps, sp);
                TExpr { kind: TKind::CallPtr(Box::new(callee), a), ty: *r, line }
            }
            Type::Err => self.bad(sp),
            t => self.fail("E0314", sp, format!("`{}` ni chaqirib bo'lmaydi", self.show(&t))),
        }
    }

    fn call_fn(&mut self, id: usize, recv: Option<TExpr>, args: &[Arg], sp: Span) -> TExpr {
        let targs = self.instantiate(id, sp);
        let s = &self.sigs[id];
        let (name, ret) = (s.name.clone(), s.ret.subst(&targs));
        let mut tys: Vec<(Type, bool)> = s.params.iter().map(|p| (p.1.subst(&targs), p.2)).collect();
        let mut all = Vec::new();
        if let Some(r) = recv {
            let (ty, inout) = tys.remove(0);
            self.unify_at(&ty, &r.ty, sp);
            if inout {
                self.need_mutable(&r, sp);
                let (ty, line) = (r.ty.clone(), r.line);
                all.push(TExpr { kind: TKind::Ref(Box::new(r)), ty, line });
            } else {
                all.push(r);
            }
        }
        all.extend(self.args_inout(&name, args, &tys, sp));
        self.exclusive(&all, sp);
        TExpr { kind: TKind::Call(id, targs, all), ty: ret, line: sp.loc() }
    }

    fn struct_lit(&mut self, id: usize, args: &[Arg], sp: Span, want: Option<&[Type]>) -> TExpr {
        let s = self.defs.structs[id].clone();
        self.see_head(sp, Head::Struct(id));
        self.complete_fields(args, id);
        let mut targs = Vec::new();
        for p in &s.tparams {
            let v = self.fresh(sp);
            self.f.bounds.push((v.clone(), p.bound, sp));
            self.f.values.push((v.clone(), sp));
            targs.push(v);
        }
        for (v, t) in targs.iter().zip(want.unwrap_or_default()) {
            self.unify(v, t);
        }
        let mut out: Vec<(usize, TExpr)> = Vec::new();
        for a in args {
            let Some(n) = &a.name else {
                self.value(&a.expr);
                self.error("E0313", a.expr.span, format!("maydon nomini yozing: `{}(maydon: qiymat)`", s.name));
                continue;
            };
            let Some(k) = s.fields.iter().position(|f| f.0 == n.s) else {
                self.value(&a.expr);
                let h = hints::nearest(&n.s, &s.fields.iter().map(|f| f.0.as_str()).collect::<Vec<_>>());
                self.diags.push(err("E0213", n.span, format!("`{}` da `{}` maydoni yo'q", s.name, n.s)).hint(n.span, h));
                continue;
            };
            if out.iter().any(|o| o.0 == k) {
                self.error("E0203", n.span, format!("`{}` maydoni ikki marta berilgan", n.s));
            }
            self.private(n, s.file);
            let ty = s.fields[k].1.subst(&targs);
            self.see_field(n.span, id, k, &ty);
            let v = self.value_for(&a.expr, &ty);
            out.push((k, v));
        }
        for (k, (_, ty)) in s.fields.iter().enumerate() {
            if let Some(&f) = self.defaults.get(&(id, k))
                && !out.iter().any(|o| o.0 == k)
            {
                let ty = ty.subst(&targs);
                out.push((k, TExpr { kind: TKind::Call(f, targs.clone(), vec![]), ty, line: sp.loc() }));
            }
        }
        let missing: Vec<_> = (0..s.fields.len())
            .filter(|&k| !out.iter().any(|o| o.0 == k) && (id, k) != (ERROR, ERROR_CODE))
            .map(|k| format!("`{}`", s.fields[k].0))
            .collect();
        if !missing.is_empty() && args.iter().all(|a| a.name.is_some()) {
            self.error("E0315", sp, format!("`{}` uchun maydon yetishmaydi: {}", s.name, missing.join(", ")));
        }
        TExpr { kind: TKind::Struct(out), ty: Type::Struct(id, targs), line: sp.loc() }
    }

    fn method(&mut self, base: &Expr, n: &Name, args: &[Arg]) -> TExpr {
        let b = self.expr(base);
        let ty = self.resolve(&b.ty);
        self.complete_member(&n.s, &ty);
        let head = match &ty {
            Type::Struct(i, _) => Some(Head::Struct(*i)),
            Type::Enum(i, _) => Some(Head::Enum(*i)),
            Type::List(_) => Some(Head::List),
            Type::Str => Some(Head::Str),
            Type::Err => {
                for a in args {
                    self.expr(&a.expr);
                }
                return self.bad(n.span);
            }
            Type::Var(_) => return self.fail("E0303", n.span, "bu yerda tip hali ma'lum emas: uni yozib ko'rsating"),
            _ => None,
        };
        if let Some(h) = head {
            if let Some(&id) = self.methods.get(&(h, n.s.clone())) {
                self.private(n, self.sigs[id].file);
                self.see_fn(n.span, id);
                // `or_err` ham `err` kabi matn yoki tayyor `Error` oladi.
                if let (Type::Enum(OPTION, targs), [Arg { name: None, amp: false, expr }]) = (&ty, args) {
                    let (targs, line) = (targs.clone(), n.span.loc());
                    let e = self.error_arg(expr, line);
                    let ty = result(targs[0].clone());
                    return TExpr { kind: TKind::Call(id, targs, vec![b, e]), ty, line };
                }
                return self.call_fn(id, Some(b), args, n.span);
            }
            if let Type::Struct(i, a) = &ty
                && let Some(k) = self.defs.structs[*i].fields.iter().position(|f| f.0 == n.s)
            {
                self.private(n, self.defs.structs[*i].file);
                let fty = self.defs.structs[*i].fields[k].1.subst(a);
                self.see_field(n.span, *i, k, &fty);
                if let Type::Fn(ps, r) = self.resolve(&fty) {
                    let callee = TExpr { kind: TKind::Field(Box::new(b), k), ty: fty, line: n.span.loc() };
                    let a = self.args(&n.s, args, &ps, n.span);
                    return TExpr { kind: TKind::CallPtr(Box::new(callee), a), ty: *r, line: n.span.loc() };
                }
            }
        }
        let Some((name, sig)) = builtin_method(&ty, &n.s) else {
            let (t, h) = (self.show(&ty), hints::member(&n.s, &self.members(&ty, true)));
            self.diags.push(err("E0214", n.span, format!("`{t}` da `{}` metodi yo'q", n.s)).hint(n.span, h));
            return self.bad(n.span);
        };
        self.see_method(n.span, &ty, &n.s, &sig);
        for (t, b) in &sig.bounds {
            self.f.bounds.push((t.clone(), *b, n.span));
        }
        if name == "join" && !self.unify(&ty, &list(Type::Str)) {
            return self.fail("E0214", n.span, "`join` faqat `List[str]` da bor");
        }
        if sig.mutates {
            self.need_mutable(&b, n.span);
        }
        let (bty, line) = (b.ty.clone(), b.line);
        let recv = if sig.mutates { TExpr { kind: TKind::Ref(Box::new(b)), ty: bty, line } } else { b };
        let mut all = vec![recv];
        all.extend(self.args(&n.s, args, &sig.params, n.span));
        TExpr { kind: TKind::Builtin(name, all), ty: sig.ret, line: n.span.loc() }
    }

    /// `min`, `max` va `abs` argumenti.
    fn number(&mut self, t: &Type, name: &str, sp: Span) -> bool {
        let t = self.resolve(t);
        let ok = matches!(t, Type::Int | Type::Float | Type::Err);
        if !ok {
            self.error("E0301", sp, format!("`{name}` `int` yoki `float` oladi, `{}` berilgan", self.show(&t)));
        }
        ok
    }

    /// Xato xabari: matn yoki tayyor `Error`.
    fn error_arg(&mut self, e: &Expr, line: u32) -> TExpr {
        let error = Type::Struct(ERROR, vec![]);
        let mut v = self.value(e);
        if self.resolve(&v.ty) == error {
            return v;
        }
        self.fit(&Type::Str, &mut v, e.span);
        TExpr { kind: TKind::Struct(vec![(0, v)]), ty: error, line }
    }

    fn builtin_fn(&mut self, n: &str, args: &[Arg], sp: Span) -> TExpr {
        let line = sp.loc();
        let name = BUILTIN_FNS.iter().find(|b| **b == n).unwrap();
        let simple = |c: &mut Self, tys: &[Type], ret: Type| {
            let a = c.args(n, args, tys, sp);
            TExpr { kind: TKind::Builtin(name, a), ty: ret, line }
        };
        use Type::*;
        match n {
            "channel" => {
                let t = self.fresh(sp);
                simple(self, &[Int], Chan(Box::new(t)))
            }
            "__cpus" => simple(self, &[], Int),
            "__unjson" => {
                let Some(j) = self.json else { return self.fail("E0212", sp, "`__unjson` topilmadi") };
                let t = self.fresh(sp);
                self.f.bounds.push((t.clone(), Bound::Json, sp));
                simple(self, &[Enum(j, vec![])], result(t))
            }
            "__read" => {
                let t = self.fresh(sp);
                self.f.bounds.push((t.clone(), Bound::Json, sp));
                simple(self, &[Str], option(t))
            }
            // Argument faqat tipni beradi.
            "__shape" | "__names" | "__kinds" => {
                let t = self.fresh(sp);
                self.f.bounds.push((t.clone(), Bound::Json, sp));
                simple(self, &[option(t)], Str)
            }
            "input" => simple(self, &[], option(Str)),
            "args" => simple(self, &[], list(Str)),
            "panic" => simple(self, &[Str], Never),
            "assert" if args.len() == 1 => simple(self, &[Bool], Void),
            "assert" => simple(self, &[Bool, Str], Void),
            "sqrt" | "floor" | "ceil" | "sin" | "cos" => simple(self, &[Float], Float),
            "pow" => simple(self, &[Float, Float], Float),
            "wrap_add" | "wrap_mul" => simple(self, &[Int, Int], Int),
            "float" => simple(self, &[Int], Float),
            "int" => simple(self, &[Float], Int),
            "abs" | "min" | "max" => {
                let t = self.fresh(sp);
                let k = if n == "abs" { 1 } else { 2 };
                let e = simple(self, &vec![t.clone(); k], t.clone());
                if matches!(self.resolve(&t), Var(_)) {
                    self.f.numbers.push((t, name, sp));
                    return e;
                }
                if self.number(&t, name, sp) { e } else { self.bad(sp) }
            }
            "print" | "eprint" | "str" => {
                if n == "str" && args.len() != 1 {
                    return self.fail("E0312", sp, format!("`str` 1 ta argument oladi, {} ta berilgan", args.len()));
                }
                let mut a = Vec::new();
                for x in args {
                    if x.amp || x.name.is_some() {
                        self.error("E0313", x.expr.span, "bu yerda oddiy argument kerak");
                    }
                    let mut v = self.value(&x.expr);
                    if self.resolve(&v.ty) == Type::Never {
                        v.ty = Str;
                    }
                    a.push(v);
                }
                if n == "str" {
                    return TExpr { kind: TKind::Interp(a), ty: Str, line };
                }
                TExpr { kind: TKind::Builtin(name, a), ty: Void, line }
            }
            "some" => {
                let t = self.fresh(sp);
                let a = self.args(n, args, std::slice::from_ref(&t), sp);
                TExpr { kind: TKind::Variant(0, a), ty: option(t), line }
            }
            "ok" if args.is_empty() => TExpr { kind: TKind::Variant(0, vec![]), ty: result(Void), line },
            "ok" => {
                let t = self.fresh(sp);
                let a = self.args(n, args, std::slice::from_ref(&t), sp);
                TExpr { kind: TKind::Variant(0, a), ty: result(t), line }
            }
            "err" => {
                let t = self.fresh(sp);
                if let [a] = args
                    && a.name.is_none()
                    && !a.amp
                {
                    let v = self.error_arg(&a.expr, line);
                    return TExpr { kind: TKind::Variant(1, vec![v]), ty: result(t), line };
                }
                self.fail("E0312", sp, "`err` bitta xabar oladi")
            }
            "none" => self.fail("E0507", sp, "`none` ga qavs kerak emas"),
            _ => unreachable!(),
        }
    }
}

pub fn op_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "and",
        BinOp::Or => "or",
    }
}

/// `i`-tip parametri `Result[..]` dan tashqarida ham uchraydimi? Faqat `Result[void]` bor.
fn needs_value(t: &Type, i: usize) -> bool {
    match t {
        Type::Param(k) => *k == i,
        Type::Enum(RESULT, a) if a[0] == Type::Param(i) => false,
        Type::List(t) | Type::Chan(t) => needs_value(t, i),
        Type::Map(k, v) => needs_value(k, i) || needs_value(v, i),
        Type::Struct(_, a) | Type::Enum(_, a) => a.iter().any(|t| needs_value(t, i)),
        Type::Fn(p, r) => p.iter().any(|t| needs_value(t, i)) || needs_value(r, i),
        _ => false,
    }
}

fn builtin_method(ty: &Type, name: &str) -> Option<(&'static str, BSig)> {
    use Type::*;
    let sig = |name, mutates, params: Vec<Type>, ret| Some((name, BSig { params, ret, mutates, bounds: vec![] }));
    let bounded = |name, mutates, params: Vec<Type>, ret, t: &Type, b| {
        Some((name, BSig { params, ret, mutates, bounds: vec![(t.clone(), b)] }))
    };
    match ty {
        Str => match name {
            "upper" => sig("upper", false, vec![], Str),
            "lower" => sig("lower", false, vec![], Str),
            "trim" => sig("trim", false, vec![], Str),
            "split" => sig("split", false, vec![Str], list(Str)),
            "contains" => sig("contains", false, vec![Str], Bool),
            "starts_with" => sig("starts_with", false, vec![Str], Bool),
            "ends_with" => sig("ends_with", false, vec![Str], Bool),
            "replace" => sig("replace", false, vec![Str, Str], Str),
            "repeat" => sig("repeat", false, vec![Int], Str),
            "find" => sig("find", false, vec![Str], option(Int)),
            "slice" => sig("slice", false, vec![Int, Int], Str),
            "chars" => sig("chars", false, vec![], list(Str)),
            "byte" => sig("byte", false, vec![Int], Int),
            "to_int" => sig("to_int", false, vec![], option(Int)),
            "to_float" => sig("to_float", false, vec![], option(Float)),
            _ => None,
        },
        Ptr => match name {
            "is_null" => sig("is_null", false, vec![], Bool),
            _ => None,
        },
        Chan(t) => {
            let e = (**t).clone();
            match name {
                "send" => sig("send", false, vec![e], Void),
                "recv" => sig("recv", false, vec![], option(e)),
                "try_recv" => sig("try_recv", false, vec![], option(e)),
                "close" => sig("close", false, vec![], Void),
                _ => None,
            }
        }
        List(t) => {
            let e = (**t).clone();
            match name {
                "get" => sig("get", false, vec![Int], option(e)),
                "push" => sig("push", true, vec![e], Void),
                "pop" => sig("pop", true, vec![], option(e)),
                "insert" => sig("insert", true, vec![Int, e], Void),
                "remove" => sig("remove", true, vec![Int], e),
                "swap" => sig("swap", true, vec![Int, Int], Void),
                "clear" => sig("clear", true, vec![], Void),
                "reverse" => sig("reverse", true, vec![], Void),
                "slice" => sig("slice", false, vec![Int, Int], ty.clone()),
                "contains" => bounded("contains", false, vec![e], Bool, t, Bound::Eq),
                "index_of" => bounded("index_of", false, vec![e], option(Int), t, Bound::Eq),
                "sort" => bounded("sort", true, vec![], Void, t, Bound::Ord),
                "sorted" => bounded("sorted", false, vec![], ty.clone(), t, Bound::Ord),
                "sort_by" => sig("sort_by", true, vec![Fn(vec![e.clone(), e], Box::new(Bool))], Void),
                "join" => sig("join", false, vec![Str], Str),
                _ => None,
            }
        }
        Map(k, v) => {
            let (k, v) = ((**k).clone(), (**v).clone());
            match name {
                "get" => sig("get", false, vec![k], option(v)),
                "get_or" => sig("get_or", false, vec![k, v.clone()], v),
                "add" if matches!(v, Int | Float) => sig("add", true, vec![k, v], Void),
                "has" => sig("has", false, vec![k], Bool),
                "remove" => sig("remove", true, vec![k], option(v)),
                "keys" => sig("keys", false, vec![], list(k)),
                "values" => sig("values", false, vec![], list(v)),
                "clear" => sig("clear", true, vec![], Void),
                _ => None,
            }
        }
        Enum(id @ (OPTION | RESULT), a) => {
            let e = a[0].clone();
            match (name, *id == OPTION) {
                ("is_some", true) => sig("is_first", false, vec![], Bool),
                ("is_none", true) => sig("is_second", false, vec![], Bool),
                ("is_ok", false) => sig("is_first", false, vec![], Bool),
                ("is_err", false) => sig("is_second", false, vec![], Bool),
                ("or_else", _) if e != Void => sig("or_else", false, vec![e.clone()], e),
                ("unwrap", true) => sig("unwrap", false, vec![], e),
                ("unwrap", false) => sig("unwrap_ok", false, vec![], e),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Bu gaplardan keyingi joyga hech qachon yetib borilmaydimi?
fn diverges(b: &[TStmt]) -> bool {
    b.iter().any(|s| match &s.kind {
        TStmtKind::Return(_) => true,
        TStmtKind::Expr(e) => e.ty == Type::Never,
        TStmtKind::If(_, a, b) => diverges(a) && diverges(b),
        TStmtKind::Match(_, arms) => !arms.is_empty() && arms.iter().all(|(_, b)| diverges(b)),
        TStmtKind::Block(b) => diverges(b),
        TStmtKind::While(c, b) => matches!(c.kind, TKind::Bool(true)) && !has_break(b),
        _ => false,
    })
}

fn has_break(b: &[TStmt]) -> bool {
    b.iter().any(|s| match &s.kind {
        TStmtKind::Break => true,
        TStmtKind::If(_, a, b) => has_break(a) || has_break(b),
        TStmtKind::Match(_, arms) => arms.iter().any(|(_, b)| has_break(b)),
        TStmtKind::Block(b) => has_break(b),
        _ => false,
    })
}
