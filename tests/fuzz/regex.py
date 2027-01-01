#!/usr/bin/env python3
"""`regex` modulini Python `re` bilan solishtiradi: tasodifiy namuna va matnlar bitta Raven dasturida bajariladi.

find_all (chegaralar va guruhlar), split, replace tekshiriladi; dasturning o'zi test, find va replace_with ni
find_all ga solishtiradi. Ataylab qilingan farqlar:
- `$` bayroqsiz faqat matn oxiri, Python'da oxirgi yangi qatordan oldin ham mos: u yerda `\\Z` yoziladi;
- split natijasiga guruhlar qo'shilmaydi;
- tanasi bo'sh moslik bera oladigan takror (`(a*)*`): bo'sh aylanishda Python guruhni qayta yozadi yoki
  takrorni to'xtatadi, biz har buyruqqa bir joyda bir marta kiramiz. Guruhlar, ba'zan chegara ham farq qiladi.
  Faqat shunday namunalarda farq sanaladi, lekin xato hisoblanmaydi.
Har o'ninchi namunaning buzilgan nusxasi ham beriladi: natijasi solishtirilmaydi, dastur qulamasligi kerak.
Ishlatish: tests/fuzz/regex.py [nechta=20000] [urug']. SAN=0 sanitizersiz.
"""
import json
import os
import random
import re
import signal
import subprocess
import sys
import tempfile
import warnings

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RAVEN = os.path.join(ROOT, "compiler/target/release/raven")

PROGRAM = """import fs
import json
import regex

struct Case { p: str, s: str, w: str }
struct Hit { a: int, b: int, g: List[Option[str]] }
struct Answer { error: str, hits: List[Hit], split: List[str], sub: str }

fn run(c: Case) -> Result[Answer] {
    let r = regex.compile(c.p)?
    let all = r.find_all(c.s)
    assert(r.test(c.s) == (all.len > 0), "test")
    match r.find(c.s) {
        some(m) => assert(m == all[0], "find")
        none => assert(all.len == 0, "find")
    }
    assert(r.replace_with(c.s, fn(m) => m.text) == c.s, "replace_with")
    assert(regex.compile(regex.escape(c.s))?.replace(c.s + c.s, "") == "", "escape")
    let hits = all.map(fn(m) => Hit(a: m.start, b: m.end, g: m.groups))
    return ok(Answer(error: "", hits: hits, split: r.split(c.s), sub: r.replace(c.s, c.w)))
}

fn main() -> Result[void] {
    let cases: List[Case] = json.decode(fs.read(args()[0])?)?
    for c in cases {
        print(json.encode(match run(c) {
            ok(a) => a
            err(e) => Answer(error: e.message, hits: [], split: [], sub: "")
        }))
    }
    return ok()
}
"""

CHARS = ["a", "b", "c", "A", "B", "1", "_", "-", " ", "\n", "é", "ж", "日", "😀"]
WEIGHTS = [9, 7, 2, 2, 1, 2, 1, 1, 2, 2, 2, 1, 2, 2]


class Gen:
    def __init__(self, r):
        self.r, self.groups, self.loose = r, 0, False
        self.flags = "".join(f for f in "ism" if r.random() < 0.15)

    def char(self):
        return self.r.choices(CHARS, WEIGHTS)[0]

    def one(self, c, inside):
        """Belgining (Raven, Python) yozuvi."""
        k = self.r.random()
        if k < 0.1:
            return f"\\x{{{ord(c):X}}}", f"\\U{ord(c):08x}"
        if k < 0.15 and ord(c) < 256:
            return (f"\\x{ord(c):02x}",) * 2
        if c == "\n" and k < 0.6:
            return ("\\n",) * 2
        if c == "-" and (inside or k < 0.5):
            return ("\\-",) * 2
        return c, c

    def cls(self):
        rv = py = "[" + "^" * (self.r.random() < 0.3)
        if self.r.random() < 0.05:
            rv, py = rv + "]", py + "]"
        for _ in range(self.r.randint(1, 3)):
            k = self.r.random()
            if k < 0.2:
                x = self.r.choice(["\\d", "\\w", "\\s", "\\D", "\\W", "\\S"])
                a = b = x
            elif k < 0.5:
                x, y = sorted([self.char(), self.char()])
                (a, b), (c, d) = self.one(x, True), self.one(y, True)
                a, b = f"{a}-{c}", f"{b}-{d}"
            else:
                a, b = self.one(self.char(), True)
            rv, py = rv + a, py + b
        if self.r.random() < 0.05:
            rv, py = rv + "-", py + "-"
        return rv + "]", py + "]", False

    def atom(self, depth):
        k = self.r.random()
        if k < 0.5 or depth <= 0:
            return (*self.one(self.char(), False), False)
        if k < 0.57:
            return ".", ".", False
        if k < 0.67:
            return self.cls()
        if k < 0.72:
            x = self.r.choice(["\\d", "\\w", "\\s", "\\D", "\\W", "\\S"])
            return x, x, False
        if k < 0.88:
            self.groups += 1
            rv, py, null = self.alt(depth - 1)
            return f"({rv})", f"({py})", null
        rv, py, null = self.alt(depth - 1)
        return f"(?:{rv})", f"(?:{py})", null

    def item(self, depth):
        k = self.r.random()
        if k < 0.08:
            x = self.r.choice(["^", "$", "\\b", "\\B"])
            return x, "\\Z" if x == "$" and "m" not in self.flags else x, True
        rv, py, null = self.atom(depth)
        if k < 0.5:
            lo, hi = self.r.choice([(0, 9), (1, 9), (0, 1), (2, 2), (0, 2), (1, 3), (2, 9), (0, 0)])
            q = {(0, 9): "*", (1, 9): "+", (0, 1): "?", (2, 9): "{2,}"}.get((lo, hi), f"{{{lo},{hi}}}" if lo != hi else f"{{{lo}}}")
            q += "?" * (self.r.random() < 0.3)
            if null and hi > 1:
                self.loose = True
            return rv + q, py + q, null or lo == 0
        return rv, py, null

    def cat(self, depth):
        rv, py, null = "", "", True
        for _ in range(self.r.choices([0, 1, 2, 3, 4], [1, 5, 6, 4, 2])[0]):
            a, b, n = self.item(depth)
            rv, py, null = rv + a, py + b, null and n
        return rv, py, null

    def alt(self, depth):
        parts = [self.cat(depth) for _ in range(self.r.choices([1, 2, 3], [6, 3, 1])[0])]
        return "|".join(p[0] for p in parts), "|".join(p[1] for p in parts), any(p[2] for p in parts)

    def case(self):
        rv, py, _ = self.alt(3)
        head = f"(?{self.flags})" if self.flags else ""
        pool = self.r.sample(CHARS, 3) + ["a", "b"]
        pick = self.char if self.r.random() < 0.5 else lambda: self.r.choice(pool)
        text = "".join(pick() for _ in range(self.r.choice([0, 1, 3, 6, 10, 16])))
        w_rv, w_py = "<$0>", "<\\g<0>>"
        for g in range(1, self.groups + 1):
            w_rv, w_py = w_rv + (f"${g}," if g % 2 else f"${{{g}}},"), w_py + f"\\g<{g}>,"
        return head + rv, head + py, text, w_rv + "$$", w_py + "$"


class Slow(Exception):
    pass


def slow(*_):
    raise Slow


def expect(py, text, with_):
    signal.setitimer(signal.ITIMER_REAL, 0.1)
    try:
        r = re.compile(py, re.ASCII)
        at = [0]
        for c in text:
            at.append(at[-1] + len(c.encode()))
        hits = [{"a": at[m.start()], "b": at[m.end()], "g": list(m.groups())} for m in r.finditer(text)]
        return {"error": "", "hits": hits, "split": r.split(text)[:: r.groups + 1], "sub": r.sub(with_, text)}
    except Slow:
        return None
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 20000
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else random.randrange(1 << 30)
    warnings.simplefilter("ignore")
    signal.signal(signal.SIGALRM, slow)
    r = random.Random(seed)
    cases, skipped = [], 0
    while len(cases) < count:
        g = Gen(r)
        rv, py, text, w_rv, w_py = g.case()
        want = expect(py, text, w_py)
        if want is None:
            skipped += 1
            continue
        cases.append((rv, py, text, w_rv, want, g.loose))
        if r.random() < 0.1:
            # Buzilgan namuna: natija tekshirilmaydi, dastur qulamasa va ichki tekshiruvlardan o'tsa bo'ldi.
            x = list(rv)
            for _ in range(r.randint(1, 3)):
                i = r.randint(0, len(x))
                x[i : i + r.randint(0, 2)] = r.choice(["(", ")", "[", "]", "{", "}", "*", "+?", "\\", "|", "{2,5}", "(?", "-", "^", "$", "\\x{", "\0", "{3}"])
            cases.append(("".join(x), None, text, "$0", None, False))
    with tempfile.TemporaryDirectory() as tmp:
        src, data = os.path.join(tmp, "regex_fuzz.rv"), os.path.join(tmp, "cases.json")
        with open(src, "w") as f:
            f.write(PROGRAM)
        with open(data, "w") as f:
            json.dump([{"p": c[0], "s": c[2], "w": c[3]} for c in cases], f, ensure_ascii=False)
        san = ["--sanitize"] if os.environ.get("SAN", "1") == "1" else []
        p = subprocess.run([RAVEN, "run", *san, src, data], capture_output=True, text=True)
    lines = p.stdout.split("\n")[:-1]
    bad = loose = hits = 0
    for c, line in zip(cases, lines):
        got = json.loads(line)
        hits += len(got["hits"])
        if c[4] is None or got == c[4]:
            continue
        if c[5] and not got["error"]:
            loose += 1
            continue
        bad += 1
        if bad <= 10:
            print(f"FARQ: namuna {c[0]!r} (Python {c[1]!r}) matn {c[2]!r}\n  kutilgan {c[4]}\n  chiqdi   {got}")
    if p.returncode or len(lines) != len(cases):
        i = min(len(lines), len(cases) - 1)
        print(f"dastur to'xtadi ({p.returncode}), {i}-holat: {cases[i][0]!r} {cases[i][2]!r}\n{p.stderr[:3000]}")
        bad += 1
    print(f"urug' {seed}: {len(cases)} holat, {hits} moslik, {bad} xato, {loose} ma'lum farq (bo'sh takror), {skipped} tashlandi (Python sekin)")
    sys.exit(bad > 0)


if __name__ == "__main__":
    main()
