import sys
n = int(sys.argv[1]); m = {}; x = 42
for _ in range(n):
    x = (x * 1103515245 + 12345) % 2147483648
    k = x // 1024 % 500000
    m[k] = m.get(k, 0) + 1
hits = 0
for i in range(n):
    if i in m: hits += 1
s = 0
for k, v in m.items(): s = (s + k * v) % 1000000007
print(len(m), hits, s)
