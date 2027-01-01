#!/usr/bin/env python3
"""Tasodifiy Raven dasturlarini Python nusxasi bilan solishtiradi.

Ishlatish: tests/fuzz/diff.py [nechta] [boshlang'ich urug'] (raven oldindan qurilgan bo'lsin)
Har dastur ASan/UBSan bilan ishga tushadi, shuning uchun xotira xatosi va oqishi ham ko'rinadi.
16 yadroda 120 dastur bir daqiqadan kam vaqt oladi.
"""
import os
import re
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RAVEN = os.path.join(ROOT, "compiler/target/release/raven")
ENV = {"RAVEN_CFLAGS": "-O1", **os.environ}
I, S, B = "int", "str", "bool"
LI, LS, LL = "List[int]", "List[str]", "List[List[int]]"
MI, ML = "Map[str, int]", "Map[str, List[str]]"
P, LP, O, T = "P", "List[P]", "Option[str]", "Tr"
TYPES = [I, S, LI, LS, LL, MI, ML, P, LP, O, T]
ELEM = {LI: I, LS: S, LL: LI, LP: P}
VAL = {MI: I, ML: LS}

PRE_RV = """struct P { a: int, s: str, l: List[str] }
enum Tr { tip, one(str, Tr), two(Tr, List[int], Tr) }
fn grow(inout xs: List[str], s: str) -> str {
    xs.push(s + "g")
    xs[0] = s
    return s
}
fn bump(inout n: int, d: int) -> int {
    n = (n + d) % 1000
    return n
}
fn edit(inout p: P, q: P) -> List[str] {
    p.a = q.a + 1
    p.l.push(q.s)
    return p.l
}
fn wrap(t: Tr, s: str) -> Tr { return Tr.one(s, t) }
fn left(t: Tr) -> Tr {
    return match t {
        tip => t
        one(s, x) => if s.len > 2 { x } else { Tr.two(x, [s.len], t) }
        two(x, l, y) => if l.len > 1 { y } else { x }
    }
}
fn deep(t: Tr) -> int {
    match t {
        tip => return 0
        one(_, x) => return 1 + deep(x)
        two(x, l, y) => {
            var n = l.len
            n += deep(x) + deep(y)
            return n
        }
    }
}
fn head(xs: List[str]) -> Option[str] {
    let h = xs.get(0)?
    if h.len > 3 { return none }
    return some(h + "h")
}
"""
PRE_PY = """
from copy import deepcopy as C
def q(s): return '"' + s.replace('\\\\', '\\\\\\\\').replace('"', '\\\\"') + '"'
class V:
    def __eq__(a, b): return type(a) is type(b) and a.__dict__ == b.__dict__
class P(V):
    def __init__(x, a, s, l): x.a, x.s, x.l = a, s, l
class Tr(V):
    def __init__(x, tag, *f): x.tag, x.f = tag, list(f)
class Op(V):
    def __init__(x, v=None): x.v = v
class Ref:
    def __init__(x, g, s): x.g, x.s = g, s
def sh(v, top=False):
    if v is True or v is False: return str(v).lower()
    if isinstance(v, int): return str(v)
    if isinstance(v, str): return v if top else q(v)
    if isinstance(v, list): return "[" + ", ".join(map(sh, v)) + "]"
    if isinstance(v, dict): return "{" + ", ".join(q(k) + ": " + sh(x) for k, x in v.items()) + "}"
    if isinstance(v, P): return f"P(a: {v.a}, s: {q(v.s)}, l: {sh(v.l)})"
    if isinstance(v, Op): return "none" if v.v is None else f"some({sh(v.v)})"
    return v.tag + ("(" + ", ".join(map(sh, v.f)) + ")" if v.f else "")
def pr(*a): print(*[sh(x, True) for x in a])
def div(a, b): n = abs(a) // abs(b); return n if (a < 0) == (b < 0) else -n
def mod(a, b): return a - div(a, b) * b
def grow(r, s): x = r.g(); x.append(s + "g"); x[0] = s; return s
def bump(r, d): r.s(mod(r.g() + d, 1000)); return r.g()
def edit(r, q): p = r.g(); p.a = q.a + 1; p.l.append(q.s); return C(p.l)
def wrap(t, s): return Tr("one", s, t)
def left(t):
    if t.tag == "tip": return t
    if t.tag == "one": return t.f[1] if len(t.f[0]) > 2 else Tr("two", t.f[1], [len(t.f[0])], t)
    return t.f[2] if len(t.f[1]) > 1 else t.f[0]
def deep(t):
    if t.tag == "tip": return 0
    if t.tag == "one": return 1 + deep(t.f[1])
    return len(t.f[1]) + deep(t.f[0]) + deep(t.f[2])
def head(x):
    if not x or len(x[0]) > 3: return Op()
    return Op(x[0] + "h")
def app(r, v): x = r.g(); x.append(v)
def pop(r):
    x = r.g()
    return Op(x.pop()) if x else Op()
def rem(r, k):
    x = r.g()
    x.pop(k, None)
def sort(r): r.g().sort(key=lambda s: s.encode())
def sorti(r): r.g().sort()
def cut(s, n): return s if len(s) < 40 else s[:n]
"""


class Gen:
    """Har ifoda (raven, python) juftligi. Python tomoni har o'qishda nusxa oladi."""

    def __init__(self, seed):
        self.r = random.Random(seed)
        self.n = 0
        self.scopes = [[]]
        self.rv, self.py = [], []
        self.ind = 1
        self.refs = False

    def emit(self, rv, py):
        self.rv.append("    " * self.ind + rv)
        for line in py.split("\n"):
            self.py.append("    " * self.ind + line)

    def vars(self, ty, mut=False):
        return [n for s in self.scopes for n, t, m in s if t == ty and (m or not mut)]

    def lit(self, ty, d=0):
        r = self.r
        if ty == I:
            v = r.randint(0, 20)
            return str(v), str(v)
        if ty == S:
            v = "".join(r.choice("abxyz") for _ in range(r.randint(0, 5)))
            return f'"{v}"', f'"{v}"'
        if ty == B:
            v = r.random() < 0.5
            return str(v).lower(), str(v)
        if ty in ELEM:
            xs = [self.expr(ELEM[ty], d + 1) for _ in range(r.randint(1, 3))]
            return "[" + ", ".join(x[0] for x in xs) + "]", "[" + ", ".join(x[1] for x in xs) + "]"
        if ty in VAL:
            ks = r.sample(["a", "b", "xy", "zz"], r.randint(1, 3))
            xs = [self.expr(VAL[ty], d + 1) for _ in ks]
            t = ", ".join(f'"{k}": %s' for k in ks)
            return "{" + t % tuple(x[0] for x in xs) + "}", "{" + t % tuple(x[1] for x in xs) + "}"
        if ty == P:
            a, s, l = self.expr(I, d + 1), self.expr(S, d + 1), self.expr(LS, d + 1)
            return f"P(a: {a[0]}, s: {s[0]}, l: {l[0]})", f"P({a[1]}, {s[1]}, {l[1]})"
        if ty == O:
            x = self.expr(S, d + 1)
            return f"some({x[0]})", f"Op({x[1]})"
        if ty == T:
            if d > 3 or r.random() < 0.3:
                return "Tr.tip", 'Tr("tip")'
            if r.random() < 0.5:
                s, t = self.expr(S, d + 1), self.expr(T, d + 1)
                return f"Tr.one({s[0]}, {t[0]})", f'Tr("one", {s[1]}, {t[1]})'
            a, l, b = self.expr(T, d + 1), self.expr(LI, d + 1), self.expr(T, d + 1)
            return f"Tr.two({a[0]}, {l[0]}, {b[0]})", f'Tr("two", {a[1]}, {l[1]}, {b[1]})'

    def place(self, ty, mut):
        """O'zgaruvchi yoki uning ichidagi joy. Elementlar doim bor bo'lganlari olinadi."""
        opts = [(n, n) for n in self.vars(ty, mut)]
        opts += [(f"{n}.{f}", f"{n}.{f}") for f, t in (("a", I), ("s", S), ("l", LS)) if t == ty for n in self.vars(P, mut)]
        if not opts:
            return None
        return self.r.choice(opts)

    def expr(self, ty, d=0):
        r = self.r
        if d > 3 or r.random() < 0.2:
            p = self.place(ty, False)
            return (p[0], f"C({p[1]})") if p and r.random() < 0.8 else self.lit(ty, d)
        e = lambda t: self.expr(t, d + 1)
        k = r.random()
        if k < 0.12:
            c, a, b = self.cond(d + 1), e(ty), e(ty)
            return f"(if {c[0]} {{ {a[0]} }} else {{ {b[0]} }})", f"({a[1]} if {c[1]} else {b[1]})"
        if k < 0.35:
            for lt, et in r.sample(list(ELEM.items()), len(ELEM)):
                if et == ty:
                    a, i = e(lt), e(I)
                    # Indeks doim chegarada: uzunlik kamida 1 bo'lgan nusxada.
                    x = self.lit(lt, 3)
                    j = r.randint(0, 0)
                    return f"({x[0]} + {a[0]})[{j}]", f"({x[1]} + {a[1]})[{j}]"
            for mt, vt in VAL.items():
                if vt == ty:
                    m, dv = e(mt), e(ty)
                    key = r.choice(["a", "b", "zz"])
                    return f'{m[0]}.get_or("{key}", {dv[0]})', f'(lambda m, d: m.get("{key}", d))({m[1]}, {dv[1]})'
        if ty == I:
            k = r.randint(0, 8 if self.refs else 6)
            a, b = e(I), e(I)
            if k < 2:
                op = r.choice("+-")
                return f"(({a[0]} {op} {b[0]}) % 1000)", f"mod({a[1]} {op} {b[1]}, 1000)"
            if k == 2:
                return f"(({a[0]} * {b[0]}) % 97)", f"mod({a[1]} * {b[1]}, 97)"
            if k == 3:
                t = r.choice([S, LI, LS, LL, MI, ML])
                x = e(t)
                return f"{x[0]}.len", f"len({x[1]})"
            if k == 4:
                x = e(P)
                return f"{x[0]}.a", f"{x[1]}.a"
            if k == 5:
                x = e(T)
                return f"deep({x[0]})", f"deep({x[1]})"
            if k == 6:
                return f"max({a[0]}, {b[0]})", f"max({a[1]}, {b[1]})"
            p = self.place(I, True)
            if p:
                return f"bump(&{p[0]}, {a[0]})", f"bump({self.ref(p[1])}, {a[1]})"
        if ty == S:
            k = r.randint(0, 7 if self.refs else 5)
            a, b = e(S), e(S)
            if k == 0:
                return f"({a[0]} + {b[0]})", f"({a[1]} + {b[1]})"
            if k == 1:
                x = e(r.choice(TYPES))
                return f"str({x[0]})", f"sh({x[1]}, True)"
            if k == 2:
                x = e(P)
                return f"{x[0]}.s", f"{x[1]}.s"
            if k == 3:
                x = e(O)
                return f"{x[0]}.or_else({a[0]})", f"(lambda o, d: d if o.v is None else o.v)({x[1]}, {a[1]})"
            if k == 4:
                x = e(LS)
                return f'{x[0]}.join("-")', f'"-".join({x[1]})'
            if k == 5:
                return f"{a[0]}.upper()", f"{a[1]}.upper()"
            p = self.place(LS, True)
            if p:
                return f"grow(&{p[0]}, {a[0]})", f"grow({self.ref(p[1])}, {a[1]})"
        if ty in ELEM and r.random() < 0.5:
            a, b = e(ty), e(ty)
            return f"({a[0]} + {b[0]})", f"({a[1]} + {b[1]})"
        if ty == LS:
            if self.refs and r.random() < 0.5 and (p := self.place(P, True)):
                x = e(P)
                return f"edit(&{p[0]}, {x[0]})", f"edit({self.ref(p[1])}, {x[1]})"
            x = e(P)
            m = e(ML)
            return r.choice([(f"{x[0]}.l", f"{x[1]}.l"), (f"{m[0]}.keys()", f"list({m[1]})")])
        if ty == O:
            x = e(LS)
            return r.choice([(f"head({x[0]})", f"head({x[1]})"), (f"{x[0]}.get(1)", f"(lambda x: Op(x[1]) if len(x) > 1 else Op())({x[1]})")])
        if ty == T:
            x, s = e(T), e(S)
            return r.choice([(f"left({x[0]})", f"C(left({x[1]}))"), (f"wrap({x[0]}, {s[0]})", f"wrap({x[1]}, {s[1]})")])
        return self.lit(ty, d)

    def ref(self, p):
        base, _, f = p.partition(".")
        if f:
            return f"Ref(lambda: {p}, lambda v: setattr({base}, '{f}', v))"
        return f"Ref(lambda: {p}, lambda v: globals().__setitem__('{p}', v))"

    def cond(self, d=0):
        r = self.r
        k = r.randint(0, 4)
        if k == 0 and d < 4:
            a, b = self.cond(d + 1), self.cond(d + 1)
            op = r.choice(["and", "or"])
            return f"({a[0]} {op} {b[0]})", f"({a[1]} {op} {b[1]})"
        if k == 1:
            t = r.choice(TYPES)
            a, b = self.expr(t, d + 2), self.expr(t, d + 2)
            return f"({a[0]} == {b[0]})", f"({a[1]} == {b[1]})"
        a, b = self.expr(I, d + 2), self.expr(I, d + 2)
        op = r.choice(["<", "<=", ">", "!="])
        return f"({a[0]} {op} {b[0]})", f"({a[1]} {op} {b[1]})"

    def fresh(self, ty, mut):
        self.n += 1
        n = f"v{self.n}"
        self.scopes[-1].append((n, ty, mut))
        return n

    def block(self, depth, count, loop=False):
        self.scopes.append([])
        self.ind += 1
        for _ in range(count):
            self.stmt(depth + 1, loop)
        self.emit("let _ = 0", "pass")
        self.ind -= 1
        self.scopes.pop()

    def stmt(self, depth, loop):
        r = self.r
        k = r.random()
        self.refs = r.random() < 0.4
        if k < 0.25 or not any(self.vars(t, True) for t in TYPES):
            t = r.choice(TYPES)
            e = self.expr(t)
            mut = r.random() < 0.7
            n = self.fresh(t, mut)
            self.emit(f"{'var' if mut else 'let'} {n}: {t} = {e[0]}", f"{n} = {e[1]}")
        elif k < 0.45:
            t = r.choice(TYPES)
            p = self.place(t, True)
            if p:
                e = self.expr(t)
                if t in (S, LS, LI) and r.random() < 0.6:
                    k = r.randint(0, 3)
                    if t == S and r.random() < 0.4:
                        # `x += "..{e}.."` oraliq satrsiz yoziladi.
                        q = self.expr(r.choice([S, I]))
                        e = (f'"<{{{e[0]}}}|{{{q[0]}}}>"', f"('<' + str({e[1]}) + '|' + str({q[1]}) + '>')")
                    es = [e] if k < 3 else [e, self.expr(t)]
                    # Siklda o'zini o'ziga qo'shish matnni ikki karra o'stiraveradi.
                    root = re.match(r"\w+", p[0])[0]
                    if self.ind > 1 and any(re.search(rf"\b{root}\b", x[0]) for x in es):
                        return
                    # Chap tomonning eski qiymati olinadi: o'ngdagi `&` uni o'zgartirishi mumkin.
                    py = f"{p[1]} = {' + '.join([f'C({p[1]})', *(x[1] for x in es)])}"
                    if k < 2:
                        self.emit(f"{p[0]} += {e[0]}", py)
                    else:
                        # `x = x + a + b` joyida qo'shiladi, natija nusxadagidek bo'lishi kerak.
                        self.emit(f"{p[0]} = {' + '.join([p[0], *(x[0] for x in es)])}", py)
                else:
                    self.emit(f"{p[0]} = {e[0]}", f"{p[1]} = {e[1]}")
        elif k < 0.6:
            t = r.choice([LS, LI, LL, LP])
            p = self.place(t, True)
            if p:
                self.refs = False
                e = self.expr(ELEM[t])
                op = r.randint(0, 3)
                if op == 1:
                    self.emit(f"let _ = {p[0]}.pop()", f"pop({self.ref(p[1])})")
                elif op == 2 and t in (LS, LI):
                    self.emit(f"{p[0]}.sort()", f"sort{'i' if t == LI else ''}({self.ref(p[1])})")
                elif op == 3:
                    i = r.randint(0, 2)
                    if t == LP and r.random() < 0.6:
                        x = self.expr(S)
                        self.emit(f"if {p[0]}.len > {i} {{ {p[0]}[{i}].l.push({x[0]}) }}", f"if len({p[1]}) > {i}: {p[1]}[{i}].l.append({x[1]})")
                    elif t == LL and r.random() < 0.6:
                        x = self.expr(I)
                        self.emit(f"if {p[0]}.len > {i} {{ {p[0]}[{i}].push({x[0]}) }}", f"if len({p[1]}) > {i}: {p[1]}[{i}].append({x[1]})")
                    else:
                        self.emit(f"if {p[0]}.len > {i} {{ {p[0]}[{i}] = {e[0]} }}", f"if len({p[1]}) > {i}: {p[1]}[{i}] = {e[1]}")
                else:
                    self.emit(f"{p[0]}.push({e[0]})", f"app({self.ref(p[1])}, {e[1]})")
        elif k < 0.7:
            t = r.choice([MI, ML])
            p = self.place(t, True)
            if p:
                e = self.expr(VAL[t])
                key = r.choice(["a", "b", "c", "zz"])
                op = r.randint(0, 3)
                if op == 0:
                    self.emit(f'let _ = {p[0]}.remove("{key}")', f'rem({self.ref(p[1])}, "{key}")')
                elif op == 1 and t == ML:
                    self.refs = False
                    x = self.expr(S)
                    self.emit(f'if {p[0]}.has("{key}") {{ {p[0]}["{key}"].push({x[0]}) }}', f'if "{key}" in {p[1]}: {p[1]}["{key}"].append({x[1]})')
                else:
                    self.emit(f'{p[0]}["{key}"] = {e[0]}', f'{p[1]}["{key}"] = {e[1]}')
        elif k < 0.8 and depth < 3:
            c = self.cond()
            self.emit(f"if {c[0]} {{", f"if {c[1]}:")
            self.block(depth, r.randint(1, 3), loop)
            if r.random() < 0.5:
                self.emit("} else {", "else:")
                self.block(depth, r.randint(1, 3), loop)
            self.emit("}", "")
        elif k < 0.88 and depth < 2:
            t = r.choice([LS, LI, LL, LP])
            e = self.expr(t)
            # Uzun ro'yxatda dastur sekinlashmasin.
            self.scopes.append([])
            i, n = self.fresh(I, False), self.fresh(ELEM[t], False)
            self.emit(f"for {i}, {n} in {e[0]} {{", f"for {i}, {n} in enumerate(C({e[1]})):")
            self.ind += 1
            self.emit(f"if {i} > 2 {{ break }}", f"if {i} > 2: break")
            self.ind -= 1
            self.block(depth, r.randint(1, 3), True)
            self.emit("}", "")
            self.scopes.pop()
        elif k < 0.91 and depth < 3:
            e = self.expr(T)
            self.scopes.append([])
            s, x = self.fresh(S, False), self.fresh(T, False)
            self.n += 1
            m = f"m{self.n}"
            self.emit(f"match {e[0]} {{", f"{m} = {e[1]}")
            self.emit(f"one({s}, {x}) => {{", f"if {m}.tag == 'one':\n    {s}, {x} = {m}.f")
            self.block(depth, r.randint(1, 3), loop)
            self.emit("}", "")
            self.scopes.pop()
            self.emit("_ => {}", "")
            self.emit("}", "")
        elif k < 0.93 and loop:
            c = self.cond()
            w = r.choice(["break", "continue"])
            self.emit(f"if {c[0]} {{ {w} }}", f"if {c[1]}: {w}")
        else:
            t = r.choice(TYPES)
            e = self.expr(t)
            self.emit(f"print({e[0]})", f"pr({e[1]})")

    def program(self):
        for _ in range(self.r.randint(5, 25)):
            self.stmt(0, False)
        for n, t, _ in self.scopes[0]:
            self.emit(f"print({n})", f"pr({n})")
        rv = PRE_RV + "fn main() {\n" + "\n".join(self.rv) + "\n}\n"
        return rv, PRE_PY + "if True:\n" + "\n".join(self.py) + "\n"


def one(seed):
    rv, py = Gen(seed).program()
    with tempfile.TemporaryDirectory(prefix="raven-fuzz-") as d:
        a, b = os.path.join(d, "a.rv"), os.path.join(d, "a.py")
        open(a, "w").write(rv)
        open(b, "w").write(py)
        try:
            want = subprocess.run([sys.executable, b], capture_output=True, timeout=20)
            if want.returncode:
                return seed, "python", want.stderr.decode()[-600:]
            got = subprocess.run([RAVEN, "run", "--sanitize", a], capture_output=True, timeout=120, env=ENV)
        except subprocess.TimeoutExpired:
            return seed, "vaqt", ""
        if got.returncode or got.stdout != want.stdout:
            g, w = got.stdout.decode().split("\n"), want.stdout.decode().split("\n")
            diff = next(((x, y) for x, y in zip(g, w) if x != y), None)
            return seed, "farq", f"kod {got.returncode} {diff}\n{got.stderr.decode()[:1500]}"
    return seed, None, ""


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 120
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    if count == 0:
        rv, py = Gen(first).program()
        print(rv)
        print(py, file=sys.stderr)
        return 0
    with ThreadPoolExecutor(os.cpu_count()) as ex:
        res = list(ex.map(one, range(first, first + count)))
    bad = [r for r in res if r[1]]
    for seed, kind, text in bad[:8]:
        print(f"urug' {seed}: {kind}\n{text}\n")
    print(f"{count - len(bad)}/{count} mos; " + ", ".join(f"{k}: {sum(b[1] == k for b in bad)}" for k in ("farq", "python", "vaqt")))
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
