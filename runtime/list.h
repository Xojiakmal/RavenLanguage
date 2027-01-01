//# type
// Sarlavha ataylab `long long`: C uni `int64_t` (long) elementlardan boshqa tur deb biladi,
// shuning uchun element yozuvi uzunlikni o'zgartirmasligi kompilyatorga ma'lum.
struct @L { long long rc, len, cap; @T data[]; };
static RV_TLS @L empty_@L = {RV_IMM, 0, 0};
//# core @E.core
static inline @L* retain_@L(@L* x) {
    x->rc++;
    return x;
}
static __attribute__((noinline)) void free_@L(@L* x) {
    for (int64_t i = 0; i < x->len; i++) release_@E(x->data[i]);
    free(x);
}
static inline void release_@L(@L* x) {
    if (--x->rc == 0) free_@L(x);
}
static inline @L* new_@L(int64_t cap) {
    @L* x = rv_alloc(rv_size(sizeof(@L), cap, sizeof(@T)));
    x->rc = 1;
    x->len = 0;
    x->cap = cap;
    return x;
}
static @L* copy_@L(@T* p, int64_t n, int64_t cap) {
    @L* x = new_@L(cap);
    for (int64_t i = 0; i < n; i++) x->data[i] = retain_@E(p[i]);
    x->len = n;
    return x;
}
static RV_COLD @L* grow_@L(@L** p, int64_t need) {
    @L* x = *p;
    int64_t cap = x->cap;
    if (need > cap) {
        cap = cap * 2 > need ? cap * 2 : need;
        if (cap < 4) cap = 4;
    }
    if (x->rc == 1) {
        x = rv_realloc(x, rv_size(sizeof(@L), cap, sizeof(@T)));
        x->cap = cap;
    } else {
        @L* y = copy_@L(x->data, x->len, cap < x->len ? x->len : cap);
        release_@L(x);
        x = y;
    }
    return *p = x;
}
static inline @L* uniq_@L(@L** p) {
    @L* x = *p;
    return rv_unlikely(x->rc != 1) ? grow_@L(p, x->len) : x;
}
static inline @T* at_@L(@L* x, int64_t i, int line) {
    if (rv_unlikely((uint64_t)i >= (uint64_t)x->len)) rv_panic_idx(i, x->len, line);
    return &x->data[i];
}
static inline @T* mat_@L(@L** p, int64_t i, int line) {
    @L* x = *p;
    if (rv_unlikely((uint64_t)i >= (uint64_t)x->len)) rv_panic_idx(i, x->len, line);
    return &uniq_@L(p)->data[i];
}
static inline void push_@L(@L** p, @T v) {
    @L* x = *p;
    if (rv_unlikely(x->rc != 1 || x->len >= x->cap)) x = grow_@L(p, x->len + 1);
    x->data[x->len++] = v;
}
//# get @O.core
static inline @O get_@L(@L* x, int64_t i) {
    if ((uint64_t)i >= (uint64_t)x->len) return mk_@O_1();
    return mk_@O_0(retain_@E(x->data[i]));
}
//# pop @O.core
static inline @O pop_@L(@L** p) {
    if ((*p)->len == 0) return mk_@O_1();
    @L* x = uniq_@L(p);
    return mk_@O_0(x->data[--x->len]);
}
//# insert
static void insert_@L(@L** p, int64_t i, @T v, int line) {
    @L* x = *p;
    if (rv_unlikely((uint64_t)i > (uint64_t)x->len)) rv_panic_idx(i, x->len, line);
    if (x->rc != 1 || x->len >= x->cap) x = grow_@L(p, x->len + 1);
    memmove(&x->data[i + 1], &x->data[i], (size_t)(x->len - i) * sizeof(@T));
    x->data[i] = v;
    x->len++;
}
//# remove
static @T remove_@L(@L** p, int64_t i, int line) {
    @T v = *mat_@L(p, i, line);
    @L* x = *p;
    x->len--;
    memmove(&x->data[i], &x->data[i + 1], (size_t)(x->len - i) * sizeof(@T));
    return v;
}
//# swap
static inline void swap_@L(@L** p, int64_t i, int64_t j, int line) {
    @T* a = mat_@L(p, i, line);
    @T* b = mat_@L(p, j, line);
    @T t = *a;
    *a = *b;
    *b = t;
}
//# clear
static void clear_@L(@L** p) {
    @L* x = *p;
    if (x->rc == 1) {
        int64_t n = x->len;
        x->len = 0;
        for (int64_t i = 0; i < n; i++) release_@E(x->data[i]);
    } else {
        *p = &empty_@L;
        release_@L(x);
    }
}
//# reverse
static void reverse_@L(@L** p) {
    if ((*p)->len < 2) return;
    @L* x = uniq_@L(p);
    for (int64_t i = 0, j = x->len - 1; i < j; i++, j--) {
        @T t = x->data[i];
        x->data[i] = x->data[j];
        x->data[j] = t;
    }
}
//# slice
static @L* slice_@L(@L* x, int64_t a, int64_t b, int line) {
    if (rv_unlikely(a < 0 || a > b)) rv_panic_idx(a, x->len, line);
    if (rv_unlikely(b > x->len)) rv_panic_idx(b, x->len, line);
    return copy_@L(x->data + a, b - a, b - a);
}
//# filled
static @L* filled_@L(int64_t n, @T v, int line) {
    if (rv_unlikely(n < 0)) rv_panic_c("`List.filled` soni manfiy", line);
    @L* x = new_@L(n);
    for (int64_t i = 0; i < n; i++) x->data[i] = retain_@E(v);
    x->len = n;
    release_@E(v);
    return x;
}
//# cat
static @L* cat_@L(@L* a, @L* b) {
    @L* x = copy_@L(a->data, a->len, a->len + b->len);
    for (int64_t i = 0; i < b->len; i++) x->data[a->len + i] = retain_@E(b->data[i]);
    x->len = a->len + b->len;
    return x;
}
//# append
static void append_@L(@L** p, @L* b) {
    int64_t n = b->len;
    b->rc++;
    @L* x = *p;
    if (x->rc != 1 || x->len + n > x->cap) x = grow_@L(p, x->len + n);
    for (int64_t i = 0; i < n; i++) x->data[x->len + i] = retain_@E(b->data[i]);
    x->len += n;
    release_@L(b);
}
//# dup @E.dup
static @L* dup_@L(@L* x) {
    @L* r = new_@L(x->len);
    for (int64_t i = 0; i < x->len; i++) r->data[i] = dup_@E(x->data[i]);
    r->len = x->len;
    return r;
}
//# give @E.give
// Egaligi bilan berilgan qiymatni boshqa oqimga tayyorlaydi: yakka egali qism joyida qoladi.
static @L* give_@L(@L* x) {
    if (x->rc != 1) {
        @L* r = dup_@L(x);
        release_@L(x);
        return r;
    }
    for (int64_t i = 0; i < x->len; i++) x->data[i] = give_@E(x->data[i]);
    return x;
}
//# eq @E.eq
static bool eq_@L(@L* a, @L* b) {
    if (a->len != b->len) return false;
    for (int64_t i = 0; i < a->len; i++)
        if (!eq_@E(a->data[i], b->data[i])) return false;
    return true;
}
//# index @E.eq
static int64_t index_@L(@L* x, @T v) {
    for (int64_t i = 0; i < x->len; i++)
        if (eq_@E(x->data[i], v)) return i;
    return -1;
}
//# show @E.show
static void show_@L(RvStr** b, @L* x, bool quoted) {
    rv_putc(b, '[');
    for (int64_t i = 0; i < x->len; i++) {
        if (i) rv_puts(b, ", ");
        show_@E(b, x->data[i], true);
    }
    rv_putc(b, ']');
}
//# sort @E.lt
#define RV_LT(a, b) lt_@E(a, b)
static __attribute__((noinline)) void sort_@L(@L** p) {
@SORT
}
#undef RV_LT
//# sort_by @F.core
#define RV_LT(a, b) f->call(f, a, b)
static __attribute__((noinline)) void sort_by_@L(@L** p, @F* f) {
@SORT
}
#undef RV_LT
//# sort_body
    // Barqaror birlashtirib saralash: 12 talik bo'laklar joylab, keyin juftlab qo'shiladi.
    if ((*p)->len < 2) return;
    @L* x = uniq_@L(p);
    @T* a = x->data;
    int64_t n = x->len;
    for (int64_t s = 0; s < n; s += 12) {
        int64_t e = s + 12 < n ? s + 12 : n;
        for (int64_t i = s + 1; i < e; i++) {
            @T v = a[i];
            int64_t j = i;
            for (; j > s && RV_LT(v, a[j - 1]); j--) a[j] = a[j - 1];
            a[j] = v;
        }
    }
    if (n <= 12) return;
    @T* src = a;
    @T* dst = rv_alloc(rv_size(0, n, sizeof(@T)));
    @T* tmp = dst;
    for (int64_t w = 12; w < n; w *= 2) {
        for (int64_t s = 0; s < n; s += 2 * w) {
            int64_t m = s + w < n ? s + w : n, e = s + 2 * w < n ? s + 2 * w : n;
            int64_t i = s, j = m, k = s;
            if (m < e && RV_LT(src[m], src[m - 1])) {
                while (i < m && j < e) {
                    bool r = RV_LT(src[j], src[i]);
                    dst[k++] = *(r ? &src[j] : &src[i]);
                    j += r;
                    i += !r;
                }
            }
            memcpy(&dst[k], &src[i], (size_t)(m - i) * sizeof(@T));
            k += m - i;
            memcpy(&dst[k], &src[j], (size_t)(e - j) * sizeof(@T));
        }
        @T* t = src;
        src = dst;
        dst = t;
    }
    if (src != a) memcpy(a, src, (size_t)n * sizeof(@T));
    free(tmp);
//# join
static RvStr* join_@L(@L* x, RvStr* sep) {
    int64_t n = 0;
    for (int64_t i = 0; i < x->len; i++) n += x->data[i]->len + sep->len;
    RvStr* r = rv_str_new(n);
    for (int64_t i = 0; i < x->len; i++) {
        if (i) rv_put(&r, sep->data, sep->len);
        rv_put(&r, x->data[i]->data, x->data[i]->len);
    }
    return r;
}
//# split
static @L* split_@L(RvStr* s, RvStr* sep, int line) {
    if (sep->len == 0) rv_panic_c("`split` ajratuvchisi bo'sh", line);
    @L* x = new_@L(4);
    int64_t i = 0;
    for (int64_t j; (j = rv_find(s, sep, i)) >= 0; i = j + sep->len) push_@L(&x, rv_str_of(s->data + i, j - i));
    push_@L(&x, rv_str_of(s->data + i, s->len - i));
    return x;
}
//# chars
static @L* chars_@L(RvStr* s) {
    @L* x = new_@L(s->len);
    // Bir baytli har belgidan bitta nusxa yetadi.
    RvStr* ascii[128];
    bool many = s->len > 32;
    if (many) memset(ascii, 0, sizeof ascii);
    for (int64_t i = 0, k; i < s->len; i += k) {
        uint8_t c = (uint8_t)s->data[i];
        if (many && c < 128) {
            k = 1;
            x->data[x->len++] = ascii[c] ? retain_str(ascii[c]) : (ascii[c] = rv_str_of(s->data + i, 1));
            continue;
        }
        k = rv_char_len(s->data[i]);
        push_@L(&x, rv_str_of(s->data + i, k));
    }
    return x;
}
//# args
static @L* args_@L(void) {
    @L* x = new_@L(rv_argc);
    for (int i = 1; i < rv_argc; i++) push_@L(&x, rv_from_bytes(rv_argv[i], (int64_t)strlen(rv_argv[i])));
    return x;
}
