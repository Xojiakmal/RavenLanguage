//! `match` to'liqligini tekshirish: Maranget'ning "foydalilik" algoritmi.

use crate::tir::TPat;
use crate::types::{Defs, Type};

/// `rows` qamramagan qiymatga misol. To'liq bo'lsa `None`.
pub fn missing(defs: &Defs, rows: &[Vec<TPat>], tys: &[Type]) -> Option<Vec<String>> {
    let Some((ty, rest)) = tys.split_first() else {
        return if rows.is_empty() { Some(vec![]) } else { None };
    };
    let any = |p: &TPat| matches!(p, TPat::Wild | TPat::Bind(_));
    // Usiz ko'p ustunli `match` eksponensial vaqt oladi.
    if rows.iter().any(|r| r.iter().all(any)) {
        return None;
    }
    // Har konstruktor: nomi, maydon tiplari va namunaning unga mos ichki qismi.
    let ctors: Vec<(String, Vec<Type>, Option<TPat>)> = match ty {
        Type::Enum(id, args) => defs.enums[*id]
            .variants
            .iter()
            .enumerate()
            .map(|(i, v)| (v.0.clone(), defs.payload(*id, args, i), Some(TPat::Variant(i, vec![]))))
            .collect(),
        Type::Bool => {
            [true, false].iter().map(|b| (b.to_string(), vec![], Some(TPat::Bool(*b)))).collect()
        }
        _ => vec![("_".into(), vec![], None)],
    };
    if rows.iter().all(|r| any(&r[0])) {
        let rows: Vec<_> = rows.iter().map(|r| r[1..].to_vec()).collect();
        let mut w = missing(defs, &rows, rest)?;
        w.insert(0, "_".into());
        return Some(w);
    }
    for (name, fields, ctor) in ctors {
        let mut sub = Vec::new();
        for r in rows {
            let inner = match (&r[0], &ctor) {
                (p, _) if any(p) => vec![TPat::Wild; fields.len()],
                (TPat::Variant(i, ps), Some(TPat::Variant(j, _))) if i == j => ps.clone(),
                (TPat::Bool(a), Some(TPat::Bool(b))) if a == b => vec![],
                _ => continue,
            };
            sub.push(inner.into_iter().chain(r[1..].iter().cloned()).collect());
        }
        let all: Vec<Type> = fields.iter().chain(rest).cloned().collect();
        if let Some(mut w) = missing(defs, &sub, &all) {
            let tail = w.split_off(fields.len());
            let head = if fields.is_empty() { name } else { format!("{name}({})", w.join(", ")) };
            return Some(std::iter::once(head).chain(tail).collect());
        }
    }
    None
}

/// `row` oldingi qatorlar qamramagan biror qiymatga mos keladimi?
pub fn useful(defs: &Defs, rows: &[Vec<TPat>], row: &[TPat], tys: &[Type]) -> bool {
    let Some((ty, rest)) = tys.split_first() else { return rows.is_empty() };
    if rows.iter().any(|r| r.iter().all(|p| matches!(p, TPat::Wild | TPat::Bind(_)))) {
        return false;
    }
    let same = |a: &TPat, b: &TPat| match (a, b) {
        (TPat::Int(a), TPat::Int(b)) => a == b,
        (TPat::Str(a), TPat::Str(b)) => a == b,
        (TPat::Bool(a), TPat::Bool(b)) => a == b,
        (TPat::Variant(a, _), TPat::Variant(b, _)) => a == b,
        _ => false,
    };
    let fields = |p: &TPat| match (p, ty) {
        (TPat::Variant(i, _), Type::Enum(id, args)) => defs.payload(*id, args, *i),
        _ => vec![],
    };
    let specialize = |c: &TPat, r: &[TPat]| -> Option<Vec<TPat>> {
        let n = fields(c).len();
        let inner = match &r[0] {
            TPat::Wild | TPat::Bind(_) => vec![TPat::Wild; n],
            p if same(c, p) => match p {
                TPat::Variant(_, ps) => ps.clone(),
                _ => vec![],
            },
            _ => return None,
        };
        Some(inner.into_iter().chain(r[1..].iter().cloned()).collect())
    };
    let try_ctor = |c: &TPat| {
        let sub: Vec<_> = rows.iter().filter_map(|r| specialize(c, r)).collect();
        let all: Vec<Type> = fields(c).iter().chain(rest).cloned().collect();
        specialize(c, row).is_some_and(|r| useful(defs, &sub, &r, &all))
    };
    if !matches!(row[0], TPat::Wild | TPat::Bind(_)) {
        return try_ctor(&row[0]);
    }
    let all: Vec<TPat> = match ty {
        Type::Enum(id, _) => (0..defs.enums[*id].variants.len()).map(|i| TPat::Variant(i, vec![])).collect(),
        Type::Bool => vec![TPat::Bool(true), TPat::Bool(false)],
        _ => vec![],
    };
    if !all.is_empty() && all.iter().all(|c| rows.iter().any(|r| same(c, &r[0]))) {
        return all.iter().any(try_ctor);
    }
    let rows: Vec<_> =
        rows.iter().filter(|r| matches!(r[0], TPat::Wild | TPat::Bind(_))).map(|r| r[1..].to_vec()).collect();
    useful(defs, &rows, &row[1..], rest)
}
