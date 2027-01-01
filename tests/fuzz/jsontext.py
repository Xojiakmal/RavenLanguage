#!/usr/bin/env python3
"""JSON'ning to'g'ridan-to'g'ri yo'lini (`read_T`, `jsonw_T`) oraliq `Json` li yo'l va Python bilan solishtiradi.

Odatiy o'qish yo'li kalitdagi qochirish bilan majburlanadi: `{"\\u0076": ...}` ni tez yo'l rad etadi.
Odatiy yozish yo'li: qiymat avval `Json` o'zgaruvchisiga olinadi. Sonlar Python `float` va `repr` bilan tekshiriladi.
Ishlatish: tests/fuzz/jsontext.py [nechta=20000] [urug']. SAN=0 sanitizersiz.
"""
import json
import os
import random
import re
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RAVEN = os.environ.get("RAVEN", os.path.join(ROOT, "compiler/target/release/raven"))

PROGRAM = r'''import fs
import json

enum Color { red, green, dark_blue }
struct Tag { key: str, n: int = 7 }
struct Item {
    id: int
    name: str
    price: float
    on: bool
    color: Color
    tags: List[Tag]
    note: Option[str]
    more: Map[str, Option[float]]
    list: List[int] = []
    any: Option[json.Json]
}
struct Box[T] { v: T }

fn same[T: Json](text: str, x: T) -> str {
    let fast: Result[T] = json.decode(text)
    let slow: Result[Box[T]] = json.decode("\{\"\\u0076\":{text}\}")
    match fast {
        ok(a) => {
            let out = json.encode(a)
            let j: json.Json = a
            assert(out == json.encode(j), "yozish {text}")
            match slow {
                ok(b) => {
                    let k: json.Json = b.v
                    assert(out == json.encode(k), "qiymat {text}")
                }
                err(e) => panic("tez yo'l xatoni o'tkazdi {e}: {text}")
            }
            assert(json.encode({"a": a, "b": [1, 2], "c": "q\"\n"}) == "\{\"a\":{out},\"b\":[1,2],\"c\":\"q\\\"\\n\"\}", "literal")
            return out
        }
        err(e) => {
            assert(slow.is_err(), "tez yo'l rad etdi {e}: {text}")
            return "-"
        }
    }
}

fn main() -> Result[void] {
    let item = Item(id: 0, name: "", price: 0.0, on: true, color: Color.red, tags: [], note: none, more: {}, any: none)
    for line in fs.read("in.txt")?.split("\n") {
        if line == "" { continue }
        let text = line.slice(1, line.len)
        if line.slice(0, 1) == "f" {
            print(same(text, [1.0]))
        } else {
            print(same(text, item))
            print(same(text, [item]))
            print(same(text, {"a": item}))
            print(same(text, Color.red))
            print(same(text, some(1)))
            let j: json.Json = 1
            print(same(text, j))
        }
    }
    return ok()
}
'''

CHARS = ["a", "b", "Z", " ", "é", "ш", "😀", "\x7f", '\\"', "\\\\", "\\n", "\\t", "\\u0001", "\\u00e9", "\\ud83d\\ude00", "\\/", "uzunroq matn"]


def text(r):
    return '"' + "".join(r.choice(CHARS) for _ in range(r.choice([0, 1, 3, 8, 20]))) + '"'


def integer(r):
    return str(r.choice([0, 1, -1, 7, 2**53, 2**53 + 1, 2**63 - 1, -(2**63), r.randrange(-(10**6), 10**6)]))


def number(r):
    k = r.randrange(8)
    if k == 0:
        return integer(r)
    if k == 1:
        v = struct.unpack("<d", struct.pack("<Q", r.getrandbits(64)))[0]
        return repr(v) if v == v and abs(v) != float("inf") else "-0.0"
    if k == 2:
        return f"{r.randrange(-(10**r.randrange(1, 19)), 10**18)}e{r.randrange(-330, 300)}"
    if k == 3:
        return f"{r.randrange(10**r.randrange(1, 17))}.{r.randrange(10**r.randrange(1, 12)):0{r.randrange(1, 14)}d}"
    if k == 4:
        return r.choice(["0.1", "-0.0", "0.0", "1e0", "1E+22", "1e23", "9007199254740993.0", "0.30000000000000004", "1e-7", "123456789012345.6", "4.35", "1e15", "1e16", "5e-324", "0.000001"])
    return f"{'-' if r.random() < 0.3 else ''}{r.randrange(2000)}.{r.randrange(100):02d}"


def value(r, d=0):
    k = r.randrange(9 if d < 3 else 6)
    if k < 6:
        return [lambda: "null", lambda: "true", lambda: "false", lambda: text(r), lambda: integer(r), lambda: number(r)][k]()
    if k == 6:
        return "[" + sp(r).join(",".join(value(r, d + 1) for _ in range(r.randrange(4))).split(" ")) + "]"
    return "{" + ",".join(f"{text(r)}:{value(r, d + 1)}" for _ in range(r.randrange(4))) + "}"


def sp(r):
    return r.choice(["", "", "", " ", " \t", "  "])


def obj(r, fields):
    fields = [f for f in fields if r.random() > (0.5 if f[2] else 0.01)]
    if r.random() < 0.3:
        r.shuffle(fields)
    if r.random() < 0.1:
        fields.insert(r.randrange(len(fields) + 1), ("begona", value(r), True))
    if fields and r.random() < 0.02:
        fields.append(r.choice(fields))
    return "{" + sp(r) + ",".join(f'{sp(r)}"{k}"{sp(r)}:{sp(r)}{v}{sp(r)}' for k, v, _ in fields) + "}"


def item(r):
    tag = lambda: obj(r, [("key", text(r), False), ("n", integer(r), True)])
    return obj(r, [
        ("id", integer(r), False),
        ("name", text(r), False),
        ("price", number(r), False),
        ("on", r.choice(["true", "false"]), False),
        ("color", r.choice(['"red"', '"green"', '"dark_blue"']), False),
        ("tags", "[" + ",".join(tag() for _ in range(r.randrange(4))) + "]", False),
        ("note", r.choice(["null", text(r)]), True),
        ("more", "{" + ",".join(f"{r.choice([text(r), chr(34) + 'k' + chr(34)])}:{r.choice(['null', number(r)])}" for _ in range(r.randrange(4))) + "}", False),
        ("list", "[" + ",".join(integer(r) for _ in range(r.randrange(4))) + "]", True),
        ("any", value(r), True),
    ])


def spoil(r, s):
    i = r.randrange(len(s) + 1)
    k = r.randrange(4)
    if k == 0:
        return s[:i]
    if k == 1:
        return s[:i] + s[i + 1:]
    if k == 2:
        return s[:i] + r.choice('{}[],:"\\0-1.eEntf x\x01') + s[i:]
    j = r.randrange(len(s) + 1)
    return s[:i] + s[j:]


def deep(r):
    n = r.choice([3, 510, 511, 513])  # 512 emas: `Box` bitta qavat qo'shadi
    return "[" * n + "]" * n


def main():
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 20000
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else random.randrange(10**9)
    r = random.Random(seed)
    lines, floats = [], []
    for i in range(count):
        if i % 4 == 0:
            xs = [number(r) for _ in range(5)]
            lines.append("f[" + ",".join(xs) + "]")
            floats.append(xs)
            continue
        s = deep(r) if r.random() < 0.002 else r.choice([item, item, lambda r: "[" + item(r) + "," + item(r) + "]", lambda r: '{"a":' + item(r) + "}", value])(r)
        if r.random() < 0.3:
            s = spoil(r, s)
        lines.append("x" + s)
    with tempfile.TemporaryDirectory(prefix="raven-fuzz-") as d:
        with open(d + "/p.rv", "w") as f:
            f.write(PROGRAM)
        with open(d + "/in.txt", "w") as f:
            f.write("\n".join(lines))
        args = [] if os.environ.get("SAN") == "0" else ["--sanitize"]
        p = subprocess.run([RAVEN, *args, "p.rv"], cwd=d, capture_output=True, timeout=600)
    if p.returncode:
        print(f"urug' {seed}: kod {p.returncode}\n" + p.stderr.decode(errors="replace")[:3000])
        sys.exit(1)
    out = p.stdout.decode().split("\n")
    at = good = 0
    for line in lines:
        if line[0] != "f":
            good += sum(x != "-" for x in out[at:at + 6])
            at += 6
            continue
        got, xs = out[at], json.loads(line[1:])
        at += 1
        want = [float(x) for x in xs]
        if any(abs(x) == float("inf") for x in want):
            continue
        digits = lambda s: re.sub(r"[eE].*|[-.]", "", s).strip("0")
        words = got[1:-1].split(",")
        for w, x in zip(words, want):
            if struct.pack("<d", float(w)) != struct.pack("<d", x) or digits(w) != digits(repr(x)):
                print(f"urug' {seed}: son {x!r} -> {w}")
                sys.exit(1)
        assert len(words) == len(want), got
    print(f"json: {count} ta matn, {good} tasi o'qildi, {len(floats) * 5} ta son, urug' {seed}: farq yo'q")


main()
