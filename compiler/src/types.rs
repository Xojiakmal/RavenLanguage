//! Tiplar va dasturdagi e'lonlar haqida ma'lumot.

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    Void,
    /// Hech qachon qaytmaydi: `panic`.
    Never,
    List(Box<Type>),
    Map(Box<Type>, Box<Type>),
    /// Oqimlar orasidagi navbat, umumiy havola.
    Chan(Box<Type>),
    /// C ko'rsatkichi.
    Ptr,
    Struct(usize, Vec<Type>),
    Enum(usize, Vec<Type>),
    Fn(Vec<Type>, Box<Type>),
    /// Generik parametr.
    Param(usize),
    /// Hali aniqlanmagan tip.
    Var(usize),
    /// Xato haqida allaqachon aytilgan: takroriy xabar bermaslik uchun.
    Err,
}

pub const OPTION: usize = 0;
pub const RESULT: usize = 1;
pub const ERROR: usize = 0;
/// `Error.code`: berilmasa 0, 0 bo'lsa `print` va JSON'da ko'rinmaydi.
pub const ERROR_CODE: usize = 1;

pub fn option(t: Type) -> Type {
    Type::Enum(OPTION, vec![t])
}

pub fn result(t: Type) -> Type {
    Type::Enum(RESULT, vec![t])
}

pub fn list(t: Type) -> Type {
    Type::List(Box::new(t))
}

impl Type {
    /// Ichki tiplarga `f` ni qo'llab, yangi tip quradi.
    pub fn map(&self, f: &mut impl FnMut(&Type) -> Type) -> Type {
        match self {
            Type::List(t) => list(f(t)),
            Type::Chan(t) => Type::Chan(Box::new(f(t))),
            Type::Map(k, v) => Type::Map(Box::new(f(k)), Box::new(f(v))),
            Type::Struct(i, a) => Type::Struct(*i, a.iter().map(f).collect()),
            Type::Enum(i, a) => Type::Enum(*i, a.iter().map(f).collect()),
            Type::Fn(p, r) => Type::Fn(p.iter().map(&mut *f).collect(), Box::new(f(r))),
            t => t.clone(),
        }
    }

    pub fn subst(&self, args: &[Type]) -> Type {
        match self {
            Type::Param(i) => args.get(*i).cloned().unwrap_or(Type::Err),
            t => t.map(&mut |t| t.subst(args)),
        }
    }

    pub fn any(&self, f: &impl Fn(&Type) -> bool) -> bool {
        f(self)
            || match self {
                Type::List(t) | Type::Chan(t) => t.any(f),
                Type::Map(k, v) => k.any(f) || v.any(f),
                Type::Struct(_, a) | Type::Enum(_, a) => a.iter().any(|t| t.any(f)),
                Type::Fn(p, r) => p.iter().any(|t| t.any(f)) || r.any(f),
                _ => false,
            }
    }

    /// Ichidagi aniqlanmagan tiplar.
    pub fn vars(&self) -> Vec<usize> {
        match self {
            Type::Var(v) => vec![*v],
            Type::List(t) | Type::Chan(t) => t.vars(),
            Type::Map(k, v) => [k.vars(), v.vars()].concat(),
            Type::Struct(_, a) | Type::Enum(_, a) => a.iter().flat_map(Type::vars).collect(),
            Type::Fn(p, r) => p.iter().chain([&**r]).flat_map(Type::vars).collect(),
            _ => vec![],
        }
    }

    /// Tip ifodasidagi tugunlar soni. `MAX_SIZE` dan kattasi cheksiz o'sish deb olinadi.
    pub fn size(&self) -> usize {
        1 + match self {
            Type::List(t) | Type::Chan(t) => t.size(),
            Type::Map(k, v) => k.size() + v.size(),
            Type::Struct(_, a) | Type::Enum(_, a) => a.iter().map(Type::size).sum(),
            Type::Fn(p, r) => p.iter().map(Type::size).sum::<usize>() + r.size(),
            _ => 0,
        }
    }
}

pub const MAX_SIZE: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bound {
    None,
    Eq,
    Ord,
    Hash,
    Json,
}

#[derive(Clone, Debug)]
pub struct TParamInfo {
    pub name: String,
    pub bound: Bound,
}

#[derive(Clone, Debug)]
pub struct StructInfo {
    pub name: String,
    pub tparams: Vec<TParamInfo>,
    pub fields: Vec<(String, Type)>,
    pub file: u32,
    /// C'dagi tipi, `extern "C"` da e'lon qilingan bo'lsa.
    pub cname: Option<String>,
}

#[derive(Clone, Debug)]
pub struct EnumInfo {
    pub name: String,
    pub tparams: Vec<TParamInfo>,
    pub variants: Vec<(String, Vec<Type>)>,
}

#[derive(Default)]
pub struct Defs {
    pub structs: Vec<StructInfo>,
    pub enums: Vec<EnumInfo>,
}

impl Defs {
    /// `Error`, `Option` va `Result` oldindan bor.
    pub fn new() -> Self {
        let tp = || vec![TParamInfo { name: "T".into(), bound: Bound::None }];
        let error = Type::Struct(ERROR, vec![]);
        Defs {
            structs: vec![StructInfo {
                name: "Error".into(),
                tparams: vec![],
                fields: vec![("message".into(), Type::Str), ("code".into(), Type::Int)],
                file: 0,
                cname: None,
            }],
            enums: vec![
                EnumInfo {
                    name: "Option".into(),
                    tparams: tp(),
                    variants: vec![("some".into(), vec![Type::Param(0)]), ("none".into(), vec![])],
                },
                EnumInfo {
                    name: "Result".into(),
                    tparams: tp(),
                    variants: vec![("ok".into(), vec![Type::Param(0)]), ("err".into(), vec![error])],
                },
            ],
        }
    }

    /// Variant maydonlari. `Result[void]` ning `ok` varianti bo'sh.
    pub fn payload(&self, id: usize, args: &[Type], variant: usize) -> Vec<Type> {
        let tys = self.enums[id].variants[variant].1.iter();
        tys.map(|t| t.subst(args)).filter(|t| *t != Type::Void).collect()
    }

    pub fn show(&self, t: &Type, tparams: &[TParamInfo]) -> String {
        let args = |name: &str, a: &[Type]| {
            if a.is_empty() {
                return name.to_string();
            }
            let a: Vec<_> = a.iter().map(|t| self.show(t, tparams)).collect();
            format!("{name}[{}]", a.join(", "))
        };
        match t {
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "str".into(),
            Type::Void | Type::Never => "void".into(),
            Type::List(t) => args("List", std::slice::from_ref(t)),
            Type::Chan(t) => args("Channel", std::slice::from_ref(t)),
            Type::Ptr => "Ptr".into(),
            Type::Map(k, v) => args("Map", &[(**k).clone(), (**v).clone()]),
            Type::Struct(i, a) => args(&self.structs[*i].name, a),
            Type::Enum(i, a) => args(&self.enums[*i].name, a),
            Type::Fn(p, r) => {
                let p: Vec<_> = p.iter().map(|t| self.show(t, tparams)).collect();
                format!("fn({}) -> {}", p.join(", "), self.show(r, tparams))
            }
            Type::Param(i) => tparams.get(*i).map_or("?".into(), |p| p.name.clone()),
            Type::Var(_) | Type::Err => "?".into(),
        }
    }
}
