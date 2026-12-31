// Qo'lda yozilgan ochiq adresli hash jadval (chiziqli qidirish, yarmigacha to'ladi).
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
typedef struct { int64_t k, v; bool used; } Ent;
typedef struct { Ent* e; uint64_t mask; int64_t len; } Map;
static uint64_t hash(int64_t k) {
    uint64_t h = (uint64_t)k * 0x9E3779B97F4A7C15u;
    return h ^ h >> 32;
}
static Ent* find(Map* m, int64_t k) {
    uint64_t p = hash(k) & m->mask;
    while (m->e[p].used && m->e[p].k != k) p = (p + 1) & m->mask;
    return &m->e[p];
}
static void put(Map* m, int64_t k, int64_t v) {
    if ((uint64_t)m->len * 2 > m->mask) {
        Map n = {calloc((m->mask + 1) * 2, sizeof(Ent)), m->mask * 2 + 1, m->len};
        for (uint64_t i = 0; i <= m->mask; i++)
            if (m->e[i].used) *find(&n, m->e[i].k) = m->e[i];
        free(m->e);
        *m = n;
    }
    Ent* e = find(m, k);
    if (!e->used) m->len++;
    *e = (Ent){k, v, true};
}
int main(int c, char** v) {
    int64_t n = atol(v[1]), x = 42, hits = 0, sum = 0;
    Map m = {calloc(16, sizeof(Ent)), 15, 0};
    for (int64_t i = 0; i < n; i++) {
        x = (x * 1103515245 + 12345) % 2147483648;
        int64_t k = x / 1024 % 500000;
        Ent* e = find(&m, k);
        put(&m, k, (e->used ? e->v : 0) + 1);
    }
    for (int64_t i = 0; i < n; i++) hits += find(&m, i)->used;
    for (uint64_t i = 0; i <= m.mask; i++)
        if (m.e[i].used) sum = (sum + m.e[i].k * m.e[i].v) % 1000000007;
    printf("%ld %ld %ld\n", m.len, hits, sum);
}
