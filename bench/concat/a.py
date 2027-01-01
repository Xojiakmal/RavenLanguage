import sys

n = int(sys.argv[1])
s = ""
xs = []
for i in range(n):
    s = s + f"qator {i}; "
    xs += [i % 7]
print(len(s), len(xs), sum(xs))
