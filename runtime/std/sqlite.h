// ---- sqlite ----
#include <dlfcn.h>

#define sqlite_error rv_error

static struct {
    int (*open_v2)(const char*, void**, int, const char*);
    int (*close_v2)(void*);
    int (*busy_timeout)(void*, int);
    int (*prepare_v2)(void*, const char*, int, void**, const char**);
    int (*step)(void*);
    int (*finalize)(void*);
    int (*bind_parameter_count)(void*);
    int (*bind_null)(void*, int);
    int (*bind_int64)(void*, int, long long);
    int (*bind_double)(void*, int, double);
    int (*bind_text)(void*, int, const char*, int, void (*)(void*));
    int (*column_count)(void*);
    const char* (*column_name)(void*, int);
    const char* (*column_decltype)(void*, int);
    int (*column_type)(void*, int);
    long long (*column_int64)(void*, int);
    double (*column_double)(void*, int);
    const unsigned char* (*column_text)(void*, int);
    int (*column_bytes)(void*, int);
    int (*changes)(void*);
    int (*total_changes)(void*);
    long long (*last_insert_rowid)(void*);
    const char* (*errmsg)(void*);
} sq;
static const char* const sq_names[] = {
    "open_v2", "close_v2", "busy_timeout", "prepare_v2", "step", "finalize", "bind_parameter_count", "bind_null",
    "bind_int64", "bind_double", "bind_text", "column_count", "column_name", "column_decltype", "column_type",
    "column_int64", "column_double", "column_text", "column_bytes", "changes", "total_changes", "last_insert_rowid",
    "errmsg",
};
static char sq_why[200];
static pthread_once_t sq_once = PTHREAD_ONCE_INIT;

static void sq_load(void) {
    void* h = dlopen("libsqlite3.so.0", RTLD_NOW);
    if (!h) h = dlopen("libsqlite3.so", RTLD_NOW);
    if (!h) {
        snprintf(sq_why, sizeof sq_why, "libsqlite3 topilmadi, uni tizimga o'rnating");
        return;
    }
    _Static_assert(sizeof sq == sizeof sq_names, "nomlar soni mos emas");
    for (size_t i = 0; i < sizeof sq_names / sizeof *sq_names; i++) {
        char n[64];
        snprintf(n, sizeof n, "sqlite3_%s", sq_names[i]);
        void* f = dlsym(h, n);
        if (!f) {
            snprintf(sq_why, sizeof sq_why, "libsqlite3 eski: `%s` yo'q", n);
            return;
        }
        memcpy((char*)&sq + i * sizeof f, &f, sizeof f);
    }
}

// Ulanishlar jadvali. Raqamda avlod ham bor: yopilgan bazaning raqami qayta ishlatilmaydi.
typedef struct {
    pthread_mutex_t mu;
    void* db;
    int64_t gen;
} SqDb;
static SqDb** sq_dbs;
static int64_t sq_len;
static pthread_mutex_t sq_mu = PTHREAD_MUTEX_INITIALIZER;

static int64_t sqlite_open(RvStr* path) {
    pthread_once(&sq_once, sq_load);
    if (sq_why[0]) {
        rv_fail("sqlite", sq_why);
        return 0;
    }
    void* db = NULL;
    // 6: o'qish, yozish va yaratish.
    if (sq.open_v2(path->data, &db, 6, NULL) != 0) {
        rv_fail(path->data, db ? sq.errmsg(db) : "xotira yetmadi");
        sq.close_v2(db);
        return 0;
    }
    sq.busy_timeout(db, 5000);
    pthread_mutex_lock(&sq_mu);
    int64_t i = 0;
    while (i < sq_len && sq_dbs[i]->db) i++;
    if (i == sq_len) {
        sq_dbs = rv_realloc(sq_dbs, (size_t)++sq_len * sizeof *sq_dbs);
        sq_dbs[i] = rv_alloc(sizeof(SqDb));
        pthread_mutex_init(&sq_dbs[i]->mu, NULL);
        sq_dbs[i]->gen = 0;
    }
    SqDb* d = sq_dbs[i];
    d->db = db;
    int64_t id = ++d->gen << 20 | i;
    pthread_mutex_unlock(&sq_mu);
    return id;
}

// Qulflangan ulanish yoki NULL.
static SqDb* sq_get(int64_t id) {
    pthread_mutex_lock(&sq_mu);
    int64_t i = id & ((1 << 20) - 1);
    SqDb* d = i < sq_len ? sq_dbs[i] : NULL;
    pthread_mutex_unlock(&sq_mu);
    if (!d) return NULL;
    pthread_mutex_lock(&d->mu);
    pthread_mutex_lock(&sq_mu);
    bool ok = d->db && d->gen == id >> 20;
    pthread_mutex_unlock(&sq_mu);
    if (ok) return d;
    pthread_mutex_unlock(&d->mu);
    return NULL;
}
static SqDb* sq_need(int64_t id) {
    SqDb* d = sq_get(id);
    if (!d) rv_fail("sqlite", "baza yopilgan");
    return d;
}

static void sqlite_close(int64_t id) {
    SqDb* d = sq_get(id);
    if (!d) return;
    void* db = d->db;
    pthread_mutex_lock(&sq_mu);
    d->db = NULL;
    pthread_mutex_unlock(&sq_mu);
    pthread_mutex_unlock(&d->mu);
    sq.close_v2(db);
}

static bool sq_bind(void* st, int k, @J v) {
    switch (v.tag) {
    case 0:
        return sq.bind_null(st, k) == 0;
    case 1:
        return sq.bind_int64(st, k, v.u.v1.f0) == 0;
    case 2:
        return sq.bind_int64(st, k, v.u.v2.f0) == 0;
    case 3:
        return sq.bind_double(st, k, v.u.v3.f0) == 0;
    default: {
        // Ro'yxat va obyekt JSON matni bo'lib yoziladi.
        RvStr* s = v.tag == 4 ? retain_str(v.u.v4.f0) : json_encode(v);
        bool ok = s->len <= INT32_MAX && sq.bind_text(st, k, s->data, (int)s->len, (void (*)(void*))-1) == 0;
        release_str(s);
        return ok;
    }
    }
}

static bool sq_column(void* st, int i, @J* out) {
    switch (sq.column_type(st, i)) {
    case 1: {
        int64_t v = sq.column_int64(st, i);
        // SQLite da mantiqiy tip yo'q: `BOOLEAN` deb e'lon qilingan ustun hisobga olinadi.
        const char* t = sq.column_decltype(st, i);
        *out = t && strncasecmp(t, "bool", 4) == 0 && (v == 0 || v == 1) ? mk_@J_1(v) : mk_@J_2(v);
        return true;
    }
    case 2:
        *out = mk_@J_3(sq.column_double(st, i));
        return true;
    case 3: {
        const char* p = (const char*)sq.column_text(st, i);
        *out = mk_@J_4(rv_from_bytes(p ? p : "", p ? sq.column_bytes(st, i) : 0));
        return true;
    }
    case 4:
        rv_fail(sq.column_name(st, i), "BLOB ustun qo'llanmaydi, `hex(...)` bilan o'qing");
        return false;
    default:
        *out = mk_@J_0();
        return true;
    }
}

// `rows` NULL bo'lsa, natija qatorlari tashlab yuboriladi.
static void sq_run(void* db, RvStr* sql, @JL* params, @JL** rows) {
    const char *p = sql->data, *end = p + sql->len;
    if (sql->len > INT32_MAX) {
        rv_fail("sqlite", "so'rov juda uzun");
        return;
    }
    if (memchr(p, 0, (size_t)sql->len)) {
        rv_fail("sqlite", "so'rovda nol bayt bor");
        return;
    }
    bool ran = false;
    while (p < end) {
        void* st = NULL;
        const char* tail = end;
        if (sq.prepare_v2(db, p, (int)(end - p), &st, &tail) != 0) {
            rv_fail("sqlite", sq.errmsg(db));
            return;
        }
        if (!st) {
            // Bo'sh joy, izoh yoki yakka `;`.
            if (tail <= p) break;
            p = tail;
            continue;
        }
        // Ikkinchi gap birinchisi bajarilishidan oldin rad etiladi.
        for (const char *q = tail, *t = end; (rows || params->len) && q < end; q = t, t = end) {
            void* more = NULL;
            int e = sq.prepare_v2(db, q, (int)(end - q), &more, &t);
            sq.finalize(more);
            if (e || more) {
                rv_fail("sqlite", rows ? "`query` bitta gap oladi" : "parametrlar bilan faqat bitta gap mumkin");
                sq.finalize(st);
                return;
            }
            if (t <= q) break;
        }
        int want = sq.bind_parameter_count(st);
        if (want != params->len) {
            char b[100];
            snprintf(b, sizeof b, "so'rovda %d ta parametr, %lld ta qiymat berildi", want, (long long)params->len);
            rv_fail("sqlite", b);
            sq.finalize(st);
            return;
        }
        bool ok = true;
        for (int i = 0; ok && i < want; i++) ok = sq_bind(st, i + 1, params->data[i]);
        int n = rows ? sq.column_count(st) : 0, r = 0;
        RvStr** names = rows && ok ? rv_alloc((size_t)(n + 1) * sizeof *names) : NULL;
        for (int i = 0; names && i < n; i++) {
            const char* c = sq.column_name(st, i);
            names[i] = rv_from_bytes(c ? c : "", c ? (int64_t)strlen(c) : 0);
        }
        while (ok && (r = sq.step(st)) == 100) {
            if (!rows) continue;
            @JM* m = retain_@JM(&empty_@JM);
            for (int i = 0; ok && i < n; i++) {
                @J v;
                ok = sq_column(st, i, &v);
                if (ok) set_@JM(&m, names[i], v);
            }
            push_@JL(rows, mk_@J_6(m));
        }
        for (int i = 0; names && i < n; i++) release_str(names[i]);
        free(names);
        if (!rv_err[0] && (!ok || r != 101)) rv_fail("sqlite", sq.errmsg(db));
        sq.finalize(st);
        if (rv_err[0]) return;
        ran = true;
        p = tail;
    }
    if (!ran && rows) rv_fail("sqlite", "so'rov bo'sh");
}

static int64_t sqlite_exec(int64_t id, RvStr* sql, @JL* params) {
    SqDb* d = sq_need(id);
    if (!d) return 0;
    int before = sq.total_changes(d->db);
    sq_run(d->db, sql, params, NULL);
    // `changes` faqat insert/update/delete dan keyin yangilanadi.
    int64_t n = sq.total_changes(d->db) == before ? 0 : sq.changes(d->db);
    pthread_mutex_unlock(&d->mu);
    return n;
}

static @JL* sqlite_query(int64_t id, RvStr* sql, @JL* params) {
    @JL* rows = new_@JL(0);
    SqDb* d = sq_need(id);
    if (!d) return rows;
    sq_run(d->db, sql, params, &rows);
    pthread_mutex_unlock(&d->mu);
    return rows;
}

static int64_t sqlite_last_id(int64_t id) {
    SqDb* d = sq_get(id);
    if (!d) return 0;
    int64_t r = sq.last_insert_rowid(d->db);
    pthread_mutex_unlock(&d->mu);
    return r;
}
