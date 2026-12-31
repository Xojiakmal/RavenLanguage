// Odatdagi C: o'suvchi bufer, har so'zga malloc, ochiq adresli hash jadval, qsort.
#include <ctype.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct { char* p; size_t len, cap; } Buf;
static void add(Buf* b, const char* s, size_t n) {
    if (b->len + n + 1 > b->cap) b->p = realloc(b->p, b->cap = (b->len + n + 1) * 2);
    memcpy(b->p + b->len, s, n);
    b->len += n;
    b->p[b->len] = 0;
}
typedef struct { char* k; size_t n; int64_t v; } Ent;
static Ent* tab;
static size_t mask = 15, len;
static Ent* find(const char* k, size_t n) {
    uint64_t h = 14695981039346656037u;
    for (size_t i = 0; i < n; i++) h = (h ^ (unsigned char)k[i]) * 1099511628211u;
    size_t p = (h ^ h >> 32) & mask;
    while (tab[p].k && (tab[p].n != n || memcmp(tab[p].k, k, n))) p = (p + 1) & mask;
    return &tab[p];
}
static int cmp(const void* a, const void* b) { return strcmp(((Ent*)a)->k, ((Ent*)b)->k); }
int main(int c, char** v) {
    int64_t n = atol(v[1]), x = 42, total = 0;
    Buf text = {0}, out = {0};
    char tmp[64];
    for (int64_t i = 0; i < n; i++) {
        x = (x * 1103515245 + 12345) % 2147483648;
        add(&text, tmp, (size_t)snprintf(tmp, sizeof tmp, "w%ld", x / 65536 % 5000));
        add(&text, i % 10 == 9 ? "\n" : " ", 1);
    }
    tab = calloc(mask + 1, sizeof *tab);
    for (char *s = text.p, *e; *s; s = e + 1) {
        e = s + strcspn(s, " \n");
        size_t k = (size_t)(e - s);
        char* w = malloc(k + 1);
        memcpy(w, s, k);
        w[k] = 0;
        Ent* t = find(w, k);
        if (t->k) {
            t->v++;
            free(w);
        } else {
            *t = (Ent){w, k, 1};
            if (++len * 2 > mask) {
                Ent* old = tab;
                size_t m = mask;
                mask = mask * 2 + 1;
                tab = calloc(mask + 1, sizeof *tab);
                for (size_t i = 0; i <= m; i++)
                    if (old[i].k) *find(old[i].k, old[i].n) = old[i];
                free(old);
            }
        }
        total += (int64_t)k;
        if (!*e) break;
    }
    Ent* a = malloc(len * sizeof *a);
    size_t j = 0;
    for (size_t i = 0; i <= mask; i++)
        if (tab[i].k) a[j++] = tab[i];
    qsort(a, len, sizeof *a, cmp);
    for (size_t i = 0; i < len; i++) {
        for (char* p = a[i].k; *p; p++) *p = (char)toupper((unsigned char)*p);
        add(&out, a[i].k, a[i].n);
        add(&out, tmp, (size_t)snprintf(tmp, sizeof tmp, ":%ld;", a[i].v));
    }
    printf("%ld %zu %zu %.20s\n", total, len, out.len, out.p);
}
