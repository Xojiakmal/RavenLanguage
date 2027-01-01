#!/usr/bin/env python3
"""Tasodifiy tiplar bilan sinov: har dasturda yangi struct, enum va funksiyalar bo'ladi.

Dastur yaratilishi bilan birga uning natijasi shu yerdagi kichik interpretator orqali hisoblanadi.
Interpretatorda hamma qiymat o'zgarmas (tuple), shuning uchun taxallus xatosi unda bo'lishi mumkin emas.
diff.py dan farqi: tasodifiy rekursiv tiplar, generiklar, ichma-ich `match`, `?`, kanal va `spawn`, struct
kalitli Map, float, Unicode satrlar, siljish va to'lib ketish, hisoblash tartibi va panic matni.
Ishlatish: tests/fuzz/typed.py [nechta=120] [boshlang'ich urug'=1]. JOBS: parallel ishlar soni,
FLAGS: raven tanlovlari (odatda `--sanitize`).
"""
import math
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RAVEN = os.path.join(ROOT, "compiler/target/release/raven")
ENV = {"RAVEN_CFLAGS": "-O0", **os.environ}
FLAGS = os.environ.get("FLAGS", "--sanitize").split()
sys.setrecursionlimit(20000)

I, F, B, S = "int", "float", "bool", "str"
MIN, MAX = -(1 << 63), (1 << 63) - 1

PRE = """fn lg[T](n: int, x: T) -> T {
    print("#", n)
    return x
}
fn thru[T](x: T) -> T {
    let c: Channel[T] = channel(2)
    c.send(x)
    return c.recv().unwrap()
}
fn relay[T](a: Channel[T], b: Channel[List[T]], x: T) {
    let y = a.recv().unwrap()
    b.send([y, x, y])
}
fn far[T](x: T) -> T {
    let a: Channel[T] = channel(1)
    let b: Channel[List[T]] = channel(1)
    spawn relay(a, b, x)
    a.send(x)
    var r = b.recv().unwrap()
    r.push(x)
    let _ = r.pop()
    return r.par_map(fn(y) => y)[0]
}
fn pick[T](c: bool, a: T, b: T) -> T {
    if c { return a }
    return b
}
fn put[T](inout a: T, b: T) -> T {
    let old = a
    a = b
    return old
}
fn swap2[T](inout a: T, inout b: T) {
    let t = a
    a = b
    b = t
}
fn addto[T](inout xs: List[T], x: T) -> int {
    xs.push(x)
    return xs.len
}
fn apply[T](f: fn(T) -> T, x: T) -> T { return f(x) }
fn same[T](x: T) -> T { return x }
fn first[T](xs: List[T]) -> Option[T] {
    let x = xs.get(0)?
    return some(x)
}
struct Box[T] { v: T, l: List[T] }
fn Box[T].put(inout self, v: T) -> T {
    let old = self.v
    self.l.push(old)
    self.v = v
    return old
}
fn boxed[T](x: T, y: T) -> List[T] {
    var b = Box(v: x, l: [])
    let c = b
    let _ = b.put(y)
    let _ = b.put(c.v)
    return b.l + c.l + [b.v]
}
"""


class Panic(Exception):
    pass


class Big(Exception):
    pass


class Ret(Exception):
    pass


class Brk(Exception):
    pass


class Cont(Exception):
    pass


def u64(v):
    v &= (1 << 64) - 1
    return v - (1 << 64) if v >> 63 else v


def over(v, op):
    if not MIN <= v <= MAX:
        raise Panic(f"butun son to'lib ketdi: `{op}`")
    return v


def div(a, b):
    n = abs(a) // abs(b)
    return n if (a < 0) == (b < 0) else -n


def oob(i, n):
    raise Panic(f"indeks chegaradan tashqarida: {i}, uzunlik {n}")


def fdiv(a, b):
    if b == 0:
        if a == 0 or a != a:
            return math.nan
        return math.copysign(math.inf, a) * math.copysign(1.0, b)
    return a / b


def bl(s):
    return len(s.encode())


class Prog:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.structs = []  # [tiplar]
        self.enums = []  # [[tiplar], ...]
        self.fns = []
        self.out = []
        self.size = 0
        self.steps = 0
        self.n = 0
        self.lgn = 0
        self.wild = self.r.random() < 0.3  # panic bo'lishi mumkin bo'lgan ifodalar ham
        self.decls()

    # ---- Tiplar ----

    def decls(self):
        r = self.r
        ns, ne = r.randint(1, 4), r.randint(1, 3)
        self.ns, self.ne = ns, ne
        self.enums = [None] * ne
        for i in range(ns):
            self.structs.append([self.ty(2, lo=i) for _ in range(r.randint(1, 4))])
        for i in range(ne):
            vs = [[self.ty(2, rec=True) for _ in range(r.randint(0, 3))] for _ in range(r.randint(1, 4))]
            # Kamida bitta variant enumlarsiz qurilsin.
            vs.insert(r.randint(0, len(vs)), [r.choice([I, S, F]) for _ in range(r.randint(0, 1))])
            self.enums[i] = vs
        # Ba'zi maydonlarning boshlang'ich qiymati: (matn, qiymat) yoki None.
        self.defaults = [[self.default(t) if r.random() < 0.4 else None for t in f] for f in self.structs]

    def default(self, t):
        r = self.r
        if t == I:
            v = r.choice([0, 1, -7, MAX])
            return str(v), v
        if t == F:
            v = r.choice([0.5, -1.5])
            return repr(v), v
        if t == B:
            return r.choice([("true", True), ("false", False)])
        if t == S:
            return r.choice([('""', ""), ('"a b"', "a b"), ('"""{x}\\"""', "{x}\\")])
        return {"list": ("[]", ()), "map": ("{}", ()), "opt": ("none", ())}.get(t[0])

    def ty(self, d, lo=None, rec=False):
        """lo: struct faqat o'zidan oldingi structlarni qiymat bo'yicha oladi."""
        r = self.r
        k = r.random()
        if d == 0 or k < 0.35:
            return r.choice([I, I, S, S, F, B])
        if k < 0.52:
            return ("list", self.ty(d - 1, lo, rec))
        if k < 0.64:
            return ("map", self.key(), self.ty(d - 1, lo, rec))
        if k < 0.72:
            return ("opt", self.ty(d - 1, lo, rec))
        if k < 0.76:
            return ("res", self.ty(d - 1, lo, rec))
        hi = len(self.structs) if lo is None else lo
        if k < 0.88 and hi:
            return ("s", r.randrange(hi))
        if lo is None:
            return ("e", r.randrange(self.ne))
        return S

    def key(self):
        ks = [I, S, S, B, ("opt", I)] + [("s", i) for i in range(len(self.structs))] + [("e", i) for i in range(self.ne)]
        return self.r.choice([t for t in ks if self.hashes(t)])

    def hashes(self, t, seen=()):
        if isinstance(t, str) or t in seen:
            return t != F
        if t[0] == "opt":
            return self.hashes(t[1], seen)
        if t[0] == "s":
            return all(self.hashes(x, seen + (t,)) for x in self.structs[t[1]])
        # Tiplar hali yaratilayotgan bo'lsa enum kalit bo'lmaydi.
        vs = self.enums[t[1]] if t[0] == "e" else None
        return bool(vs) and all(self.hashes(x, seen + (t,)) for v in vs for x in v)

    def rv(self, t):
        if isinstance(t, str):
            return t
        k = t[0]
        if k == "list":
            return f"List[{self.rv(t[1])}]"
        if k == "map":
            return f"Map[{self.rv(t[1])}, {self.rv(t[2])}]"
        if k == "opt":
            return f"Option[{self.rv(t[1])}]"
        if k == "res":
            return f"Result[{self.rv(t[1])}]"
        return f"S{t[1]}" if k == "s" else f"E{t[1]}"

    # ---- Qiymatlar ----

    def show(self, t, v, top=False):
        if t == I:
            return str(v)
        if t == F:
            return repr(v)
        if t == B:
            return "true" if v else "false"
        if t == S:
            if top:
                return v
            for a, b in (("\\", "\\\\"), ('"', '\\"'), ("\n", "\\n"), ("\t", "\\t"), ("\r", "\\r")):
                v = v.replace(a, b)
            return f'"{v}"'
        k = t[0]
        if k == "list":
            return "[" + ", ".join(self.show(t[1], x) for x in v) + "]"
        if k == "map":
            return "{" + ", ".join(self.show(t[1], a) + ": " + self.show(t[2], b) for a, b in v) + "}"
        if k == "opt":
            return f"some({self.show(t[1], v[0])})" if v else "none"
        if k == "res":
            if v[0] == "ok":
                return f"ok({self.show(t[1], v[1])})"
            return f"err(Error(message: {self.show(S, v[1])}))"
        if k == "s":
            return f"S{t[1]}(" + ", ".join(f"f{i}: {self.show(x, y)}" for i, (x, y) in enumerate(zip(self.structs[t[1]], v))) + ")"
        n, ps = v[0], self.enums[t[1]][v[0]]
        return f"v{n}" + ("(" + ", ".join(self.show(x, y) for x, y in zip(ps, v[1:])) + ")" if ps else "")

    def eq(self, t, a, b):
        if isinstance(t, str):
            return a == b
        k = t[0]
        if k == "list":
            return len(a) == len(b) and all(self.eq(t[1], x, y) for x, y in zip(a, b))
        if k == "map":
            if len(a) != len(b):
                return False
            d = dict(b)
            return all(x in d and self.eq(t[2], y, d[x]) for x, y in a)
        if k == "opt":
            return len(a) == len(b) and (not a or self.eq(t[1], a[0], b[0]))
        if k == "res":
            return a[0] == b[0] and (a[1] == b[1] if a[0] == "err" else self.eq(t[1], a[1], b[1]))
        if k == "s":
            return all(self.eq(x, y, z) for x, y, z in zip(self.structs[t[1]], a, b))
        return a[0] == b[0] and all(self.eq(x, y, z) for x, y, z in zip(self.enums[t[1]][a[0]], a[1:], b[1:]))

    def weight(self, v):
        if isinstance(v, tuple):
            return 1 + sum(map(self.weight, v))
        return 1 + (len(v) // 8 if isinstance(v, str) else 0)

    def chk(self, v):
        self.steps += 1
        if self.steps > 60000 or (isinstance(v, (tuple, str)) and self.weight(v) > 1500):
            raise Big
        return v

    def print(self, s):
        self.out.append(s)
        self.size += len(s)
        if self.size > 200000:
            raise Big

    def program(self):
        r = self.r
        text = [PRE]
        for i, f in enumerate(self.structs):
            text.append(f"struct S{i} {{ " + ", ".join(f"f{k}: {self.rv(t)}" + (f" = {q[0]}" if q else "") for k, (t, q) in enumerate(zip(f, self.defaults[i]))) + " }")
        for i, vs in enumerate(self.enums):
            vs = [f"v{k}" + ("(" + ", ".join(map(self.rv, p)) + ")" if p else "") for k, p in enumerate(vs)]
            text.append(f"enum E{i} {{ " + ", ".join(vs) + " }")
        for i in range(r.randint(2, 6)):
            text.append(self.function(i))
        g = Fn(self, None)
        body, run = g.block(0, r.randint(10, 24), False, main=True)
        text.append("fn main() {\n" + body + "}\n")
        code, err = 0, ""
        try:
            run({})
        except Panic as e:
            code, err = 101, "panic: " + str(e)
        except Ret:
            pass
        return "\n".join(text), "".join(x + "\n" for x in self.out), code, err

    def function(self, i):
        r = self.r
        ps = [(f"p{k}", self.ty(2), r.random() < 0.35) for k in range(r.randint(0, 4))]
        ret = self.ty(2)
        if r.random() < 0.4:
            ret = (r.choice(["opt", "res"]), ret)
        g = Fn(self, ret)
        g.scopes = [[(n, t, m) for n, t, m in ps]]
        body, run = g.block(0, r.randint(1, 7), False)
        e = g.expr(ret, 0, True)
        sig = ", ".join(("inout " if m else "") + f"{n}: {self.rv(t)}" for n, t, m in ps)

        def call(vals):
            env = dict(zip((p[0] for p in ps), vals))
            self.steps += 5
            try:
                run(env)
                v = e[1](env)
            except Ret as x:
                v = x.args[0]
            return v, [env[n] for n, _, m in ps if m]

        self.fns.append((f"fn{i}", ps, ret, call))
        return f"fn fn{i}({sig}) -> {self.rv(ret)} {{\n{body}    return {e[0]}\n}}"


SAMPLE = ["", "a", "ab", "b", "o'zbek", "ўзбек", "é", "😀x", 'q"t', "a\\b", "t\ta", "n\nn", "zz zz", "-12", "3.5", "x" * 30]
FLOATS = [0.0, 1.0, 0.1, 2.5, 1e16, 1e-5, 123456789.125, 1e300, 5e-324, 0.3, 1 / 3, 1e15, 999999999999999.9, 2.0**60]


class Fn:
    """Bitta funksiya tanasi. Ifoda: (matn, env -> qiymat)."""

    def __init__(self, p, ret):
        self.p, self.r, self.ret = p, p.r, ret
        self.scopes = [[]]
        self.refs = True

    def vars(self, t, mut=False):
        seen, out = set(), []
        for s in reversed(self.scopes):
            for n, ty, m in s:
                if n not in seen and ty == t and (m or not mut):
                    out.append(n)
                seen.add(n)
        return out

    def fresh(self, t, mut):
        self.p.n += 1
        n = f"x{self.p.n}"
        self.scopes[-1].append((n, t, mut))
        return n

    # ---- Joylar: (matn, prep(env) -> qadamlar, tip, asosiy nom) ----

    def places(self, t, mut, d):
        """Barcha ko'rinadigan o'zgaruvchilardan `t` tipli joylar."""
        r, p = self.r, self.p
        out = []
        for s in self.scopes:
            for n, ty, m in s:
                if mut and not m:
                    continue
                self.walk(n, ty, [], t, out, 0)
        if not out:
            return None
        n, path = r.choice(out)
        text, steps = n, []
        for kind, k in path:
            if kind == "f":
                text += f".f{k}"
                steps.append(lambda e, k=k: ("f", k))
            elif kind == "i":
                i = self.idx(d)
                text += f"[{i[0]}]"
                steps.append(lambda e, i=i: ("i", i[1](e)))
            else:
                i = self.expr(k, d + 2, True)
                text += f"[{i[0]}]"
                steps.append(lambda e, i=i, k=k: ("k", i[1](e)))
        return text, (lambda e: [s(e) for s in steps]), n, bool(path) and path[-1][0], steps

    def walk(self, n, ty, path, t, out, d):
        if ty == t:
            out.append((n, path))
        if d > 2 or isinstance(ty, str):
            return
        if ty[0] == "s":
            for k, f in enumerate(self.p.structs[ty[1]]):
                self.walk(n, f, path + [("f", k)], t, out, d + 1)
        elif ty[0] == "list" and self.p.wild:
            self.walk(n, ty[1], path + [("i", 0)], t, out, d + 1)
        elif ty[0] == "map" and self.p.wild:
            self.walk(n, ty[2], path + [("k", ty[1])], t, out, d + 1)

    def idx(self, d):
        if self.r.random() < 0.9:
            i = self.r.choice([0, 0, 0, 1])
            return str(i), lambda e: i
        return self.expr(I, d + 2)

    def get(self, v, path):
        for k, i in path:
            if k == "f":
                v = v[i]
            elif k == "i":
                if not 0 <= i < len(v):
                    oob(i, len(v))
                v = v[i]
            else:
                v = self.find(v, i)
        return v

    def read(self, v, steps, e):
        """O'qishda har indeks oldingisi olingandan keyin hisoblanadi."""
        for s in steps:
            v = self.get(v, [s(e)])
        return v

    def find(self, m, k):
        for a, b in m:
            if a == k:
                return b
        raise Panic("Map'da bunday kalit yo'q")

    def set(self, v, path, x, insert=False):
        if not path:
            return x
        (k, i), rest = path[0], path[1:]
        if k == "f":
            return v[:i] + (self.set(v[i], rest, x, insert),) + v[i + 1 :]
        if k == "i":
            if not 0 <= i < len(v):
                oob(i, len(v))
            return v[:i] + (self.set(v[i], rest, x, insert),) + v[i + 1 :]
        if insert and not rest:
            return mset(v, i, x)
        self.find(v, i)
        return tuple((a, self.set(b, rest, x, insert) if a == i else b) for a, b in v)

    def store(self, e, pl, steps, v, insert=False):
        e[pl[2]] = self.p.chk(self.set(e[pl[2]], steps, v, insert))

    # ---- Ifodalar ----

    def lit(self, t, d, ctx):
        r, p = self.r, self.p
        if t == I:
            v = r.choice([0, 1, 2, 3, 5, 7, 10, 63, 100, r.randint(0, 999)] + ([MAX, MAX - 1, 1 << 40] if p.wild else []))
            if r.random() < 0.2 and v:
                return f"(-{v})", lambda e: -v
            return str(v), lambda e: v
        if t == F:
            v = r.choice(FLOATS)
            return repr(v).replace("e+", "e"), lambda e: v
        if t == B:
            v = r.random() < 0.5
            return str(v).lower(), lambda e: v
        if t == S:
            v = r.choice(SAMPLE)
            if r.random() < 0.2 and v.isprintable() and '"""' not in v:
                return f'"""{v}"""', lambda e: v
            s = v.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n").replace("\t", "\\t")
            return f'"{s}"', lambda e: v
        k = t[0]
        x = lambda t: self.expr(t, d + 1, True)
        if k == "list":
            n = r.randint(0 if ctx else 1, 3 if d < 3 else 1)
            xs = [self.expr(t[1], d + 1, ctx) for _ in range(n)]
            return "[" + ", ".join(a[0] for a in xs) + "]", lambda e: tuple([a[1](e) for a in xs])
        if k == "map":
            n = r.randint(0 if ctx else 1, 3 if d < 3 else 1)
            xs = [(self.expr(t[1], d + 2, ctx), self.expr(t[2], d + 1, ctx)) for _ in range(n)]

            def run(e):
                vs = [(a[1](e), b[1](e)) for a, b in xs]
                m = ()
                for a, b in vs:
                    m = mset(m, a, b)
                return m

            return "{" + ", ".join(f"{a[0]}: {b[0]}" for a, b in xs) + "}", run
        if k == "opt":
            if ctx and r.random() < 0.25:
                return "none", lambda e: ()
            a = self.expr(t[1], d + 1, ctx)
            return f"some({a[0]})", lambda e: (a[1](e),)
        if k == "res":
            if ctx and r.random() < 0.25:
                a = self.expr(S, d + 1)
                return f"err({a[0]})", lambda e: ("err", a[1](e))
            a = self.expr(t[1], d + 1, ctx)
            return f"ok({a[0]})", lambda e: ("ok", a[1](e))
        if k == "s":
            fs = p.structs[t[1]]
            free = p.defaults[t[1]]
            order = [i for i in range(len(fs)) if not free[i] or r.random() < 0.5]
            r.shuffle(order)
            xs = [(i, x(fs[i])) for i in order]

            def run(e):
                v = [q and q[1] for q in free]
                for i, a in xs:
                    v[i] = a[1](e)
                return tuple(v)

            return f"S{t[1]}(" + ", ".join(f"f{i}: {a[0]}" for i, a in xs) + ")", run
        vs = p.enums[t[1]]
        ok = [i for i, q in enumerate(vs) if d < 3 or all(isinstance(a, str) for a in q)]
        i = r.choice(ok)
        xs = [x(q) for q in vs[i]]
        text = f"E{t[1]}.v{i}" + ("(" + ", ".join(a[0] for a in xs) + ")" if xs else "")
        return text, lambda e: (i,) + tuple([a[1](e) for a in xs])

    def expr(self, t, d, ctx=False):
        r = self.r
        x = self.raw(t, d, ctx)
        chk = self.p.chk
        if r.random() < 0.06 and d < 4 and "#" not in x[0][:3]:
            self.p.lgn += 1
            n = self.p.lgn
            # Generik argument: tip kontekstdan ma'lum bo'lmasa bo'sh literal xato beradi.
            y = self.raw(t, d + 1, False)

            def run(e):
                v = y[1](e)
                self.p.print(f"# {n}")
                return v

            return f"lg({n}, {y[0]})", run
        return x[0], lambda e: chk(x[1](e))

    def raw(self, t, d, ctx):
        r, p = self.r, self.p
        k = r.random()
        if d > 4 or k < 0.18:
            return self.lit(t, d, ctx)
        if k < 0.42:
            pl = self.places(t, False, d)
            if pl:
                return pl[0], lambda e: self.read(e[pl[2]], pl[4], e)
        x = lambda t, c=False: self.expr(t, d + 1, c)
        if k < 0.75:
            # Har tipga yaraydigan yo'llar.
            c = r.randint(0, 19)
            if c == 0:
                a, b, q = x(B), x(t, ctx), x(t, ctx)
                return f"(if {a[0]} {{ {b[0]} }} else {{ {q[0]} }})", lambda e: b[1](e) if a[1](e) else q[1](e)
            if c == 1:
                a = x(t)
                f = r.choice(["thru", "same", "thru", "far"])
                return f"{f}({a[0]})", a[1]
            if c == 2:
                a, b, q = x(B), x(t), x(t)

                def run(e):
                    c, m, n = a[1](e), b[1](e), q[1](e)
                    return m if c else n

                return f"pick({a[0]}, {b[0]}, {q[0]})", run
            if c == 3 and self.refs:
                pl = self.places(t, True, d)
                if pl:
                    b = x(t)

                    def run(e):
                        st = pl[1](e)
                        v = b[1](e)
                        old = self.get(e[pl[2]], st)
                        self.store(e, pl, st, v)
                        return old

                    return f"put(&{pl[0]}, {b[0]})", run
            if c == 4:
                a, b = x(("opt", t)), x(t)

                def run(e):
                    o, q = a[1](e), b[1](e)
                    return o[0] if o else q

                return f"{a[0]}.or_else({b[0]})", run
            if c == 5:
                a, b, i = x(("list", t)), x(t), r.randint(0, 1)

                def run(e):
                    l, q = a[1](e), b[1](e)
                    return l[i] if i < len(l) else q

                return f"{a[0]}.get({i}).or_else({b[0]})", run
            if c == 6:
                kt = p.key()
                a, b, q = x(("map", kt, t)), x(kt), x(t)

                def run(e):
                    m, k, v = a[1](e), b[1](e), q[1](e)
                    return next((y for z, y in m if z == k), v)

                return f"{a[0]}.get_or({b[0]}, {q[0]})", run
            if c == 7 and self.ret and self.ret[0] in ("opt", "res") and d < 4:
                a = x((self.ret[0], t))

                def run(e):
                    v = a[1](e)
                    if self.ret[0] == "opt":
                        if not v:
                            raise Ret(())
                        return v[0]
                    if v[0] == "err":
                        raise Ret(v)
                    return v[1]

                return f"{a[0]}?", run
            if c in (8, 9) and p.fns:
                fs = [f for f in p.fns if f[2] == t]
                if fs:
                    y = self.call(r.choice(fs), d)
                    if y:
                        return y
            if c in (10, 11):
                for i, f in r.sample(list(enumerate(p.structs)), len(p.structs)):
                    js = [j for j, q in enumerate(f) if q == t]
                    if js:
                        a, j = x(("s", i)), r.choice(js)
                        return f"{a[0]}.f{j}", lambda e: a[1](e)[j]
            if c in (12, 13):
                return self.match(t, d, ctx)
            if c in (18, 19):
                fs = [(n, q[1]) for s in self.scopes for n, q, _ in s if q[0] == "fn" and q[2] == t]
                if fs and r.random() < 0.8:
                    n, q = r.choice(fs)
                    a = x(q, True)
                    return f"{n}({a[0]})", lambda e: [f := e[n], f(a[1](e))][1]
                if d < 3:
                    q = p.ty(1)
                    f, a = self.closure(q, t, 2), x(q, True)
                    return f"{f[0]}({a[0]})", lambda e: [g := f[1](e), g(a[1](e))][1]
            if c == 14:
                a, b, i = x(t), x(t), r.randint(0, 2)
                return f"boxed({a[0]}, {b[0]})[{i}]", lambda e: [f := a[1](e), g := b[1](e)] and (f, g, f)[i]
            if c == 15:
                a, b = x(("list", t)), x(t)

                def run(e):
                    l, q = a[1](e), b[1](e)
                    return (l + (q,))[0]

                return f"({a[0]} + [{b[0]}])[0]", run
            if c == 16:
                a = x(t)
                return f"some({a[0]}).unwrap()", a[1]
            if c == 17:
                a = x(t)
                return f"apply(same, {a[0]})", a[1]
        f = getattr(self, "e_" + (t if isinstance(t, str) else t[0]))
        return f(t, d, ctx, x) or self.lit(t, d, ctx)

    def closure(self, q, t, depth):
        """Nomsiz funksiya: tashqi nomlarning o'zgarmas nusxasini ko'radi."""
        r, p = self.r, self.p
        g = Fn(p, t)
        p.n += 1
        a = f"a{p.n}"
        g.scopes = [[(n, ty, False) for n, ty, _ in s] for s in self.scopes] + [[(a, q, False)]]
        body, run = g.block(depth, r.randint(0, 3), False)
        v = g.expr(t, 1, True)

        def make(e):
            env = dict(e)

            def go(x):
                # Har chaqiruv o'z nusxasida: ichki `var` lar keyingisiga o'tmaydi.
                own = {**env, a: x}
                p.steps += 5
                try:
                    run(own)
                    return v[1](own)
                except Ret as y:
                    return y.args[0]

            return go

        ind = "    " * (depth + 1)
        return f"fn({a}: {p.rv(q)}) -> {p.rv(t)} {{\n{body}{ind}return {v[0]}\n{ind[4:]}}}", make

    def arrow(self, q, t, d):
        """Qisqa closure: parametr tipi ko'pincha yozilmaydi, natijasi ifodadan olinadi."""
        r, p = self.r, self.p
        g = Fn(p, None)
        p.n += 1
        a = f"a{p.n}"
        g.scopes = [[(n, ty, False) for n, ty, _ in s] for s in self.scopes] + [[(a, q, False)]]
        v = g.expr(t, d + 1)

        def make(e):
            env = dict(e)

            def go(x):
                p.steps += 2
                return v[1]({**env, a: x})

            return go

        return f"fn({a}{': ' + p.rv(q) if r.random() < 0.2 else ''}) => {v[0]}", make

    def over(self, x, q, t, d, name, run):
        """`ro'yxat.name(closure)`: `run(qiymatlar, funksiya)`."""
        a = x(("list", q))
        f = self.arrow(q, t, d)

        def go(e):
            l = a[1](e)
            return run(l, f[1](e))

        return f"{a[0]}.{name}({f[0]})", go

    def call(self, f, d):
        name, ps, _, run = f
        args, used = [], set()
        for _, t, m in ps:
            if m:
                pl = self.places(t, True, d) if self.refs else None
                if not pl or pl[2] in used:
                    return None
                used.add(pl[2])
                args.append(("&" + pl[0], pl, True))
            else:
                a = self.expr(t, d + 1, True)
                args.append((a[0], a, False))

        def go(e):
            vs = [(a[1](e), m) for _, a, m in args]
            vals = [self.get(e[a[2]], v) if m else v for (v, m), (_, a, _) in zip(vs, args)]
            r, outs = run(vals)
            it = iter(outs)
            for (v, m), (_, a, _) in zip(vs, args):
                if m:
                    self.store(e, a, v, next(it))
            return r

        return f"{name}(" + ", ".join(a[0] for a in args) + ")", go

    # ---- match ----

    def pat(self, t, d, binds):
        """(matn, sinov(qiymat, env) -> bool, shakl). Bog'langan nomlar `binds` ga; shakl: None yoki (belgi, ichkilar)."""
        r, p = self.r, self.p
        k = r.random()
        if k < 0.2:
            return "_", lambda v, e: True, None
        if k < 0.5 or d > 2 or t == F or (not isinstance(t, str) and t[0] in ("list", "map", "s")):
            p.n += 1
            n = f"x{p.n}"
            binds.append((n, t, False))

            def f(v, e):
                e[n] = v
                return True

            return n, f, None
        if isinstance(t, str):
            a = self.lit(t, 9, False)
            v0 = a[1]({})
            return a[0].strip("()"), lambda v, e: v == v0, (v0, [])
        if t[0] == "opt":
            if r.random() < 0.3:
                return "none", lambda v, e: v == (), ("none", [])
            q = self.pat(t[1], d + 1, binds)
            return f"some({q[0]})", lambda v, e: len(v) == 1 and q[1](v[0], e), ("some", [q[2]])
        if t[0] == "res":
            if r.random() < 0.3:
                return "err(_)", lambda v, e: v[0] == "err", ("err", [None])
            q = self.pat(t[1], d + 1, binds)
            return f"ok({q[0]})", lambda v, e: v[0] == "ok" and q[1](v[1], e), ("ok", [q[2]])
        i = r.randrange(len(p.enums[t[1]]))
        qs = [self.pat(x, d + 1, binds) for x in p.enums[t[1]][i]]
        text = f"v{i}" + ("(" + ", ".join(q[0] for q in qs) + ")" if qs else "")
        return text, lambda v, e: v[0] == i and all([q[1](a, e) for q, a in zip(qs, v[1:])]), (i, [q[2] for q in qs])

    def ctors(self, t):
        """Tipning barcha belgilari: {belgi: ichki tiplar}; cheksiz bo'lsa None."""
        if t == B:
            return {True: [], False: []}
        if isinstance(t, str) or t[0] in ("list", "map", "s"):
            return None
        if t[0] == "opt":
            return {"none": [], "some": [t[1]]}
        if t[0] == "res":
            return {"ok": [t[1]], "err": [S]}
        return dict(enumerate(self.p.enums[t[1]]))

    def useful(self, rows, q, ts):
        """`q` qatori `rows` qamramagan biror qiymatni ushlaydimi (kompilyator E0505 beradi)."""
        if not q:
            return not rows
        cs = self.ctors(ts[0])

        def into(c, sub):
            keep = [(w[0][1] if w[0] else [None] * len(sub)) + w[1:] for w in rows if w[0] is None or w[0][0] == c]
            return self.useful(keep, (q[0][1] if q[0] else [None] * len(sub)) + q[1:], sub + ts[1:])

        if q[0]:
            return into(q[0][0], cs[q[0][0]] if cs else [])
        if cs and all(any(w[0] and w[0][0] == c for w in rows) for c in cs):
            return any(into(c, sub) for c, sub in cs.items())
        return self.useful([w[1:] for w in rows if w[0] is None], q[1:], ts[1:])

    def arms(self, t, make):
        """Shoxlar: hammasi qamralmagan bo'lsa oxirgisi `_`."""
        out, rows = [], []
        for _ in range(self.r.randint(1, 4)):
            binds = []
            q = self.pat(t, 0, binds)
            if q[2] is None or not self.useful(rows, [q[2]], [t]):
                continue
            rows.append([q[2]])
            self.scopes.append(list(binds))
            out.append((q, make()))
            self.scopes.pop()
        if self.useful(rows, [None], [t]):
            out.append((("_", lambda v, e: True), make()))
        return out

    def scrut(self):
        r, p = self.r, self.p
        k = r.random()
        if k < 0.6:
            return ("e", r.randrange(p.ne))
        if k < 0.85:
            return (r.choice(["opt", "res"]), r.choice([I, S, ("e", r.randrange(p.ne)), ("opt", I)]))
        return r.choice([I, S, B])

    def match(self, t, d, ctx):
        s = self.scrut()
        a = self.expr(s, d + 1)
        arms = self.arms(s, lambda: self.expr(t, d + 2, ctx))

        def run(e):
            v = a[1](e)
            for q, b in arms:
                if q[1](v, e):
                    return b[1](e)

        return f"(match {a[0]} {{\n" + "\n".join(f"{q[0]} => {b[0]}" for q, b in arms) + "\n})", run

    # ---- Tipga xos ifodalar ----

    def e_int(self, t, d, ctx, x):
        r, p = self.r, self.p
        if d < 4 and r.random() < 0.05:
            return self.over(x, p.ty(1), B, d, "count", lambda l, f: sum(map(f, l)))
        k = r.randint(0, 17)
        if k <= 5:
            op = r.choice("+-*+-/%&|^") if r.random() < 0.85 else r.choice(["<<", ">>"])
            a, b = x(I), x(I)
            if op in "+-*" and (not p.wild or r.random() < 0.6):
                f = {"+": lambda u, v: u + v, "-": lambda u, v: u - v, "*": lambda u, v: u * v}[op]

                def run(e):
                    u, v = a[1](e), b[1](e)
                    w = over(f(over_rem(u), over_rem(v)), op)
                    return w

                over_rem = lambda v: v - div(v, 9973) * 9973
                return f"(({a[0]} % 9973) {op} ({b[0]} % 9973))", run

            def run(e):
                u, v = a[1](e), b[1](e)
                if op in "/%":
                    if v == 0:
                        raise Panic("nolga bo'lish")
                    return over(div(u, v), "/") if op == "/" else u - div(u, v) * v
                if op in ("<<", ">>"):
                    if not 0 <= v <= 63:
                        raise Panic("siljish 0..63 oralig'ida bo'lishi kerak")
                    return u64(u << v) if op == "<<" else u >> v
                if op in "+-*":
                    return over({"+": u + v, "-": u - v, "*": u * v}[op], op)
                return {"&": u & v, "|": u | v, "^": u ^ v}[op]

            if op in ("/", "%") and not p.wild:
                n = r.choice([-7, -1, 1, 2, 3, 10]) if op == "%" else r.choice([-7, 1, 2, 3, 10])
                b = (f"({n})", lambda e: n)
            if op in ("<<", ">>") and not p.wild:
                n = r.choice([0, 1, 5, 62, 63])
                b = (str(n), lambda e: n)
            return f"({a[0]} {op} {b[0]})", run
        if k == 6:
            a, b = x(I), x(I)
            f = r.choice(["min", "max", "wrap_add", "wrap_mul"])
            fn = {"min": min, "max": max, "wrap_add": lambda u, v: u64(u + v), "wrap_mul": lambda u, v: u64(u * v)}[f]

            def run(e):
                u, v = a[1](e), b[1](e)
                return fn(u, v)

            return f"{f}({a[0]}, {b[0]})", run
        if k == 7:
            a = x(I)
            if r.random() < 0.5:
                return f"abs({a[0]})", lambda e: over(abs(a[1](e)), "-")
            return f"~{a[0]}" if a[0][0] != "-" else f"~({a[0]})", lambda e: ~a[1](e)
        if k in (8, 9):
            a = x(("list", r.choice([I, S, p.ty(1)])))
            return f"{a[0]}.len", lambda e: len(a[1](e))
        if k == 10:
            a = x(S)
            return f"{a[0]}.len", lambda e: bl(a[1](e))
        if k == 11:
            a = x(("map", p.key(), r.choice([I, S])))
            return f"{a[0]}.len", lambda e: len(a[1](e))
        if k == 12 and self.refs:
            y = r.choice([I, S, p.ty(1)])
            pl = self.places(("list", y), True, d)
            if pl:
                a = x(y, True)

                def run(e):
                    st = pl[1](e)
                    v = a[1](e)
                    l = self.get(e[pl[2]], st) + (v,)
                    self.store(e, pl, st, l)
                    return len(l)

                return f"addto(&{pl[0]}, {a[0]})", run
        if k == 13:
            a, b = x(S), x(S)

            def run(e):
                u, v = a[1](e), b[1](e)
                i = u.encode().find(v.encode())
                return i

            return f"{a[0]}.find({b[0]}).or_else(-1)", run
        if k == 14:
            y = r.choice([I, S, p.ty(1)])
            a, b = x(("list", y)), x(y)

            def run(e):
                u, v = a[1](e), b[1](e)
                return next((i for i, w in enumerate(u) if self.p.eq(y, w, v)), -1)

            return f"{a[0]}.index_of({b[0]}).or_else(-1)", run
        if k == 15:
            a = x(S)

            def run(e):
                s = a[1](e)
                q = s[1:] if s[:1] in ("+", "-") else s
                if q.isascii() and q.isdigit() and MIN <= int(s) <= MAX:
                    return int(s)
                return 5

            return f"{a[0]}.to_int().or_else(5)", run
        if k == 16:
            a = x(F)

            def run(e):
                return toint(a[1](e))

            if p.wild:
                return f"int({a[0]})", run
            return f"int(min(max({a[0]}, -9000.0), 9000.0))", lambda e: toint(nmin(nmax(a[1](e), -9000.0), 9000.0))
        return None

    def e_float(self, t, d, ctx, x):
        r = self.r
        k = r.randint(0, 6)
        a, b = x(F), x(F)
        if k < 4:
            op = r.choice("+-*/")

            def run(e):
                u, v = a[1](e), b[1](e)
                w = u + v if op == "+" else u - v if op == "-" else u * v if op == "*" else fdiv(u, v)
                return w

            return f"({a[0]} {op} {b[0]})", run
        if k == 4:
            a = x(I)
            return f"float({a[0]})", lambda e: float(a[1](e))
        if k == 5:
            return f"abs({a[0]})", lambda e: abs(a[1](e))
        a = x(S)

        def run(e):
            s = a[1](e)
            try:
                return float(s) if s.strip() == s and s and s[0] in "+-.0123456789" and "_" not in s and s.isascii() else 0.5
            except ValueError:
                return 0.5

        return f"{a[0]}.to_float().or_else(0.5)", run

    def e_bool(self, t, d, ctx, x):
        r, p = self.r, self.p
        if d < 4 and r.random() < 0.12:
            return self.over(x, p.ty(1), B, d, *r.choice([("any", lambda l, f: any(map(f, l))), ("all", lambda l, f: all(map(f, l)))]))
        k = r.randint(0, 9)
        if k < 3:
            a, b = x(B), x(B)
            if r.random() < 0.5:
                return f"({a[0]} and {b[0]})", lambda e: a[1](e) and b[1](e)
            return f"({a[0]} or {b[0]})", lambda e: a[1](e) or b[1](e)
        if k == 3:
            a = x(B)
            return f"(not {a[0]})", lambda e: not a[1](e)
        if k < 6:
            y = p.ty(2)
            a, b = x(y), x(y)
            ne = r.random() < 0.3

            def run(e):
                u, v = a[1](e), b[1](e)
                return p.eq(y, u, v) != ne

            return f"({a[0]} {'!=' if ne else '=='} {b[0]})", run
        if k < 8:
            y = r.choice([I, F, S])
            a, b = x(y), x(y)
            op = r.choice(["<", "<=", ">", ">="])

            def run(e):
                u, v = a[1](e), b[1](e)
                return {"<": u < v, "<=": u <= v, ">": u > v, ">=": u >= v}[op]

            return f"({a[0]} {op} {b[0]})", run
        if k == 8:
            a, b = x(S), x(S)
            f = r.choice(["contains", "starts_with", "ends_with"])

            def run(e):
                u, v = a[1](e), b[1](e)
                return v in u if f == "contains" else u.startswith(v) if f == "starts_with" else u.endswith(v)

            return f"{a[0]}.{f}({b[0]})", run
        kt = p.key()
        a, b = x(("map", kt, p.ty(1))), x(kt)

        def run(e):
            u, v = a[1](e), b[1](e)
            return any(k == v for k, _ in u)

        return f"{a[0]}.has({b[0]})", run

    def e_str(self, t, d, ctx, x):
        r, p = self.r, self.p
        if r.random() < 0.06:
            a, n, left = x(S), r.randint(-1, 9), r.random() < 0.5
            q = r.choice(["0", " ", "ў"])
            return f'{a[0]}.pad_{"left" if left else "right"}({n}, "{q}")', lambda e: a[1](e).rjust(n, q) if left else a[1](e).ljust(n, q)
        k = r.randint(0, 11)
        if k < 3:
            a, b = x(S), x(S)

            def run(e):
                u, v = a[1](e), b[1](e)
                return u + v

            return f"({a[0]} + {b[0]})", run
        if k < 6:
            y = [p.ty(2) for _ in range(r.randint(1, 3))]
            xs = [x(q) for q in y]
            if any("\n" in a[0] for a in xs):  # Satr ichidagi ifoda bir qatorda bo'ladi.
                a = xs[0]
                return f"str({a[0]})", lambda e: p.show(y[0], a[1](e), True)
            return (
                '"' + "~".join("{" + a[0] + "}" for a in xs) + '"',
                lambda e: "~".join([p.show(q, v, True) for q, v in zip(y, [a[1](e) for a in xs])]),
            )
        a = x(S)
        if k == 6:
            up = r.random() < 0.5
            tr = str.maketrans("abcdefghijklmnopqrstuvwxyz", "ABCDEFGHIJKLMNOPQRSTUVWXYZ")
            lo = str.maketrans("ABCDEFGHIJKLMNOPQRSTUVWXYZ", "abcdefghijklmnopqrstuvwxyz")
            return f"{a[0]}.{'upper' if up else 'lower'}()", lambda e: a[1](e).translate(tr if up else lo)
        if k == 7:
            return f"{a[0]}.trim()", lambda e: a[1](e).strip(" \t\n\v\f\r")
        if k == 8:
            q, b = r.choice(["a", "zz", "é", "x"]), x(S)

            def run(e):
                u, v = a[1](e), b[1](e)
                return u.replace(q, v)

            return f'{a[0]}.replace("{q}", {b[0]})', run
        if k == 9:
            n = r.randint(0, 3)
            return f"{a[0]}.repeat({n})", lambda e: a[1](e) * n
        if k == 10:
            a, b = x(("list", S)), x(S)

            def run(e):
                u, v = a[1](e), b[1](e)
                return v.join(u)

            return f"{a[0]}.join({b[0]})", run
        if p.wild:
            i, j = r.randint(0, 3), r.randint(0, 5)

            def run(e):
                s = a[1](e).encode()
                if i > j:
                    oob(i, len(s))
                if j > len(s):
                    oob(j, len(s))
                try:
                    for c in (i, j):
                        s[c:].decode()
                except UnicodeDecodeError:
                    raise Panic("`slice` belgi o'rtasidan kesmoqda")
                return s[i:j].decode()

            return f"{a[0]}.slice({i}, {j})", run
        return None

    def e_list(self, t, d, ctx, x):
        r, p = self.r, self.p
        k = r.randint(0, 9)
        y = t[1]
        if d < 4 and r.random() < 0.25:
            if r.random() < 0.5:
                return self.over(x, y, B, d, "filter", lambda l, f: tuple(filter(f, l)))
            return self.over(x, p.ty(1), y, d, "map", lambda l, f: tuple(map(f, l)))
        if k < 3:
            a, b = x(t), x(t)

            def run(e):
                u, v = a[1](e), b[1](e)
                return u + v

            return f"({a[0]} + {b[0]})", run
        if k == 3 and y in (I, S):
            a = x(t)
            return f"{a[0]}.sorted()", lambda e: tuple(sorted(a[1](e)))
        if k == 4:
            a, n = x(y), r.randint(0, 3)
            return f"List.filled({n}, {a[0]})", lambda e: (a[1](e),) * n
        if k == 5 and y == S:
            a = x(S)
            if r.random() < 0.5:
                return f"{a[0]}.chars()", lambda e: tuple(a[1](e))
            q = r.choice(["a", "zz", " ", "~"])
            return f'{a[0]}.split("{q}")', lambda e: tuple(a[1](e).split(q))
        if k == 6:
            a = x(t)
            i = r.randint(0, 1)
            return f"{a[0]}.slice(0, {i})" if p.wild else f"({a[0]} + {a[0]}).slice(0, 0)", lambda e: self.cut(a[1](e), i, a)
        if k == 7:
            ks = p.key()
            a = x(("map", ks, y))
            return f"{a[0]}.values()", lambda e: tuple(v for _, v in a[1](e))
        if k == 8 and p.hashes(y):
            a = x(("map", y, r.choice([I, S, p.ty(1)])))
            return f"{a[0]}.keys()", lambda e: tuple(k for k, _ in a[1](e))
        return None

    def cut(self, v, i, a):
        if not self.p.wild:
            raise Big
        if i > len(v):
            oob(i, len(v))
        return v[:i]

    def e_map(self, t, d, ctx, x):
        return None

    def e_opt(self, t, d, ctx, x):
        r = self.r
        k = r.random()
        if k < 0.12 and d < 4:
            return self.over(x, t[1], B, d, "find", lambda l, f: next(((v,) for v in l if f(v)), ()))
        if k < 0.2:
            a = x(("list", t[1]))
            return f"{a[0]}.last()", lambda e: a[1](e)[-1:]
        if k < 0.4 and t[1] == S:
            a, b, pre = x(S), x(S), r.random() < 0.5

            def run(e):
                u, v = a[1](e), b[1](e)
                if pre:
                    return (u[len(v):],) if u.startswith(v) else ()
                return (u[: len(u) - len(v)],) if u.endswith(v) else ()

            return f"{a[0]}.strip_{'prefix' if pre else 'suffix'}({b[0]})", run
        if k < 0.6 and t[1] == ("list", S):
            a, q = x(S), r.choice(["a", " ", "~"])
            return f'{a[0]}.split_once("{q}")', lambda e: [u := a[1](e)] and ((tuple(u.split(q, 1)),) if q in u else ())
        k = r.randint(0, 5)
        if k == 0:
            a, i = x(("list", t[1])), r.randint(0, 2)
            return f"{a[0]}.get({i})", lambda e: a[1](e)[i : i + 1]
        if k == 1:
            a = x(("list", t[1]))
            return f"first({a[0]})", lambda e: a[1](e)[:1]
        if k == 2:
            kt = self.p.key()
            a, b = x(("map", kt, t[1])), x(kt)

            def run(e):
                m, k = a[1](e), b[1](e)
                return tuple(v for q, v in m if q == k)

            return f"{a[0]}.get({b[0]})", run
        if k in (3, 4) and self.refs:
            pl = self.places(("list", t[1]), True, d)
            if pl:

                def run(e):
                    st = pl[1](e)
                    l = self.get(e[pl[2]], st)
                    self.store(e, pl, st, l[:-1])
                    return l[-1:]

                return f"{pl[0]}.pop()", run
        if k == 5 and self.refs:
            kt = self.p.key()
            pl = self.places(("map", kt, t[1]), True, d)
            if pl:
                b = x(kt)

                def run(e):
                    st = pl[1](e)
                    k = b[1](e)
                    m = self.get(e[pl[2]], st)
                    self.store(e, pl, st, tuple(q for q in m if q[0] != k))
                    return tuple(v for q, v in m if q == k)

                return f"{pl[0]}.remove({b[0]})", run
        return None

    def e_res(self, t, d, ctx, x):
        if self.r.random() < 0.5:
            return None
        a, b = x(("opt", t[1])), x(S)

        def run(e):
            u, v = a[1](e), b[1](e)
            return ("ok", u[0]) if u else ("err", v)

        return f"{a[0]}.or_err({b[0]})", run

    def e_s(self, t, d, ctx, x):
        return None

    e_e = e_s

    # ---- Gaplar ----

    def block(self, depth, count, loop, main=False):
        """(matn, bajaruvchi)."""
        self.scopes.append([])
        xs = [self.stmt(depth, loop, main) for _ in range(count)]
        if main:
            for n, t, _ in self.scopes[-1]:
                if t[0] == "fn":
                    continue
                xs.append((f"print({n})", lambda e, n=n, t=t: self.p.print(self.p.show(t, e[n], True))))
        self.scopes.pop()
        ind = "    " * (depth + 1)
        xs = [x for x in xs if x]

        def run(e):
            for x in xs:
                self.p.steps += 1
                x[1](e)

        return "".join(ind + x[0] + "\n" for x in xs) + ind + "let _ = 0\n", run

    def stmt(self, depth, loop, main):
        r, p = self.r, self.p
        self.refs = r.random() < 0.6
        k = r.random()
        some = [t for s in self.scopes for _, t, m in s if m]
        if r.random() < 0.06 and depth < 3:
            q, t = p.ty(2), p.ty(2)
            a = self.closure(q, t, depth + 1)
            n = self.fresh(("fn", q, t), False)

            def run(e):
                e[n] = a[1](e)

            return f"let {n} = {a[0]}", run
        if k < 0.24 or not some:
            t = p.ty(3)
            a = self.expr(t, 0, True)
            mut = r.random() < 0.65
            n = self.fresh(t, mut)

            def run(e):
                e[n] = a[1](e)

            return f"{'var' if mut else 'let'} {n}: {p.rv(t)} = {a[0]}", run
        if k < 0.42:
            t = r.choice(some)
            for _ in range(r.randint(0, 2)):  # Ichkariroqdagi joy tipi.
                if not isinstance(t, str) and t[0] == "s":
                    t = r.choice(p.structs[t[1]])
                elif p.wild and not isinstance(t, str) and t[0] in ("list", "map"):
                    t = t[-1]
            pl = self.places(t, True, 1)
            if not pl:
                return None
            a = self.expr(t, 0, True)
            if (t in (S, F) or t[0] == "list") and r.random() < 0.4:
                def run(e):
                    st = pl[1](e)
                    try:
                        old = self.get(e[pl[2]], st)
                    except Panic:
                        # Yo'q joy o'ng tomondan keyin bilinadi, o'ng tomon uni o'zgartirmasa.
                        if not re.search(rf"&{pl[2]}\b", a[0]):
                            a[1](e)
                        raise
                    self.store(e, pl, st, old + a[1](e))

                return f"{pl[0]} += {a[0]}", run

            def run(e):
                st = pl[1](e)
                self.store(e, pl, st, a[1](e), True)

            return f"{pl[0]} = {a[0]}", run
        if k < 0.62:
            ls = [t for t in some if not isinstance(t, str) and t[0] in ("list", "map")]
            if not ls:
                return None
            t = r.choice(ls)
            pl = self.places(t, True, 1)
            if pl:
                return self.method(t, pl)
            return None
        if k < 0.67 and depth < 3:
            y = self.pattern_stmt(depth, loop)
            if y:
                return y
        if k < 0.7 and depth < 3:
            c = self.expr(B, 1)
            a = self.block(depth + 1, r.randint(1, 3), loop)
            b = self.block(depth + 1, r.randint(1, 2), loop) if r.random() < 0.5 else None
            ind = "    " * (depth + 1)
            text = f"if {c[0]} {{\n{a[0]}{ind}}}" + (f" else {{\n{b[0]}{ind}}}" if b else "")
            return text, lambda e: a[1](e) if c[1](e) else b and b[1](e)
        if k < 0.8 and depth < 2:
            return self.loop(depth)
        if k < 0.87 and depth < 3:
            t = self.scrut()
            a = self.expr(t, 1)
            arms = self.arms(t, lambda: self.block(depth + 1, r.randint(1, 3), loop))
            ind = "    " * (depth + 1)

            def run(e):
                v = a[1](e)
                for q, b in arms:
                    if q[1](v, e):
                        return b[1](e)

            return f"match {a[0]} {{\n" + "".join(f"{ind}{q[0]} => {{\n{b[0]}{ind}}}\n" for q, b in arms) + ind + "}", run
        if k < 0.91 and loop:
            c, w = self.expr(B, 1), r.choice(["break", "continue"])

            def run(e):
                if c[1](e):
                    raise Brk if w == "break" else Cont

            return f"if {c[0]} {{ {w} }}", run
        if k < 0.94 and self.ret:
            c, a = self.expr(B, 1), self.expr(self.ret, 1, True)

            def run(e):
                if c[1](e):
                    raise Ret(a[1](e))

            return f"if {c[0]} {{ return {a[0]} }}", run
        ts = [p.ty(2) for _ in range(r.randint(1, 3))]
        xs = [self.expr(t, 1) for t in ts]

        def run(e):
            vs = [x[1](e) for x in xs]
            p.print(" ".join(p.show(t, v, True) for t, v in zip(ts, vs)))

        return "print(" + ", ".join(x[0] for x in xs) + ")", run

    def pattern_stmt(self, depth, loop):
        """`if namuna = ifoda` va `while some(x) = joy.pop()`."""
        r, p = self.r, self.p
        ind = "    " * (depth + 1)
        ls = [t[1] for s in self.scopes for _, t, m in s if m and t[0] == "list"]
        if ls and r.random() < 0.5 and depth < 2:
            t = r.choice(ls)
            pl = self.places(("list", t), True, 1)
            if not pl:
                return None
            p.n += 1
            w, n = f"w{p.n}", r.randint(1, 3)
            self.scopes.append([])
            i = self.fresh(t, False)
            b = self.block(depth + 1, r.randint(1, 3), True)
            self.scopes.pop()

            def run(e):
                q = 0
                while True:
                    st = pl[1](e)
                    l = self.get(e[pl[2]], st)
                    self.store(e, pl, st, l[:-1])
                    if not l:
                        break
                    e[i] = l[-1]
                    q += 1
                    if q > n:
                        break
                    try:
                        b[1](e)
                    except Brk:
                        break
                    except Cont:
                        pass

            return f"var {w} = 0\n{ind}while some({i}) = {pl[0]}.pop() {{\n{ind}    {w} += 1\n{ind}    if {w} > {n} {{ break }}\n{b[0]}{ind}}}", run
        t = r.choice([("e", r.randrange(p.ne)), ("opt", p.ty(1)), ("res", p.ty(1))])
        a = self.expr(t, 1)
        binds = []
        q = self.pat(t, 0, binds)
        if q[2] is None or "(" not in q[0]:
            return None
        self.scopes.append(list(binds))
        b = self.block(depth + 1, r.randint(1, 3), loop)
        self.scopes.pop()
        c = self.block(depth + 1, r.randint(1, 2), loop) if r.random() < 0.5 else None
        text = f"if {q[0]} = {a[0]} {{\n{b[0]}{ind}}}" + (f" else {{\n{c[0]}{ind}}}" if c else "")
        return text, lambda e: b[1](e) if q[1](a[1](e), e) else c and c[1](e)

    def loop(self, depth):
        r, p = self.r, self.p
        ind = "    " * (depth + 1)
        k = r.random()
        if k < 0.25:
            p.n += 1
            w, n = f"w{p.n}", r.randint(1, 3)
            c = self.expr(B, 2)
            b = self.block(depth + 1, r.randint(1, 3), True)

            def run(e):
                i = 0
                while i < n and c[1](e):
                    i += 1
                    try:
                        b[1](e)
                    except Brk:
                        break
                    except Cont:
                        pass

            return f"var {w} = 0\n{ind}while {w} < {n} and {c[0]} {{\n{ind}    {w} += 1\n{b[0]}{ind}}}", run
        if k < 0.45:
            a, n = self.expr(I, 2), r.randint(0, 3)
            inc = r.random() < 0.5
            self.scopes.append([])
            i = self.fresh(I, False)
            b = self.block(depth + 1, r.randint(1, 3), True)
            self.scopes.pop()

            def run(e):
                lo = max(-1000, min(1000, a[1](e)))
                for q in range(lo, lo + n + inc):
                    e[i] = q
                    try:
                        b[1](e)
                    except Brk:
                        break
                    except Cont:
                        pass

            p.n += 1
            v = f"w{p.n}"
            return f"let {v} = max(-1000, min(1000, {a[0]}))\n{ind}for {i} in {v}..{'=' if inc else ''}{v} + {n} {{\n{b[0]}{ind}}}", run
        some = [t for s in self.scopes for _, t, _ in s if not isinstance(t, str) and t[0] in ("list", "map")]
        t = r.choice(some) if some and r.random() < 0.8 else r.choice([("list", p.ty(2)), ("map", p.key(), p.ty(2))])
        a = self.expr(t, 1)
        self.scopes.append([])
        two = r.random() < 0.6
        x = self.fresh(I if t[0] == "list" else t[1], False) if two or t[0] == "map" else None
        y = self.fresh(t[-1], False) if two or t[0] == "list" else None
        b = self.block(depth + 1, r.randint(1, 3), True)
        self.scopes.pop()
        p.n += 1
        c = f"c{p.n}"

        def run(e):
            v = a[1](e)
            for i, q in enumerate(v[:4]):
                if x:
                    e[x] = i if t[0] == "list" else q[0]
                if y:
                    e[y] = q if t[0] == "list" else q[1]
                try:
                    b[1](e)
                except Brk:
                    break
                except Cont:
                    pass

        names = ", ".join(n for n in (x, y) if n)
        return (
            f"var {c} = 0\n{ind}for {names} in {a[0]} {{\n{ind}    if {c} == 4 {{ break }}\n{ind}    {c} += 1\n{b[0]}{ind}}}",
            run,
        )

    def method(self, t, pl):
        r, p = self.r, self.p
        x = lambda t: self.expr(t, 1, True)

        def upd(f, *args):
            def run(e):
                st = pl[1](e)
                vs = [a[1](e) for a in args]
                self.store(e, pl, st, f(self.get(e[pl[2]], st), *vs))

            return run

        if t[0] == "map":
            k = r.randint(0, 4)
            a = x(t[1])
            if k == 0:
                return f"let _ = {pl[0]}.remove({a[0]})", upd(lambda m, k: tuple(q for q in m if q[0] != k), a)
            if k == 1:
                return f"{pl[0]}.clear()", upd(lambda m: ())
            b = x(t[2])
            if k == 2 and t[2] == I:

                def add(m, k, v):
                    return mset(m, k, over(next((y for z, y in m if z == k), 0) + v, "+"))

                return f"{pl[0]}.add({a[0]}, {b[0]})", upd(add, a, b)

            def run(e):
                st = pl[1](e) + [("k", a[1](e))]
                self.store(e, pl, st, b[1](e), True)

            return f"{pl[0]}[{a[0]}] = {b[0]}", run
        k = r.randint(0, 8)
        i, j = r.randint(0, 2), r.randint(0, 2)
        if k == 0:
            return f"{pl[0]}.clear()", upd(lambda l: ())
        if k == 1:
            return f"{pl[0]}.reverse()", upd(lambda l: l[::-1])
        if k == 2 and t[1] in (I, S):
            return f"{pl[0]}.sort()", upd(lambda l: tuple(sorted(l)))
        if k in (3, 4, 5) and p.wild:

            def at(l, i, n):
                if not 0 <= i < n:
                    oob(i, len(l))

            if k == 3:
                a = x(t[1])

                def f(l, v):
                    at(l, i, len(l) + 1)
                    return l[:i] + (v,) + l[i:]

                return f"{pl[0]}.insert({i}, {a[0]})", upd(f, a)
            if k == 4:

                def f(l):
                    at(l, i, len(l))
                    return l[:i] + l[i + 1 :]

                return f"let _ = {pl[0]}.remove({i})", upd(f)

            def f(l):
                at(l, i, len(l))
                at(l, j, len(l))
                l = list(l)
                l[i], l[j] = l[j], l[i]
                return tuple(l)

            return f"{pl[0]}.swap({i}, {j})", upd(f)
        a = x(t[1])
        return f"{pl[0]}.push({a[0]})", upd(lambda l, v: l + (v,), a)


def mset(m, k, v):
    for i, (a, _) in enumerate(m):
        if a == k:
            return m[:i] + ((a, v),) + m[i + 1 :]
    return m + ((k, v),)


def toint(v):
    if not (v >= -(2.0**63) and v < 2.0**63):
        raise Panic("float qiymat int ga sig'maydi")
    return int(v)


def nmin(a, b):
    return b if b < a else a


def nmax(a, b):
    return b if b > a else a


def make(seed):
    for k in range(200):
        try:
            return Prog(seed * 1000 + k).program()
        except (Big, RecursionError):
            pass
    return None


def one(seed):
    p = make(seed)
    if not p:
        return seed, "bo'sh", ""
    rv, want, code, err = p
    with tempfile.TemporaryDirectory(prefix="raven-fuzz-") as d:
        a = os.path.join(d, "a.rv")
        open(a, "w").write(rv)
        try:
            got = subprocess.run([RAVEN, "run", *FLAGS, a], capture_output=True, timeout=60, env=ENV)
        except subprocess.TimeoutExpired:
            return seed, "vaqt", ""
    out, e = got.stdout.decode(errors="replace"), got.stderr.decode(errors="replace")
    if got.returncode != code or out != want or (code and e.split("\n")[0] != err):
        g, w = out.split("\n"), want.split("\n")
        diff = next(((n, x, y) for n, (x, y) in enumerate(zip(g, w)) if x != y), (len(g), len(w)))
        return seed, "farq", f"kod {got.returncode}, kutilgan {code} {err}\n{diff}\n{e[:1500]}"
    return seed, None, ""


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 120
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    if count == 0:
        rv, want, code, err = make(first)
        print(rv)
        print(want, code, err, file=sys.stderr)
        return 0
    with ProcessPoolExecutor(int(os.environ.get("JOBS", os.cpu_count()))) as ex:
        bad = 0
        for seed, kind, text in ex.map(one, range(first, first + count)):
            if kind:
                bad += 1
                print(f"urug' {seed}: {kind}\n{text}\n", flush=True)
    print(f"{count - bad}/{count} mos")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
