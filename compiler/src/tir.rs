//! Tipli daraxt (IR): nomlar hal qilingan, har ifodaning tipi ma'lum.
//! Generik funksiya bir marta saqlanadi, nusxalar C chiqarishda yaratiladi.

pub use crate::ast::{Abi, BinOp, UnOp};
use crate::types::{Defs, Type};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct TExpr {
    pub kind: TKind,
    pub ty: Type,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum TKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Interp(Vec<TExpr>),
    Local(usize),
    FnRef(usize, Vec<Type>),
    /// `Program::fns` dagi tana va ushlangan o'zgaruvchilar (`Local`). Tip parametrlari o'rab turgan funksiyaniki.
    Closure(usize, Vec<TExpr>),
    List(Vec<TExpr>),
    Map(Vec<(TExpr, TExpr)>),
    /// Yozilish tartibida: maydon raqami va qiymat.
    Struct(Vec<(usize, TExpr)>),
    Variant(usize, Vec<TExpr>),
    Field(Box<TExpr>, usize),
    Len(Box<TExpr>),
    Index(Box<TExpr>, Box<TExpr>),
    Unary(UnOp, Box<TExpr>),
    Binary(BinOp, Box<TExpr>, Box<TExpr>),
    Call(usize, Vec<Type>, Vec<TExpr>),
    CallPtr(Box<TExpr>, Vec<TExpr>),
    /// O'rnatilgan funksiya yoki metod. Metodda birinchi argument qabul qiluvchi.
    Builtin(&'static str, Vec<TExpr>),
    /// `&joy`: faqat argument sifatida.
    Ref(Box<TExpr>),
    Try(Box<TExpr>),
    If(Box<TExpr>, Box<TExpr>, Box<TExpr>),
    Match(Box<TExpr>, Vec<(TPat, TExpr)>),
    /// Xatodan keyingi o'rinbosar, C chiqarishga yetib bormaydi.
    Bad,
}

#[derive(Clone, Debug)]
pub enum TPat {
    Wild,
    Bind(usize),
    Int(i64),
    Bool(bool),
    Str(String),
    Variant(usize, Vec<TPat>),
}

#[derive(Clone, Debug)]
pub struct TStmt {
    pub kind: TStmtKind,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub enum TStmtKind {
    Let(Option<usize>, TExpr),
    Assign(TExpr, Option<BinOp>, TExpr),
    Expr(TExpr),
    If(TExpr, Vec<TStmt>, Vec<TStmt>),
    While(TExpr, Vec<TStmt>),
    ForRange(usize, TExpr, TExpr, bool, Vec<TStmt>),
    ForIn(usize, Option<usize>, TExpr, Vec<TStmt>),
    Match(TExpr, Vec<(TPat, Vec<TStmt>)>),
    Return(Option<TExpr>),
    /// Yangi oqim: ichida `TKind::Call`.
    Spawn(TExpr),
    Break,
    Continue,
    Block(Vec<TStmt>),
}

/// Buyruqlarda shu lokal o'zgaruvchi uchraydimi.
pub fn mentions(b: &[TStmt], l: usize) -> bool {
    use TStmtKind::*;
    let e = |e: &TExpr| e.any(&|e| matches!(e.kind, TKind::Local(i) if i == l));
    b.iter().any(|s| match &s.kind {
        Let(_, x) | Expr(x) | Return(Some(x)) | Spawn(x) => e(x),
        Assign(x, _, y) => e(x) || e(y),
        If(c, a, b) => e(c) || mentions(a, l) || mentions(b, l),
        While(x, b) | ForIn(_, _, x, b) => e(x) || mentions(b, l),
        ForRange(_, x, y, _, b) => e(x) || e(y) || mentions(b, l),
        Match(x, arms) => e(x) || arms.iter().any(|a| mentions(&a.1, l)),
        Block(b) => mentions(b, l),
        Return(None) | Break | Continue => false,
    })
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    pub mutable: bool,
    pub inout: bool,
}

pub struct TFn {
    pub name: String,
    pub params: usize,
    pub ret: Type,
    /// Avval parametrlar.
    pub locals: Vec<Local>,
    pub body: Vec<TStmt>,
    /// Tip o'zgaruvchilarining yechimlari.
    pub vars: Vec<Option<Type>>,
    pub ext: Option<Abi>,
    /// `extern` funksiya uchun `Program::links` dagi o'rni.
    pub link: usize,
    /// `extern "C"`: parametrlarning yozilgan C tiplari.
    pub ctys: Vec<Option<String>>,
    /// C konstantasi.
    pub value: bool,
    /// Closure tanasi: ushlangan qiymatlar turadigan lokallar.
    pub captures: Option<Vec<usize>>,
}

/// `extern` blokining sarlavhasi va kutubxonalari.
pub struct Link {
    pub abi: Abi,
    pub header: Option<String>,
    pub libs: Vec<String>,
}

pub struct Program {
    pub defs: Defs,
    /// Maydonning boshlang'ich qiymatini beradigan parametrsiz funksiya: (struct, maydon) -> `fns` dagi o'rni.
    pub defaults: HashMap<(usize, usize), usize>,
    /// `core.rv` funksiyalari `fns` ning shu qismida.
    pub core: std::ops::Range<usize>,
    pub fns: Vec<TFn>,
    /// Faqat testli faylda bo'lmasligi mumkin.
    pub main: Option<usize>,
    /// Asosiy fayldagi testlar: `fns` dagi o'rni va nomi.
    pub tests: Vec<(usize, String)>,
    pub links: Vec<Link>,
    pub json: Option<usize>,
    /// Fayl nomlari, `Span::file` tartibida.
    pub files: Vec<String>,
}

impl TExpr {
    pub fn kids(&self) -> Vec<&TExpr> {
        use TKind::*;
        match &self.kind {
            Int(_) | Float(_) | Bool(_) | Str(_) | Local(_) | FnRef(..) | Bad => vec![],
            Interp(v) | List(v) | Variant(_, v) | Call(_, _, v) | Builtin(_, v) | Closure(_, v) => v.iter().collect(),
            Map(v) => v.iter().flat_map(|(k, v)| [k, v]).collect(),
            Struct(v) => v.iter().map(|(_, e)| e).collect(),
            Field(e, _) | Len(e) | Unary(_, e) | Ref(e) | Try(e) => vec![e],
            Index(a, b) | Binary(_, a, b) => vec![a, b],
            CallPtr(f, a) => std::iter::once(&**f).chain(a).collect(),
            If(a, b, c) => vec![a, b, c],
            Match(e, arms) => std::iter::once(&**e).chain(arms.iter().map(|(_, e)| e)).collect(),
        }
    }

    pub fn any(&self, f: &impl Fn(&TExpr) -> bool) -> bool {
        f(self) || self.kids().into_iter().any(|e| e.any(f))
    }

    /// `a.b[i].c` ko'rinishidagi joyning asosiy o'zgaruvchisi.
    pub fn root(&self) -> Option<usize> {
        match &self.kind {
            TKind::Local(i) => Some(*i),
            TKind::Field(e, _) | TKind::Index(e, _) => e.root(),
            _ => None,
        }
    }
}
