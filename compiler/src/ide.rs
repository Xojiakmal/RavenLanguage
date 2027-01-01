//! Muharrir uchun yozuvlar: qaysi nom nimani bildiradi va kursor turgan joyga nimalar mos keladi.
//! `check` ning ichki moduli, dastur kompilyatsiyasiga ta'sir qilmaydi.

use super::*;
use std::collections::HashSet;

/// Kursor turgan nom shu so'zga almashtirilib tekshiriladi.
pub const CURSOR: &str = "_raven_cursor";

/// Asosiy fayldagi nom.
pub struct Use {
    pub span: Span,
    pub text: String,
    /// E'lon qilingan joyi.
    pub def: Option<Span>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Method,
    Function,
    Field,
    Variable,
    Struct,
    Enum,
    Variant,
    Const,
}

pub struct Item {
    pub label: String,
    pub kind: Kind,
    pub detail: String,
}

/// Kursor turgan joy turi: `.` dan keyin faqat a'zolar, boshqa joyda kalit so'zlar ham mos.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Member,
    Type,
    Pattern,
    Expr,
}

pub type Pending = (Span, String, Type, Option<Span>);

#[derive(Default)]
pub struct Ide {
    pub uses: Vec<Use>,
    pub items: Vec<Item>,
    pub place: Option<Place>,
    /// Tipi funksiya oxirida aniq bo'ladigan nomlar.
    pending: Vec<Pending>,
    /// `Task`, `Task.title`, `http.listen`, `http.Request.json` -> e'lon joyi.
    defs: HashMap<String, Span>,
    pub main: bool,
}

const BUILTINS: &[(&str, &str)] = &[
    ("print", "fn print(...)"),
    ("eprint", "fn eprint(...)"),
    ("input", "fn input() -> Option[str]"),
    ("args", "fn args() -> List[str]"),
    ("panic", "fn panic(xabar: str)"),
    ("assert", "fn assert(shart: bool, xabar: str = \"\")"),
    ("abs", "fn abs(x: int | float) -> int | float"),
    ("min", "fn min(a, b: int | float) -> int | float"),
    ("max", "fn max(a, b: int | float) -> int | float"),
    ("sqrt", "fn sqrt(x: float) -> float"),
    ("pow", "fn pow(asos: float, daraja: float) -> float"),
    ("floor", "fn floor(x: float) -> float"),
    ("ceil", "fn ceil(x: float) -> float"),
    ("sin", "fn sin(x: float) -> float"),
    ("cos", "fn cos(x: float) -> float"),
    ("wrap_add", "fn wrap_add(a: int, b: int) -> int"),
    ("wrap_mul", "fn wrap_mul(a: int, b: int) -> int"),
    ("int", "fn int(x: float) -> int"),
    ("float", "fn float(x: int) -> float"),
    ("str", "fn str(x) -> str"),
    ("some", "fn some(x: T) -> Option[T]"),
    ("none", "none: Option[T]"),
    ("ok", "fn ok(x: T) -> Result[T]"),
    ("err", "fn err(xabar: str) -> Result[T]"),
    ("channel", "fn channel(hajm: int) -> Channel[T]"),
];

const TYPES: &[&str] = &["int", "float", "bool", "str", "void", "List", "Map", "Option", "Result", "Error", "Channel", "Ptr"];

pub const METHODS: &[&str] = &[
    "upper", "lower", "trim", "split", "contains", "starts_with", "ends_with", "replace", "repeat", "find", "slice",
    "chars", "byte", "to_int", "to_float", "is_null", "send", "recv", "try_recv", "close", "get", "push", "pop",
    "insert", "remove", "swap", "clear", "reverse", "index_of", "sort", "sorted", "sort_by", "join", "get_or", "has", "add",
    "keys", "values", "is_some", "is_none", "is_ok", "is_err", "or_else", "unwrap",
];

/// Xato bo'lsa ham bor narsani qaytaradi. Dastur faqat xatosiz va `main` bilan bo'ladi.
pub fn inspect(decls: &[Decl]) -> (Option<Program>, Vec<Diag>, Ide) {
    let mut ide = Ide::default();
    for d in decls {
        match d {
            Decl::Struct(s) => {
                ide.defs.insert(s.name.s.clone(), s.name.span);
                ide.defs.extend(s.fields.iter().map(|(n, ..)| (format!("{}.{}", s.name.s, n.s), n.span)));
            }
            Decl::Enum(e) => {
                ide.defs.insert(e.name.s.clone(), e.name.span);
                ide.defs.extend(e.variants.iter().map(|(n, _)| (format!("{}.{}", e.name.s, n.s), n.span)));
            }
            Decl::Fn(f) => {
                let name = f.owner.as_ref().map_or(f.name.s.clone(), |o| format!("{}.{}", o.s, f.name.s));
                ide.main |= name == "main";
                ide.defs.insert(name, f.name.span);
            }
            Decl::Const(n, ..) => drop(ide.defs.insert(n.s.clone(), n.span)),
            _ => {}
        }
    }
    let (p, ds, ide) = run(decls, Some(ide));
    (p, ds, ide.unwrap_or_default())
}

/// Boshqa modulning `_nom` lari ko'rsatilmaydi.
fn hidden(name: &str, at: Option<Span>) -> bool {
    name.starts_with('_') && at.is_some_and(|s| s.file != 0)
}

impl Checker {
    fn def(&self, key: &str) -> Option<Span> {
        self.ide.as_ref()?.defs.get(key).copied()
    }

    fn put(&mut self, span: Span, text: impl FnOnce(&Self) -> String, def: Option<Span>) {
        if span.file != 0 || self.ide.is_none() {
            return;
        }
        let text = text(self);
        if let Some(ide) = &mut self.ide {
            ide.uses.push(Use { span, text, def });
        }
    }

    /// `text` dan keyin tip yoziladi, u funksiya oxirida aniqlanadi.
    pub(super) fn see_value(&mut self, span: Span, text: impl FnOnce() -> String, ty: &Type, def: Option<Span>) {
        if span.file == 0
            && let Some(ide) = &mut self.ide
        {
            ide.pending.push((span, text(), ty.clone(), def));
        }
    }

    pub(super) fn see_local(&mut self, span: Span, id: usize) {
        let l = &self.f.locals[id];
        let (word, name, ty) = (if l.mutable && !l.inout { "var " } else { "" }, l.name.clone(), l.ty.clone());
        let def = self.f.spans.get(id).copied();
        self.see_value(span, || format!("{word}{name}: "), &ty, def);
    }

    pub(super) fn see_const(&mut self, span: Span, name: &str, ty: &Type) {
        let def = self.def(name);
        self.see_value(span, || format!("let {name}: "), ty, def);
    }

    /// Closure tanasi tugaguncha tashqi funksiyaning yozuvlari chetda turadi: tiplari boshqa.
    pub(super) fn swap_pending(&mut self, other: &mut Vec<Pending>) {
        if let Some(ide) = &mut self.ide {
            std::mem::swap(&mut ide.pending, other);
        }
    }

    pub(super) fn settle(&mut self) {
        let Some(ide) = &mut self.ide else { return };
        for (span, text, ty, def) in std::mem::take(&mut ide.pending) {
            self.put(span, |c| text + &c.show(&ty), def);
        }
    }

    fn sig_key(&self, id: usize) -> String {
        let s = &self.sigs[id];
        match (s.method, s.params.first()) {
            (true, Some((_, Type::Struct(i, _), _))) => format!("{}.{}", self.defs.structs[*i].name, s.name),
            (true, Some((_, Type::Enum(i, _), _))) => format!("{}.{}", self.defs.enums[*i].name, s.name),
            (true, Some((_, Type::List(_), _))) => format!("List.{}", s.name),
            (true, Some((_, Type::Str, _))) => format!("str.{}", s.name),
            _ => s.name.clone(),
        }
    }

    fn tparams_text(&self, ps: &[TParamInfo]) -> String {
        let one = |p: &TParamInfo| match p.bound {
            Bound::None => p.name.clone(),
            b => format!("{}: {b:?}", p.name),
        };
        if ps.is_empty() { String::new() } else { format!("[{}]", ps.iter().map(one).collect::<Vec<_>>().join(", ")) }
    }

    fn sig_text(&self, id: usize) -> String {
        let s = &self.sigs[id];
        let ps: Vec<String> = s
            .params
            .iter()
            .enumerate()
            .map(|(i, (n, t, inout))| {
                let amp = if *inout { "inout " } else { "" };
                if s.method && i == 0 { format!("{amp}self") } else { format!("{amp}{n}: {}", self.defs.show(t, &s.tparams)) }
            })
            .collect();
        let ret = if s.ret == Type::Void { String::new() } else { format!(" -> {}", self.defs.show(&s.ret, &s.tparams)) };
        if s.value {
            return format!("let {}: {}", self.sig_key(id), self.defs.show(&s.ret, &s.tparams));
        }
        format!("fn {}{}({}){ret}", self.sig_key(id), self.tparams_text(&s.tparams), ps.join(", "))
    }

    pub(super) fn see_fn(&mut self, span: Span, id: usize) {
        if self.ide.is_some() {
            let def = self.def(&self.sig_key(id));
            self.put(span, |c| c.sig_text(id), def);
        }
    }

    fn variant_text(&self, id: usize, i: usize) -> String {
        let e = &self.defs.enums[id];
        let (n, tys) = &e.variants[i];
        let tys: Vec<String> = tys.iter().map(|t| self.defs.show(t, &e.tparams)).collect();
        let args = if tys.is_empty() { String::new() } else { format!("({})", tys.join(", ")) };
        format!("{}.{n}{args}", e.name)
    }

    pub(super) fn see_variant(&mut self, span: Span, id: usize, i: usize) {
        if self.ide.is_some() {
            let e = &self.defs.enums[id];
            let def = self.def(&format!("{}.{}", e.name, e.variants[i].0));
            self.put(span, |c| c.variant_text(id, i), def);
        }
    }

    pub(super) fn see_field(&mut self, span: Span, id: usize, k: usize, ty: &Type) {
        if self.ide.is_some() {
            let s = &self.defs.structs[id];
            let name = s.fields[k].0.clone();
            let def = self.def(&format!("{}.{name}", s.name));
            self.see_value(span, || format!("{name}: "), ty, def);
        }
    }

    pub(super) fn see_head(&mut self, span: Span, h: Head) {
        if self.ide.is_none() {
            return;
        }
        let name = match h {
            Head::Struct(i) => &self.defs.structs[i].name,
            Head::Enum(i) => &self.defs.enums[i].name,
            Head::List | Head::Str => return,
        };
        let def = self.def(name);
        let text = |c: &Self| {
            let (word, name, tps, rows): (_, _, _, Vec<String>) = match h {
                Head::Struct(i) => {
                    let s = &c.defs.structs[i];
                    let rows = s.fields.iter().filter(|f| !hidden(&f.0, def));
                    let rows = rows.map(|f| format!("    {}: {}\n", f.0, c.defs.show(&f.1, &s.tparams))).collect();
                    ("struct", &s.name, &s.tparams, rows)
                }
                Head::Enum(i) => {
                    let e = &c.defs.enums[i];
                    let cut = e.name.len() + 1;
                    let rows = (0..e.variants.len()).map(|k| format!("    {}\n", &c.variant_text(i, k)[cut..])).collect();
                    ("enum", &e.name, &e.tparams, rows)
                }
                Head::List | Head::Str => unreachable!(),
            };
            let tps = c.tparams_text(tps);
            if rows.is_empty() { format!("{word} {name}{tps}") } else { format!("{word} {name}{tps} {{\n{}}}", rows.concat()) }
        };
        self.put(span, text, def);
    }

    pub(super) fn see_builtin(&mut self, span: Span, name: &str) {
        if let Some(b) = BUILTINS.iter().find(|b| b.0 == name) {
            self.put(span, |_| b.1.to_string(), None);
        }
    }

    fn method_text(&self, ty: &Type, name: &str, s: &BSig) -> String {
        let ps: Vec<String> = s.params.iter().map(|t| self.show(t)).collect();
        let ret = if s.ret == Type::Void { String::new() } else { format!(" -> {}", self.show(&s.ret)) };
        format!("fn {}.{name}({}){ret}", self.show(ty), ps.join(", "))
    }

    pub(super) fn see_method(&mut self, span: Span, ty: &Type, name: &str, s: &BSig) {
        self.put(span, |c| c.method_text(ty, name, s), None);
    }

    /// Butun fayldagi e'lonlarning o'z nomlari.
    pub(super) fn see_decls(&mut self, decls: &[Decl]) {
        if self.ide.is_none() {
            return;
        }
        let mut id = 0;
        for d in decls {
            match d {
                Decl::Struct(StructDecl { name, .. }) | Decl::Enum(EnumDecl { name, .. }) => {
                    if let Some(&h) = self.types.get(&name.s) {
                        self.see_head(name.span, h);
                    }
                }
                Decl::Fn(f) => {
                    if id < self.sigs.len() {
                        self.see_fn(f.name.span, id);
                    }
                    if let Some(o) = &f.owner
                        && let Some(&h) = self.types.get(&o.s)
                    {
                        self.see_head(o.span, h);
                    }
                    id += 1;
                }
                Decl::Const(n, ..) => {
                    if let Some((_, t)) = self.consts.get(&n.s) {
                        let t = t.clone();
                        self.see_value(n.span, || format!("let {}: ", n.s), &t, Some(n.span));
                    }
                }
                _ => {}
            }
        }
        self.settle();
    }

    // ---- Tugallash ----

    fn offer(&mut self, place: Place, items: Vec<(String, Kind, String)>) {
        if let Some(ide) = &mut self.ide {
            ide.place = Some(place);
            ide.items.extend(items.into_iter().map(|(label, kind, detail)| Item { label, kind, detail }));
        }
    }

    fn at_cursor(&self, n: &str) -> bool {
        n == CURSOR && self.ide.is_some()
    }

    fn type_items(&self) -> Vec<(String, Kind, String)> {
        let mut out: Vec<_> = self
            .types
            .iter()
            .filter(|(n, _)| !n.contains('.') && !TYPES.contains(&n.as_str()))
            .map(|(n, h)| match h {
                Head::Struct(_) => (n.clone(), Kind::Struct, "struct".to_string()),
                _ => (n.clone(), Kind::Enum, "enum".to_string()),
            })
            .collect();
        out.extend(TYPES.iter().map(|n| (n.to_string(), Kind::Struct, String::new())));
        out.extend(self.f.tparams.iter().map(|p| (p.name.clone(), Kind::Struct, "tip parametri".to_string())));
        out
    }

    pub(super) fn complete_type(&mut self, n: &str) {
        if self.at_cursor(n) {
            self.offer(Place::Type, self.type_items());
        }
    }

    pub(super) fn complete_name(&mut self, n: &str) {
        if !self.at_cursor(n) {
            return;
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut f = Some(&self.f);
        while let Some(st) = f {
            for (n, &id) in st.scopes.iter().rev().flatten() {
                if n != CURSOR && seen.insert(n.clone()) {
                    let ty = self.defs.show(&st.zonk(&st.locals[id].ty), &st.tparams);
                    out.push((n.clone(), Kind::Variable, ty));
                }
            }
            f = st.outer.as_deref();
        }
        let main = |n: &str| !n.contains('.') && !seen.contains(n);
        out.extend(self.fns.iter().filter(|(n, _)| main(n)).map(|(n, &id)| (n.clone(), if self.sigs[id].value { Kind::Const } else { Kind::Function }, self.sig_text(id))));
        let consts = self.consts.iter().filter(|(n, _)| main(n));
        out.extend(consts.map(|(n, (_, t))| (n.clone(), Kind::Const, self.show(t))));
        out.extend(BUILTINS.iter().filter(|b| main(b.0)).map(|b| (b.0.to_string(), Kind::Function, b.1.to_string())));
        out.extend(self.type_items().into_iter().filter(|t| !BUILTIN_FNS.contains(&t.0.as_str()) && t.0 != "void"));
        self.offer(Place::Expr, out);
    }

    pub(super) fn complete_member(&mut self, n: &str, ty: &Type) {
        if !self.at_cursor(n) {
            return;
        }
        let ty = self.zonk(ty);
        let mut out = Vec::new();
        let head = match &ty {
            Type::Struct(i, a) => {
                let s = &self.defs.structs[*i];
                for (n, t) in &s.fields {
                    if !hidden(n, self.def(&s.name)) {
                        out.push((n.clone(), Kind::Field, self.show(&t.subst(a))));
                    }
                }
                Some(Head::Struct(*i))
            }
            Type::Enum(i, _) => Some(Head::Enum(*i)),
            Type::Str | Type::List(_) | Type::Map(..) => {
                out.push(("len".into(), Kind::Field, "int".into()));
                match ty {
                    Type::Str => Some(Head::Str),
                    Type::List(_) => Some(Head::List),
                    _ => None,
                }
            }
            _ => None,
        };
        for ((h, n), &id) in &self.methods {
            if Some(*h) == head && !hidden(n, self.def(&self.sig_key(id))) {
                out.push((n.clone(), Kind::Method, self.sig_text(id)));
            }
        }
        for m in METHODS {
            if (*m != "join" || matches!(&ty, Type::List(t) if **t == Type::Str))
                && let Some((_, s)) = builtin_method(&ty, m)
            {
                out.push((m.to_string(), Kind::Method, self.method_text(&ty, m, &s)));
            }
        }
        self.offer(Place::Member, out);
    }

    pub(super) fn complete_variant(&mut self, n: &str, id: usize, place: Place) {
        if self.at_cursor(n) {
            let e = &self.defs.enums[id];
            let items = (0..e.variants.len()).map(|i| (e.variants[i].0.clone(), Kind::Variant, self.variant_text(id, i)));
            self.offer(place, items.collect());
        }
    }

    /// `Task(` dan keyin hali berilmagan maydonlar.
    pub(super) fn complete_fields(&mut self, args: &[Arg], id: usize) {
        if self.ide.is_none() || !args.iter().any(|a| a.name.is_none() && matches!(&a.expr.kind, ExprKind::Name(n) if n == CURSOR)) {
            return;
        }
        let s = &self.defs.structs[id];
        let given = |n: &String| args.iter().any(|a| a.name.as_ref().is_some_and(|m| m.s == *n));
        let left = s.fields.iter().filter(|f| !given(&f.0) && !hidden(&f.0, self.def(&s.name)));
        let items = left.map(|f| (f.0.clone(), Kind::Field, self.defs.show(&f.1, &s.tparams))).collect();
        self.offer(Place::Expr, items);
    }
}

#[test]
fn tables_match_the_checker() {
    for b in BUILTIN_FNS.iter().filter(|b| !b.starts_with('_')) {
        assert!(BUILTINS.iter().any(|t| t.0 == *b), "{b}");
    }
    let src = include_str!("check.rs");
    let table = &src[src.find("fn builtin_method").unwrap()..src.find("fn diverges").unwrap()];
    for l in table.lines().map(str::trim_start) {
        let Some(name) = l.strip_prefix('"').or(l.strip_prefix("(\"")).and_then(|l| l.split('"').next()) else { continue };
        assert!(METHODS.contains(&name), "{name}");
    }
}
