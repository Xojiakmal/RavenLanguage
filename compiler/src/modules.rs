//! `import`: modullarni yuklaydi va hamma e'lonni bitta ro'yxatga yig'adi.
//! Modul ichidagi `foo` nomi `modul.foo` bo'lib qoladi, shuning uchun tekshiruvchi modullarni bilmaydi.

use crate::ast::*;
use crate::check::{BUILTIN_FNS, BUILTIN_TYPES};
use crate::diag::{Diag, MAX_FILES, Span, err};
use crate::{lexer, parser};
use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::path::{Path, PathBuf};

/// Standart modullar: nomi va Raven manbasi.
pub const STD: &[(&str, &str)] = &[
    ("fs", include_str!("../../runtime/std/fs.rv")),
    ("os", include_str!("../../runtime/std/os.rv")),
    ("json", include_str!("../../runtime/std/json.rv")),
    ("http", include_str!("../../runtime/std/http.rv")),
    ("sqlite", include_str!("../../runtime/std/sqlite.rv")),
    ("sql", include_str!("../../runtime/std/sql.rv")),
    ("crypto", include_str!("../../runtime/std/crypto.rv")),
    ("web", include_str!("../../runtime/std/web.rv")),
    ("memo", include_str!("../../runtime/std/memo.rv")),
    ("smtp", include_str!("../../runtime/std/smtp.rv")),
    ("math", include_str!("../../runtime/std/math.rv")),
    ("random", include_str!("../../runtime/std/random.rv")),
    ("regex", include_str!("../../runtime/std/regex.rv")),
    ("bytes", include_str!("../../runtime/std/bytes.rv")),
    ("time", include_str!("../../runtime/std/time.rv")),
    ("csv", include_str!("../../runtime/std/csv.rv")),
];

/// O'rnatilgan tiplarning Raven'da yozilgan metodlari. Har dasturga importsiz qo'shiladi.
pub const CORE: (&str, &str) = ("<std>/core.rv", include_str!("../../runtime/std/core.rv"));
/// Foydalanuvchi moduli bunday prefiks ololmaydi.
pub const CORE_PREFIX: &str = "#.";

/// Standart modullarning C qismi, chiqarish tartibida.
pub const STD_C: &[(&str, &str)] = &[
    ("raven/fs.h", include_str!("../../runtime/std/fs.h")),
    ("raven/os.h", include_str!("../../runtime/std/os.h")),
    ("raven/math.h", include_str!("../../runtime/std/math.h")),
    ("raven/random.h", include_str!("../../runtime/std/random.h")),
    ("raven/regex.h", include_str!("../../runtime/std/regex.h")),
    ("raven/bytes.h", include_str!("../../runtime/std/bytes.h")),
    ("raven/time.h", include_str!("../../runtime/std/time.h")),
    ("raven/json.h", include_str!("../../runtime/std/json.h")),
    ("raven/http.h", include_str!("../../runtime/std/http.h")),
    ("raven/smtp.h", include_str!("../../runtime/std/smtp.h")),
    ("raven/memo.h", include_str!("../../runtime/std/memo.h")),
    ("raven/sqlite.h", include_str!("../../runtime/std/sqlite.h")),
    ("raven/sql.h", include_str!("../../runtime/std/sql.h")),
    ("raven/crypto.h", include_str!("../../runtime/std/crypto.h")),
    ("raven/template.h", include_str!("../../runtime/std/template.h")),
    ("raven/web.h", include_str!("../../runtime/std/web.h")),
    ("raven/socket.h", include_str!("../../runtime/std/socket.h")),
];

pub struct Source {
    pub name: String,
    pub text: String,
}

struct Module {
    /// Nomlar oldiga qo'yiladi: asosiy faylda bo'sh, qolganida `util.`.
    prefix: String,
    /// Shu faylda ko'rinadigan modullar: nom -> modul raqami.
    imports: HashMap<String, usize>,
    names: HashSet<String>,
    decls: Vec<Decl>,
    /// Import yo'llari shu papkadan qidiriladi. Standart modulda yo'q.
    dir: Option<PathBuf>,
}

#[derive(Default)]
struct Loader<'a> {
    sources: Vec<Source>,
    modules: Vec<Module>,
    /// Fayl yo'li yoki `<std>/nom` -> modul raqami.
    seen: HashMap<PathBuf, usize>,
    prefixes: HashSet<String>,
    diags: Vec<Diag>,
    mentions: Vec<(Span, usize)>,
    failed: Vec<(PathBuf, Option<Metadata>)>,
    ide: Option<&'a Overlay>,
    /// Loyiha ildizi: asosiy fayldan yuqoridagi `vendor/` bor eng yaqin papka.
    root: Option<PathBuf>,
}

/// Muharrirda ochiq, hali saqlanmagan fayllar: haqiqiy yo'li va matni.
pub type Overlay = HashMap<PathBuf, String>;

pub struct Loaded {
    pub sources: Vec<Source>,
    /// Xato bo'lsa ham o'qilgan e'lonlar, muharrir uchun.
    pub decls: Vec<Decl>,
    pub diags: Vec<Diag>,
    /// Har faylning importlari: nomi va modul raqami.
    pub imports: Vec<HashMap<String, usize>>,
    /// Modul nomi uchragan joylar.
    pub mentions: Vec<(Span, usize)>,
    /// Import qidirilgan, lekin olinmagan fayllar va ularning o'sha paytdagi holati, `--watch` uchun.
    pub failed: Vec<(PathBuf, Option<Metadata>)>,
}

/// `ide`: tahrirdagi fayl istalgan modul bo'lishi mumkin, uni boshqalar import qilsa ham xato emas.
pub fn load(file: &str, src: String, ide: Option<&Overlay>) -> Loaded {
    let path = Path::new(file);
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut l = Loader { ide, root: project_root(&dir, ide.is_some()), ..Default::default() };
    l.seen.insert(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()), 0);
    l.add(file.to_string(), src, String::new(), Some(dir));
    // Ro'yxat import topilgan sari uzayadi, halqali import ham muammo emas.
    let mut i = 0;
    while i < l.modules.len() {
        l.imports(i);
        i += 1;
    }
    l.add(CORE.0.into(), CORE.1.into(), CORE_PREFIX.into(), None);
    if l.diags.is_empty() || ide.is_some() {
        let all: Vec<(String, HashSet<String>)> =
            l.modules.iter().map(|m| (m.prefix.clone(), m.names.clone())).collect();
        for m in &mut l.modules {
            let mut r = Resolver { all: &all, prefix: &m.prefix, names: &m.names, imports: &m.imports, scopes: vec![], tparams: vec![], diags: vec![], mentions: vec![] };
            for d in &mut m.decls {
                r.decl(d);
            }
            l.diags.append(&mut r.diags);
            l.mentions.append(&mut r.mentions);
        }
    }
    let (decls, imports): (Vec<_>, Vec<_>) = l.modules.into_iter().map(|m| (m.decls, m.imports)).unzip();
    let decls = decls.into_iter().flatten().collect();
    Loaded { sources: l.sources, decls, diags: l.diags, imports, mentions: l.mentions, failed: l.failed }
}

/// `full` bo'lmasa, yo'l xabarlarda qisqa ko'rinishi uchun joriy papkaga nisbatan yoziladi.
fn project_root(dir: &Path, full: bool) -> Option<PathBuf> {
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir }.canonicalize().ok()?;
    let root = dir.ancestors().find(|d| d.join("vendor").is_dir())?;
    let here = std::env::current_dir().ok().filter(|_| !full);
    Some(here.and_then(|h| root.strip_prefix(h).ok()).unwrap_or(root).to_path_buf())
}

fn decl_name(d: &Decl) -> Option<&Name> {
    match d {
        Decl::Struct(s) => Some(&s.name),
        Decl::Enum(e) => Some(&e.name),
        Decl::Const(n, ..) => Some(n),
        Decl::Fn(f) if f.owner.is_none() => Some(&f.name),
        _ => None,
    }
}

impl Loader<'_> {
    fn add(&mut self, name: String, text: String, prefix: String, dir: Option<PathBuf>) -> usize {
        let id = self.sources.len();
        let mut decls = Vec::new();
        match lexer::lex(&text, id as u32) {
            Ok(toks) => {
                let (d, mut ds) = parser::parse(toks);
                decls = d;
                self.diags.append(&mut ds);
            }
            Err(d) => self.diags.push(d),
        }
        for d in &decls {
            if let Decl::Fn(FnDecl { name, ext: Some(Abi::Raven), .. }) = d
                && dir.is_some()
            {
                self.diags.push(err("E0114", name.span, "`extern \"Raven\"` faqat standart kutubxona uchun: `\"C\"` yozing"));
            }
        }
        let names = decls.iter().filter_map(decl_name).map(|n| n.s.clone()).collect();
        self.sources.push(Source { name, text });
        self.modules.push(Module { prefix, imports: HashMap::new(), names, decls, dir });
        id
    }

    fn imports(&mut self, i: usize) {
        let mut decls = std::mem::take(&mut self.modules[i].decls);
        let mut head = true;
        for d in &mut decls {
            if let (Decl::Link { header: Some(h), .. }, Some(dir)) = (&mut *d, &self.modules[i].dir)
                && h.s.starts_with('.')
            {
                // C kompilyatori boshqa papkada ishlaydi.
                match dir.join(&h.s).canonicalize() {
                    Ok(p) => h.s = p.display().to_string(),
                    Err(e) => self.diags.push(err("E0113", h.span, format!("{}: {e}", h.s))),
                }
            }
            let Decl::Import(path, name) = d else {
                head = false;
                continue;
            };
            if !head {
                self.diags.push(err("E0113", path[0].span, "`import` lar fayl boshida turadi"));
            }
            if self.modules[i].imports.contains_key(&name.s) || self.modules[i].names.contains(&name.s) {
                self.diags.push(err("E0203", name.span, format!("`{}` nomi band", name.s)));
                continue;
            }
            match self.find(i, path) {
                Ok(m) => {
                    self.mentions.extend(path.iter().chain([&*name]).map(|n| (n.span, m)));
                    self.modules[i].imports.insert(name.s.clone(), m);
                }
                Err(msg) => self.diags.push(err("E0113", path[0].span, msg)),
            }
        }
        self.modules[i].decls = decls;
    }

    fn find(&mut self, from: usize, path: &[Name]) -> Result<usize, String> {
        let last = path[path.len() - 1].s.clone();
        let dir = self.modules[from].dir.clone();
        let rel: PathBuf = path.iter().map(|n| n.s.as_str()).collect::<PathBuf>().with_extension("rv");
        let local = dir.as_ref().map(|d| d.join(&rel));
        if let ([_], Some((_, text))) = (path, STD.iter().find(|s| s.0 == last)) {
            if let Some(f) = local.filter(|f| f.exists()) {
                self.failed.push((f.clone(), f.metadata().ok()));
                return Err(format!("`{last}` standart modul nomi, `{}` faylini boshqacha nomlang", f.display()));
            }
            let key = PathBuf::from(format!("<std>/{last}.rv"));
            if let Some(&m) = self.seen.get(&key) {
                return Ok(m);
            }
            let m = self.new_module(key.display().to_string(), text.to_string(), &last, None)?;
            self.seen.insert(key, m);
            return Ok(m);
        }
        let local = local.ok_or("standart modul topilmadi")?;
        let mut places = vec![local];
        if let Some(r) = &self.root {
            places.extend([r.join(&rel), r.join("vendor").join(&rel)]);
        }
        // Topilmagan joylar ham kuzatiladi: u yerda fayl paydo bo'lsa, import o'zgaradi.
        let found = places.iter().position(|f| f.canonicalize().is_ok());
        let missed = &places[..found.unwrap_or(places.len())];
        self.failed.extend(missed.iter().map(|f| (f.clone(), None)));
        let Some(file) = found.map(|i| places[i].clone()) else {
            let std: Vec<&str> = STD.iter().map(|s| s.0).collect();
            let more = if places.len() > 1 { ", loyiha ildizi va `vendor/` da ham yo'q" } else { "" };
            return Err(format!("`{}` topilmadi{more} (standart modullar: {})", places[0].display(), std.join(", ")));
        };
        let key = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
        if let Some(&m) = self.seen.get(&key) {
            return if m == 0 && self.ide.is_none() { Err("asosiy faylni import qilib bo'lmaydi".into()) } else { Ok(m) };
        }
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        if let Some(text) = self.ide.and_then(|o| o.get(&key)) {
            let m = self.new_module(file.display().to_string(), text.clone(), &last, Some(dir))?;
            self.seen.insert(key, m);
            return Ok(m);
        }
        let meta = key.metadata().ok();
        let read = std::fs::read(&key).map_err(|e| format!("{}: {e}", file.display()));
        let text = read.and_then(|b| String::from_utf8(b).map_err(|_| format!("{}: fayl UTF-8 emas", file.display())));
        let text = text.inspect_err(|_| self.failed.push((file.clone(), meta)))?;
        let m = self.new_module(file.display().to_string(), text, &last, Some(dir))?;
        self.seen.insert(key, m);
        Ok(m)
    }

    fn new_module(&mut self, name: String, text: String, stem: &str, dir: Option<PathBuf>) -> Result<usize, String> {
        if self.sources.len() >= MAX_FILES {
            return Err("modullar juda ko'p".into());
        }
        // Turli papkadagi bir xil nomli modullar ajralib turadi.
        let mut prefix = format!("{stem}.");
        let mut n = 2;
        while !self.prefixes.insert(prefix.clone()) {
            prefix = format!("{stem}#{n}.");
            n += 1;
        }
        Ok(self.add(name, text, prefix, dir))
    }
}

/// Enum bo'yicha `match`mi? Unda yuqori darajadagi nomlar variant, o'zgaruvchi emas.
/// Tiplar hali noma'lum: o'zgaruvchi faqat oxirgi shoxda turishi mumkin, shundan bilinadi.
fn names_variants<T>(arms: &[(Pat, T)]) -> bool {
    arms.iter().enumerate().any(|(i, (p, _))| match p.kind {
        PatKind::Variant(..) => true,
        PatKind::Name(_) => i + 1 < arms.len(),
        _ => false,
    })
}

struct Resolver<'a> {
    all: &'a [(String, HashSet<String>)],
    prefix: &'a str,
    names: &'a HashSet<String>,
    imports: &'a HashMap<String, usize>,
    scopes: Vec<HashSet<String>>,
    tparams: Vec<String>,
    diags: Vec<Diag>,
    mentions: Vec<(Span, usize)>,
}

impl Resolver<'_> {
    fn decl(&mut self, d: &mut Decl) {
        match d {
            Decl::Struct(s) => {
                self.tparams = s.tparams.iter().map(|t| t.name.s.clone()).collect();
                self.scopes.clear();
                for (_, t, default) in &mut s.fields {
                    self.ty(t);
                    default.iter_mut().for_each(|e| self.expr(e));
                }
                self.own(&mut s.name);
            }
            Decl::Enum(e) => {
                self.tparams = e.tparams.iter().map(|t| t.name.s.clone()).collect();
                e.variants.iter_mut().flat_map(|v| &mut v.1).for_each(|t| self.ty(t));
                self.own(&mut e.name);
            }
            Decl::Const(n, t, _) => {
                self.tparams.clear();
                t.iter_mut().for_each(|t| self.ty(t));
                self.own(n);
            }
            Decl::Fn(f) => {
                f.module = self.prefix.to_string();
                self.tparams = f.tparams.iter().map(|t| t.name.s.clone()).collect();
                let params = f.params.iter().map(|p| p.name.s.clone()).collect();
                f.params.iter_mut().filter_map(|p| p.ty.as_mut()).for_each(|t| self.ty(t));
                f.ret.iter_mut().for_each(|t| self.ty(t));
                self.scopes = vec![params];
                self.block(&mut f.body);
                match &mut f.owner {
                    Some(o) => {
                        if self.names.contains(&o.s) {
                            self.own(o);
                        } else if self.of_main(&o.s) {
                            self.diags.push(err("E0209", o.span, format!("`{}` tipiga metod qo'shib bo'lmaydi", o.s)));
                        }
                    }
                    None => self.own(&mut f.name),
                }
            }
            Decl::Import(..) | Decl::Link { .. } => {}
        }
    }

    fn own(&self, n: &mut Name) {
        n.s.insert_str(0, self.prefix);
    }

    /// `modul.nom` uchun to'liq nom, xato bo'lsa ham bitta xabar bilan qaytadi.
    fn member(&mut self, module: &str, m: usize, name: &str, span: Span) -> String {
        let (prefix, names) = &self.all[m];
        if name.starts_with('_') {
            self.diags.push(err("E0216", span, format!("`{name}` `{module}` modulining ichki nomi")));
        } else if !names.contains(name) {
            let near = crate::hints::nearest(name, &names.iter().map(|n| n.as_str()).collect::<Vec<_>>());
            self.diags.push(err("E0215", span, format!("`{module}` modulida `{name}` yo'q")).hint(span, near));
        }
        format!("{prefix}{name}")
    }

    fn ty(&mut self, t: &mut TypeExpr) {
        match &mut t.kind {
            TypeKind::Fn(ps, r) => {
                ps.iter_mut().for_each(|p| self.ty(p));
                self.ty(r);
            }
            TypeKind::Name(n, args) => {
                args.iter_mut().for_each(|a| self.ty(a));
                if let Some((m, name)) = n.clone().split_once('.') {
                    match self.imports.get(m) {
                        Some(&id) => *n = self.member(m, id, name, t.span),
                        None => self.no_module(m, t.span),
                    }
                } else if self.names.contains(n) && !self.tparams.contains(n) {
                    n.insert_str(0, self.prefix);
                } else if self.of_main(n) && !self.tparams.contains(n) {
                    self.diags.push(err("E0210", t.span, format!("`{n}` tipi topilmadi")));
                }
            }
        }
    }

    /// Asosiy fayl nomlari prefikssiz: modul ularni bilmasdan ishlatib qo'ymasin.
    fn of_main(&self, n: &str) -> bool {
        let builtin = matches!(n, "bool" | "void") || BUILTIN_FNS.contains(&n) || BUILTIN_TYPES.contains(&n);
        !self.prefix.is_empty() && !builtin && self.all[0].1.contains(n)
    }

    fn no_module(&mut self, m: &str, span: Span) {
        self.diags.push(err("E0215", span, format!("`{m}` moduli import qilinmagan")).hint(span, crate::hints::value(m, &[])));
    }

    fn local(&self, n: &str) -> bool {
        self.scopes.iter().any(|s| s.contains(n))
    }

    fn bind(&mut self, n: &Name) {
        self.scopes.last_mut().unwrap().insert(n.s.clone());
    }

    fn block(&mut self, b: &mut [Stmt]) {
        self.scopes.push(HashSet::new());
        b.iter_mut().for_each(|s| self.stmt(s));
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            StmtKind::Let { name, ty, init, .. } => {
                ty.iter_mut().for_each(|t| self.ty(t));
                self.expr(init);
                self.bind(name);
            }
            StmtKind::Assign(a, _, b) => {
                self.expr(a);
                self.expr(b);
            }
            StmtKind::Expr(e) | StmtKind::Spawn(e) => self.expr(e),
            StmtKind::If(c, a, b) => {
                self.expr(c);
                self.block(a);
                self.block(b);
            }
            StmtKind::While(c, b) => {
                self.expr(c);
                self.block(b);
            }
            StmtKind::ForRange { var, from, to, body, .. } => {
                self.expr(from);
                self.expr(to);
                self.scopes.push(HashSet::from([var.s.clone()]));
                self.block(body);
                self.scopes.pop();
            }
            StmtKind::ForIn { first, second, iter, body } => {
                self.expr(iter);
                self.scopes.push([&*first].into_iter().chain(second.as_ref()).map(|n| n.s.clone()).collect());
                self.block(body);
                self.scopes.pop();
            }
            StmtKind::Match(e, arms) => {
                self.expr(e);
                let of_enum = names_variants(arms);
                for (p, b) in arms {
                    self.scopes.push(HashSet::new());
                    self.arm(p, of_enum);
                    self.block(b);
                    self.scopes.pop();
                }
            }
            StmtKind::Return(e) => e.iter_mut().for_each(|e| self.expr(e)),
            StmtKind::Block(b) => self.block(b),
            StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn arm(&mut self, p: &Pat, of_enum: bool) {
        if !(of_enum && matches!(p.kind, PatKind::Name(_))) {
            self.pat(p);
        }
    }

    fn pat(&mut self, p: &Pat) {
        match &p.kind {
            PatKind::Name(s) => {
                self.scopes.last_mut().unwrap().insert(s.clone());
            }
            PatKind::Variant(_, ps) => ps.iter().for_each(|p| self.pat(p)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            ExprKind::Name(n) => {
                if self.names.contains(n) && !self.local(n) && !self.tparams.contains(n) {
                    n.insert_str(0, self.prefix);
                } else if self.imports.contains_key(n) && !self.local(n) {
                    let msg = format!("`{n}` modul, undan keyin `.nom` yozing");
                    self.diags.push(err("E0215", e.span, msg));
                } else if self.of_main(n) && !self.local(n) {
                    self.diags.push(err("E0212", e.span, format!("`{n}` topilmadi")));
                }
            }
            ExprKind::Field(b, f) => {
                if let ExprKind::Name(m) = &b.kind
                    && !self.local(m)
                    && let Some(&id) = self.imports.get(m)
                {
                    self.mentions.push((b.span, id));
                    let full = self.member(&m.clone(), id, &f.s, f.span);
                    e.kind = ExprKind::Name(full);
                } else {
                    self.expr(b);
                }
            }
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) => {}
            ExprKind::Str(ps) => {
                for p in ps {
                    if let StrPart::Expr(e) = p {
                        self.expr(e);
                    }
                }
            }
            ExprKind::List(es) => es.iter_mut().for_each(|e| self.expr(e)),
            ExprKind::Map(kv) => kv.iter_mut().for_each(|(k, v)| {
                self.expr(k);
                self.expr(v);
            }),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Call(f, args) => {
                self.expr(f);
                args.iter_mut().for_each(|a| self.expr(&mut a.expr));
            }
            ExprKind::Try(a) | ExprKind::Unary(_, a) => self.expr(a),
            ExprKind::Closure(c) => {
                c.params.iter_mut().filter_map(|p| p.ty.as_mut()).for_each(|t| self.ty(t));
                c.ret.iter_mut().for_each(|t| self.ty(t));
                self.scopes.push(c.params.iter().map(|p| p.name.s.clone()).collect());
                self.block(&mut c.body);
                self.scopes.pop();
            }
            ExprKind::If(c, a, b) => {
                self.expr(c);
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Match(v, arms) => {
                self.expr(v);
                let of_enum = names_variants(arms);
                for (p, b) in arms {
                    self.scopes.push(HashSet::new());
                    self.arm(p, of_enum);
                    self.expr(b);
                    self.scopes.pop();
                }
            }
        }
    }
}
