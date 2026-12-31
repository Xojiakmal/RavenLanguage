#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
static void quick(int64_t* a, int64_t lo, int64_t hi) {
    int64_t i = lo, j = hi, p = a[(lo + hi) / 2];
    while (i <= j) {
        while (a[i] < p) i++;
        while (a[j] > p) j--;
        if (i <= j) {
            int64_t t = a[i];
            a[i++] = a[j];
            a[j--] = t;
        }
    }
    if (lo < j) quick(a, lo, j);
    if (i < hi) quick(a, i, hi);
}
int main(int c, char** v) {
    int64_t n = atol(v[1]), x = 42, h = 0, len = 0, cap = 0, *a = NULL;
    for (int64_t i = 0; i < n; i++) {
        x = (x * 1103515245 + 12345) % 2147483648;
        if (len == cap) a = realloc(a, (cap = cap ? cap * 2 : 4) * sizeof *a);
        a[len++] = x;
    }
    quick(a, 0, n - 1);
    for (int64_t i = 0; i < n; i++) h = (h * 31 + a[i]) % 1000000007;
    printf("%ld\n", h);
}
