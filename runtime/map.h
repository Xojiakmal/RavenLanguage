//# type
// Yozuvlar qo'shilish tartibida, idx: xeshning yuqori 32 biti va yozuv raqami + 1.
// h == 0: o'chirilgan yozuv. idx da 0: bo'sh, 0xFFFFFFFF: o'chirilgan.
typedef struct { uint64_t h; @KT k; @VT v; } Ent_@M;
struct @M { int64_t rc, len, used, cap; uint64_t mask; Ent_@M* ents; uint64_t* idx; };
static RV_TLS @M empty_@M = {RV_IMM, 0, 0, 0, 0, NULL, NULL};
//# core @K.core @V.core @K.eq @K.hash
static inline @M* retain_@M(@M* m) {
    m->rc++;
    return m;
}
static void drop_ents_@M(@M* m) {
    for (int64_t i = 0; i < m->used; i++) {
        if (!m->ents[i].h) continue;
        release_@K(m->ents[i].k);
        release_@V(m->ents[i].v);
    }
    free(m->ents);
}
static inline void release_@M(@M* m) {
    if (--m->rc == 0) {
        drop_ents_@M(m);
        free(m);
    }
}
static inline uint64_t mhash_@M(@KT k) { return hash_@K(k) | ((uint64_t)1 << 63); }
static inline int64_t find_@M(@M* m, @KT k, uint64_t h) {
    if (m->len == 0) return -1;
    for (uint64_t p = h & m->mask;; p = (p + 1) & m->mask) {
        uint64_t s = m->idx[p];
        if (s == 0) return -1;
        if ((s >> 32) == (h >> 32)) {
            int64_t i = (int64_t)(uint32_t)s - 1;
            if (eq_@K(m->ents[i].k, k)) return i;
        }
    }
}
// Jadvalning o'zi: yozuvlarning egalari hali sanalmagan.
static @M* clone_@M(@M* m) {
    @M* r = rv_alloc(sizeof(@M));
    *r = *m;
    r->rc = 1;
    size_t es = (size_t)m->cap * sizeof(Ent_@M);
    r->ents = rv_alloc(es + (size_t)m->cap * 2 * sizeof(uint64_t));
    r->idx = (uint64_t*)((char*)r->ents + es);
    memcpy(r->ents, m->ents, (size_t)m->used * sizeof(Ent_@M));
    memcpy(r->idx, m->idx, (size_t)m->cap * 2 * sizeof(uint64_t));
    return r;
}
// Yagona nusxa qiladi, grow bo'lsa kamida bitta bo'sh joy bilan.
static RV_COLD @M* rebuild_@M(@M** p, bool grow) {
    @M* m = *p;
    if (!grow && m->cap) {
        @M* r = clone_@M(m);
        for (int64_t i = 0; i < r->used; i++) {
            if (!r->ents[i].h) continue;
            r->ents[i].k = retain_@K(r->ents[i].k);
            r->ents[i].v = retain_@V(r->ents[i].v);
        }
        release_@M(m);
        return *p = r;
    }
    int64_t cap = m->cap;
    if (cap == 0) cap = 8;
    else if (grow && m->len > cap / 2) cap *= 2;
    if (cap >= (int64_t)1 << 31) rv_oom();
    size_t es = rv_size(0, cap, sizeof(Ent_@M));
    Ent_@M* ents = rv_alloc(rv_size(es, cap * 2, sizeof(uint64_t)));
    uint64_t* idx = (uint64_t*)((char*)ents + es);
    memset(idx, 0, (size_t)cap * 2 * sizeof(uint64_t));
    uint64_t mask = (uint64_t)cap * 2 - 1;
    bool shared = m->rc != 1;
    int64_t n = 0;
    for (int64_t i = 0; i < m->used; i++) {
        Ent_@M e = m->ents[i];
        if (!e.h) continue;
        if (shared) {
            e.k = retain_@K(e.k);
            e.v = retain_@V(e.v);
        }
        ents[n++] = e;
        uint64_t q = e.h & mask;
        while (idx[q]) q = (q + 1) & mask;
        idx[q] = (e.h >> 32 << 32) | (uint64_t)n;
    }
    if (shared) {
        release_@M(m);
        m = rv_alloc(sizeof(@M));
        m->rc = 1;
        m->len = n;
        *p = m;
    } else {
        free(m->ents);
    }
    m->used = n;
    m->cap = cap;
    m->mask = mask;
    m->ents = ents;
    m->idx = idx;
    return m;
}
static inline @M* uniq_@M(@M** p) {
    @M* m = *p;
    return rv_unlikely(m->rc != 1) ? rebuild_@M(p, false) : m;
}
static RV_COLD _Noreturn void nokey_@M(int line) { rv_panic_c("Map'da bunday kalit yo'q", line); }
static inline @VT* at_@M(@M* m, @KT k, int line) {
    int64_t i = find_@M(m, k, mhash_@M(k));
    if (rv_unlikely(i < 0)) nokey_@M(line);
    return &m->ents[i].v;
}
static inline @VT* mat_@M(@M** p, @KT k, int line) {
    @M* m = uniq_@M(p);
    return at_@M(m, k, line);
}
static inline bool has_@M(@M* m, @KT k) { return find_@M(m, k, mhash_@M(k)) >= 0; }
static inline void put_@M(@M** p, @M* m, @KT k, uint64_t h, @VT v) {
    if (rv_unlikely(m->used >= m->cap)) m = rebuild_@M(p, true);
    m->ents[m->used++] = (Ent_@M){h, retain_@K(k), v};
    m->len++;
    uint64_t q = h & m->mask;
    while (m->idx[q]) q = (q + 1) & m->mask;
    m->idx[q] = (h >> 32 << 32) | (uint64_t)m->used;
}
static void set_@M(@M** p, @KT k, @VT v) {
    @M* m = uniq_@M(p);
    uint64_t h = mhash_@M(k);
    int64_t i = find_@M(m, k, h);
    if (i < 0) {
        put_@M(p, m, k, h, v);
        return;
    }
    @VT old = m->ents[i].v;
    m->ents[i].v = v;
    release_@V(old);
}
//# add
static inline void add_@M(@M** p, @KT k, @VT n, int line) {
    @M* m = uniq_@M(p);
    uint64_t h = mhash_@M(k);
    int64_t i = find_@M(m, k, h);
    if (i < 0) put_@M(p, m, k, h, 0 + n);
    else m->ents[i].v = _Generic(n, double: m->ents[i].v + n, default: rv_add(m->ents[i].v, n, line));
}
//# get @O.core
static @O get_@M(@M* m, @KT k) {
    int64_t i = find_@M(m, k, mhash_@M(k));
    return i < 0 ? mk_@O_1() : mk_@O_0(retain_@V(m->ents[i].v));
}
//# get_or
static inline @VT get_or_@M(@M* m, @KT k, @VT d) {
    int64_t i = find_@M(m, k, mhash_@M(k));
    return retain_@V(i < 0 ? d : m->ents[i].v);
}
//# remove @O.core
static @O remove_@M(@M** p, @KT k) {
    uint64_t h = mhash_@M(k);
    if (find_@M(*p, k, h) < 0) return mk_@O_1();
    @M* m = uniq_@M(p);
    int64_t i = find_@M(m, k, h);
    uint64_t q = h & m->mask;
    while ((uint32_t)m->idx[q] != (uint32_t)(i + 1)) q = (q + 1) & m->mask;
    m->idx[q] = 0xFFFFFFFFu;
    Ent_@M* e = &m->ents[i];
    e->h = 0;
    m->len--;
    @VT v = e->v;
    release_@K(e->k);
    return mk_@O_0(v);
}
//# keys @LK.core
static @LK* keys_@M(@M* m) {
    @LK* x = new_@LK(m->len);
    for (int64_t i = 0; i < m->used; i++)
        if (m->ents[i].h) x->data[x->len++] = retain_@K(m->ents[i].k);
    return x;
}
//# values @LV.core
static @LV* values_@M(@M* m) {
    @LV* x = new_@LV(m->len);
    for (int64_t i = 0; i < m->used; i++)
        if (m->ents[i].h) x->data[x->len++] = retain_@V(m->ents[i].v);
    return x;
}
//# clear
static void clear_@M(@M** p) {
    @M* m = *p;
    *p = &empty_@M;
    release_@M(m);
}
//# dup @K.dup @V.dup
static @M* dup_@M(@M* m) {
    // Bo'shi ham yangi xotira: `empty_@M` shu oqimniki, oqim tugasa o'chadi.
    if (!m->len) {
        @M* r = rv_alloc(sizeof(@M));
        *r = (@M){.rc = 1};
        return r;
    }
    @M* r = clone_@M(m);
    for (int64_t i = 0; i < r->used; i++) {
        if (!r->ents[i].h) continue;
        r->ents[i].k = dup_@K(r->ents[i].k);
        r->ents[i].v = dup_@V(r->ents[i].v);
    }
    return r;
}
//# give @K.give @V.give
static @M* give_@M(@M* m) {
    if (m->rc != 1) {
        @M* r = dup_@M(m);
        release_@M(m);
        return r;
    }
    for (int64_t i = 0; i < m->used; i++) {
        if (!m->ents[i].h) continue;
        m->ents[i].k = give_@K(m->ents[i].k);
        m->ents[i].v = give_@V(m->ents[i].v);
    }
    return m;
}
//# eq @V.eq
static bool eq_@M(@M* a, @M* b) {
    if (a->len != b->len) return false;
    for (int64_t i = 0; i < a->used; i++) {
        Ent_@M* e = &a->ents[i];
        if (!e->h) continue;
        int64_t j = find_@M(b, e->k, e->h);
        if (j < 0 || !eq_@V(e->v, b->ents[j].v)) return false;
    }
    return true;
}
//# show @K.show @V.show
static void show_@M(RvStr** b, @M* m, bool quoted) {
    bool first = true;
    rv_putc(b, '{');
    for (int64_t i = 0; i < m->used; i++) {
        if (!m->ents[i].h) continue;
        if (!first) rv_puts(b, ", ");
        first = false;
        show_@K(b, m->ents[i].k, true);
        rv_puts(b, ": ");
        show_@V(b, m->ents[i].v, true);
    }
    rv_putc(b, '}');
}
