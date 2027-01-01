import queue
import sys
import threading

n = int(sys.argv[1])
jobs, out = queue.Queue(64), queue.Queue(64)


def feed():
    for i in range(n):
        jobs.put((i, [f"qator {k}" for k in range(100)]))
    for _ in range(4):
        jobs.put(None)


def work():
    while (j := jobs.get()) is not None:
        out.put(sum(map(len, j[1])) + j[0] % 3)
    out.put(-1)


for f in [feed] + [work] * 4:
    threading.Thread(target=f).start()
total, left = 0, 4
while left:
    x = out.get()
    if x < 0:
        left -= 1
    else:
        total += x
print(total)
