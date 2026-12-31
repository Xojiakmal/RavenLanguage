//! Sikl tahlili: qaysi ro'yxat sarlavhasi butun sikl davomida o'zgarmasligini topadi.
//!
//! Generator shunday ro'yxat uchun sikldan oldin bir marta tekshirib, ko'rsatkichni saqlaydi
//! va siklning tez nusxasini chiqaradi (`Gen::versioned`). Shart bajarilmasa odatdagi nusxa
//! ishlaydi: natija va panic o'zgarmaydi.
//!
//! O'zgaruvchan `c` faqat shunda yaroqli: sikl ichida u faqat hisoblagichsiz qiymatgacha
//! (`c[i][j]`, `c[i].x`, `c[i].len`) o'qiladi yoki yoziladi. Shunda hech narsa ro'yxatni
//! almashtira, o'stira yoki ikkinchi egaga bera olmaydi.

use crate::tir::*;
use crate::types::Type;
use std::collections::HashSet;

#[derive(Default)]
pub struct Scan<'a> {
    /// Sikl ichida e'lon qilinganlar.
    pub bound: HashSet<usize>,
    /// Sikl ichida (qisman bo'lsa ham) yozilganlar.
    pub written: HashSet<usize>,
    /// Butunligicha yoki hisoblagichli qismi ishlatilganlar.
    pub bare: HashSet<usize>,
    pub chains: Vec<&'a TExpr>,
    /// Ichida yana sikl bor: bunday sikl ikki nusxada chiqarilmaydi.
    pub nested: bool,
}

impl<'a> Scan<'a> {
    pub fn stmts(&mut self, b: &'a [TStmt], rc: &mut impl FnMut(&Type) -> bool) {
        for s in b {
            self.stmt(s, rc);
        }
    }

    fn stmt(&mut self, s: &'a TStmt, rc: &mut impl FnMut(&Type) -> bool) {
        match &s.kind {
            TStmtKind::Let(l, e) => {
                self.bound.extend(l);
                self.expr(e, rc);
            }
            TStmtKind::Assign(p, _, e) => {
                self.written.extend(p.root());
                self.expr(p, rc);
                self.expr(e, rc);
            }
            TStmtKind::Expr(e) | TStmtKind::Spawn(e) => self.expr(e, rc),
            TStmtKind::If(c, a, b) => {
                self.expr(c, rc);
                self.stmts(a, rc);
                self.stmts(b, rc);
            }
            TStmtKind::While(c, b) => {
                self.nested = true;
                self.expr(c, rc);
                self.stmts(b, rc);
            }
            TStmtKind::ForRange(l, a, b, _, body) => {
                self.bound.insert(*l);
                self.expr(a, rc);
                self.expr(b, rc);
                self.nested = true;
                self.stmts(body, rc);
            }
            TStmtKind::ForIn(a, b, e, body) => {
                self.bound.insert(*a);
                self.bound.extend(b);
                self.expr(e, rc);
                self.nested = true;
                self.stmts(body, rc);
            }
            TStmtKind::Match(e, arms) => {
                self.expr(e, rc);
                for (p, b) in arms {
                    self.pat(p);
                    self.stmts(b, rc);
                }
            }
            TStmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e, rc);
                }
            }
            TStmtKind::Block(b) => self.stmts(b, rc),
            TStmtKind::Break | TStmtKind::Continue => {}
        }
    }

    fn pat(&mut self, p: &TPat) {
        match p {
            TPat::Bind(l) => {
                self.bound.insert(*l);
            }
            TPat::Variant(_, ps) => ps.iter().for_each(|p| self.pat(p)),
            _ => {}
        }
    }

    pub fn expr(&mut self, e: &'a TExpr, rc: &mut impl FnMut(&Type) -> bool) {
        match &e.kind {
            TKind::Len(b) if b.root().is_some() => self.chain(b, rc),
            _ if let Some(r) = e.root() => {
                if rc(&e.ty) {
                    self.bare.insert(r);
                }
                self.chain(e, rc);
            }
            TKind::Ref(p) => {
                self.written.extend(p.root());
                self.expr(p, rc);
            }
            TKind::Match(v, arms) => {
                self.expr(v, rc);
                for (p, e) in arms {
                    self.pat(p);
                    self.expr(e, rc);
                }
            }
            _ => e.kids().into_iter().for_each(|k| self.expr(k, rc)),
        }
    }

    /// Joy yo'li: indekslar alohida ifoda sifatida ko'riladi.
    fn chain(&mut self, e: &'a TExpr, rc: &mut impl FnMut(&Type) -> bool) {
        self.chains.push(e);
        let mut e = e;
        loop {
            match &e.kind {
                TKind::Field(b, _) => e = b,
                TKind::Index(b, i) => {
                    self.expr(i, rc);
                    e = b;
                }
                _ => return,
            }
        }
    }

    /// Yo'l sikl davomida bir joyni bildiradimi.
    pub fn fixed(&self, e: &TExpr) -> bool {
        let still = |l: &usize| !self.bound.contains(l) && !self.written.contains(l);
        match &e.kind {
            TKind::Local(l) => !self.bound.contains(l),
            TKind::Field(b, _) => self.fixed(b),
            TKind::Index(b, i) => {
                matches!(b.ty, Type::List(_))
                    && self.fixed(b)
                    && match &i.kind {
                        TKind::Local(l) => still(l),
                        TKind::Int(_) => true,
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

/// Oddiy indeksli yo'lning kaliti: bir xil kalit bir xil joy.
pub fn key(e: &TExpr) -> Option<String> {
    Some(match &e.kind {
        TKind::Local(l) => format!("{l}"),
        TKind::Field(b, k) => format!("{}.{k}", key(b)?),
        TKind::Index(b, i) => match &i.kind {
            TKind::Local(l) => format!("{}[l{l}]", key(b)?),
            TKind::Int(n) => format!("{}[{n}]", key(b)?),
            _ => return None,
        },
        _ => return None,
    })
}
