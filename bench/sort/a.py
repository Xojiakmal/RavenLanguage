import sys
def quick(a, lo, hi):
    i = lo; j = hi; p = a[(lo + hi) // 2]
    while i <= j:
        while a[i] < p: i += 1
        while a[j] > p: j -= 1
        if i <= j:
            a[i], a[j] = a[j], a[i]
            i += 1; j -= 1
    if lo < j: quick(a, lo, j)
    if i < hi: quick(a, i, hi)
n = int(sys.argv[1]); a = []; x = 42
for _ in range(n):
    x = (x * 1103515245 + 12345) % 2147483648
    a.append(x)
quick(a, 0, n - 1)
h = 0
for v in a: h = (h * 31 + v) % 1000000007
print(h)
