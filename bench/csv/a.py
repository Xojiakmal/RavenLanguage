import sys

n = int(sys.argv[1])
parts = []
for i in range(n):
    parts.append(f"{i},nom{i % 1000},{i * 37 % 1000}\n")
text = "".join(parts)
total = longest = digits = 0
for line in text.split("\n"):
    if line == "":
        continue
    cells = line.split(",")
    total += int(cells[2])
    longest = max(longest, len(cells[1]))
    for c in cells[1]:
        if "0" <= c <= "9":
            digits += 1
print(total, longest, digits)
