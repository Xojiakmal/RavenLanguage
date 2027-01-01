"""Har testni bir necha marta ishlatib, eng kichik vaqtni oladi (shovqinga eng chidamli o'lchov)."""
import os
import resource
import subprocess
import sys
import tempfile
import time

CC = os.environ.get("CC", "clang")
RUNS = int(os.environ.get("RUNS", "7"))
RAVEN = os.environ.get("RAVEN", "compiler/target/release/raven")
# Nomi: (Raven va C uchun hajm, Python uchun kichikroq hajm)
TESTS = {
    "fib": (40, 30),
    "nbody": (5_000_000, 50_000),
    "matrix": (800, 160),
    "sort": (10_000_000, 300_000),
    "map": (10_000_000, 1_000_000),
    "strings": (5_000_000, 500_000),
}
# C nusxasi yo'q: kutubxona va xotira bilan ishlash. Vaqt va eng ko'p xotira oldingi o'lchov bilan solishtiriladi.
MORE = {
    "concat": (100_000, 20_000),
    "csv": (2_000_000, 200_000),
    "group": (3_000_000, 300_000),
    "json": (1_000, 200),
    "chan": (30_000, 3_000),
}


def peak(cmd):
    """Protsessor vaqti va o'tgan vaqt (ms), eng ko'p xotira (MB), chiqishi."""
    with tempfile.TemporaryFile() as f:
        t = time.perf_counter()
        p = subprocess.Popen(cmd, stdout=f)
        _, code, u = os.wait4(p.pid, 0)
        wall = (time.perf_counter() - t) * 1000
        p.returncode = os.waitstatus_to_exitcode(code)
        assert p.returncode == 0, (cmd, p.returncode)
        f.seek(0)
        return (u.ru_utime + u.ru_stime) * 1000, wall, u.ru_maxrss / 1024, f.read().decode()


def more(only, d):
    print(f"\n{'test':<9}{'Raven, ms':>11}{'soat, ms':>10}{'xotira, MB':>12}{'Python/Raven':>14}")
    for t in only:
        big, small = MORE[t]
        r = f"{d}/{t}-rv"
        subprocess.run([RAVEN, "build", f"bench/{t}/a.rv", "-o", r], check=True, env={**os.environ, "RAVEN_CC": CC})
        runs = [peak([r, str(big)]) for _ in range(RUNS)]
        py = min((peak([sys.executable, f"bench/{t}/a.py", str(small)]) for _ in range(2)), key=lambda x: x[1])
        rs = min((peak([r, str(small)]) for _ in range(5)), key=lambda x: x[1])
        assert same(py[3], rs[3]), f"{t}: Python natijasi farqli\n{py[3]}\n{rs[3]}"
        cpu, wall, mem = (min(x[i] for x in runs) for i in range(3))
        print(f"{t:<9}{cpu:>11.0f}{wall:>10.0f}{mem:>12.0f}{py[1] / rs[1]:>13.0f}x", flush=True)


def start():
    """`raven fayl.rv`: birinchi va keyingi ishga tushish."""
    with tempfile.TemporaryDirectory(prefix="raven-bench-") as d:
        env = {**os.environ, "RAVEN_CC": CC, "XDG_CACHE_HOME": d}
        ms = []
        for _ in range(4):
            t = time.perf_counter()
            subprocess.run([RAVEN, "bench/concat/a.rv", "1"], check=True, env=env, stdout=subprocess.DEVNULL)
            ms.append((time.perf_counter() - t) * 1000)
    print(f"\nishga tushish: birinchi {ms[0]:.0f} ms, keyingi {min(ms[1:]):.0f} ms")


def measure(cmd):
    """Protsessor vaqti (foydalanuvchi + tizim), ms, va chiqishi."""
    a = resource.getrusage(resource.RUSAGE_CHILDREN)
    out = subprocess.run(cmd, capture_output=True, check=True).stdout.decode()
    b = resource.getrusage(resource.RUSAGE_CHILDREN)
    return (b.ru_utime + b.ru_stime - a.ru_utime - a.ru_stime) * 1000, out


def same(a, b):
    """Matnlar teng yoki sonlari 1e-9 aniqlikda teng."""
    a, b = a.split(), b.split()

    def eq(x, y):
        try:
            return x == y or abs(float(x) - float(y)) <= 1e-9 * abs(float(y))
        except ValueError:
            return False

    return len(a) == len(b) and all(map(eq, a, b))


def main():
    names = sys.argv[1:] or [*TESTS, *MORE, "start"]
    only = [t for t in names if t in TESTS]
    ratios = []
    if only:
        print(f"{CC} -O2, {RUNS} martadan eng yaxshisi, protsessor vaqti")
        print(f"{'test':<9}{'C, ms':>9}{'Raven, ms':>11}{'Raven/C':>9}{'Python/Raven':>14}")
    with tempfile.TemporaryDirectory(prefix="raven-bench-") as d:
        for t in only:
            big, small = TESTS[t]
            c, r = f"{d}/{t}-c", f"{d}/{t}-rv"
            subprocess.run([CC, "-O2", "-o", c, f"bench/{t}/a.c", "-lm"], check=True)
            subprocess.run([RAVEN, "build", f"bench/{t}/a.rv", "-o", r], check=True, env={**os.environ, "RAVEN_CC": CC})
            best = {c: 1e18, r: 1e18}
            # Navbatma-navbat: chastota va harorat o'zgarishi ikkalasiga teng ta'sir qiladi.
            for _ in range(RUNS):
                outs = []
                for exe in (c, r):
                    ms, out = measure([exe, str(big)])
                    best[exe] = min(best[exe], ms)
                    outs.append(out)
                assert same(*outs), f"{t}: natijalar farqli\n{outs}"
            # Python kichik hajmda, Raven bilan aynan bir xil hajmda solishtiriladi.
            py, po = min(measure([sys.executable, f"bench/{t}/a.py", str(small)]) for _ in range(2))
            rs, ro = min(measure([r, str(small)]) for _ in range(5))
            assert same(po, ro), f"{t}: Python natijasi farqli\n{po}\n{ro}"
            ratio = best[r] / best[c]
            ratios.append(ratio)
            fast = f"{py / rs:.0f}x" if rs >= 1 else f">{py:.0f}x"
            print(f"{t:<9}{best[c]:>9.0f}{best[r]:>11.0f}{ratio:>9.2f}{fast:>14}", flush=True)
        if ratios:
            ratios.sort()
            n = len(ratios)
            med = (ratios[(n - 1) // 2] + ratios[n // 2]) / 2
            print(f"mediana Raven/C: {med:.2f}")
        rest = [t for t in names if t in MORE]
        if rest:
            more(rest, d)
    if "start" in names:
        start()


main()
