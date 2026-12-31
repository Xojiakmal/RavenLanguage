#include <math.h>
#include <stdio.h>
#include <stdlib.h>
typedef struct { double x, y, z, vx, vy, vz, m; } Body;
static double energy(Body* b, long n) {
    double e = 0;
    for (long i = 0; i < n; i++) {
        e += 0.5 * b[i].m * (b[i].vx * b[i].vx + b[i].vy * b[i].vy + b[i].vz * b[i].vz);
        for (long j = i + 1; j < n; j++) {
            double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
            e -= b[i].m * b[j].m / sqrt(dx * dx + dy * dy + dz * dz);
        }
    }
    return e;
}
static void advance(Body* b, long n, double dt) {
    for (long i = 0; i < n; i++) {
        for (long j = i + 1; j < n; j++) {
            double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
            double d2 = dx * dx + dy * dy + dz * dz, mag = dt / (d2 * sqrt(d2));
            double mi = b[i].m * mag, mj = b[j].m * mag;
            b[i].vx -= dx * mj; b[i].vy -= dy * mj; b[i].vz -= dz * mj;
            b[j].vx += dx * mi; b[j].vy += dy * mi; b[j].vz += dz * mi;
        }
    }
    for (long i = 0; i < n; i++) {
        b[i].x += dt * b[i].vx; b[i].y += dt * b[i].vy; b[i].z += dt * b[i].vz;
    }
}
int main(int c, char** v) {
    long n = atol(v[1]);
    Body* b = malloc(5 * sizeof *b);
    b[0] = (Body){0, 0, 0, 0, 0, 0, 39.47};
    b[1] = (Body){4.84, -1.16, -0.1, 0.6, 2.81, -0.02, 0.037};
    b[2] = (Body){8.34, 4.12, -0.4, -1.01, 1.81, 0.008, 0.011};
    b[3] = (Body){12.89, -15.11, -0.22, 1.08, 0.86, -0.01, 0.0017};
    b[4] = (Body){15.37, -25.9, 0.179, 0.97, 0.59, -0.03, 0.002};
    printf("%.17g\n", energy(b, 5));
    for (long i = 0; i < n; i++) advance(b, 5, 0.01);
    printf("%.17g\n", energy(b, 5));
}
