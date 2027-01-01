//! Boshqa tildan qolgan odat yoki harf xatosi uchun maslahat.

use crate::diag::{Diag, Span};

/// Maslahat matni va nom o'rniga yozilsa yetadigan so'z.
pub type Hint = (String, Option<String>);

impl Diag {
    /// Xabar oxiriga maslahat qo'shadi. `at`: almashtiriladigan nom.
    pub fn hint(mut self, at: Span, h: Option<Hint>) -> Diag {
        if let Some((text, fix)) = h {
            self.msg += ": ";
            self.msg += &text;
            self.fix = fix.map(|f| (at, f));
        }
        self
    }
}

fn swap(to: &str) -> Hint {
    (format!("`{to}` demoqchimisiz?"), Some(to.to_string()))
}

fn tip(text: &str) -> Hint {
    (text.to_string(), None)
}

/// Sintaksisga sig'magan so'z: `elif`, `const`, `async`...
pub fn word(w: &str) -> Option<Hint> {
    Some(match w {
        "elif" | "elsif" | "elseif" => swap("else if"),
        "def" | "func" | "function" | "fun" => swap("fn"),
        "const" | "final" | "val" => swap("let"),
        "switch" | "when" => swap("match"),
        "foreach" => swap("for"),
        "mut" => tip("o'zgaradigan o'zgaruvchi `var x = ...` deb yoziladi"),
        "class" | "interface" | "trait" | "type" | "record" | "object" => {
            tip("`struct Nom { maydon: tip }` yozing, metod `fn Nom.ish(self)` bo'ladi, variantlar uchun `enum` bor")
        }
        "async" | "await" => tip("`async` va `await` yo'q: funksiya oddiy chaqiriladi, parallel ish uchun `spawn f()`"),
        "try" | "catch" | "except" | "finally" => tip("istisno yo'q: `f()?` xatoni yuqoriga uzatadi yoki `match f() { ok(v) => ..., err(e) => ... }`"),
        "throw" | "raise" => tip("istisno yo'q: `return err(\"sabab\")` yozing, funksiya `Result[T]` qaytaradi"),
        "pub" | "public" | "private" | "static" | "export" => tip("bu so'z kerak emas: `_` bilan boshlangan nom ichki, qolgani ochiq"),
        "from" => tip("`import modul` yozing va `modul.nom` deb ishlating"),
        "new" => tip("`new` kerak emas: `Nom(maydon: qiymat)`"),
        "lambda" => tip("`fn(x) => x + 1` yozing"),
        "loop" | "do" => tip("cheksiz sikl `while true { ... }`"),
        "unless" => tip("`if not (...)` yozing"),
        "until" => tip("`while not (...)` yozing"),
        "then" => tip("shartdan keyin darrov `{ ... }` keladi"),
        "del" | "delete" => tip("ro'yxat va lug'atdan `xs.remove(i)`, `m.remove(k)` o'chiradi, xotira o'zi bo'shaydi"),
        "global" | "nonlocal" => tip("global o'zgaruvchi yo'q: qiymatni parametr qilib bering"),
        "is" => tip("taqqoslash `==`, `Option` uchun `x.is_none()`"),
        "as" => tip("`float(x)`, `int(x)`, `str(x)` tipni o'zgartiradi"),
        "int" | "float" | "bool" | "str" => tip("tip nomdan keyin yoziladi: `let x: int = 1`"),
        _ => return None,
    })
}

/// Topilmagan qiymat yoki funksiya.
pub fn value(w: &str, known: &[&str]) -> Option<Hint> {
    Some(match w {
        "null" | "nil" | "None" | "NULL" | "nullptr" | "undefined" | "Nothing" => swap("none"),
        "True" | "TRUE" => swap("true"),
        "False" | "FALSE" => swap("false"),
        "Some" => swap("some"),
        "Ok" => swap("ok"),
        "Err" | "Error" => swap("err"),
        "println" | "printf" | "echo" | "puts" | "say" => swap("print"),
        "console" | "fmt" | "System" | "stdout" => tip("`print(...)` yozing"),
        "this" => swap("self"),
        "len" | "length" | "size" | "count" | "strlen" => tip("uzunlik maydon: `xs.len`"),
        "range" => tip("`for i in 0..n { ... }` yozing"),
        "enumerate" => tip("`for i, x in xs { ... }` yozing"),
        "parseInt" | "atoi" => tip("`\"12\".to_int()` yozing, natijasi `Option[int]`"),
        "parseFloat" | "atof" => tip("`\"1.5\".to_float()` yozing, natijasi `Option[float]`"),
        "String" | "string" | "repr" => swap("str"),
        "open" => tip("`import fs` va `fs.read(yo'l)?` yozing"),
        "exit" | "sleep" | "env" | "getenv" => {
            return Some((format!("`import os` va `os.{}(...)` yozing", if w == "getenv" { "env" } else { w }), None));
        }
        "append" | "push" => tip("`xs.push(x)` yozing"),
        "pass" => tip("bo'sh blok `{}` deb yoziladi"),
        "map" | "filter" | "any" | "all" => return Some((format!("bu ro'yxat metodi: `xs.{w}(fn(x) => ...)`"), None)),
        "sorted" | "reversed" => tip("bu ro'yxat metodi: `xs.sorted()`, `xs.reverse()`"),
        "sum" => tip("sikl bilan yig'ing: `for x in xs { s += x }`"),
        _ if crate::modules::STD.iter().any(|m| m.0 == w) => return Some((format!("fayl boshiga `import {w}` yozing"), None)),
        _ => return nearest(w, known),
    })
}

pub fn ty(w: &str, known: &[&str]) -> Option<Hint> {
    Some(match w {
        "string" | "String" | "char" | "Str" | "text" => swap("str"),
        "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "usize" | "isize" | "Int" | "integer" | "long" | "short" | "byte" => {
            swap("int")
        }
        "f32" | "f64" | "double" | "Float" | "number" => swap("float"),
        "boolean" | "Bool" | "Boolean" => swap("bool"),
        "Vec" | "Array" | "list" | "array" | "vector" | "ArrayList" | "Set" => swap("List"),
        "dict" | "Dict" | "HashMap" | "map" | "Dictionary" | "BTreeMap" => swap("Map"),
        "None" | "unit" | "Void" => swap("void"),
        "Maybe" | "Optional" => swap("Option"),
        _ => return nearest(w, known),
    })
}

/// Bir xil ishni qiladigan metodning boshqa tillardagi nomlari.
const SAME: &[(&str, &[&str])] = &[
    ("push", &["append", "add", "push_back", "insert"]),
    ("extend", &["concat", "addAll", "push_all", "append_all"]),
    ("upper", &["toUpperCase", "to_uppercase", "toUpper", "ToUpper", "to_upper", "uppercase", "upcase"]),
    ("lower", &["toLowerCase", "to_lowercase", "toLower", "ToLower", "to_lower", "lowercase", "downcase"]),
    ("trim", &["strip", "trimmed", "Trim"]),
    ("starts_with", &["startsWith", "startswith", "has_prefix", "hasPrefix"]),
    ("ends_with", &["endsWith", "endswith", "has_suffix", "hasSuffix"]),
    ("has", &["contains_key", "containsKey", "has_key", "hasOwnProperty", "contains", "includes"]),
    ("contains", &["includes", "has", "contain"]),
    ("index_of", &["indexOf", "index", "position", "find_index", "findIndex"]),
    ("find", &["indexOf", "index_of", "index", "first"]),
    ("slice", &["substring", "substr", "sub", "subList"]),
    ("replace", &["replaceAll", "replace_all", "gsub"]),
    ("to_int", &["parse_int", "toInt", "as_int"]),
    ("to_float", &["parse_float", "toFloat", "toDouble", "as_float"]),
    ("or_else", &["unwrap_or", "unwrapOr", "getOrElse", "orElse", "value_or", "unwrap_or_else"]),
    ("or_err", &["ok_or", "ok_or_else", "expect"]),
    ("get_or", &["getOrDefault", "get_or_default", "unwrap_or", "or_else"]),
    ("remove", &["delete", "erase", "removeAt", "remove_at", "del", "splice"]),
    ("pop", &["pop_back", "removeLast", "remove_last"]),
    ("any", &["some", "exists", "contains_where"]),
    ("all", &["every"]),
    ("filter", &["where", "select"]),
    ("map", &["collect", "transform"]),
    ("sort_by", &["sort_by_key", "sortBy", "sort_with"]),
    ("sorted", &["toSorted"]),
    ("clear", &["removeAll", "remove_all"]),
    ("pad_left", &["padStart", "rjust", "zfill"]),
    ("pad_right", &["padEnd", "ljust"]),
    ("split", &["splitlines", "lines"]),
    ("recv", &["receive", "read"]),
    ("send", &["write"]),
];

/// `known`: shu qiymatda haqiqatan bor metod va maydonlar.
pub fn member(w: &str, known: &[&str]) -> Option<Hint> {
    let has = |n: &str| known.contains(&n);
    if has("len") {
        match w {
            "length" | "size" | "count" | "len" => return Some(("`len` maydon, qavssiz yoziladi: `xs.len`".into(), None)),
            "is_empty" | "isEmpty" | "empty" => return Some(tip("`xs.len == 0` yozing")),
            _ => {}
        }
    }
    if let Some((to, _)) = SAME.iter().find(|(to, from)| has(to) && from.contains(&w)) {
        return Some(swap(to));
    }
    match w {
        "to_string" | "toString" | "to_str" | "String" => return Some(tip("`str(x)` yoki `\"{x}\"` yozing")),
        "parse" if has("to_int") => return Some(tip("`s.to_int()` yoki `s.to_float()` yozing")),
        "charAt" | "char_at" if has("chars") => return Some(tip("`s.slice(i, i + 1)` yozing")),
        "format" if has("chars") => return Some(tip("qiymat satr ichiga yoziladi: `\"salom {ism}\"`")),
        "forEach" | "for_each" | "each" => return Some(tip("`for x in xs { ... }` yozing")),
        "reduce" | "fold" => return Some(tip("sikl bilan yig'ing: `for x in xs { s += x }`")),
        "items" | "entries" | "iteritems" => return Some(tip("`for k, v in m { ... }` yozing")),
        "iter" | "into_iter" | "iterator" | "stream" => return Some(tip("bu kerak emas: `for x in xs { ... }` va `xs.map(...)` to'g'ridan-to'g'ri ishlaydi")),
        "clone" | "copy" => return Some(tip("nusxa kerak emas: `let b = a` o'zi alohida qiymat")),
        _ => {}
    }
    nearest(w, known)
}

/// Eng yaqin nom. Juda uzoq bo'lsa `None`: noto'g'ri maslahat maslahatsizdan yomon.
pub fn nearest(w: &str, known: &[&str]) -> Option<Hint> {
    let max = match w.chars().count() {
        0..=2 => 0,
        3..=5 => 1,
        _ => 2,
    };
    let far = |k: &str| if k.eq_ignore_ascii_case(w) { 0 } else { distance(w, k) };
    known
        .iter()
        .filter(|k| **k != w && !k.starts_with('_') && !k.contains([' ', '.', '#']))
        .map(|k| (far(k), *k))
        .filter(|(d, _)| *d <= max)
        .min()
        .map(|(_, k)| swap(k))
}

/// Harf qo'shish, o'chirish, almashtirish yoki yonma-yon ikkitasining o'rnini almashtirish soni.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 2 {
        return usize::MAX;
    }
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let mut m = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    m = m.min(d[i - 2][j - 2] + 1);
                }
                m
            };
        }
    }
    d[a.len()][b.len()]
}
