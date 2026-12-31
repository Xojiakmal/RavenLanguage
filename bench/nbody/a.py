import sys
from math import sqrt
class Body:
    __slots__ = "x", "y", "z", "vx", "vy", "vz", "m"
    def __init__(s, *a): s.x, s.y, s.z, s.vx, s.vy, s.vz, s.m = a
def energy(b):
    e = 0.0
    for i, p in enumerate(b):
        e += 0.5 * p.m * (p.vx * p.vx + p.vy * p.vy + p.vz * p.vz)
        for q in b[i + 1:]:
            dx = p.x - q.x; dy = p.y - q.y; dz = p.z - q.z
            e -= p.m * q.m / sqrt(dx * dx + dy * dy + dz * dz)
    return e
def advance(b, dt):
    n = len(b)
    for i in range(n):
        p = b[i]
        for j in range(i + 1, n):
            q = b[j]
            dx = p.x - q.x; dy = p.y - q.y; dz = p.z - q.z
            d2 = dx * dx + dy * dy + dz * dz
            mag = dt / (d2 * sqrt(d2))
            mi = p.m * mag; mj = q.m * mag
            p.vx -= dx * mj; p.vy -= dy * mj; p.vz -= dz * mj
            q.vx += dx * mi; q.vy += dy * mi; q.vz += dz * mi
    for p in b:
        p.x += dt * p.vx; p.y += dt * p.vy; p.z += dt * p.vz
b = [Body(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 39.47), Body(4.84, -1.16, -0.1, 0.6, 2.81, -0.02, 0.037),
     Body(8.34, 4.12, -0.4, -1.01, 1.81, 0.008, 0.011), Body(12.89, -15.11, -0.22, 1.08, 0.86, -0.01, 0.0017),
     Body(15.37, -25.9, 0.179, 0.97, 0.59, -0.03, 0.002)]
print(energy(b))
for _ in range(int(sys.argv[1])): advance(b, 0.01)
print(energy(b))
