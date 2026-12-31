import sys
def make(n, k): return [[float((i * k + j) % 10) for j in range(n)] for i in range(n)]
def mul(a, b, n):
    c = [[0.0] * n for _ in range(n)]
    for i in range(n):
        ci = c[i]
        for k in range(n):
            x = a[i][k]; bk = b[k]
            for j in range(n): ci[j] += x * bk[j]
    return c
n = int(sys.argv[1])
print(sum(sum(r) for r in mul(make(n, 3), make(n, 7), n)))
