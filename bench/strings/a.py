import sys
n = int(sys.argv[1]); parts = []; x = 42
for i in range(n):
    x = (x * 1103515245 + 12345) % 2147483648
    parts.append(f"w{x // 65536 % 5000}")
    parts.append("\n" if i % 10 == 9 else " ")
count = {}; total = 0
for line in "".join(parts).split("\n"):
    for w in line.split(" "):
        if not w: continue
        count[w] = count.get(w, 0) + 1
        total += len(w)
keys = sorted(count)
out = "".join(k.upper() + ":" + str(count[k]) + ";" for k in keys)
print(total, len(keys), len(out), out[:20])
