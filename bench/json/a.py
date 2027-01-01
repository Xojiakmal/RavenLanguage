import json
import sys

n = int(sys.argv[1])
items = [{"id": i, "name": f'nom "{i}"', "price": i * 0.5, "tags": ["a", f"b{i}"], "note": None} for i in range(200)]
size = total = 0
for _ in range(n):
    text = json.dumps(items)
    size += len(text)
    total += json.loads(text)[-1]["id"]
print("true" if size > 0 else "false", total)
