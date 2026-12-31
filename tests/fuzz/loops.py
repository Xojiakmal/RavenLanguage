#!/usr/bin/env python3
"""Sikl optimallashtirishini (compiler/src/hoist.rs) sinaydi: indeksli sikllar Python nusxasi bilan solishtiriladi.

Ro'yxatlar ataylab bir-biri bilan bo'lishiladi, sikl ichida almashtiriladi, indeks ba'zan chegaradan chiqadi
(bunda Raven 101 kod bilan to'xtashi va shungacha bir xil chiqish berishi kerak).
Ishlatish: tests/fuzz/loops.py [nechta dastur=100] [boshlang'ich urug']. Har dasturda 6 ta funksiya bor.
"""
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RAVEN = os.path.join(ROOT, "compiler/target/release/raven")
FNS = 6
SAN = os.environ.get("SAN", "1") == "1"

PRE_RV = """struct S { v: List[int], n: int }
struct Q { y: int, ok: bool }
struct P { x: int, q: Q, l: List[int] }
fn bump(inout x: int, d: int) { x = (x * 3 + d) % 1009 }
fn show(g: List[List[int]], h: List[List[int]], a: List[int], b: List[int], ss: List[S], s: S, ps: List[P], fl: List[float], m: Map[str, List[int]]) {
    print(g, h, a, b, ss, s, ps, fl, m)
}
"""
PRE_PY = """import sys
from copy import deepcopy as C
class S:
    def __init__(s, v, n): s.v, s.n = v, n
    def __repr__(s): return f"S(v: {s.v}, n: {s.n})"
class Q:
    def __init__(s, y, ok): s.y, s.ok = y, ok
    def __repr__(s): return f"Q(y: {s.y}, ok: {str(s.ok).lower()})"
class P:
    def __init__(s, x, q, l): s.x, s.q, s.l = x, q, l
    def __repr__(s): return f"P(x: {s.x}, q: {s.q}, l: {s.l})"
def show(*a): print(*[str(x).replace("'", '"') for x in a])
class Stop(Exception): pass
def G(x, i):
    if not 0 <= i < len(x): raise Stop
    return x[i]
def W(x, i, v):
    if not 0 <= i < len(x): raise Stop
    x[i] = v
def mod(a, b): r = abs(a) % b; return r if a >= 0 else -r
def push(x, v): x.append(v)
def pop(x):
    if x: x.pop()
"""


class Gen:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.rv, self.py, self.ind, self.n = [], [], 1, 0
        self.loops, self.whiles = [], 0

    def emit(self, rv, py):
        self.rv.append("    " * self.ind + rv)
        self.py.append("    " * self.ind + py)

    def idx(self):
        r = self.r
        if self.loops and r.random() < 0.88:
            i = r.choice(self.loops[-2:])
            k = r.random()
            if k < 0.9:
                return i, i
            if k < 0.95:
                return f"abs(2 - {i})", f"abs(2 - {i})"
            if k < 0.975:
                return f"min({i}, 2)", f"min({i}, 2)"
            if k < 0.985:
                x = self.r.choice([("a", "a"), ("ps", "ps"), ("fl", "fl")])
                return f"max({x[0]}.len - 1 - {i}, 0)", f"max(len({x[1]}) - 1 - {i}, 0)"
            return (f"({i} + 1)",) * 2 if k < 0.993 else (f"({i} - 1)",) * 2
        return (str(r.choice([0, 0, 1, 1, 2, 3 if r.random() < 0.1 else 0])),) * 2

    def row(self):
        """List[int] tipidagi joy."""
        k = self.r.random()
        if k < 0.1:
            i = self.idx()
            return f"ps[{i[0]}].l", f"G(ps, {i[1]}).l"
        if k < 0.15:
            return ('m["a"]',) * 2
        if k < 0.5:
            n, i = self.r.choice("gggh"), self.idx()
            return f"{n}[{i[0]}]", f"G({n}, {i[1]})"
        if k < 0.75:
            return (self.r.choice("aab"),) * 2
        if k < 0.88:
            i = self.idx()
            return f"ss[{i[0]}].v", f"G(ss, {i[1]}).v"
        return "s.v", "s.v"

    def read(self):
        r = self.r
        k = r.random()
        if k < 0.1:
            return (str(r.randint(0, 9)),) * 2
        if k < 0.2 and self.loops:
            return (r.choice(self.loops),) * 2
        if k < 0.3:
            x = self.row()
            return f"{x[0]}.len", f"len({x[1]})"
        if k < 0.35:
            return "s.n", "s.n"
        if k < 0.45:
            x = self.cell()
            return (f"int({x[0]})", f"int({x[1]})") if x[0][:2] == "fl" else x
        x = r.choice([self.row(), ("k[0]", "G(k, 0)")]) if r.random() < 0.3 else self.row()
        i = self.idx()
        return f"{x[0]}[{i[0]}]", f"G({x[1]}, {i[1]})"

    def cell(self):
        """Hisoblagichsiz maydon yoki float element."""
        i = self.idx()
        return self.r.choice([(f"{t}[{i[0]}]{f}", f"G({t}, {i[1]}){f}") for t, f in (("ps", ".x"), ("ps", ".q.y"), ("fl", ""), ("ss", ".n"))])

    def value(self):
        a, b = self.read(), self.read()
        op = self.r.choice("+-*")
        return f"({a[0]} {op} {b[0]}) % 1009", f"mod({a[1]} {op} {b[1]}, 1009)"

    def stmt(self, depth):
        r = self.r
        k = r.random()
        if k < 0.5 or (k < 0.75 and depth >= 3):
            x, i, v = self.row(), self.idx(), self.value()
            m = r.random()
            if m < 0.5:
                self.emit(f"{x[0]}[{i[0]}] = {v[0]}", f"_v = {v[1]}; W({x[1]}, {i[1]}, _v)")
            elif m < 0.8:
                self.emit(f"{x[0]}[{i[0]}] += {v[0]}", f"_v = {v[1]}; _x = {x[1]}; W(_x, {i[1]}, G(_x, {i[1]}) + _v)")
            else:
                self.emit(f"bump(&{x[0]}[{i[0]}], {v[0]})", f"_v = {v[1]}; _x = {x[1]}; W(_x, {i[1]}, mod(G(_x, {i[1]}) * 3 + _v, 1009))")
        elif k < 0.75:
            self.loop(depth)
        elif k < 0.77:
            v = self.value()
            self.emit(f"s.n = {v[0]}", f"s.n = {v[1]}")
        elif k < 0.8:
            x, v = self.cell(), self.value()
            c = "float" if x[0][:2] == "fl" else ""
            y = f"{x[1]}" if x[0][:2] != "fl" else None
            if y:
                o, f = y.rsplit(".", 1)
                self.emit(f"{x[0]} = {v[0]}", f"_v = {v[1]}; {o}.{f} = _v")
            else:
                i = x[0][3:-1]
                j = x[1][6:-1]
                self.emit(f"{x[0]} = float({v[0]})", f"_v = {v[1]}; W(fl, {j}, float(_v))")
        elif k < 0.82:
            i, v = self.idx(), self.value()
            self.emit(f"match ps[{i[0]}].q.ok {{", f"if G(ps, {i[1]}).q.ok:")
            self.ind += 1
            self.emit(f"true => ps[{i[0]}].q.ok = {v[0]} > 30", f"_v = {v[1]}; G(ps, {i[1]}).q.ok = _v > 30")
            self.ind -= 1
            self.emit("    false => {", "else:")
            self.ind += 1
            self.stmt(3)
            self.emit("}", "pass")
            self.ind -= 1
            self.emit("}", "pass")
        elif k < 0.88:
            v = self.value()
            self.emit(f"if {v[0]} > 20 {{", f"if {v[1]} > 20:")
            self.ind += 1
            if self.loops and r.random() < 0.3:
                self.emit(*(r.choice(["break", "continue"]),) * 2)
            else:
                self.stmt(3)
            self.ind -= 1
            self.emit("}", "pass")
        else:
            self.share()

    def share(self):
        """Ro'yxatni almashtiradi yoki ikkinchi ega qo'shadi."""
        r = self.r
        x, y = self.row(), self.row()
        k = r.randint(0, 10)
        if k == 8:
            i = self.idx()
            self.emit(f"ps[{i[0]}].l = {x[0]}", f"_v = C({x[1]}); G(ps, {i[1]}).l = _v")
        elif k == 9 and r.random() < 0.3:
            self.emit("let _ = ps.pop()", "pop(ps)")
        elif k >= 9:
            i = self.idx()
            self.emit(f"ps.push(ps[{i[0]}])", f"push(ps, C(G(ps, {i[1]})))")
        elif k == 0:
            self.emit("h = g", "h = C(g)")
        elif k == 1:
            self.emit("g = h", "g = C(h)")
        elif k == 2:
            n = r.choice("ab")
            self.emit(f"{n} = {x[0]}", f"{n} = C({x[1]})")
        elif k == 3:
            i = self.idx()
            self.emit(f"g[{i[0]}] = {x[0]}", f"W(g, {i[1]}, C({x[1]}))")
        elif k == 4:
            self.emit(f"{x[0]}.push(7)", f"push({x[1]}, 7)")
        elif k == 5:
            self.emit(f"let _ = {x[0]}.pop()", f"pop({x[1]})")
        elif k == 6:
            self.emit(f"s = S(v: {x[0]}, n: 1)", f"s = S(C({x[1]}), 1)")
        else:
            self.emit(f"ss.push(S(v: {x[0]}, n: 2))", f"push(ss, S(C({x[1]}), 2))")

    def loop(self, depth):
        r = self.r
        self.n += 1
        i = f"i{self.n}"
        k = r.random()
        close = None
        if k < 0.7:
            x = r.choice([("g", "g"), self.row()])
            a = r.choice(["0"] * 8 + ["1", "2", "-1" if r.random() < 0.15 else "0"] + self.loops[-1:])
            b, c = r.choice([(f"{x[0]}.len", f"len({x[1]})")] * 2 + [("3", "3")] * 3 + [("4", "4")])
            if r.random() < 0.2:
                self.emit(f"for {i} in {a}..={b} - 1 {{", f"for {i} in range({a}, {c}):")
            else:
                self.emit(f"for {i} in {a}..{b} {{", f"for {i} in range({a}, {c}):")
        elif k < 0.85:
            x = self.row()
            self.emit(f"for {i}, e{i} in {x[0]} {{", f"for {i}, e{i} in enumerate(C({x[1]})):")
        else:
            self.emit(f"var {i} = -1", f"{i} = -1")
            self.emit(f"while {i} < 2 {{", f"while {i} < 2:")
            close = (f"{i} += 1",) * 2
        self.ind += 1
        if close:
            self.emit(*close)
        self.loops.append(i)
        for _ in range(r.choice([1, 1, 2, 3])):
            self.stmt(depth + 1)
        self.loops.pop()
        self.ind -= 1
        self.emit("}", "    pass")

    def program(self):
        r = self.r
        rv, py = [PRE_RV], [PRE_PY]
        for f in range(FNS):
            self.rv, self.py = [], []
            rows = r.randint(3, 4)
            w = r.randint(3, 4)
            g = [[r.randint(0, 9) for _ in range(w)] for _ in range(rows)]
            # g va h, b va g[0], s.v va ss[..].v ma'lumotni bo'lishadi; k: qarzga olingan parametr.
            self.emit(f"var a = [3, 1, 4, 1]", "a = [3, 1, 4, 1]")
            same = r.random() < 0.3
            self.emit(f"var h = List.filled({rows}, a)" if same else "var h = g", f"h = [C(a) for _ in range({rows})]" if same else "h = C(g)")
            self.emit("var b = g[0]", "b = C(g[0])")
            self.emit("var s = S(v: b, n: 5)", "s = S(C(b), 5)")
            self.emit("var ss = [s, S(v: a, n: 1), s]", "ss = [C(s), S(C(a), 1), C(s)]")
            self.emit("var ps = [P(x: 1, q: Q(y: 2, ok: true), l: a), P(x: 3, q: Q(y: 4, ok: false), l: b)]", "ps = [P(1, Q(2, True), C(a)), P(3, Q(4, False), C(b))]")
            self.emit("ps += ps", "ps += C(ps)")
            self.emit("var fl = [1.0, 2.0, 3.0, 4.0]", "fl = [1.0, 2.0, 3.0, 4.0]")
            self.emit('var m = {"a": a}', 'm = {"a": C(a)}')
            if r.random() < 0.6:
                # Egalikni ajratib, tez nusxani tez-tez ishlatadi.
                self.emit(f"for z in 0..{rows} {{ g[z][0] += z }}", f"for z in range({rows}): g[z][0] += z")
            for _ in range(r.randint(2, 4)):
                self.loop(0)
                self.emit("show(g, h, a, b, ss, s, ps, fl, m)", "show(g, h, a, b, ss, s, ps, fl, m)")
            rv.append(f"fn f{f}(inout g: List[List[int]], k: List[List[int]]) {{\n" + "\n".join(self.rv) + "\n}\n")
            py.append(f"def f{f}(g, k):\n" + "\n".join(self.py) + "\n    return g\n")
            self.main = getattr(self, "main", []) + [(f, g)]
        rv.append("fn main() {\n    let w = args().get(0).unwrap().to_int().unwrap()")
        py.append("w = int(sys.argv[1])\ntry:")
        for f, g in self.main:
            rv.append(f"    if w == {f} {{\n        var g = {g}\n        f{f}(&g, g)\n        print(g)\n    }}")
            py.append(f"    if w == {f}:\n        g = {g}\n        print(f{f}(g, C(g)))")
        rv.append("}\n")
        py.append("except Stop:\n    sys.stdout.flush(); sys.exit(101)\n")
        return "\n".join(rv), "\n".join(py)


def one(seed):
    rv, py = Gen(seed).program()
    out = []
    with tempfile.TemporaryDirectory(prefix="raven-loops-") as d:
        a, b, x = (os.path.join(d, n) for n in ("a.rv", "a.py", "a"))
        open(a, "w").write(rv)
        open(b, "w").write(py)
        env = {**os.environ, "RAVEN_CFLAGS": os.environ.get("RAVEN_CFLAGS", "-O1" if SAN else "-O2")}
        c = subprocess.run([RAVEN, "build", *(["--sanitize"] if SAN else []), a, "-o", x], capture_output=True, env=env)
        if c.returncode:
            return [(seed, -1, c.stderr.decode()[:1500])], 0
        stops = 0
        for f in range(FNS):
            want = subprocess.run([sys.executable, b, str(f)], capture_output=True, timeout=60)
            if want.returncode not in (0, 101):
                out.append((seed, f, "python: " + want.stderr.decode()[-400:]))
                continue
            stops += want.returncode == 101
            got = subprocess.run([x, str(f)], capture_output=True, timeout=60)
            if (got.returncode, got.stdout) != (want.returncode, want.stdout):
                out.append((seed, f, f"kod {got.returncode}, kutilgan {want.returncode}\n{got.stderr.decode()[:900]}"))
    return out, stops


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 100
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    if count == 0:
        rv, py = Gen(first).program()
        print(rv)
        print(py, file=sys.stderr)
        return 0
    with ThreadPoolExecutor(int(os.environ.get("JOBS", os.cpu_count()))) as ex:
        res = list(ex.map(one, range(first, first + count)))
    bad = [b for r, _ in res for b in r]
    for seed, f, text in bad[:6]:
        print(f"urug' {seed}, f{f}: {text}\n")
    print(f"{count * FNS - len(bad)}/{count * FNS} mos, {sum(s for _, s in res)} tasi panic bilan tugadi")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
