import sys

n = int(sys.argv[1])
count = {}
groups = {}
for i in range(n):
    k = f"k{i * 7919 % 2000}"
    count[k] = count.get(k, 0) + 1
    groups.setdefault(i * 31 % 500, []).append(i)
copies = 0
for i in range(200):
    c = dict(count)
    c[f"yangi{i}"] = i
    copies += len(c)
print(len(count), len(groups), max(map(len, groups.values())), copies)
