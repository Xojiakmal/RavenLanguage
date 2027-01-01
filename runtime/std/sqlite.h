// ---- sqlite ----
#include <dlfcn.h>
#include <sys/stat.h>

#define sqlite_error rv_error
#define SQ_DUPLICATE 2067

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
    int (*extended_errcode)(void*);
    int (*get_autocommit)(void*);
    int (*libversion_number)(void);
    void (*set_last_insert_rowid)(void*, long long);
    int (*reset)(void*);
    int (*clear_bindings)(void*);
    int (*stmt_readonly)(void*);
} sq;
static const char* const sq_names[] = {
    "open_v2", "close_v2", "busy_timeout", "prepare_v2", "step", "finalize", "bind_parameter_count", "bind_null",
    "bind_int64", "bind_double", "bind_text", "column_count", "column_name", "column_decltype", "column_type",
    "column_int64", "column_double", "column_text", "column_bytes", "changes", "total_changes", "last_insert_rowid",
    "errmsg", "extended_errcode", "get_autocommit", "libversion_number", "set_last_insert_rowid",
    "reset", "clear_bindings", "stmt_readonly",
};
static char sq_why[200];
static pthread_once_t sq_once = PTHREAD_ONCE_INIT;
static pthread_key_t sq_key;
static bool sq_old;
static void sq_abandon_all(void* p);
static void sq_cancel(void);
static void sq_exit(void);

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
    pthread_key_create(&sq_key, sq_abandon_all);
    __atomic_store_n(&rv_at_exit[0], sq_exit, __ATOMIC_RELEASE);
    __atomic_store_n(&rv_tx_cancel, sq_cancel, __ATOMIC_RELEASE);
    // https://sqlite.org/wal.html: 3.51.3 gacha ikki ulanish bir paytda yozsa, WAL bazani buzishi mumkin.
    int v = sq.libversion_number();
    sq_old = v < 3051003 && !(v >= 3044006 && v < 3045000) && !(v >= 3050007 && v < 3051000);
}

// Ulanishlar jadvali. Raqamda avlod ham bor: yopilgan bazaning raqami qayta ishlatilmaydi.
//
// `mu` bir vaqtda bitta gap bajarilishini ta'minlaydi. Ochiq tranzaksiya esa uni boshlagan oqimniki (`owner`):
// boshqalar u tugaguncha `cv` da kutadi. Eski SQLite'da bitta faylning barcha ulanishlari bitta navbatda turadi (`turn`).
typedef struct SqDb {
    pthread_mutex_t mu;
    pthread_cond_t cv;
    pthread_t owner;
    int held, users, waiting;
    int64_t turns;
    struct SqDb* turn;
    void* db;
    int64_t gen;
    bool open;
    dev_t dev;
    ino_t ino;
} SqDb;
static SqDb** sq_dbs;
static int64_t sq_len;
static pthread_mutex_t sq_mu = PTHREAD_MUTEX_INITIALIZER;

// Oqimning o'z hisobi: `last_id` va ochiq tranzaksiyalari. Tartibi jadvalniki bilan bir xil.
typedef struct {
    int64_t id, last;
    bool open;
} SqMine;
static _Thread_local SqMine* sq_mine;
static _Thread_local int64_t sq_nmine;
static _Thread_local int sq_nopen, sq_code;

static int64_t sqlite_code(void) {
    int c = sq_code;
    sq_code = 0;
    return c;
}
static void sq_fail(void* db) {
    int c = sq.extended_errcode(db);
    sq_code = c == 2067 || c == 1555 || c == 2579 ? SQ_DUPLICATE : 0;
    rv_fail("sqlite", sq.errmsg(db));
}

// Parametrsiz gap. Javobning birinchi ustuni `want` bo'lsa yoki `want` NULL bo'lsa, true.
static bool sq_do(void* db, const char* sql, const char* want) {
    void* st = NULL;
    if (sq.prepare_v2(db, sql, -1, &st, NULL) != 0) return false;
    int r = sq.step(st);
    const char* t = r == 100 && want ? (const char*)sq.column_text(st, 0) : NULL;
    bool ok = want ? t && strcmp(t, want) == 0 : r == 100 || r == 101;
    sq.finalize(st);
    return ok;
}

static int64_t sqlite_open(RvStr* path) {
    pthread_once(&sq_once, sq_load);
    if (sq_why[0]) {
        rv_fail("sqlite", sq_why);
        return 0;
    }
    if (strlen(path->data) != (size_t)path->len) {
        rv_fail("baza yo'li", "ichida nol bayt bor");
        return 0;
    }
    void* db = NULL;
    // 6: o'qish, yozish va yaratish.
    if (sq.open_v2(path->data, &db, 6, NULL) != 0) {
        rv_fail(path->data, db ? sq.errmsg(db) : "xotira yetmadi");
        sq.close_v2(db);
        return 0;
    }
    struct stat st;
    bool file = path->len && strcmp(path->data, ":memory:") && stat(path->data, &st) == 0;
    // Kutish vaqti hali qo'yilmagan: boshqa dastur band qilib turgan baza eski holicha qoladi.
    if (file && sq_do(db, "pragma journal_mode=wal", "wal")) sq_do(db, "pragma synchronous=normal", NULL);
    sq.busy_timeout(db, 5000);
    rv_guard.hold++;
    pthread_mutex_lock(&sq_mu);
    int64_t i = 0;
    while (i < sq_len && (sq_dbs[i]->db || sq_dbs[i]->users)) i++;
    if (i == sq_len) {
        sq_dbs = rv_realloc(sq_dbs, (size_t)(sq_len + 1) * sizeof *sq_dbs);
        SqDb* d = rv_alloc(sizeof *d);
        *d = (SqDb){0};
        pthread_condattr_t a;
        pthread_condattr_init(&a);
        pthread_condattr_setclock(&a, CLOCK_MONOTONIC);
        pthread_mutex_init(&d->mu, NULL);
        pthread_cond_init(&d->cv, &a);
        sq_dbs[sq_len++] = d;
    }
    SqDb* d = sq_dbs[i];
    d->turn = d;
    d->dev = file ? st.st_dev : 0;
    d->ino = file ? st.st_ino : 0;
    for (int64_t k = 0; sq_old && file && k < sq_len; k++) {
        SqDb* o = sq_dbs[k];
        if (o->db && o->ino == d->ino && o->dev == d->dev) d->turn = o->turn;
    }
    d->turn->users++;
    d->db = db;
    int64_t id = ++d->gen << 20 | i;
    pthread_mutex_unlock(&sq_mu);
    rv_guard.hold--;
    return id;
}

static SqMine* sq_own(int64_t id) {
    int64_t i = id & ((1 << 20) - 1);
    if (i >= sq_nmine) {
        sq_mine = rv_realloc(sq_mine, (size_t)(i + 1) * sizeof *sq_mine);
        memset(sq_mine + sq_nmine, 0, (size_t)(i + 1 - sq_nmine) * sizeof *sq_mine);
        sq_nmine = i + 1;
        pthread_setspecific(sq_key, sq_mine);
    }
    if (sq_mine[i].id != id) sq_mine[i] = (SqMine){.id = id};
    return &sq_mine[i];
}

static bool sq_live(SqDb* d, int64_t id) {
    pthread_mutex_lock(&sq_mu);
    bool ok = d->db && d->gen == id >> 20;
    pthread_mutex_unlock(&sq_mu);
    return ok;
}

static bool sq_mine_turn(SqDb* t) { return !t->held || pthread_equal(t->owner, pthread_self()); }

// Navbat bo'sh bo'lsa, kutayotganlardan biri uyg'otiladi.
static void sq_leave(SqDb* t) {
    if (!t->held && t->waiting) pthread_cond_signal(&t->cv);
    rv_guard.hold--;
    pthread_mutex_unlock(&t->mu);
}

// Navbati kelgan ulanish yoki NULL. `sq_give` bilan qaytariladi.
// Boshqa oqimning bitta tranzaksiyasi 5 soniyadan uzoq cho'zilsa, `SQ_USE` xato beradi, `SQ_CLOSE` esa kutmay oladi.
enum { SQ_USE, SQ_CLOSE, SQ_EXIT };
static SqDb* sq_take(int64_t id, int why) {
    int64_t i = id & ((1 << 20) - 1);
    pthread_mutex_lock(&sq_mu);
    SqDb* d = i < sq_len ? sq_dbs[i] : NULL;
    SqDb* t = d && d->db && d->gen == id >> 20 ? d->turn : NULL;
    pthread_mutex_unlock(&sq_mu);
    if (!t) {
        rv_fail("sqlite", "baza yopilgan");
        return NULL;
    }
    if (why != SQ_EXIT) pthread_mutex_lock(&t->mu);
    else if (pthread_mutex_trylock(&t->mu)) return NULL;
    rv_guard.hold++;
    while (why != SQ_EXIT && !sq_mine_turn(t)) {
        int64_t turn = t->turns;
        int e = 0;
        struct timespec at;
        clock_gettime(CLOCK_MONOTONIC, &at);
        at.tv_sec += 5;
        t->waiting++;
        while (!e && t->held && t->turns == turn) e = pthread_cond_timedwait(&t->cv, &t->mu, &at);
        t->waiting--;
        if (e && t->held && t->turns == turn) break;
    }
    const char* bad = !sq_live(d, id)                        ? "baza yopilgan"
                      : why != SQ_CLOSE && !sq_mine_turn(t) ? "bazani boshqa oqimning yopilmagan tranzaksiyasi band qilib turibdi"
                                                             : NULL;
    if (!bad) return d;
    // Baza yopilgan bo'lsa, qolgan kutayotganlar ham buni darhol bilsin.
    sq_leave(t);
    rv_fail("sqlite", bad);
    return NULL;
}

// Tranzaksiya ochiq qolsa, navbat shu oqimda qoladi.
static void sq_mark(SqDb* d, bool open) {
    SqDb* t = d->turn;
    if (open == d->open) return;
    d->open = open;
    t->held += open ? 1 : -1;
    if (open) t->owner = pthread_self();
    else t->turns++;
}
static void sq_give(SqDb* d, int64_t id) {
    bool open = !sq.get_autocommit(d->db);
    SqMine* m = sq_own(id);
    if (open != m->open) {
        sq_nopen += open ? 1 : -1;
        rv_ntx += open ? 1 : -1;
    }
    m->open = open;
    sq_mark(d, open);
    sq_leave(d->turn);
}

static void sq_close(int64_t id, int why) {
    SqDb* d = sq_take(id, why);
    if (!d) {
        rv_err[0] = 0;
        return;
    }
    // Yopish `-wal` ni bazaga ko'chiradi, shuning uchun u ham navbat ichida.
    sq.close_v2(d->db);
    sq_mark(d, false);
    SqDb* t = d->turn;
    pthread_mutex_lock(&sq_mu);
    d->db = NULL;
    t->users--;
    pthread_mutex_unlock(&sq_mu);
    sq_leave(t);
}
static void sqlite_close(int64_t id) { sq_close(id, SQ_CLOSE); }

// Yopilmay qolgan bazalar dastur tugaganda yopiladi, shunda yonida `-wal` fayl qolmaydi.
static void sq_exit(void) {
    for (int64_t i = 0;; i++) {
        pthread_mutex_lock(&sq_mu);
        int64_t id = i < sq_len ? sq_dbs[i]->gen << 20 | i : -1;
        pthread_mutex_unlock(&sq_mu);
        if (id < 0) return;
        sq_close(id, SQ_EXIT);
    }
}

// `sql` modulining xuddi shunday ishi, u import qilinmagan bo'lsa NULL. `mark`: bekor qilmaydi,
// hozir ochiq tranzaksiyalarni chegara qiladi, keyingi chaqiruv shulargacha qaytaradi.
static int (*sq_more)(bool mark);

// Shu oqim yopmay qoldirgan tranzaksiyalarni bekor qiladi va sonini qaytaradi.
// `held`: `sq_floor` paytida bu modulning ochiq tranzaksiyasi bor edi, ular chaqiruvchiniki.
static int sq_abandon(bool held) {
    int n = 0;
    for (int64_t i = 0; !held && sq_nopen && i < sq_nmine; i++) {
        if (!sq_mine[i].open) continue;
        int64_t id = sq_mine[i].id;
        SqDb* d = sq_take(id, SQ_USE);
        if (d) {
            sq_do(d->db, "rollback", NULL);
            sq_give(d, id);
            n++;
        } else {
            rv_err[0] = 0;
            sq_mine[i].open = false;
            sq_nopen--;
            rv_ntx--;
        }
    }
    int (*more)(bool) = __atomic_load_n(&sq_more, __ATOMIC_ACQUIRE);
    return more ? n + more(false) : n;
}
static void sq_cancel(void) { sq_abandon(false); }
// Hozir ochiq tranzaksiyalarni keyingi `sq_abandon` dan asraydi.
static bool sq_floor(void) {
    int (*more)(bool) = __atomic_load_n(&sq_more, __ATOMIC_ACQUIRE);
    if (more) more(true);
    return sq_nopen > 0;
}
static void sq_abandon_all(void* p) {
    sq_abandon(false);
    free(sq_mine);
    sq_mine = NULL;
    sq_nmine = 0;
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
            sq_fail(db);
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
        int n = 0, r = 0;
        RvStr** names = NULL;
        while (ok && (r = sq.step(st)) == 100) {
            if (!rows) continue;
            // Jadval boshqa ulanishda o'zgargan bo'lsa, ustunlar birinchi `step` dan keyin aniq bo'ladi.
            if (!names) {
                n = sq.column_count(st);
                names = rv_alloc((size_t)(n + 1) * sizeof *names);
                for (int i = 0; i < n; i++) {
                    const char* c = sq.column_name(st, i);
                    names[i] = rv_from_bytes(c ? c : "", c ? (int64_t)strlen(c) : 0);
                }
            }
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
        if (!rv_err[0] && (!ok || r != 101)) sq_fail(db);
        sq.finalize(st);
        if (rv_err[0]) return;
        ran = true;
        p = tail;
    }
    if (!ran && rows) rv_fail("sqlite", "so'rov bo'sh");
}

// `last_insert_rowid()` ulanishniki, uni har oqim o'ziniki deb ko'rishi uchun gapdan oldin tiklab, keyin saqlab olamiz.
static SqDb* sq_begin(int64_t id) {
    SqDb* d = sq_take(id, SQ_USE);
    if (d) sq.set_last_insert_rowid(d->db, sq_own(id)->last);
    return d;
}
static void sq_end(SqDb* d, int64_t id) {
    sq_own(id)->last = sq.last_insert_rowid(d->db);
    sq_give(d, id);
}

static int64_t sqlite_exec(int64_t id, RvStr* sql, @JL* params) {
    SqDb* d = sq_begin(id);
    if (!d) return 0;
    int before = sq.total_changes(d->db);
    sq_run(d->db, sql, params, NULL);
    // `changes` faqat insert/update/delete dan keyin yangilanadi.
    int64_t n = sq.total_changes(d->db) == before ? 0 : sq.changes(d->db);
    sq_end(d, id);
    return n;
}

static @JL* sqlite_query(int64_t id, RvStr* sql, @JL* params) {
    @JL* rows = new_@JL(0);
    SqDb* d = sq_begin(id);
    if (!d) return rows;
    sq_run(d->db, sql, params, &rows);
    sq_end(d, id);
    return rows;
}

static int64_t sqlite_last_id(int64_t id) {
    int64_t i = id & ((1 << 20) - 1);
    return i < sq_nmine && sq_mine[i].id == id ? sq_mine[i].last : 0;
}

// `tx`: ichma-ich chaqirilsa, ichkisi `savepoint` bo'ladi. Qiymati: ichki ekani.
static bool sqlite_begin(int64_t id) {
    SqDb* d = sq_take(id, SQ_USE);
    if (!d) return false;
    bool inner = !sq.get_autocommit(d->db);
    if (!sq_do(d->db, inner ? "savepoint raven" : "begin immediate", NULL)) sq_fail(d->db);
    sq_give(d, id);
    return inner;
}
static void sqlite_end(int64_t id, bool inner, bool keep) {
    SqDb* d = sq_take(id, SQ_USE);
    if (!d) return;
    if (keep && !sq_do(d->db, inner ? "release raven" : "commit", NULL)) {
        sq_fail(d->db);
        keep = false;
    }
    if (!keep) {
        sq_do(d->db, inner ? "rollback to raven" : "rollback", NULL);
        if (inner) sq_do(d->db, "release raven", NULL);
    }
    sq_give(d, id);
}
