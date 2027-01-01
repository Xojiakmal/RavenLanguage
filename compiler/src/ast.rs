//! Sintaktik daraxt: tiplar hali tekshirilmagan.

use crate::diag::Span;

#[derive(Clone, Debug)]
pub struct Name {
    pub s: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Name(String, Vec<TypeExpr>),
    Fn(Vec<TypeExpr>, Box<TypeExpr>),
}

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TParam {
    pub name: Name,
    pub bound: Option<Name>,
}

#[derive(Debug)]
pub struct StructDecl {
    pub name: Name,
    pub tparams: Vec<TParam>,
    /// Nomi, tipi va boshlang'ich qiymati.
    pub fields: Vec<(Name, TypeExpr, Option<Expr>)>,
    /// `extern "C"` ichidagi struct: C'dagi tipi.
    pub cname: Option<Name>,
}

#[derive(Debug)]
pub struct EnumDecl {
    pub name: Name,
    pub tparams: Vec<TParam>,
    pub variants: Vec<(Name, Vec<TypeExpr>)>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    /// `self` uchun va nomsiz funksiyada tipi kutilayotgan joydan olinsa `None`.
    pub ty: Option<TypeExpr>,
    pub inout: bool,
    /// `extern "C"` da yozilgan C tipi: `n: int "short"`.
    pub cty: Option<Name>,
}

#[derive(Debug)]
pub struct FnDecl {
    pub name: Name,
    /// Modulining prefiksi (`nom.`), asosiy faylda bo'sh.
    pub module: String,
    pub owner: Option<Name>,
    /// Avval egasining, keyin metodning o'z parametrlari.
    pub tparams: Vec<TParam>,
    pub owner_tparams: usize,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Vec<Stmt>,
    /// C'da yozilgan funksiya, tanasi yo'q.
    pub ext: Option<Abi>,
    /// `test "nom" { ... }`: nomi `test nom`, kod uni chaqira olmaydi.
    pub test: bool,
    /// `extern "C"` dagi `let NOM: tip`: chaqirilmaydi, nomi yozilgan joyda o'qiladi.
    pub value: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Abi {
    C,
    /// Raven qiymatlari o'zgarishsiz uzatiladi. Faqat standart kutubxona uchun.
    Raven,
}

#[derive(Debug)]
pub enum Decl {
    Struct(StructDecl),
    Enum(EnumDecl),
    Fn(FnDecl),
    Const(Name, Option<TypeExpr>, Expr),
    /// `import a/b as c`: yo'l bo'laklari va moduldagi nomi.
    Import(Vec<Name>, Name),
    /// `extern` bloki uchun sarlavha va kutubxonalar.
    Link { header: Option<Name>, libs: Vec<Name> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Debug)]
pub enum StrPart {
    Lit(String),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Name>,
    pub amp: bool,
    pub expr: Expr,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(Vec<StrPart>),
    Name(String),
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Field(Box<Expr>, Name),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Arg>),
    Try(Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Match(Box<Expr>, Vec<(Pat, Expr)>),
    Closure(Box<Closure>),
}

/// `fn(a: int) -> int { ... }` yoki `fn(a) => a + 1`: nomsiz funksiya.
#[derive(Clone, Debug)]
pub struct Closure {
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Vec<Stmt>,
    /// `=>` bilan yozilgan: tanasi bitta `return ifoda`.
    pub arrow: bool,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatKind {
    Wild,
    Int(i64),
    Bool(bool),
    Str(String),
    /// Yakka nom: variant yoki bog'lash.
    Name(String),
    Variant(String, Vec<Pat>),
}

#[derive(Clone, Debug)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let { name: Name, mutable: bool, ty: Option<TypeExpr>, init: Expr },
    Assign(Expr, Option<BinOp>, Expr),
    Expr(Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    ForRange { var: Name, from: Expr, to: Expr, inclusive: bool, body: Vec<Stmt> },
    ForIn { first: Name, second: Option<Name>, iter: Expr, body: Vec<Stmt> },
    Match(Expr, Vec<(Pat, Vec<Stmt>)>),
    Return(Option<Expr>),
    Spawn(Expr),
    Break,
    Continue,
    Block(Vec<Stmt>),
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}
