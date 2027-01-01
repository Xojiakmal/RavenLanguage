//! `json.encode` ga boradigan qiymatni oraliq `Json` siz to'g'ridan-to'g'ri matnga yozish uchun tahlil.

use crate::tir::*;
use crate::types::Type;

/// Har funksiyaning shunday parametrlari (bitlar): tipi `Json` va u faqat matnga aylantiriladi,
/// o'zi yoki shunday boshqa funksiya orqali. Chaqiruvchi ularga tayyor matn berishi mumkin.
pub fn text_params(p: &Program) -> Vec<u64> {
    let mut can = vec![0u64; p.fns.len()];
    let Some(json) = p.json else { return can };
    for (can, f) in can.iter_mut().zip(&p.fns) {
        if f.ext.is_some() {
            *can = (f.name == "json._encode") as u64;
        } else if f.captures.is_none() {
            for (i, l) in f.locals.iter().enumerate().take(f.params.min(64)) {
                if matches!(&l.ty, Type::Enum(e, _) if *e == json) && !l.mutable && !l.inout {
                    *can |= 1 << i;
                }
            }
        }
    }
    loop {
        let mut same = true;
        for (i, f) in p.fns.iter().enumerate() {
            if can[i] != 0 && f.ext.is_none() {
                let mut bad = 0;
                stmts(&f.body, &can, &mut bad);
                same &= can[i] & bad == 0;
                can[i] &= !bad;
            }
        }
        if same {
            return can;
        }
    }
}

fn stmts(b: &[TStmt], can: &[u64], bad: &mut u64) {
    use TStmtKind::*;
    for s in b {
        match &s.kind {
            Let(_, e) | Expr(e) | Return(Some(e)) => expr(e, can, bad),
            Assign(a, _, b) => {
                expr(a, can, bad);
                expr(b, can, bad);
            }
            If(c, a, b) => {
                expr(c, can, bad);
                stmts(a, can, bad);
                stmts(b, can, bad);
            }
            While(e, b) | ForIn(_, _, e, b) => {
                expr(e, can, bad);
                stmts(b, can, bad);
            }
            ForRange(_, x, y, _, b) => {
                expr(x, can, bad);
                expr(y, can, bad);
                stmts(b, can, bad);
            }
            Match(e, arms) => {
                expr(e, can, bad);
                arms.iter().for_each(|a| stmts(&a.1, can, bad));
            }
            // Oqimga doim qiymatning o'zi beriladi.
            Spawn(e) => e.kids().into_iter().for_each(|e| expr(e, can, bad)),
            Block(b) => stmts(b, can, bad),
            Return(None) | Break | Continue => {}
        }
    }
}

fn expr(e: &TExpr, can: &[u64], bad: &mut u64) {
    match &e.kind {
        TKind::Local(i) if *i < 64 => *bad |= 1 << i,
        TKind::Call(id, _, args) => {
            for (k, a) in args.iter().enumerate() {
                if !(k < 64 && can[*id] >> k & 1 == 1 && matches!(a.kind, TKind::Local(_))) {
                    expr(a, can, bad);
                }
            }
        }
        _ => e.kids().into_iter().for_each(|e| expr(e, can, bad)),
    }
}
