#include <stdio.h>
#include <stdlib.h>
static double** new(long n) {
    double** m = malloc(n * sizeof *m);
    for (long i = 0; i < n; i++) m[i] = calloc(n, sizeof **m);
    return m;
}
static double** make(long n, long k) {
    double** m = new(n);
    for (long i = 0; i < n; i++)
        for (long j = 0; j < n; j++) m[i][j] = (i * k + j) % 10;
    return m;
}
static double** mul(double** a, double** b, long n) {
    double** c = new(n);
    for (long i = 0; i < n; i++)
        for (long k = 0; k < n; k++) {
            double x = a[i][k];
            for (long j = 0; j < n; j++) c[i][j] += x * b[k][j];
        }
    return c;
}
int main(int argc, char** v) {
    long n = atol(v[1]);
    double **c = mul(make(n, 3), make(n, 7), n), sum = 0;
    for (long i = 0; i < n; i++)
        for (long j = 0; j < n; j++) sum += c[i][j];
    printf("%.1f\n", sum);
}
