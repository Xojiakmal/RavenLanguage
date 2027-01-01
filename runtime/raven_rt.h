// Raven runtime: panic, satr, stdin/stdout va sonlar. Har dastur ichiga to'liq qo'shiladi.
#define _GNU_SOURCE
#include <errno.h>
#include <math.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/uio.h>
#include <time.h>
#ifdef __GLIBC__
#include <ucontext.h>
#endif
#include <sched.h>
#include <unistd.h>

#define RV_COLD __attribute__((cold, noinline))
#define rv_unlikely(x) __builtin_expect(!!(x), 0)
// Statik qiymatlar hisoblagichi: hech qachon 0 yoki 1 ga tushmaydi.
#define RV_IMM ((int64_t)1 << 62)

// Har oqimning o'z konstantalari bor: hisoblagichlar atomar emas.
// Oqimlar orasida faqat to'liq nusxa (`dup_`) yoki yakka egali qiymat (`give_`) o'tadi.
#ifdef RV_THREADS
#define RV_TLS _Thread_local
#else
#define RV_TLS
#endif

// may_alias: satr konstantalari o'z o'lchamidagi alohida struct sifatida e'lon qilinadi.
typedef struct __attribute__((may_alias)) {
    int64_t rc, len, cap;
    char data[];
} RvStr;

static RV_TLS struct {
    int64_t rc, len, cap;
    char data[1];
} rv_empty = {RV_IMM, 0, 0, ""};
#define RV_EMPTY ((RvStr*)&rv_empty)

// ---- Chiqish va panic ----

static char rv_out[1 << 16];
static size_t rv_out_len;
static bool rv_out_tty;
static pthread_mutex_t rv_out_mu = PTHREAD_MUTEX_INITIALIZER;
// Ishlayotgan oqimlar soni.
static int rv_live = 1;

static inline void rv_out_lock(void) {
#ifdef RV_THREADS
    pthread_mutex_lock(&rv_out_mu);
#endif
}
static inline void rv_out_unlock(void) {
#ifdef RV_THREADS
    pthread_mutex_unlock(&rv_out_mu);
#endif
}

static void rv_write_all(int fd, const char* p, size_t n) {
    while (n > 0) {
        ssize_t k = write(fd, p, n);
        if (k < 0) {
            if (errno == EINTR) continue;
            if (fd == 1) _exit(1);
            return;
        }
        p += k;
        n -= (size_t)k;
    }
}

static void rv_flush_out(void) {
    size_t n = rv_out_len;
    rv_out_len = 0;
    rv_write_all(1, rv_out, n);
}

// Dastur odatdagidek tugaganda bajariladigan ish: `sqlite` va `sql` ochiq bazalarni yopadi.
static void (*rv_at_exit[2])(void);

static void rv_flush(void) {
    rv_out_lock();
    rv_flush_out();
    rv_out_unlock();
}
static void rv_end(void) {
    rv_flush();
    for (int i = 0; i < 2; i++) {
        void (*f)(void) = __atomic_load_n(&rv_at_exit[i], __ATOMIC_ACQUIRE);
        if (f) f();
    }
}
static _Noreturn void rv_exit(int code) {
    rv_end();
    _exit(code);
}

static void rv_put_out(const char* p, size_t n) {
    if (n > sizeof rv_out - rv_out_len) {
        rv_flush_out();
        if (n > sizeof rv_out) {
            rv_write_all(1, p, n);
            return;
        }
    }
    memcpy(rv_out + rv_out_len, p, n);
    rv_out_len += n;
}

// Standart modulning C funksiyasi xatoni shu yerga yozadi, Raven tomoni `_error()` bilan oladi.
static _Thread_local char rv_err[512];

// Panic chegarasi. Odatda panic dasturni tugatadi, `web` esa so'rovni shu chegara ichida bajaradi:
// panic o'sha joyga sakrab qaytadi, xabari `rv_err` da qoladi, so'rovning xotirasi ozod bo'lmaydi.
// `_setjmp` turgan funksiya chaqiruvchisiga qo'shilib ketmaydi: kompilyator buni taqiqlaydi.
static _Thread_local struct {
    jmp_buf at;
    bool on;
    // C kodi qulf ushlab turganda yoki umumiy jadvalni o'zgartirayotganda 0 dan katta: u yerda
    // xotira yetmasa sakrab bo'lmaydi, dastur tugaydi.
    int hold;
} rv_guard;
#define rv_enter() (_setjmp(rv_guard.at) == 0 && (rv_guard.on = true))
static void rv_leave(void) { rv_guard.on = false; }
static RV_COLD _Noreturn void rv_escape(void) {
    rv_guard.on = false;
    _longjmp(rv_guard.at, 1);
}

// Shu oqimdagi ochiq tranzaksiyalar soni va ularni bekor qiladigan funksiya (`sqlite.h`, `sql.h`).
static _Thread_local int rv_ntx;
static void (*rv_tx_cancel)(void);

// Yadro (`core.rv`) metodi chaqirilgan qator.
static __thread int rv_user;

static RV_COLD _Noreturn void rv_die(const char* msg, size_t n, int line) {
    static const char* const files[] = RV_FILES;
    if (rv_user && !strcmp(files[line >> RV_LINE_BITS], "<std>/core.rv")) line = rv_user;
    // Dastur tugasa qulf ochilmaydi: boshqa oqim xabarni aralashtirib yubormaydi.
    rv_out_lock();
    rv_flush_out();
    char at[4200];
    int k = snprintf(at, sizeof at, "\n%.4000s:%d\n", files[line >> RV_LINE_BITS], line & ((1 << RV_LINE_BITS) - 1));
    rv_write_all(2, "panic: ", 7);
    rv_write_all(2, msg, n);
    rv_write_all(2, at, (size_t)k);
    if (!rv_guard.on || rv_guard.hold) _exit(101);
    rv_out_unlock();
    snprintf(rv_err, sizeof rv_err, "%.*s\n%.*s", n < 300 ? (int)n : 300, msg, k < 200 ? k - 2 : 200, at + 1);
    rv_escape();
}

static RV_COLD _Noreturn void rv_panic_c(const char* msg, int line) { rv_die(msg, strlen(msg), line); }

static RV_COLD _Noreturn void rv_panic_idx(int64_t i, int64_t len, int line) {
    char b[120];
    snprintf(b, sizeof b, "indeks chegaradan tashqarida: %lld, uzunlik %lld", (long long)i, (long long)len);
    rv_panic_c(b, line);
}

static RV_COLD _Noreturn void rv_oom(void) {
    rv_flush();
    rv_write_all(2, "panic: xotira yetmadi\n", 22);
    if (!rv_guard.on || rv_guard.hold) _exit(101);
    snprintf(rv_err, sizeof rv_err, "xotira yetmadi");
    rv_escape();
}

// ---- C struct'lari va massivlari ----

// Tekshiruvlar C kompilyatorida: haqiqiy tiplarni faqat sarlavha biladi. Xato qatori `rv_user` da.
#define RV_IS_FLOAT(T) ((T)0.5 == 0.5)
#define RV_NEXT_TO(end, at, align) ((at) >= (end) && (at) - (end) < (align))
#define RV_INT_TO_C(T, what, v) ({ \
    _Static_assert(!RV_IS_FLOAT(T), what ": C tipi kasr son, `float` deb yozing"); \
    int64_t v_ = (v); \
    T t_ = (T)v_; \
    if (rv_unlikely((int64_t)t_ != v_ || (v_ < 0 && (T)-1 > (T)0))) rv_c_range(v_); \
    t_; \
})
#define RV_INT_OF_C(what, v) ({ \
    _Static_assert(!RV_IS_FLOAT(__typeof__(v)), what ": C tipi kasr son, `float` deb yozing"); \
    __auto_type t_ = (v); \
    if (rv_unlikely((int64_t)t_ < 0 && t_ > 0)) rv_panic_c("C qiymati `int` ga sig'maydi", rv_user); \
    (int64_t)t_; \
})
#define RV_FLOAT_TO_C(T, what, v) ({ \
    _Static_assert(RV_IS_FLOAT(T), what ": C tipi butun son, `int` deb yozing"); \
    (T)(v); \
})
#define RV_FLOAT_OF_C(what, v) ({ \
    _Static_assert(RV_IS_FLOAT(__typeof__(v)), what ": C tipi butun son, `int` deb yozing"); \
    (double)(v); \
})
static RV_COLD _Noreturn void rv_c_range(int64_t v) {
    char b[96];
    snprintf(b, sizeof b, "%lld C tipiga sig'maydi", (long long)v);
    rv_panic_c(b, rv_user);
}

static inline void* rv_alloc(size_t n) {
    void* p = malloc(n);
    if (rv_unlikely(!p)) rv_oom();
    return p;
}

static inline void* rv_realloc(void* q, size_t n) {
    void* p = realloc(q, n);
    if (rv_unlikely(!p)) rv_oom();
    return p;
}

// head + n * each, to'lib ketsa to'xtaydi.
static inline size_t rv_size(size_t head, int64_t n, size_t each) {
    size_t r;
    if (rv_unlikely(__builtin_mul_overflow((size_t)n, each, &r) || __builtin_add_overflow(r, head, &r) || r > PTRDIFF_MAX))
        rv_oom();
    return r;
}

// ---- Butun sonlar ----

static inline int64_t rv_add(int64_t a, int64_t b, int line) {
    int64_t r;
    if (rv_unlikely(__builtin_add_overflow(a, b, &r))) rv_panic_c("butun son to'lib ketdi: `+`", line);
    return r;
}
static inline int64_t rv_sub(int64_t a, int64_t b, int line) {
    int64_t r;
    if (rv_unlikely(__builtin_sub_overflow(a, b, &r))) rv_panic_c("butun son to'lib ketdi: `-`", line);
    return r;
}
static inline int64_t rv_mul(int64_t a, int64_t b, int line) {
    int64_t r;
    if (rv_unlikely(__builtin_mul_overflow(a, b, &r))) rv_panic_c("butun son to'lib ketdi: `*`", line);
    return r;
}
static inline int64_t rv_div(int64_t a, int64_t b, int line) {
    if (rv_unlikely(b == 0)) rv_panic_c("nolga bo'lish", line);
    if (rv_unlikely(b == -1 && a == INT64_MIN)) rv_panic_c("butun son to'lib ketdi: `/`", line);
    return a / b;
}
static inline int64_t rv_rem(int64_t a, int64_t b, int line) {
    if (rv_unlikely(b == 0)) rv_panic_c("nolga bo'lish", line);
    return rv_unlikely(b == -1) ? 0 : a % b;
}
static inline int64_t rv_shl(int64_t a, int64_t b, int line) {
    if (rv_unlikely((uint64_t)b > 63)) rv_panic_c("siljish 0..63 oralig'ida bo'lishi kerak", line);
    return (int64_t)((uint64_t)a << b);
}
static inline int64_t rv_shr(int64_t a, int64_t b, int line) {
    if (rv_unlikely((uint64_t)b > 63)) rv_panic_c("siljish 0..63 oralig'ida bo'lishi kerak", line);
    return a >> b;
}
static inline int64_t rv_wrap_add(int64_t a, int64_t b) { return (int64_t)((uint64_t)a + (uint64_t)b); }
static inline int64_t rv_wrap_mul(int64_t a, int64_t b) { return (int64_t)((uint64_t)a * (uint64_t)b); }
static inline int64_t rv_f2i(double x, int line) {
    if (rv_unlikely(!(x >= -9223372036854775808.0 && x < 9223372036854775808.0)))
        rv_panic_c("float qiymat int ga sig'maydi", line);
    return (int64_t)x;
}

// ---- Xesh ----

static uint64_t rv_seed = 0x9e3779b97f4a7c15u;
#define RV_K1 0xa0761d6478bd642fu
#define RV_K2 0xe7037ed1a0b428dbu

static inline uint64_t rv_mix(uint64_t a, uint64_t b) {
    __uint128_t m = (__uint128_t)a * b;
    return (uint64_t)m ^ (uint64_t)(m >> 64);
}

static inline uint64_t rv_hash_bytes(const char* p, int64_t n) {
    uint64_t h = rv_seed ^ ((uint64_t)n * RV_K2), w;
    for (; n >= 8; p += 8, n -= 8) {
        memcpy(&w, p, 8);
        h = rv_mix(h ^ w, RV_K1);
    }
    if (n >= 4) {
        uint32_t a, b;
        memcpy(&a, p, 4);
        memcpy(&b, p + n - 4, 4);
        h = rv_mix(h ^ (((uint64_t)a << 32) | b), RV_K1);
    } else if (n > 0) {
        w = ((uint64_t)(uint8_t)p[0] << 16) | ((uint64_t)(uint8_t)p[n >> 1] << 8) | (uint8_t)p[n - 1];
        h = rv_mix(h ^ w, RV_K1);
    }
    return rv_mix(h, RV_K2);
}

// ---- Satr ----

static inline RvStr* retain_str(RvStr* s) {
    s->rc++;
    return s;
}
static inline void release_str(RvStr* s) {
    if (--s->rc == 0) free(s);
}

static inline RvStr* rv_str_new(int64_t cap) {
    RvStr* s = rv_alloc(rv_size(sizeof(RvStr) + 1, cap, 1));
    s->rc = 1;
    s->len = 0;
    s->cap = cap;
    s->data[0] = 0;
    return s;
}

static inline RvStr* rv_str_of(const char* p, int64_t n) {
    if (n == 0) return RV_EMPTY;
    RvStr* s = rv_str_new(n);
    memcpy(s->data, p, (size_t)n);
    s->data[n] = 0;
    s->len = n;
    return s;
}

static RV_COLD void rv_str_grow(RvStr** p, int64_t need) {
    RvStr* s = *p;
    int64_t cap = s->cap * 2 > need ? s->cap * 2 : need;
    if (cap < 24) cap = 24;
    if (s->rc == 1) {
        s = rv_realloc(s, rv_size(sizeof(RvStr) + 1, cap, 1));
        s->cap = cap;
    } else {
        RvStr* t = rv_str_new(cap);
        memcpy(t->data, s->data, (size_t)s->len + 1);
        t->len = s->len;
        release_str(s);
        s = t;
    }
    *p = s;
}

static inline void rv_put(RvStr** p, const char* q, int64_t n) {
    RvStr* s = *p;
    int64_t len = s->len + n;
    if (rv_unlikely(s->rc != 1 || len > s->cap)) {
        rv_str_grow(p, len);
        s = *p;
    }
    memcpy(s->data + s->len, q, (size_t)n);
    s->len = len;
    s->data[len] = 0;
}
static inline void rv_putc(RvStr** p, char c) { rv_put(p, &c, 1); }
static inline void rv_puts(RvStr** p, const char* s) { rv_put(p, s, (int64_t)strlen(s)); }

static inline void rv_str_append(RvStr** p, RvStr* t) {
    if (rv_unlikely(*p == t)) {
        // s += s: o'sishda t ko'chib ketishi mumkin.
        t->rc++;
        rv_str_grow(p, t->len * 2);
        rv_put(p, t->data, t->len);
        release_str(t);
        return;
    }
    rv_put(p, t->data, t->len);
}

static inline RvStr* rv_str_cat(RvStr* a, RvStr* b) {
    int64_t n = a->len + b->len;
    if (n == 0) return RV_EMPTY;
    RvStr* s = rv_str_new(n);
    memcpy(s->data, a->data, (size_t)a->len);
    memcpy(s->data + a->len, b->data, (size_t)b->len);
    s->data[n] = 0;
    s->len = n;
    return s;
}

static inline bool eq_str(RvStr* a, RvStr* b) {
    return a == b || (a->len == b->len && memcmp(a->data, b->data, (size_t)a->len) == 0);
}
static inline bool lt_str(RvStr* a, RvStr* b) {
    int c = memcmp(a->data, b->data, (size_t)(a->len < b->len ? a->len : b->len));
    return c ? c < 0 : a->len < b->len;
}
static inline uint64_t hash_str(RvStr* s) { return rv_hash_bytes(s->data, s->len); }

static RV_COLD _Noreturn void rv_panic(RvStr* msg, int line) { rv_die(msg->data, (size_t)msg->len, line); }
static inline void rv_assert(bool ok, RvStr* msg, int line) {
    if (rv_unlikely(!ok)) rv_panic(msg, line);
}

// `assert(a == b)` uchun: ikkala qiymat ham ko'rinadi.
static RV_COLD _Noreturn void rv_assert_cmp(const char* op, RvStr* a, RvStr* b, int line) {
    enum { MAX = 2000 };
    RvStr* v[2] = {a, b};
    const char* more[2] = {"", ""};
    for (int i = 0; i < 2; i++) {
        if (v[i]->len <= MAX) continue;
        int64_t n = MAX;
        while (n && ((unsigned char)v[i]->data[n] & 0xC0) == 0x80) n--;
        v[i]->len = n;
        more[i] = "...";
    }
    char m[2 * MAX + 200];
    int n = snprintf(m, sizeof m, "assert: chap %s o'ng bajarilmadi\n  chap: %.*s%s\n  o'ng: %.*s%s", op, (int)a->len, a->data, more[0],
                     (int)b->len, b->data, more[1]);
    rv_die(m, (size_t)n, line);
}

static inline bool rv_space(char c) { return c == ' ' || (c >= '\t' && c <= '\r'); }

static RvStr* rv_upper(RvStr* s) {
    RvStr* r = rv_str_of(s->data, s->len);
    for (int64_t i = 0; i < r->len; i++)
        if (r->data[i] >= 'a' && r->data[i] <= 'z') r->data[i] -= 32;
    return r;
}
static RvStr* rv_lower(RvStr* s) {
    RvStr* r = rv_str_of(s->data, s->len);
    for (int64_t i = 0; i < r->len; i++)
        if (r->data[i] >= 'A' && r->data[i] <= 'Z') r->data[i] += 32;
    return r;
}
static RvStr* rv_trim(RvStr* s) {
    int64_t a = 0, b = s->len;
    while (a < b && rv_space(s->data[a])) a++;
    while (b > a && rv_space(s->data[b - 1])) b--;
    return a == 0 && b == s->len ? retain_str(s) : rv_str_of(s->data + a, b - a);
}

// from dan boshlab qidiradi, topilmasa -1.
static inline int64_t rv_find(RvStr* s, RvStr* t, int64_t from) {
    if (t->len == 1) {
        const char* p = memchr(s->data + from, t->data[0], (size_t)(s->len - from));
        return p ? p - s->data : -1;
    }
    const char* p = memmem(s->data + from, (size_t)(s->len - from), t->data, (size_t)t->len);
    return p ? p - s->data : -1;
}
static inline bool rv_starts(RvStr* s, RvStr* t) {
    return s->len >= t->len && memcmp(s->data, t->data, (size_t)t->len) == 0;
}
static inline bool rv_ends(RvStr* s, RvStr* t) {
    return s->len >= t->len && memcmp(s->data + s->len - t->len, t->data, (size_t)t->len) == 0;
}

static RvStr* rv_replace(RvStr* s, RvStr* a, RvStr* b, int line) {
    if (a->len == 0) rv_panic_c("`replace` da qidirilayotgan satr bo'sh", line);
    int64_t i = 0, j = rv_find(s, a, 0);
    if (j < 0) return retain_str(s);
    RvStr* r = rv_str_new(s->len);
    for (; j >= 0; j = rv_find(s, a, i)) {
        rv_put(&r, s->data + i, j - i);
        rv_put(&r, b->data, b->len);
        i = j + a->len;
    }
    rv_put(&r, s->data + i, s->len - i);
    return r;
}

static RvStr* rv_repeat(RvStr* s, int64_t n, int line) {
    if (n < 0) rv_panic_c("`repeat` soni manfiy", line);
    int64_t total;
    if (__builtin_mul_overflow(s->len, n, &total)) rv_oom();
    if (total == 0) return RV_EMPTY;
    RvStr* r = rv_str_new(total);
    for (int64_t i = 0; i < n; i++) memcpy(r->data + i * s->len, s->data, (size_t)s->len);
    r->len = total;
    r->data[total] = 0;
    return r;
}

static inline bool rv_boundary(RvStr* s, int64_t i) { return i == s->len || ((uint8_t)s->data[i] & 0xC0) != 0x80; }

static RvStr* rv_slice(RvStr* s, int64_t a, int64_t b, int line) {
    if (rv_unlikely(a < 0 || a > b)) rv_panic_idx(a, s->len, line);
    if (rv_unlikely(b > s->len)) rv_panic_idx(b, s->len, line);
    if (rv_unlikely(!rv_boundary(s, a) || !rv_boundary(s, b))) rv_panic_c("`slice` belgi o'rtasidan kesmoqda", line);
    return rv_str_of(s->data + a, b - a);
}

static inline int64_t rv_byte(RvStr* s, int64_t i, int line) {
    if (rv_unlikely((uint64_t)i >= (uint64_t)s->len)) rv_panic_idx(i, s->len, line);
    return (uint8_t)s->data[i];
}

// Satr doim to'g'ri UTF-8, shuning uchun birinchi bayt yetarli.
static inline int64_t rv_char_len(char c) {
    uint8_t b = (uint8_t)c;
    return b < 0x80 ? 1 : b < 0xE0 ? 2 : b < 0xF0 ? 3 : 4;
}

static bool rv_to_int(RvStr* s, int64_t* out) {
    int64_t i = 0, r = 0;
    bool neg = s->len > 0 && s->data[0] == '-';
    if (neg || (s->len > 0 && s->data[0] == '+')) i++;
    if (i == s->len) return false;
    for (; i < s->len; i++) {
        int d = s->data[i] - '0';
        if (d < 0 || d > 9) return false;
        if (__builtin_mul_overflow(r, 10, &r) || __builtin_sub_overflow(r, d, &r)) return false;
    }
    if (!neg && r == INT64_MIN) return false;
    *out = neg ? r : -r;
    return true;
}

static bool rv_to_float(RvStr* s, double* out) {
    bool digit = false;
    for (int64_t i = 0; i < s->len; i++) {
        char c = s->data[i];
        if (c >= '0' && c <= '9') digit = true;
        else if (!(c == '+' || c == '-' || c == '.' || c == 'e' || c == 'E')) return false;
    }
    if (!digit) return false;
    char* end;
    *out = strtod(s->data, &end);
    return end == s->data + s->len;
}

// ---- Satrga aylantirish ----

// `p` dagi UTF-8 belgining uzunligi, noto'g'ri bo'lsa 0. `n`: qolgan baytlar.
static inline int64_t rv_utf8_len(const char* p, int64_t n) {
    uint8_t c = (uint8_t)p[0];
    int64_t k = c < 0x80 ? 1 : c >= 0xC2 && c < 0xE0 ? 2 : c >= 0xE0 && c < 0xF0 ? 3 : c >= 0xF0 && c < 0xF5 ? 4 : 0;
    if (k > n) return 0;
    for (int64_t j = 1; j < k; j++)
        if (((uint8_t)p[j] & 0xC0) != 0x80) return 0;
    if (k > 2) {
        uint8_t d = (uint8_t)p[1];
        if ((c == 0xE0 && d < 0xA0) || (c == 0xED && d >= 0xA0) || (c == 0xF0 && d < 0x90) || (c == 0xF4 && d >= 0x90)) return 0;
    }
    return k;
}

static void show_str(RvStr** b, RvStr* s, bool quoted) {
    if (!quoted) {
        rv_put(b, s->data, s->len);
        return;
    }
    rv_putc(b, '"');
    for (int64_t i = 0; i < s->len; i++) {
        char c = s->data[i];
        if (c == '"') rv_puts(b, "\\\"");
        else if (c == '\\') rv_puts(b, "\\\\");
        else if (c == '\n') rv_puts(b, "\\n");
        else if (c == '\t') rv_puts(b, "\\t");
        else if (c == '\r') rv_puts(b, "\\r");
        else if (c >= 0) rv_putc(b, c);
        else {
            // `bytes.Bytes` ichida har qanday bayt bo'lishi mumkin, chiqadigan satr esa doim UTF-8.
            int64_t k = rv_utf8_len(s->data + i, s->len - i);
            char hex[8];
            if (k == 0) k = 1, snprintf(hex, sizeof hex, "\\x%02x", (uint8_t)c), rv_puts(b, hex);
            else rv_put(b, s->data + i, k);
            i += k - 1;
        }
    }
    rv_putc(b, '"');
}

static void show_int(RvStr** b, int64_t v, bool quoted) {
    char t[24];
    int i = 24;
    uint64_t u = v < 0 ? 0 - (uint64_t)v : (uint64_t)v;
    do {
        t[--i] = (char)('0' + u % 10);
        u /= 10;
    } while (u);
    if (v < 0) t[--i] = '-';
    rv_put(b, t + i, 24 - i);
}

static void show_bool(RvStr** b, bool v, bool quoted) { rv_puts(b, v ? "true" : "false"); }

// Aniq ifodalanadigan 10 ning darajalari.
static const double rv_tens[] = {1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22};

// Eng qisqa, qayta o'qilganda aynan shu qiymatni beradigan yozuv (Python `repr` kabi).
static void show_float(RvStr** b, double v, bool quoted) {
    if (isnan(v)) {
        rv_puts(b, "nan");
        return;
    }
    if (isinf(v)) {
        rv_puts(b, v < 0 ? "-inf" : "inf");
        return;
    }
    if (v == 0) {
        rv_puts(b, signbit(v) ? "-0.0" : "0.0");
        return;
    }
    if (fabs(v) < 1e15 && v == (double)(int64_t)v) {
        show_int(b, (int64_t)v, false);
        rv_puts(b, ".0");
        return;
    }
    char t[64], digits[32];
    int ex, n = 0;
    // Ko'p uchraydigan qisqa o'nlik son: m / 10^k aynan `v` bo'lsa, 15 xonadan oshmagan yagona yozuv shu.
    for (int k = 1; k <= 18; k++) {
        double m = nearbyint(fabs(v) * rv_tens[k]);
        if (m >= 1e15) break;
        if (m / rv_tens[k] != fabs(v)) continue;
        int64_t u = (int64_t)m;
        char* q = t + 24;
        for (; u; u /= 10) *--q = (char)('0' + u % 10);
        n = (int)(t + 24 - q);
        memcpy(digits, q, (size_t)n);
        ex = n - 1 - k;
        goto layout;
    }
    // Juda kichik (denormal) sonlarda 15 raqam ortiqcha bo'lishi mumkin.
    int p = fabs(v) < 1e-300 ? 1 : 15;
    for (; p <= 17; p++) {
        snprintf(t, sizeof t, "%.*e", p - 1, v);
        if (strtod(t, NULL) == v) break;
        if (p == 16) {
            // 2 ning darajalarida qo'shni 16 raqamli son ham mos kelishi mumkin.
            long long m = 0;
            char* e = strchr(t, 'e');
            for (char* q = t; q < e; q++)
                if (*q >= '0' && *q <= '9') m = m * 10 + (*q - '0');
            int ex = atoi(e + 1);
            bool found = false;
            for (int d = 1; d >= -1 && !found; d -= 2) {
                char u[64];
                snprintf(u, sizeof u, "%s%llde%d", v < 0 ? "-" : "", m + d, ex - 15);
                if (strtod(u, NULL) == v && m + d < 10000000000000000LL) {
                    snprintf(u, sizeof u, "%lld", m + d);
                    snprintf(t, sizeof t, "%s%c.%se%d", v < 0 ? "-" : "", u[0], u + 1, ex);
                    found = true;
                }
            }
            if (found) break;
        }
    }
    char* e = strchr(t, 'e');
    ex = atoi(e + 1);
    for (char* q = t; q < e; q++)
        if (*q >= '0' && *q <= '9') digits[n++] = *q;
layout:
    while (n > 1 && digits[n - 1] == '0') n--;
    if (v < 0) rv_putc(b, '-');
    if (ex < -4 || ex >= 16) {
        rv_putc(b, digits[0]);
        if (n > 1) {
            rv_putc(b, '.');
            rv_put(b, digits + 1, n - 1);
        }
        snprintf(t, sizeof t, "e%c%02d", ex < 0 ? '-' : '+', abs(ex));
        rv_puts(b, t);
    } else if (ex < 0) {
        rv_puts(b, "0.");
        for (int i = -1; i > ex; i--) rv_putc(b, '0');
        rv_put(b, digits, n);
    } else {
        for (int i = 0; i <= ex; i++) rv_putc(b, i < n ? digits[i] : '0');
        rv_putc(b, '.');
        if (n > ex + 1) rv_put(b, digits + ex + 1, n - ex - 1);
        else rv_putc(b, '0');
    }
}

static void rv_print(RvStr* s) {
    rv_out_lock();
    rv_put_out(s->data, (size_t)s->len);
    rv_put_out("\n", 1);
    // Oqimlar ishlayotganda chiqish kutib qolmaydi.
    if (rv_out_tty || __atomic_load_n(&rv_live, __ATOMIC_RELAXED) > 1) rv_flush_out();
    rv_out_unlock();
}

static void rv_eprint(RvStr* s) {
    rv_out_lock();
    // Avval chiqqan satr terminalda ham avval turadi.
    rv_flush_out();
    struct iovec v[2] = {{s->data, (size_t)s->len}, {"\n", 1}};
    ssize_t k = writev(2, v, 2);
    size_t n = k < 0 ? 0 : (size_t)k;
    if (n < (size_t)s->len) rv_write_all(2, s->data + n, (size_t)s->len - n), n = (size_t)s->len;
    if (n == (size_t)s->len) rv_write_all(2, "\n", 1);
    rv_out_unlock();
}

// ---- Oddiy tiplar uchun bir xil nomli yordamchilar ----

static inline int64_t retain_int(int64_t v) { return v; }
static inline double retain_float(double v) { return v; }
static inline bool retain_bool(bool v) { return v; }
static inline void release_int(int64_t v) {}
static inline void release_float(double v) {}
static inline void release_bool(bool v) {}
static inline bool eq_int(int64_t a, int64_t b) { return a == b; }
static inline bool eq_float(double a, double b) { return a == b; }
static inline bool eq_bool(bool a, bool b) { return a == b; }
static inline bool lt_int(int64_t a, int64_t b) { return a < b; }
static inline bool lt_float(double a, double b) { return a < b; }
static inline uint64_t hash_int(int64_t v) { return rv_mix((uint64_t)v ^ rv_seed, RV_K1); }
static inline uint64_t hash_bool(bool v) { return hash_int(v); }

// ---- Kirish ----

// Noto'g'ri UTF-8 baytlar U+FFFD ga almashtiriladi.
static RvStr* rv_from_bytes(const char* p, int64_t n) {
    RvStr* r = RV_EMPTY;
    int64_t start = 0, i = 0;
    while (i < n) {
        int64_t k = rv_utf8_len(p + i, n - i);
        if (k) {
            i += k;
            continue;
        }
        rv_put(&r, p + start, i - start);
        rv_puts(&r, "\xEF\xBF\xBD");
        start = ++i;
    }
    if (start == 0) return rv_str_of(p, n);
    rv_put(&r, p + start, n - start);
    return r;
}

static const char rv_abc64[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

// `out` ga (n + 2) / 3 * 4 belgigacha yozadi, nol bayt qo'ymaydi. Uzunlikni qaytaradi.
static size_t rv_b64(const uint8_t* p, size_t n, char* out, bool url_no_pad) {
    char* o = out;
    for (size_t i = 0; i < n; i += 3) {
        size_t k = n - i < 3 ? n - i : 3;
        uint32_t x = (uint32_t)p[i] << 16 | (k > 1 ? (uint32_t)p[i + 1] << 8 : 0) | (k > 2 ? p[i + 2] : 0);
        for (size_t j = 0; j < 4; j++) {
            char c = j > k ? '=' : rv_abc64[x >> (18 - 6 * j) & 63];
            if (url_no_pad) {
                if (c == '=') break;
                c = c == '+' ? '-' : c == '/' ? '_' : c;
            }
            *o++ = c;
        }
    }
    return (size_t)(o - out);
}
static RvStr* rv_base64(const char* p, size_t n) {
    if (n == 0) return RV_EMPTY;
    RvStr* s = rv_str_new((int64_t)((n + 2) / 3 * 4));
    s->len = (int64_t)rv_b64((const uint8_t*)p, n, s->data, false);
    s->data[s->len] = 0;
    return s;
}

// Fayl tugasa NULL.
static RvStr* rv_input(void) {
    static RV_TLS char* line;
    static RV_TLS size_t cap;
    rv_flush();
    ssize_t n = getline(&line, &cap, stdin);
    if (n < 0) return NULL;
    if (n > 0 && line[n - 1] == '\n') n--;
    return rv_from_bytes(line, n);
}

static int rv_argc;
static char** rv_argv;

// ---- Oqimlar orasidagi nusxa, C ko'rsatkichi, standart kutubxona xatosi ----

// Doim yangi xotira: `RV_EMPTY` ham oqimniki.
static RvStr* dup_str(RvStr* s) {
    RvStr* r = rv_str_new(s->len);
    memcpy(r->data, s->data, (size_t)s->len + 1);
    r->len = s->len;
    return r;
}
static inline RvStr* give_str(RvStr* s) {
    if (s->rc == 1) return s;
    RvStr* r = dup_str(s);
    release_str(s);
    return r;
}
static inline int64_t give_int(int64_t v) { return v; }
static inline double give_float(double v) { return v; }
static inline bool give_bool(bool v) { return v; }
static inline void* give_ptr(void* v) { return v; }
static inline int64_t dup_int(int64_t v) { return v; }
static inline double dup_float(double v) { return v; }
static inline bool dup_bool(bool v) { return v; }
static inline void* dup_ptr(void* v) { return v; }
static inline void* retain_ptr(void* v) { return v; }
static inline void release_ptr(void* v) {}
static inline bool eq_ptr(void* a, void* b) { return a == b; }
static inline uint64_t hash_ptr(void* v) { return hash_int((int64_t)(uintptr_t)v); }
static void show_ptr(RvStr** b, void* v, bool quoted) { rv_puts(b, v ? "Ptr" : "Ptr(null)"); }

static RV_COLD void rv_fail(const char* what, const char* why) {
    snprintf(rv_err, sizeof rv_err, "%.300s%s%.200s", what, *what ? ": " : "", why);
}
static RvStr* rv_error(void) {
    if (!rv_err[0]) return retain_str(RV_EMPTY);
    RvStr* s = rv_from_bytes(rv_err, (int64_t)strlen(rv_err));
    rv_err[0] = 0;
    return s;
}

typedef struct {
    RvStr *path, *msg;
} RvJsonErr;
// O'qilayotgan JSON matni.
typedef struct {
    const char *start, *p, *end;
    const char* msg;
    int depth;
} JsonIn;

// ---- Ishga tushirish ----

static void rv_main(void);

#ifndef RV_SAN
#define RV_STACK ((size_t)1 << 30)
#define RV_GUARD ((size_t)1 << 16)
static RV_TLS char* rv_stack;
#ifdef __GLIBC__
static ucontext_t rv_main_ctx, rv_ctx;
#endif

static void rv_on_segv(int sig, siginfo_t* info, void* ctx) {
    char* a = info->si_addr;
#ifdef RV_THREADS
    if (pthread_mutex_trylock(&rv_out_mu) == 0)
#endif
        rv_flush_out();
    if (a >= rv_stack && a < rv_stack + RV_GUARD)
        rv_write_all(2, "panic: stek to'lib ketdi (juda chuqur rekursiya)\n", 49);
    else
        rv_write_all(2, "panic: xotira xatosi (runtime nuqsoni)\n", 39);
    _exit(101);
}
#endif

// ---- Oqimlar ----

static int64_t rv_cpus(void) {
    cpu_set_t set;
    // Konteynerga ajratilgan yadrolar soni.
    if (sched_getaffinity(0, sizeof set, &set) == 0) return CPU_COUNT(&set);
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 ? n : 1;
}

#define RV_SPIN 200
// Kanal holati `same` dan o'zgarishini uxlamasdan qisqa kutadi: uxlab-uyg'onish bir necha mikrosoniya oladi.
static bool rv_spin(int64_t* len, int64_t same, bool* spun, pthread_mutex_t* mu) {
    if (*spun) return false;
    *spun = true;
    pthread_mutex_unlock(mu);
    for (int i = 0; i < RV_SPIN && __atomic_load_n(len, __ATOMIC_RELAXED) == same; i++) {
#if defined(__x86_64__)
        __builtin_ia32_pause();
#elif defined(__aarch64__)
        __asm__ volatile("yield");
#endif
    }
    pthread_mutex_lock(mu);
    return true;
}

// Kutayotganda qolgan oqimlar tugashi mumkin, shuning uchun `rv_live` har soniyada qayta tekshiriladi.
static void rv_wait(pthread_cond_t* cv, pthread_mutex_t* mu) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    t.tv_sec++;
    pthread_cond_timedwait(cv, mu, &t);
}

static RV_COLD _Noreturn void rv_panic_in(pthread_mutex_t* mu, const char* msg, int line) {
    pthread_mutex_unlock(mu);
    rv_panic_c(msg, line);
}

#ifdef RV_THREADS
#define RV_THREAD_STACK ((size_t)1 << 28)
typedef struct {
    void (*fn)(void*);
    void* arg;
} RvStart;

static void* rv_thread(void* p) {
    RvStart s = *(RvStart*)p;
    free(p);
#ifndef RV_SAN
    char alt[1 << 14];
    pthread_attr_t at;
    void* lo;
    size_t n;
    if (pthread_getattr_np(pthread_self(), &at) == 0) {
        if (pthread_attr_getstack(&at, &lo, &n) == 0) rv_stack = (char*)lo - RV_GUARD;
        pthread_attr_destroy(&at);
    }
    stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt};
    sigaltstack(&ss, NULL);
#endif
    s.fn(s.arg);
#ifndef RV_SAN
    ss.ss_flags = SS_DISABLE;
    sigaltstack(&ss, NULL);
#endif
    __atomic_sub_fetch(&rv_live, 1, __ATOMIC_RELAXED);
    return NULL;
}

static void rv_spawn(void (*fn)(void*), void* arg, int line) {
    RvStart* s = rv_alloc(sizeof *s);
    *s = (RvStart){fn, arg};
    rv_flush();
    pthread_attr_t at;
    pthread_attr_init(&at);
    pthread_attr_setdetachstate(&at, PTHREAD_CREATE_DETACHED);
#ifndef RV_SAN
    pthread_attr_setstacksize(&at, RV_THREAD_STACK);
    pthread_attr_setguardsize(&at, RV_GUARD);
#endif
    __atomic_add_fetch(&rv_live, 1, __ATOMIC_RELAXED);
    pthread_t t;
    int e = pthread_create(&t, &at, rv_thread, s);
    pthread_attr_destroy(&at);
    if (e) {
        __atomic_sub_fetch(&rv_live, 1, __ATOMIC_RELAXED);
        free(s);
        char b[200];
        snprintf(b, sizeof b, "oqim ochilmadi: %s", strerror(e));
        rv_panic_c(b, line);
    }
}
#endif

#if !defined(__GLIBC__) && !defined(RV_SAN)
// musl'da makecontext yo'q: `main` katta stekli oqimda ishlaydi. sigaltstack har oqimniki alohida.
static void* rv_main_thread(void* stack) {
    static char alt[1 << 16];
    stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt};
    sigaltstack(&ss, NULL);
    rv_stack = stack;
    rv_main();
    return NULL;
}
#endif

int main(int argc, char** argv) {
    rv_argc = argc;
    rv_argv = argv;
    rv_out_tty = isatty(1);
    uint64_t seed;
    if (getrandom(&seed, sizeof seed, GRND_NONBLOCK) == sizeof seed) rv_seed = seed;
#ifdef RV_SAN
    rv_main();
#else
    // 1 GB virtual stek: xotira faqat ishlatilganda ajraladi.
    rv_stack = mmap(NULL, RV_STACK, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | MAP_STACK, -1, 0);
    if (rv_stack == MAP_FAILED) {
        rv_main();
    } else {
        static char alt[1 << 16];
        mprotect(rv_stack, RV_GUARD, PROT_NONE);
        stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt};
        sigaltstack(&ss, NULL);
        struct sigaction sa = {.sa_sigaction = rv_on_segv, .sa_flags = SA_SIGINFO | SA_ONSTACK};
        sigaction(SIGSEGV, &sa, NULL);
        sigaction(SIGBUS, &sa, NULL);
#ifdef __GLIBC__
        getcontext(&rv_ctx);
        rv_ctx.uc_stack.ss_sp = rv_stack;
        rv_ctx.uc_stack.ss_size = RV_STACK;
        rv_ctx.uc_link = &rv_main_ctx;
        makecontext(&rv_ctx, rv_main, 0);
        swapcontext(&rv_main_ctx, &rv_ctx);
#else
        pthread_t t;
        pthread_attr_t a;
        pthread_attr_init(&a);
        if (pthread_attr_setstack(&a, rv_stack, RV_STACK) || pthread_create(&t, &a, rv_main_thread, rv_stack)) rv_main();
        else pthread_join(t, NULL);
#endif
    }
#endif
    rv_end();
#if defined(RV_THREADS) && !defined(RV_SAN)
    // Boshqa oqimlar hali ishlayotgan bo'lishi mumkin.
    _exit(0);
#elif defined(RV_THREADS)
    // Ishini tugatgan oqim hali yopilayotgan bo'lsa, sanitizer uning xotirasini oqish deb hisoblaydi.
    for (int i = 0; i < 200 && __atomic_load_n(&rv_live, __ATOMIC_RELAXED) > 1; i++) usleep(1000);
#endif
    return 0;
}
