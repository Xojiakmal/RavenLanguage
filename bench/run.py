"""Har testni bir necha marta ishlatib, eng kichik vaqtni oladi (shovqinga eng chidamli o'lchov)."""
import os
import resource
import subprocess
import sys
import tempfile
import time

CC = os.environ.get("CC", "clang")
RUNS = int(os.environ.get("RUNS", "7"))
RAVEN = "compiler/target/release/raven"
# Nomi: (Raven va C uchun hajm, Python uchun kichikroq hajm)
TESTS = {
    "fib": (40, 30),
    "nbody": (5_000_000, 50_000),
    "matrix": (800, 160),
    "sort": (10_000_000, 300_000),
    "map": (10_000_000, 1_000_000),
    "strings": (5_000_000, 500_000),
}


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
    only = sys.argv[1:] or list(TESTS)
    ratios = []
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
    ratios.sort()
    n = len(ratios)
    med = (ratios[(n - 1) // 2] + ratios[n // 2]) / 2
    print(f"mediana Raven/C: {med:.2f}")


main()
