// ---- sql ----
// SQLite funksiyalari (`sq`, `sq_bind`, `sq_column`) `sqlite.h` dan olinadi.
#include <ctype.h>
#include <poll.h>
#include <stddef.h>

#define sql_error rv_error
enum { SQL_LITE, SQL_PG, SQL_MY };
enum { SQL_DUPLICATE = 2067, SQL_REFERENCE = 787, SQL_RETRY = 5 };
static const char* const sql_names[] = {"sqlite", "postgres", "mysql"};

static _Thread_local int sql_codev;
static int64_t sql_code(void) {
    int c = sql_codev;
    sql_codev = 0;
    return c;
}

// ---- Kutubxonalar ----

static struct {
    void* (*connectdbParams)(const char* const*, const char* const*, int);
    void (*finish)(void*);
    int (*status)(const void*);
    int (*transactionStatus)(const void*);
    int (*socket)(const void*);
    int (*consumeInput)(void*);
    char* (*errorMessage)(const void*);
    void* (*exec)(void*, const char*);
    void* (*prepare)(void*, const char*, const char*, int, const unsigned*);
    void* (*execPrepared)(void*, const char*, int, const char* const*, const int*, const int*, int);
    int (*resultStatus)(const void*);
    char* (*resultErrorField)(const void*, int);
    void (*clear)(void*);
    int (*ntuples)(const void*);
    int (*nfields)(const void*);
    char* (*fname)(const void*, int);
    unsigned (*ftype)(const void*, int);
    char* (*getvalue)(const void*, int, int);
    int (*getlength)(const void*, int, int);
    int (*getisnull)(const void*, int, int);
    char* (*cmdTuples)(void*);
    char* (*cmdStatus)(void*);
    void (*(*setNoticeReceiver)(void*, void (*)(void*, const void*), void*))(void*, const void*);
    void* (*notifies)(void*);
    void (*freemem)(void*);
} pg;
static const char* const pg_names[] = {
    "connectdbParams", "finish", "status", "transactionStatus", "socket", "consumeInput", "errorMessage", "exec", "prepare",
    "execPrepared", "resultStatus", "resultErrorField", "clear", "ntuples", "nfields", "fname", "ftype", "getvalue",
    "getlength", "getisnull", "cmdTuples", "cmdStatus", "setNoticeReceiver", "notifies", "freemem",
};

// libmariadb tuzilmalari (mariadb_stmt.h, mysql.h). Bu joylashuv `libmariadb.so.3` da o'zgarmaydi.
typedef struct {
    unsigned long* length;
    char* is_null;
    void* buffer;
    char* error;
    void* row_ptr;
    void (*fn[3])(void);
    unsigned long buffer_length, offset, length_value;
    unsigned flags, pack_length, buffer_type;
    char error_value, is_unsigned, long_data_used, is_null_value;
    void* extension;
} MyBind;
typedef struct {
    char *name, *org_name, *table, *org_table, *db, *catalog, *def;
    unsigned long length, max_length;
    unsigned lengths[7], flags, decimals, charsetnr, type;
    void* extension;
} MyField;
_Static_assert(sizeof(void*) != 8 || (sizeof(MyBind) == 112 && offsetof(MyBind, buffer_type) == 96 && sizeof(MyField) == 128 && offsetof(MyField, type) == 112), "libmariadb ABI");

static struct {
    int (*server_init)(int, char**, char**);
    void* (*init)(void*);
    int (*options)(void*, int, const void*);
    void* (*real_connect)(void*, const char*, const char*, const char*, const char*, unsigned, const char*, unsigned long);
    void (*close)(void*);
    unsigned (*errnum)(void*);
    const char* (*error)(void*);
    int (*get_socket)(void*);
    int (*real_query)(void*, const char*, unsigned long);
    int (*set_server_option)(void*, int);
    void* (*store_result)(void*);
    void (*free_result)(void*);
    int (*next_result)(void*);
    unsigned (*field_count)(void*);
    unsigned long long (*affected_rows)(void*);
    unsigned long long (*insert_id)(void*);
    void* (*stmt_init)(void*);
    int (*stmt_prepare)(void*, const char*, unsigned long);
    unsigned long (*stmt_param_count)(void*);
    char (*stmt_bind_param)(void*, MyBind*);
    char (*stmt_bind_result)(void*, MyBind*);
    int (*stmt_execute)(void*);
    int (*stmt_store_result)(void*);
    int (*stmt_fetch)(void*);
    int (*stmt_fetch_column)(void*, MyBind*, unsigned, unsigned long);
    char (*stmt_free_result)(void*);
    void* (*stmt_result_metadata)(void*);
    MyField* (*fetch_fields)(void*);
    unsigned (*num_fields)(void*);
    unsigned long long (*stmt_affected_rows)(void*);
    unsigned long long (*stmt_insert_id)(void*);
    unsigned (*stmt_errno)(void*);
    const char* (*stmt_error)(void*);
    char (*stmt_close)(void*);
    char (*get_infov)(void*, int, void*, ...);
} my;
static const char* const my_names[] = {
    "mysql_server_init", "mysql_init", "mysql_options", "mysql_real_connect", "mysql_close", "mysql_errno", "mysql_error",
    "mysql_get_socket", "mysql_real_query", "mysql_set_server_option", "mysql_store_result", "mysql_free_result",
    "mysql_next_result", "mysql_field_count", "mysql_affected_rows", "mysql_insert_id", "mysql_stmt_init",
    "mysql_stmt_prepare", "mysql_stmt_param_count", "mysql_stmt_bind_param", "mysql_stmt_bind_result", "mysql_stmt_execute",
    "mysql_stmt_store_result", "mysql_stmt_fetch", "mysql_stmt_fetch_column", "mysql_stmt_free_result",
    "mysql_stmt_result_metadata", "mysql_fetch_fields", "mysql_num_fields", "mysql_stmt_affected_rows",
    "mysql_stmt_insert_id", "mysql_stmt_errno", "mysql_stmt_error", "mysql_stmt_close", "mariadb_get_infov",
};

static char pg_why[200], my_why[200];
static pthread_once_t pg_once = PTHREAD_ONCE_INIT, my_once = PTHREAD_ONCE_INIT, sql_once = PTHREAD_ONCE_INIT;

static void sql_load(const char* lib, const char* plain, const char* prefix, const char* const* names, size_t n, void* out, char why[200]) {
    void* h = dlopen(lib, RTLD_NOW);
    if (!h) h = dlopen(plain, RTLD_NOW);
    if (!h) {
        snprintf(why, 200, "%s topilmadi, uni tizimga o'rnating", lib);
        return;
    }
    for (size_t i = 0; i < n; i++) {
        char s[64];
        snprintf(s, sizeof s, "%s%s", prefix, names[i]);
        void* f = dlsym(h, s);
        if (!f) {
            snprintf(why, 200, "%s eski: `%s` yo'q", lib, s);
            return;
        }
        memcpy((char*)out + i * sizeof f, &f, sizeof f);
    }
}
static void pg_load(void) {
    _Static_assert(sizeof pg == sizeof pg_names, "nomlar soni mos emas");
    sql_load("libpq.so.5", "libpq.so", "PQ", pg_names, sizeof pg_names / sizeof *pg_names, &pg, pg_why);
}
static void my_load(void) {
    _Static_assert(sizeof my == sizeof my_names, "nomlar soni mos emas");
    sql_load("libmariadb.so.3", "libmariadb.so", "", my_names, sizeof my_names / sizeof *my_names, &my, my_why);
    if (!my_why[0]) my.server_init(0, NULL, NULL);
}

// ---- Pul ----
//
// Har gap puldan bitta ulanish oladi va tugagach qaytaradi. Ochiq tranzaksiyaning ulanishi uni boshlagan oqimda qoladi.
// SQLite'da o'qish parallel, yozish esa `SqlWriter` navbatida: u bitta faylni ochgan hamma pulga umumiy. Shu bois
// dastur ichida ikki ulanish bir paytda yozmaydi (https://sqlite.org/wal.html, "The WAL-Reset Bug").

#define SQL_STMTS 256
typedef struct SqlStmt {
    struct SqlStmt* next;
    uint64_t hash, used;
    void* h;
    unsigned no, params;
    size_t len;
    char key[];
} SqlStmt;

typedef struct SqlConn {
    struct SqlConn* next;
    void* h;
    SqlStmt* stmts[SQL_STMTS / 4];
    int nstmts;
    unsigned no;
    uint64_t tick;
    bool dead, writing;
} SqlConn;

typedef struct SqlWriter {
    struct SqlWriter* next;
    pthread_mutex_t mu;
    pthread_cond_t cv;
    dev_t dev;
    ino_t ino;
    int refs, waiting;
    bool held;
    int64_t turns;
} SqlWriter;

typedef struct {
    pthread_mutex_t mu;
    pthread_cond_t cv;
    SqlConn* idle;
    SqlWriter* writer;
    char* url;
    int64_t gen, turns;
    int kind, total, max, waiting;
    bool open;
} SqlPool;

static SqlPool** sql_pools;
static int64_t sql_npools;
static SqlWriter* sql_writers;
static pthread_mutex_t sql_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_key_t sql_key;

// Oqimning o'z hisobi: `last_id`, ochiq tranzaksiyasining ulanishi va ichma-ich chuqurligi.
// `floor`: `sql_abandon` shu chuqurlikkacha qaytaradi, undan pastdagisi chaqiruvchiniki.
typedef struct {
    int64_t id, last;
    SqlConn* tx;
    int depth, floor;
} SqlMine;
static _Thread_local SqlMine* sql_mine;
static _Thread_local int64_t sql_nmine;
static _Thread_local int sql_nopen;

// Shu oqimda `sql.watch` dan beri bajarilgan so'rovlar. Qiymatlari yozilmaydi: ular maxfiy bo'lishi mumkin.
typedef struct {
    RvStr* sql;
    char* error;
    int64_t ns;
} SqlSeen;
enum { SQL_SEEN = 1000 };
static _Thread_local struct {
    SqlSeen* at;
    int n, cap;
    bool on;
    int64_t min;
} sql_log;
static struct {
    _Alignas(64) uint64_t n, bad, ns;
} sql_sums[16];

static void sql_unwatch(void) {
    for (int i = 0; i < sql_log.n; i++) {
        release_str(sql_log.at[i].sql);
        free(sql_log.at[i].error);
    }
    free(sql_log.at);
    memset(&sql_log, 0, sizeof sql_log);
}
static void sql_watch(double ms) {
    sql_unwatch();
    sql_log.on = true;
    sql_log.min = ms > 0 ? ms < 1e9 ? (int64_t)(ms * 1e6) : INT64_MAX : 0;
}
static int64_t sql_seen_count(void) {
    sql_log.on = false;
    return sql_log.n;
}
static RvStr* sql_seen_sql(int64_t i) { return retain_str(sql_log.at[i].sql); }
static RvStr* sql_seen_error(int64_t i) {
    const char* e = sql_log.at[i].error;
    return rv_str_of(e ? e : "", e ? (int64_t)strlen(e) : 0);
}
static double sql_seen_ms(int64_t i) { return (double)sql_log.at[i].ns / 1e6; }
static double sql_total(int64_t what) {
    uint64_t all = 0;
    for (int i = 0; i < 16; i++) all += __atomic_load_n(what == 0 ? &sql_sums[i].n : what == 1 ? &sql_sums[i].bad : &sql_sums[i].ns, __ATOMIC_RELAXED);
    return (double)all;
}
static int64_t sql_clock(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}
static void sql_note(RvStr* sql, int64_t from) {
    static int next;
    static _Thread_local int shard;
    if (!shard) shard = __atomic_fetch_add(&next, 1, __ATOMIC_RELAXED) % 16 + 1;
    int64_t ns = sql_clock() - from;
    __atomic_fetch_add(&sql_sums[shard - 1].n, 1, __ATOMIC_RELAXED);
    __atomic_fetch_add(&sql_sums[shard - 1].ns, (uint64_t)ns, __ATOMIC_RELAXED);
    if (rv_err[0]) __atomic_fetch_add(&sql_sums[shard - 1].bad, 1, __ATOMIC_RELAXED);
    if (!sql_log.on || sql_log.n == SQL_SEEN || (ns < sql_log.min && !rv_err[0])) return;
    if (sql_log.n == sql_log.cap) {
        sql_log.cap = sql_log.cap ? sql_log.cap * 2 : 16;
        sql_log.at = rv_realloc(sql_log.at, (size_t)sql_log.cap * sizeof *sql_log.at);
    }
    sql_log.at[sql_log.n++] = (SqlSeen){retain_str(sql), rv_err[0] ? strdup(rv_err) : NULL, ns};
}

static int sql_abandon(bool mark);
static void sql_abandon_all(void* p) {
    sql_unwatch();
    for (int64_t i = 0; i < sql_nmine; i++) sql_mine[i].floor = 0;
    sql_abandon(false);
    free(sql_mine);
    sql_mine = NULL;
    sql_nmine = 0;
}
static void sql_exit(void);
static void sql_start(void) {
    pthread_key_create(&sql_key, sql_abandon_all);
    __atomic_store_n(&sq_more, sql_abandon, __ATOMIC_RELEASE);
    __atomic_store_n(&rv_tx_cancel, sq_cancel, __ATOMIC_RELEASE);
    __atomic_store_n(&rv_at_exit[1], sql_exit, __ATOMIC_RELEASE);
}

static void sql_cond(pthread_cond_t* cv) {
    pthread_condattr_t a;
    pthread_condattr_init(&a);
    pthread_condattr_setclock(&a, CLOCK_MONOTONIC);
    pthread_cond_init(cv, &a);
}
// Navbat 5 soniya siljimasa, false.
static bool sql_wait(pthread_cond_t* cv, pthread_mutex_t* mu, const int64_t* turns, int* waiting) {
    int64_t turn = *turns;
    struct timespec at;
    clock_gettime(CLOCK_MONOTONIC, &at);
    at.tv_sec += 5;
    (*waiting)++;
    int e = pthread_cond_timedwait(cv, mu, &at);
    (*waiting)--;
    return !e || *turns != turn;
}

static SqlMine* sql_own(int64_t id) {
    int64_t i = id & ((1 << 20) - 1);
    if (i >= sql_nmine) {
        sql_mine = rv_realloc(sql_mine, (size_t)(i + 1) * sizeof *sql_mine);
        memset(sql_mine + sql_nmine, 0, (size_t)(i + 1 - sql_nmine) * sizeof *sql_mine);
        sql_nmine = i + 1;
        pthread_setspecific(sql_key, sql_mine);
    }
    return &sql_mine[i];
}

static SqlPool* sql_pool(int64_t id) {
    int64_t i = id & ((1 << 20) - 1);
    pthread_mutex_lock(&sql_mu);
    SqlPool* p = i < sql_npools ? sql_pools[i] : NULL;
    pthread_mutex_unlock(&sql_mu);
    return p;
}

static void sql_fail(SqlPool* p, const char* why) { rv_fail(sql_names[p->kind], why); }

static bool sql_write_lock(SqlPool* p, SqlConn* c) {
    SqlWriter* w = p->writer;
    if (!w || c->writing) return true;
    pthread_mutex_lock(&w->mu);
    while (w->held && sql_wait(&w->cv, &w->mu, &w->turns, &w->waiting)) {}
    bool ok = !w->held;
    if (ok) w->held = c->writing = true;
    pthread_mutex_unlock(&w->mu);
    if (!ok) {
        sql_codev = SQL_RETRY;
        sql_fail(p, "bazani boshqa oqimning yopilmagan tranzaksiyasi band qilib turibdi");
    }
    return ok;
}
static void sql_write_unlock(SqlPool* p, SqlConn* c) {
    if (!c->writing) return;
    SqlWriter* w = p->writer;
    c->writing = false;
    pthread_mutex_lock(&w->mu);
    w->held = false;
    w->turns++;
    if (w->waiting) pthread_cond_signal(&w->cv);
    pthread_mutex_unlock(&w->mu);
}

// ---- Tayyorlangan so'rovlar keshi ----

static void sql_drop_stmt(SqlPool* p, SqlConn* c, SqlStmt* s) {
    SqlStmt** at = &c->stmts[s->hash % (SQL_STMTS / 4)];
    while (*at != s) at = &(*at)->next;
    *at = s->next;
    c->nstmts--;
    if (p->kind == SQL_LITE) sq.finalize(s->h);
    else if (p->kind == SQL_MY) my.stmt_close(s->h);
    else if (!c->dead) {
        char q[40];
        snprintf(q, sizeof q, "deallocate r%u", s->no);
        pg.clear(pg.exec(c->h, q));
    }
    free(s);
}
static SqlStmt* sql_find(SqlConn* c, RvStr* sql, uint64_t* hash) {
    *hash = hash_str(sql);
    for (SqlStmt* s = c->stmts[*hash % (SQL_STMTS / 4)]; s; s = s->next)
        if (s->hash == *hash && s->len == (size_t)sql->len && !memcmp(s->key, sql->data, s->len)) {
            s->used = ++c->tick;
            return s;
        }
    return NULL;
}
static SqlStmt* sql_keep(SqlPool* p, SqlConn* c, RvStr* sql, uint64_t hash, void* h, unsigned params) {
    if (c->nstmts == SQL_STMTS) {
        SqlStmt* old = NULL;
        for (int i = 0; i < SQL_STMTS / 4; i++)
            for (SqlStmt* s = c->stmts[i]; s; s = s->next)
                if (!old || s->used < old->used) old = s;
        sql_drop_stmt(p, c, old);
    }
    SqlStmt* s = rv_alloc(sizeof *s + (size_t)sql->len + 1);
    SqlStmt** at = &c->stmts[hash % (SQL_STMTS / 4)];
    *s = (SqlStmt){.next = *at, .hash = hash, .used = ++c->tick, .h = h, .no = c->no, .params = params, .len = (size_t)sql->len};
    memcpy(s->key, sql->data, s->len + 1);
    *at = s;
    c->nstmts++;
    return s;
}
static bool sql_count(SqlPool* p, unsigned want, @JL* params) {
    if ((int64_t)want == params->len) return true;
    char b[100];
    snprintf(b, sizeof b, "so'rovda %u ta parametr, %lld ta qiymat berildi", want, (long long)params->len);
    sql_fail(p, b);
    return false;
}
static RvStr* sql_name(const char* s) { return s ? rv_from_bytes(s, (int64_t)strlen(s)) : RV_EMPTY; }
static void sql_blob(const char* column) { rv_fail(column, "BLOB ustun qo'llanmaydi, uni `hex` qilib o'qing"); }

// ---- SQLite ----

static void lite_fail(void* db) {
    int c = sq.extended_errcode(db);
    sql_codev = c == 2067 || c == 1555 || c == 2579 ? SQL_DUPLICATE : c == 787 ? SQL_REFERENCE : (c & 255) == 5 || (c & 255) == 6 ? SQL_RETRY : 0;
    rv_fail("sqlite", sq.errmsg(db));
}

static void* lite_connect(SqlPool* p) {
    void* db = NULL;
    // 6: o'qish, yozish va yaratish.
    if (sq.open_v2(p->url, &db, 6, NULL) != 0) {
        rv_fail(p->url, db ? sq.errmsg(db) : "xotira yetmadi");
        sq.close_v2(db);
        return NULL;
    }
    sq.busy_timeout(db, 5000);
    sq_do(db, "pragma synchronous=normal", NULL);
    sq_do(db, "pragma foreign_keys=on", NULL);
    return db;
}

static bool lite_ready(SqlPool* p, SqlConn* c, void* st, const char* at) {
    // `pragma` o'zini o'qiydigan deb ko'rsatadi, lekin yozishi ham mumkin.
    while (*at == ' ' || *at == '\n' || *at == '\t' || *at == '\r') at++;
    return (sq.stmt_readonly(st) && strncasecmp(at, "pragma", 6)) || sql_write_lock(p, c);
}

static bool lite_step(SqlPool* p, SqlConn* c, void* st, @JL* params, @JL** rows) {
    if (!sql_count(p, (unsigned)sq.bind_parameter_count(st), params)) return false;
    bool ok = true;
    for (int i = 0; ok && i < params->len; i++) ok = sq_bind(st, i + 1, params->data[i]);
    int n = 0, r = 0;
    RvStr** names = NULL;
    while (ok && (r = sq.step(st)) == 100) {
        if (!rows) continue;
        // Jadval boshqa ulanishda o'zgargan bo'lsa, ustunlar birinchi `step` dan keyin aniq bo'ladi.
        if (!names) {
            n = sq.column_count(st);
            names = rv_alloc((size_t)(n + 1) * sizeof *names);
            for (int i = 0; i < n; i++) names[i] = sql_name(sq.column_name(st, i));
        }
        @JM* m = retain_@JM(&empty_@JM);
        for (int i = 0; ok && i < n; i++) {
            @J v;
            ok = sq_column(st, i, &v);
            const char* t = ok && v.tag == 4 ? sq.column_decltype(st, i) : NULL;
            if (t && strncasecmp(t, "json", 4) == 0) {
                @J j = json_parse(v.u.v4.f0);
                release_@J(v);
                v = j;
                ok = !rv_err[0];
            }
            if (ok) set_@JM(&m, names[i], v);
        }
        push_@JL(rows, mk_@J_6(m));
    }
    for (int i = 0; names && i < n; i++) release_str(names[i]);
    free(names);
    if (!rv_err[0] && (!ok || r != 101)) lite_fail(c->h);
    return !rv_err[0];
}

static void lite_run(SqlPool* p, SqlConn* c, RvStr* sql, @JL* params, @JL** rows) {
    uint64_t hash;
    SqlStmt* s = sql_find(c, sql, &hash);
    if (s) {
        if (lite_ready(p, c, s->h, s->key)) lite_step(p, c, s->h, params, rows);
        sq.reset(s->h);
        sq.clear_bindings(s->h);
        return;
    }
    const char *at = sql->data, *end = at + sql->len;
    bool ran = false;
    while (at < end) {
        void* st = NULL;
        const char* tail = end;
        if (sq.prepare_v2(c->h, at, (int)(end - at), &st, &tail) != 0) {
            lite_fail(c->h);
            return;
        }
        if (!st) {
            // Bo'sh joy, izoh yoki yakka `;`.
            if (tail <= at) break;
            at = tail;
            continue;
        }
        bool one = !ran;
        for (const char *q = tail, *t = end; q < end; q = t, t = end) {
            void* more = NULL;
            int e = sq.prepare_v2(c->h, q, (int)(end - q), &more, &t);
            sq.finalize(more);
            if (e || more) one = false;
            if (e || more || t <= q) break;
        }
        // Ikkinchi gap birinchisi bajarilishidan oldin rad etiladi.
        if (!one && (rows || params->len)) {
            sql_fail(p, rows ? "`query` bitta gap oladi" : "parametrlar bilan faqat bitta gap mumkin");
            sq.finalize(st);
            return;
        }
        bool ok = lite_ready(p, c, st, at) && lite_step(p, c, st, params, rows);
        if (ok && one) {
            sq.reset(st);
            sq.clear_bindings(st);
            sql_keep(p, c, sql, hash, st, 0);
            return;
        }
        sq.finalize(st);
        if (!ok) return;
        ran = true;
        at = tail;
    }
    if (!ran && rows) sql_fail(p, "so'rov bo'sh");
}

static int64_t lite_exec(SqlPool* p, SqlConn* c, RvStr* sql, @JL* params, @JL** rows, int64_t* last) {
    sq.set_last_insert_rowid(c->h, *last);
    int before = sq.total_changes(c->h);
    lite_run(p, c, sql, params, rows);
    *last = sq.last_insert_rowid(c->h);
    // `changes` faqat insert/update/delete dan keyin yangilanadi.
    return sq.total_changes(c->h) == before ? 0 : sq.changes(c->h);
}

// ---- PostgreSQL ----

static void pg_quiet(void* arg, const void* res) {}

static void* pg_connect(SqlPool* p) {
    const char* keys[] = {"connect_timeout", "dbname", "client_encoding", NULL};
    const char* vals[] = {"10", p->url, "UTF8", NULL};
    void* h = pg.connectdbParams(keys, vals, 1);
    if (!h || pg.status(h) != 0) {
        char b[200];
        snprintf(b, sizeof b, "%s", h ? pg.errorMessage(h) : "xotira yetmadi");
        b[strcspn(b, "\n")] = 0;
        sql_fail(p, b);
        if (h) pg.finish(h);
        return NULL;
    }
    pg.setNoticeReceiver(h, pg_quiet, NULL);
    pg.clear(pg.exec(h, "set timezone to 'UTC'"));
    return h;
}

static bool pg_ok(SqlConn* c, void* r) {
    int s = r ? pg.resultStatus(r) : 7;
    // 0..2: bo'sh so'rov, buyruq, qatorlar.
    if (s <= 2) return true;
    const char* state = r ? pg.resultErrorField(r, 'C') : NULL;
    const char* msg = r ? pg.resultErrorField(r, 'M') : NULL;
    if (!state) state = "";
    sql_codev = !strcmp(state, "23505")                               ? SQL_DUPLICATE
                : !strcmp(state, "23503") || !strcmp(state, "23001") ? SQL_REFERENCE
                : !strcmp(state, "40001") || !strcmp(state, "40P01") || !strcmp(state, "55P03") ? SQL_RETRY
                                                                                                 : 0;
    char b[200];
    snprintf(b, sizeof b, "%s", s == 3 || s == 4 || s == 8 ? "`copy` qo'llanmaydi" : msg ? msg : pg.errorMessage(c->h));
    b[strcspn(b, "\n")] = 0;
    rv_fail("postgres", b);
    // `copy` dan keyin ulanish boshqa so'rov olmaydi.
    if (pg.status(c->h) != 0 || s == 3 || s == 4 || s == 8) c->dead = true;
    return false;
}

// `?` ni `$1`, `$2` ga o'giradi. Satr, nom va izoh ichidagisi tegilmaydi, `??` bitta `?` bo'ladi.
static RvStr* pg_params(RvStr* sql, unsigned* n) {
    RvStr* out = rv_str_new(sql->len + 16);
    const char *p = sql->data, *end = p + sql->len;
    *n = 0;
    while (p < end) {
        const char* from = p;
        char ch = *p;
        if (ch == '\'' || ch == '"') {
            // E'...' da teskari chiziq keyingi belgini qochiradi.
            bool esc = ch == '\'' && p > sql->data && (p[-1] | 32) == 'e' && (p == sql->data + 1 || (!isalnum((uint8_t)p[-2]) && p[-2] != '_'));
            for (p++; p < end; p++) {
                if (*p == ch && p[1] != ch) break;
                // Ikkilangan qo'shtirnoq ham satr ichida qoladi.
                if (*p == ch || (esc && *p == '\\')) p++;
            }
            if (p < end) p++;
        } else if (ch == '-' && p[1] == '-') {
            while (p < end && *p != '\n') p++;
        } else if (ch == '/' && p[1] == '*') {
            int deep = 0;
            do {
                if (p[0] == '/' && p[1] == '*') deep++, p += 2;
                else if (p[0] == '*' && p[1] == '/') deep--, p += 2;
                else p++;
            } while (deep && p < end);
        } else if (ch == '$' && (p == sql->data || (!isalnum((uint8_t)p[-1]) && p[-1] != '_'))) {
            // $belgi$ ... $belgi$
            const char* t = p + 1;
            while (isalnum((uint8_t)*t) || *t == '_' || (uint8_t)*t >= 0x80) t++;
            p++;
            if (*t == '$' && !isdigit((uint8_t)from[1])) {
                size_t k = (size_t)(t + 1 - from);
                const char* q = memmem(t + 1, (size_t)(end - t - 1), from, k);
                p = q ? q + k : end;
            }
        } else if (ch == '?' && p[1] != '?') {
            char b[16];
            snprintf(b, sizeof b, "$%u", ++*n);
            rv_puts(&out, b);
            p++;
            continue;
        } else if (ch == '?') {
            p += 2;
            from++;
        } else {
            p++;
        }
        if (p > end) p = end;
        rv_put(&out, from, p - from);
    }
    return out;
}

static bool pg_value(void* r, int row, int i, unsigned type, @J* out) {
    if (pg.getisnull(r, row, i)) {
        *out = mk_@J_0();
        return true;
    }
    const char* v = pg.getvalue(r, row, i);
    switch (type) {
    case 16:
        *out = mk_@J_1(*v == 't');
        return true;
    case 20: case 21: case 23: case 26:
        *out = mk_@J_2(strtoll(v, NULL, 10));
        return true;
    case 700: case 701:
        *out = mk_@J_3(strtod(v, NULL));
        return true;
    case 17:
        sql_blob(pg.fname(r, i));
        return false;
    }
    RvStr* s = rv_str_of(v, pg.getlength(r, row, i));
    if (type != 114 && type != 3802) {
        *out = mk_@J_4(s);
        return true;
    }
    *out = json_parse(s);
    release_str(s);
    return !rv_err[0];
}

static int64_t pg_result(void* r, @JL** rows, int64_t* last) {
    int n = pg.nfields(r), count = pg.ntuples(r);
    if (rows && n) {
        RvStr** names = rv_alloc((size_t)n * (sizeof *names + sizeof(unsigned)));
        unsigned* types = (unsigned*)(names + n);
        for (int i = 0; i < n; i++) names[i] = sql_name(pg.fname(r, i)), types[i] = pg.ftype(r, i);
        bool ok = true;
        for (int k = 0; ok && k < count; k++) {
            @JM* m = retain_@JM(&empty_@JM);
            for (int i = 0; ok && i < n; i++) {
                @J v;
                ok = pg_value(r, k, i, types[i], &v);
                if (ok) set_@JM(&m, names[i], v);
            }
            push_@JL(rows, mk_@J_6(m));
        }
        for (int i = 0; i < n; i++) release_str(names[i]);
        free(names);
    } else if (n && count && !strncmp(pg.cmdStatus(r), "INSERT", 6) && !pg.getisnull(r, count - 1, 0)) {
        unsigned t = pg.ftype(r, 0);
        if (t == 20 || t == 21 || t == 23) *last = strtoll(pg.getvalue(r, count - 1, 0), NULL, 10);
    }
    return strncmp(pg.cmdStatus(r), "SELECT", 6) ? strtoll(pg.cmdTuples(r), NULL, 10) : 0;
}

static int64_t pg_run(SqlPool* p, SqlConn* c, RvStr* sql, @JL* params, @JL** rows, int64_t* last) {
    int64_t n = 0;
    // Oddiy protokol bir nechta gapni ham oladi. `?` bo'lsa, u parametr yetishmagani.
    if (!params->len && !rows && !memchr(sql->data, '?', (size_t)sql->len)) {
        void* r = pg.exec(c->h, sql->data);
        if (pg_ok(c, r)) n = pg_result(r, NULL, last);
        pg.clear(r);
        return n;
    }
    if (params->len > 65535) {
        sql_fail(p, "parametrlar 65535 tadan oshmaydi");
        return 0;
    }
    size_t k = (size_t)params->len;
    const char** vals = rv_alloc(k * (sizeof *vals + sizeof(RvStr*) + 32) + 1);
    RvStr** texts = (RvStr**)(vals + k);
    char* nums = (char*)(texts + k);
    for (size_t i = 0; i < k; i++) {
        @J v = params->data[i];
        char* b = nums + 32 * i;
        texts[i] = v.tag == 4 ? retain_str(v.u.v4.f0) : v.tag > 4 ? json_encode(v) : RV_EMPTY;
        vals[i] = v.tag == 0 ? NULL : v.tag > 3 ? texts[i]->data : b;
        if (v.tag == 1) strcpy(b, v.u.v1.f0 ? "true" : "false");
        if (v.tag == 2) snprintf(b, 32, "%lld", (long long)v.u.v2.f0);
        if (v.tag == 3) snprintf(b, 32, "%.17g", v.u.v3.f0);
        if (strlen(texts[i]->data) != (size_t)texts[i]->len && !rv_err[0]) sql_fail(p, "PostgreSQL matnida nol bayt bo'lmaydi");
    }
    for (bool again = true; again && !rv_err[0];) {
        again = false;
        uint64_t hash;
        SqlStmt* s = sql_find(c, sql, &hash);
        bool fresh = !s;
        char name[16];
        if (fresh) {
            unsigned want;
            RvStr* text = pg_params(sql, &want);
            bool ok = sql_count(p, want, params);
            if (ok) {
                snprintf(name, sizeof name, "r%u", ++c->no);
                void* r = pg.prepare(c->h, name, text->data, 0, NULL);
                ok = pg_ok(c, r);
                pg.clear(r);
            }
            release_str(text);
            if (!ok) break;
            s = sql_keep(p, c, sql, hash, NULL, want);
        } else if (!sql_count(p, s->params, params)) {
            break;
        }
        snprintf(name, sizeof name, "r%u", s->no);
        void* r = pg.execPrepared(c->h, name, (int)k, vals, NULL, NULL, 0);
        if (pg_ok(c, r)) {
            if (rows && pg.resultStatus(r) == 0) sql_fail(p, "so'rov bo'sh");
            else n = pg_result(r, rows, last);
        } else {
            // Jadval o'zgargan yoki server so'rovni unutgan: bajarilmagan, qayta tayyorlanadi.
            const char* state = r ? pg.resultErrorField(r, 'C') : NULL;
            // Parametr turi birinchi tayyorlashda qotadi: ustun turi o'zgarsa, tur (42804, 42883) yoki qiymat (22-sinf) xatosi chiqadi.
            bool old = state && (!strncmp(state, "22", 2) || !strcmp(state, "0A000") || !strcmp(state, "26000") || !strcmp(state, "42804") || !strcmp(state, "42883"));
            if (old) {
                again = !fresh && pg.transactionStatus(c->h) == 0;
                sql_drop_stmt(p, c, s);
                if (again) rv_err[0] = 0, sql_codev = 0;
            }
        }
        pg.clear(r);
    }
    for (size_t i = 0; i < k; i++) release_str(texts[i]);
    free(vals);
    return n;
}

// ---- MySQL ----

static void my_fail(SqlConn* c, unsigned e, const char* msg) {
    sql_codev = e == 1062 || e == 1586                                       ? SQL_DUPLICATE
                : e == 1451 || e == 1452 || e == 1216 || e == 1217           ? SQL_REFERENCE
                : e == 1213 || e == 1205 || e == 3572 ? SQL_RETRY : 0;
    // 2000-2999 mijoz tomondagi uzilishlar, 4031 server bo'sh turgan ulanishni yopgani, 1317 va 1927 o'ldirilgani.
    if ((e >= 2000 && e < 3000 && e != 2030 && e != 2031 && e != 2034 && e != 2057) || e == 4031 || e == 1317 || e == 1927) c->dead = true;
    rv_fail("mysql", msg);
}

// `%41` ko'rinishidagi belgilarni joyida ochadi. Bo'sh satr konstanta bo'lishi mumkin, unga yozilmaydi.
static void my_unescape(char* s) {
    char* o = s;
    if (!*s) return;
    for (; *s; s++) {
        unsigned v;
        if (*s == '%' && isxdigit((uint8_t)s[1]) && isxdigit((uint8_t)s[2]) && sscanf(s + 1, "%2x", &v) == 1 && v) *o++ = (char)v, s += 2;
        else *o++ = *s;
    }
    *o = 0;
}

// mysql://ism:parol@host:port/baza?socket=/yo'l&tls=on|verify
static void* my_connect(SqlPool* p) {
    char* u = strdup(p->url + 8);
    void* h = my.init(NULL);
    if (!u || !h) rv_oom();
    char *user = "", *pass = "", *host = u, *port = NULL, *db = NULL, *sock = NULL, *tls = NULL, *opts = strchr(u, '?');
    if (opts) *opts++ = 0;
    if ((db = strchr(u, '/'))) *db++ = 0;
    char* at = strrchr(u, '@');
    if (at) {
        *at = 0;
        user = u;
        host = at + 1;
        if ((pass = strchr(u, ':'))) *pass++ = 0;
        else pass = "";
    }
    char* close = *host == '[' ? strchr(host, ']') : NULL;
    if ((port = strchr(close ? close : host, ':'))) *port++ = 0;
    if (close) host++, *close = 0;
    for (char *o = opts, *next; o; o = next) {
        if ((next = strchr(o, '&'))) *next++ = 0;
        if (!strncmp(o, "socket=", 7)) sock = o + 7;
        else if (!strncmp(o, "tls=", 4)) tls = o + 4;
        else if (*o) sql_fail(p, "manzilda noma'lum sozlama, `socket` va `tls` mumkin");
    }
    if (tls && strcmp(tls, "on") && strcmp(tls, "verify")) sql_fail(p, "`tls` qiymati `on` yoki `verify` bo'ladi");
    my_unescape(user), my_unescape(pass);
    if (db) my_unescape(db);
    if (sock) my_unescape(sock);
    // `localhost` ni kutubxona socket fayl deb tushunadi.
    if (!*host || !strcmp(host, "localhost")) host = "127.0.0.1";
    unsigned wait = 10, zero = 0;
    char verify = tls && !strcmp(tls, "verify"), force = tls != NULL;
    my.options(h, 0, &wait);
    my.options(h, 7, "utf8mb4");
    my.options(h, 8, &zero);
    my.options(h, 21, &verify);
    my.options(h, 38, &force);
    // `"nom"` uchala bazada ham jadval yoki ustun nomi, MySQL'da odatda satr bo'lardi.
    static const char utc[] = "set time_zone='+00:00', sql_mode=concat(@@sql_mode, ',ANSI_QUOTES')";
    // 2: `update` mos kelgan qatorlarni sanaydi, boshqa bazalardagidek.
    bool ok = !rv_err[0] && my.real_connect(h, sock ? "localhost" : host, user, pass, db && *db ? db : NULL, port ? (unsigned)atoi(port) : 3306, sock, 2);
    if (ok) ok = !my.real_query(h, utc, sizeof utc - 1);
    if (!ok && !rv_err[0]) sql_fail(p, my.error(h));
    free(u);
    if (ok) return h;
    my.close(h);
    return NULL;
}

static unsigned my_status(SqlConn* c) {
    unsigned s = 0;
    my.get_infov(c->h, 30, &s);
    return s;
}

// Parametrsiz `exec`: matnli protokol, bir nechta gap ham mumkin.
static int64_t my_text(SqlConn* c, RvStr* sql, int64_t* last) {
    bool many = memchr(sql->data, ';', (size_t)sql->len);
    int64_t n = 0;
    if (many) my.set_server_option(c->h, 0);
    int e = my.real_query(c->h, sql->data, (unsigned long)sql->len);
    while (!e) {
        void* r = my.store_result(c->h);
        if (r) my.free_result(r);
        else if (my.field_count(c->h)) break;
        else {
            n = (int64_t)my.affected_rows(c->h);
            int64_t id = (int64_t)my.insert_id(c->h);
            if (id) *last = id;
        }
        e = my.next_result(c->h);
    }
    if (my.errnum(c->h)) my_fail(c, my.errnum(c->h), my.error(c->h));
    if (many && !c->dead) my.set_server_option(c->h, 1);
    return n;
}

typedef union {
    int64_t i;
    double d;
} MyNum;

static bool my_column(SqlPool* p, void* st, MyField* f, MyBind* b, MyNum* num, unsigned i, @J* out) {
    if (b->is_null_value) {
        *out = mk_@J_0();
        return true;
    }
    if (b->buffer_type == 8) {
        if (b->is_unsigned && num->i < 0) {
            rv_fail(f->name, "son `int` ga sig'maydi");
            return false;
        }
        // BOOLEAN bu MySQL'da TINYINT(1).
        *out = f->type == 1 && f->length == 1 && (num->i == 0 || num->i == 1) ? mk_@J_1(num->i) : mk_@J_2(num->i);
        return true;
    }
    if (b->buffer_type == 5) {
        *out = mk_@J_3(num->d);
        return true;
    }
    if (f->type == 16 || f->type == 255 || f->type == 242 || (f->type >= 249 && f->type <= 254 && f->charsetnr == 63)) {
        sql_blob(f->name);
        return false;
    }
    int64_t n = (int64_t)b->length_value;
    RvStr* s = rv_str_new(n);
    if (n) {
        MyBind t = {.buffer = s->data, .buffer_length = (unsigned long)n + 1, .buffer_type = 254};
        my.stmt_fetch_column(st, &t, i, 0);
        s->data[n] = 0;
        s->len = n;
    }
    if (f->type != 245) {
        *out = mk_@J_4(s);
        return true;
    }
    *out = json_parse(s);
    release_str(s);
    return !rv_err[0];
}

static void my_rows(SqlPool* p, void* st, void* meta, @JL** rows) {
    unsigned n = my.num_fields(meta);
    MyField* f = my.fetch_fields(meta);
    MyBind* b = calloc(n, sizeof *b);
    MyNum* nums = calloc(n, sizeof *nums);
    RvStr** names = calloc(n, sizeof *names);
    if (!b || !nums || !names) rv_oom();
    for (unsigned i = 0; i < n; i++) {
        unsigned t = f[i].type;
        bool whole = t == 1 || t == 2 || t == 3 || t == 8 || t == 9 || t == 13;
        names[i] = sql_name(f[i].name);
        b[i].buffer = &nums[i];
        b[i].buffer_type = whole ? 8 : t == 4 || t == 5 ? 5 : 254;
        b[i].buffer_length = b[i].buffer_type == 254 ? 0 : 8;
        // 32: UNSIGNED.
        b[i].is_unsigned = whole && f[i].flags & 32;
        b[i].length = &b[i].length_value;
        b[i].is_null = &b[i].is_null_value;
    }
    bool ok = !my.stmt_bind_result(st, b) && !my.stmt_store_result(st);
    int r = 0;
    // 101: matn qisman o'qildi, qolgani `my_column` da olinadi.
    while (ok && ((r = my.stmt_fetch(st)) == 0 || r == 101)) {
        @JM* m = retain_@JM(&empty_@JM);
        for (unsigned i = 0; ok && i < n; i++) {
            @J v;
            ok = my_column(p, st, &f[i], &b[i], &nums[i], i, &v);
            if (ok) set_@JM(&m, names[i], v);
        }
        push_@JL(rows, mk_@J_6(m));
    }
    for (unsigned i = 0; i < n; i++) release_str(names[i]);
    free(names);
    free(nums);
    free(b);
}

static int64_t my_run(SqlPool* p, SqlConn* c, RvStr* sql, @JL* params, @JL** rows, int64_t* last) {
    if (!params->len && !rows && !memchr(sql->data, '?', (size_t)sql->len)) return my_text(c, sql, last);
    uint64_t hash;
    SqlStmt* s = sql_find(c, sql, &hash);
    if (!s) {
        void* st = my.stmt_init(c->h);
        if (!st) rv_oom();
        if (my.stmt_prepare(st, sql->data, (unsigned long)sql->len)) {
            my_fail(c, my.stmt_errno(st), my.stmt_error(st));
            my.stmt_close(st);
            return 0;
        }
        s = sql_keep(p, c, sql, hash, st, (unsigned)my.stmt_param_count(st));
    }
    if (!sql_count(p, s->params, params)) return 0;
    size_t k = (size_t)params->len;
    MyBind* b = calloc(k + 1, sizeof *b);
    MyNum* nums = calloc(k + 1, sizeof *nums);
    RvStr** texts = calloc(k + 1, sizeof *texts);
    if (!b || !nums || !texts) rv_oom();
    for (size_t i = 0; i < k; i++) {
        @J v = params->data[i];
        b[i].buffer = &nums[i];
        b[i].buffer_type = v.tag == 0 ? 6 : v.tag < 3 ? 8 : v.tag == 3 ? 5 : 254;
        if (v.tag == 1) nums[i].i = v.u.v1.f0;
        if (v.tag == 2) nums[i].i = v.u.v2.f0;
        if (v.tag == 3) nums[i].d = v.u.v3.f0;
        if (v.tag < 4) continue;
        texts[i] = v.tag == 4 ? retain_str(v.u.v4.f0) : json_encode(v);
        b[i].buffer = texts[i]->data;
        b[i].buffer_length = b[i].length_value = (unsigned long)texts[i]->len;
        b[i].length = &b[i].length_value;
    }
    int64_t n = 0;
    void* st = s->h;
    bool changed = false;
    if ((k && my.stmt_bind_param(st, b)) || my.stmt_execute(st)) {
        // 2057: jadval o'zgargan, ustunlar soni boshqa. Gap bajarilib bo'lgan, faqat o'qiydigani takrorlanadi.
        changed = my.stmt_errno(st) == 2057 && (!strncasecmp(sql->data, "select", 6) || !strncasecmp(sql->data, "with", 4));
        if (!changed) my_fail(c, my.stmt_errno(st), my.stmt_error(st));
    } else {
        void* meta = my.stmt_result_metadata(st);
        if (meta && rows) my_rows(p, st, meta, rows);
        else if (!meta) {
            n = (int64_t)my.stmt_affected_rows(st);
            int64_t id = (int64_t)my.stmt_insert_id(st);
            if (id) *last = id;
        }
        if (!rv_err[0] && my.stmt_errno(st)) my_fail(c, my.stmt_errno(st), my.stmt_error(st));
        if (meta) my.free_result(meta);
    }
    my.stmt_free_result(st);
    for (size_t i = 0; i < k; i++)
        if (texts[i]) release_str(texts[i]);
    free(texts);
    free(nums);
    free(b);
    // Xato bo'lgan so'rov qayta tayyorlanadi: jadval o'zgargan bo'lishi mumkin.
    if (changed || rv_err[0]) sql_drop_stmt(p, c, s);
    return changed ? my_run(p, c, sql, params, rows, last) : n;
}

// ---- Ulanishni olish va qaytarish ----

static SqlConn* sql_connect(SqlPool* p) {
    void* h = p->kind == SQL_LITE ? lite_connect(p) : p->kind == SQL_PG ? pg_connect(p) : my_connect(p);
    if (!h) return NULL;
    SqlConn* c = calloc(1, sizeof *c);
    if (!c) rv_oom();
    c->h = h;
    return c;
}
static void sql_disconnect(SqlPool* p, SqlConn* c) {
    // Server bilan gaplashmay yopiladi: so'rovlarni u ulanish bilan birga unutadi.
    if (p->kind == SQL_PG) c->dead = true;
    for (int i = 0; i < SQL_STMTS / 4; i++)
        while (c->stmts[i]) sql_drop_stmt(p, c, c->stmts[i]);
    if (p->kind == SQL_LITE) {
        // Oxirgi ulanish `-wal` ni bazaga ko'chiradi, bu ham yozish.
        char keep[sizeof rv_err];
        memcpy(keep, rv_err, sizeof keep);
        int code = sql_codev;
        sql_write_lock(p, c);
        memcpy(rv_err, keep, sizeof keep);
        sql_codev = code;
        sq.close_v2(c->h);
    } else if (p->kind == SQL_PG) {
        pg.finish(c->h);
    } else {
        my.close(c->h);
    }
    sql_write_unlock(p, c);
    free(c);
}
// Bitta joy bo'shadi. Yopilgan pulning oxirgi ulanishi yozish navbatini ham qo'yib yuboradi.
static void sql_less(SqlPool* p) {
    pthread_mutex_lock(&p->mu);
    p->total--;
    p->turns++;
    if (p->waiting) pthread_cond_signal(&p->cv);
    SqlWriter* w = NULL;
    if (!p->open && !p->total) w = p->writer, p->writer = NULL;
    pthread_mutex_unlock(&p->mu);
    if (!w) return;
    pthread_mutex_lock(&sql_mu);
    w->refs--;
    pthread_mutex_unlock(&sql_mu);
}
// Bo'sh turgan ulanishda o'qiladigan narsa bo'lsa, server uni yopgan.
static bool sql_stale(SqlPool* p, SqlConn* c) {
    if (p->kind == SQL_LITE) return false;
    struct pollfd f = {.fd = p->kind == SQL_PG ? pg.socket(c->h) : my.get_socket(c->h), .events = POLLIN};
    if (poll(&f, 1, 0) == 0) return false;
    // PostgreSQL xabarnoma ham yuboradi.
    return p->kind != SQL_PG || !pg.consumeInput(c->h) || pg.status(c->h) != 0;
}
static bool sql_in_tx(SqlPool* p, SqlConn* c) {
    if (c->dead) return false;
    if (p->kind == SQL_LITE) return !sq.get_autocommit(c->h);
    if (p->kind == SQL_PG) return pg.transactionStatus(c->h) != 0;
    return my_status(c) & 1;
}

// `*out` ga pul yoziladi. `sql_give` bilan qaytariladi.
static SqlConn* sql_take(int64_t id, SqlPool** out) {
    SqlPool* p = *out = sql_pool(id);
    SqlMine* m = sql_own(id);
    if (m->id == id && m->tx) {
        rv_guard.hold++;
        return m->tx;
    }
    if (!p) {
        rv_fail("sql", "baza yopilgan");
        return NULL;
    }
    SqlConn* c = NULL;
    rv_guard.hold++;
    pthread_mutex_lock(&p->mu);
    for (;;) {
        if (!p->open || p->gen != id >> 20) {
            rv_fail("sql", "baza yopilgan");
            break;
        }
        if ((c = p->idle)) {
            p->idle = c->next;
            if (!sql_stale(p, c)) break;
            pthread_mutex_unlock(&p->mu);
            sql_disconnect(p, c);
            sql_less(p);
            pthread_mutex_lock(&p->mu);
            c = NULL;
            continue;
        }
        if (p->total < p->max) {
            p->total++;
            pthread_mutex_unlock(&p->mu);
            c = sql_connect(p);
            if (!c) sql_less(p);
            pthread_mutex_lock(&p->mu);
            break;
        }
        if (!sql_wait(&p->cv, &p->mu, &p->turns, &p->waiting)) {
            sql_codev = SQL_RETRY;
            sql_fail(p, "hamma ulanish band, 5 soniya kutildi");
            break;
        }
    }
    pthread_mutex_unlock(&p->mu);
    if (!c) rv_guard.hold--;
    // Raqam yangi bazaniki bo'lsa, eskisining hisobi unutiladi.
    else if (m->id != id) *m = (SqlMine){.id = id};
    return c;
}
static void sql_give(SqlPool* p, SqlConn* c, SqlMine* m) {
    bool open = sql_in_tx(p, c);
    if (open != !!m->tx) {
        sql_nopen += open ? 1 : -1;
        rv_ntx += open ? 1 : -1;
    }
    m->tx = open ? c : NULL;
    if (!open) {
        m->depth = m->floor = 0;
        sql_write_unlock(p, c);
        pthread_mutex_lock(&p->mu);
        bool drop = c->dead || !p->open;
        if (!drop) {
            c->next = p->idle;
            p->idle = c;
            p->turns++;
            if (p->waiting) pthread_cond_signal(&p->cv);
        }
        pthread_mutex_unlock(&p->mu);
        if (drop) {
            sql_disconnect(p, c);
            sql_less(p);
        }
    }
    rv_guard.hold--;
}

static const char* const sql_begins[] = {"begin immediate", "begin", "start transaction"};

// Natijasiz xizmat gapi.
static bool sql_do(SqlPool* p, SqlConn* c, const char* q) {
    if (p->kind == SQL_LITE) {
        if (!strcmp(q, sql_begins[SQL_LITE]) && !sql_write_lock(p, c)) return false;
        if (sq_do(c->h, q, NULL)) return true;
        lite_fail(c->h);
        return false;
    }
    if (p->kind == SQL_PG) {
        void* r = pg.exec(c->h, q);
        bool ok = pg_ok(c, r);
        // Xatodan keyingi `commit` ni server `rollback` ga aylantiradi.
        if (ok && !strcmp(q, "commit") && strcmp(pg.cmdStatus(r), "COMMIT")) {
            sql_fail(p, "tranzaksiya ichida xato bo'lgan, u bekor qilindi");
            ok = false;
        }
        pg.clear(r);
        return ok;
    }
    if (!my.real_query(c->h, q, (unsigned long)strlen(q))) return true;
    my_fail(c, my.errnum(c->h), my.error(c->h));
    return false;
}

// Savepoint nomi qavatiga bog'liq: MySQL bir xil nomdagi eskisini o'chirib yuboradi.
static bool sql_savepoint(SqlPool* p, SqlConn* c, const char* what, int depth) {
    char q[64];
    snprintf(q, sizeof q, "%s raven_%d", what, depth);
    return sql_do(p, c, q);
}
static bool sql_undo(SqlPool* p, SqlConn* c, int depth) {
    return sql_savepoint(p, c, "rollback to savepoint", depth) && sql_savepoint(p, c, "release savepoint", depth);
}

// Shu oqim yopmay qoldirgan tranzaksiyalarni bekor qiladi va sonini qaytaradi.
static int sql_abandon(bool mark) {
    int n = 0;
    for (int64_t i = 0; sql_nopen && i < sql_nmine; i++) {
        SqlMine* m = &sql_mine[i];
        if (!m->tx) continue;
        if (mark) {
            m->floor = m->depth;
            continue;
        }
        if (m->floor && m->depth == m->floor) {
            m->floor = 0;
            continue;
        }
        SqlPool* p = sql_pool(m->id);
        SqlConn* c = m->tx;
        rv_guard.hold++;
        bool ok = true;
        if (!m->floor) ok = sql_do(p, c, "rollback");
        for (; m->floor && ok && m->depth > m->floor; m->depth--) {
            ok = sql_undo(p, c, m->depth);
        }
        m->floor = 0;
        if (!ok) c->dead = true;
        rv_err[0] = 0;
        sql_codev = 0;
        sql_give(p, c, m);
        n++;
    }
    return n;
}

// Login yoki paroldagi `@ / ? %` kodlanmasa, manzil noto'g'ri bo'linadi va parolning bir qismi
// kutubxonaning xato matnida (host yoki port nomi bo'lib) chiqib qoladi.
static bool sql_url_ok(const char* u) {
    u = strstr(u, "://") + 3;
    const char *at = strchr(u, '@'), *end = u + strcspn(u, "/?");
    if (at && (at > end || strchr(at + 1, '@'))) return false;
    for (; (u = strchr(u, '%')); u++)
        if (!isxdigit((uint8_t)u[1]) || !isxdigit((uint8_t)u[2]) || !memcmp(u + 1, "00", 2)) return false;
    return true;
}

static int64_t sql_open(RvStr* url, int64_t size) {
    pthread_once(&sql_once, sql_start);
    const char* u = url->data;
    int kind = !strncmp(u, "sqlite:", 7) ? SQL_LITE : !strncmp(u, "postgres://", 11) || !strncmp(u, "postgresql://", 13) ? SQL_PG : !strncmp(u, "mysql://", 8) ? SQL_MY : -1;
    const char* why = NULL;
    if (kind < 0) why = "manzil `sqlite:`, `postgres://` yoki `mysql://` bilan boshlanadi";
    else if (strlen(u) != (size_t)url->len) why = "manzilda nol bayt bor";
    else if (kind != SQL_LITE && !sql_url_ok(u)) why = "manzil noto'g'ri: login, parol va sozlamadagi `@ / ? %` belgilarini %XX ko'rinishida yozing";
    else if (size < 0 || size > 10000) why = "pul hajmi 0 dan 10000 gacha";
    else if (kind == SQL_LITE) pthread_once(&sq_once, sq_load), why = sq_why[0] ? sq_why : NULL;
    else if (kind == SQL_PG) pthread_once(&pg_once, pg_load), why = pg_why[0] ? pg_why : NULL;
    else pthread_once(&my_once, my_load), why = my_why[0] ? my_why : NULL;
    if (kind == SQL_LITE) {
        u += 7;
        if (!strncmp(u, "//", 2)) u += 2;
        if (!*u && !why) why = "fayl nomi yo'q";
    }
    if (why) {
        rv_fail("sql", why);
        return 0;
    }
    if (!size) {
        long cpus = sysconf(_SC_NPROCESSORS_ONLN);
        size = cpus < 2 ? 4 : cpus > 16 ? 32 : 2 * cpus;
    }
    SqlPool probe = {.kind = kind, .url = (char*)u};
    bool memory = kind == SQL_LITE && !strcmp(u, ":memory:");
    rv_guard.hold++;
    SqlConn* c = sql_connect(&probe);
    struct stat st;
    bool file = c && kind == SQL_LITE && !memory && stat(u, &st) == 0;
    SqlWriter* w = NULL;
    pthread_mutex_lock(&sql_mu);
    if (file) {
        w = sql_writers;
        while (w && (!w->refs || w->dev != st.st_dev || w->ino != st.st_ino)) w = w->next;
        // Bo'shagan navbat boshqa faylga beriladi.
        if (!w)
            for (w = sql_writers; w && w->refs;) w = w->next;
        if (!w) {
            w = calloc(1, sizeof *w);
            if (!w) rv_oom();
            pthread_mutex_init(&w->mu, NULL);
            sql_cond(&w->cv);
            w->next = sql_writers;
            sql_writers = w;
        }
        w->dev = st.st_dev;
        w->ino = st.st_ino;
        w->refs++;
    }
    int64_t id = 0, i = 0;
    if (c) {
        for (; i < sql_npools; i++) {
            SqlPool* q = sql_pools[i];
            pthread_mutex_lock(&q->mu);
            bool spare = !q->open && !q->total;
            pthread_mutex_unlock(&q->mu);
            if (spare) break;
        }
        if (i == sql_npools) {
            sql_pools = rv_realloc(sql_pools, (size_t)(sql_npools + 1) * sizeof *sql_pools);
            SqlPool* p = calloc(1, sizeof *p);
            if (!p) rv_oom();
            pthread_mutex_init(&p->mu, NULL);
            sql_cond(&p->cv);
            sql_pools[sql_npools++] = p;
        }
        SqlPool* p = sql_pools[i];
        pthread_mutex_lock(&p->mu);
        free(p->url);
        p->url = strdup(u);
        if (!p->url) rv_oom();
        p->kind = kind;
        p->max = memory ? 1 : (int)size;
        p->total = 1;
        p->idle = c;
        p->writer = w;
        p->open = true;
        id = ++p->gen << 20 | i;
        pthread_mutex_unlock(&p->mu);
    }
    pthread_mutex_unlock(&sql_mu);
    // Jurnal turi faylda saqlanadi: uni bir marta, yozish navbatida almashtirish yetadi.
    SqlPool* p;
    if (file && (c = sql_take(id, &p))) {
        if (sql_write_lock(p, c)) sq_do(c->h, "pragma journal_mode=wal", "wal");
        rv_err[0] = 0;
        sql_give(p, c, sql_own(id));
    }
    rv_guard.hold--;
    return id;
}

static RvStr* sql_kind(int64_t id) {
    SqlPool* p = sql_pool(id);
    return p ? sql_name(sql_names[p->kind]) : RV_EMPTY;
}

static void sql_shut(SqlPool* p, int64_t id) {
    rv_guard.hold++;
    pthread_mutex_lock(&p->mu);
    SqlConn* c = NULL;
    if (p->open && p->gen == id >> 20) {
        p->open = false;
        c = p->idle;
        p->idle = NULL;
        pthread_cond_broadcast(&p->cv);
    }
    pthread_mutex_unlock(&p->mu);
    for (SqlConn* next; c; c = next) {
        next = c->next;
        sql_disconnect(p, c);
        sql_less(p);
    }
    rv_guard.hold--;
}
static void sql_close(int64_t id) {
    SqlPool* p = sql_pool(id);
    if (!p) return;
    SqlMine* m = sql_own(id);
    if (m->id == id && m->tx) {
        rv_guard.hold++;
        if (!sql_do(p, m->tx, "rollback")) m->tx->dead = true;
        sql_give(p, m->tx, m);
    }
    sql_shut(p, id);
    rv_err[0] = 0;
    sql_codev = 0;
}
// Dastur tugaganda bo'sh ulanishlar yopiladi, shunda bazaning yonida `-wal` fayl qolmaydi.
static void sql_exit(void) {
    for (int64_t i = 0; i < sql_nmine; i++) sql_mine[i].floor = 0;
    sql_abandon(false);
    for (int64_t i = 0;; i++) {
        SqlPool* p = sql_pool(i);
        if (!p) return;
        pthread_mutex_lock(&p->mu);
        int64_t id = p->gen << 20 | i;
        pthread_mutex_unlock(&p->mu);
        sql_shut(p, id);
    }
}

static int64_t sql_run(int64_t id, RvStr* sql, @JL* params, @JL** rows) {
    SqlPool* p;
    if (sql->len > INT32_MAX || memchr(sql->data, 0, (size_t)sql->len)) {
        rv_fail("sql", sql->len > INT32_MAX ? "so'rov juda uzun" : "so'rovda nol bayt bor");
        return 0;
    }
    // Bo'sh ulanishni kutish ham hisobga kiradi.
    int64_t from = sql_clock();
    SqlConn* c = sql_take(id, &p);
    if (!c) {
        sql_note(sql, from);
        return 0;
    }
    SqlMine* m = sql_own(id);
    int64_t n = p->kind == SQL_LITE ? lite_exec(p, c, sql, params, rows, &m->last)
                : p->kind == SQL_PG ? pg_run(p, c, sql, params, rows, &m->last)
                                    : my_run(p, c, sql, params, rows, &m->last);
    sql_note(sql, from);
    sql_give(p, c, m);
    return n;
}
static int64_t sql_exec(int64_t id, RvStr* sql, @JL* params) { return sql_run(id, sql, params, NULL); }
static @JL* sql_query(int64_t id, RvStr* sql, @JL* params) {
    @JL* rows = new_@JL(0);
    sql_run(id, sql, params, &rows);
    return rows;
}

static int64_t sql_last_id(int64_t id) {
    int64_t i = id & ((1 << 20) - 1);
    return i < sql_nmine && sql_mine[i].id == id ? sql_mine[i].last : 0;
}

// `tx`: ichma-ich chaqirilsa, ichkisi `savepoint` bo'ladi. Qiymati: ichki ekani.
static bool sql_in_tx_now(int64_t id) { return sql_own(id)->id == id && sql_own(id)->tx != NULL; }
static bool sql_begin(int64_t id) {
    SqlPool* p;
    SqlConn* c = sql_take(id, &p);
    if (!c) return false;
    SqlMine* m = sql_own(id);
    bool inner = m->tx != NULL;
    if (inner ? sql_savepoint(p, c, "savepoint", m->depth + 1) : sql_do(p, c, sql_begins[p->kind])) m->depth++;
    sql_give(p, c, m);
    return inner;
}
static void sql_end(int64_t id, bool inner, bool keep) {
    SqlMine* m = sql_own(id);
    if (m->id != id || !m->tx) {
        // MySQL'da `create table` kabi gaplar tranzaksiyani o'zi saqlab yopadi, to'qnashuv esa uni bekor qiladi.
        if (keep) rv_fail("sql", "tranzaksiya muddatidan oldin yopilib qolgan");
        return;
    }
    SqlPool* p = sql_pool(id);
    SqlConn* c = m->tx;
    rv_guard.hold++;
    if (keep) {
        int64_t from = sql_clock();
        if (!(inner ? sql_savepoint(p, c, "release savepoint", m->depth) : sql_do(p, c, "commit"))) keep = false;
        if (!inner) {
            RvStr* t = rv_str_of("commit", 6);
            sql_note(t, from);
            release_str(t);
        }
    }
    if (!keep && sql_in_tx(p, c)) {
        // Asosiy xato saqlanadi.
        char first[sizeof rv_err];
        memcpy(first, rv_err, sizeof first);
        int code = sql_codev;
        bool ok = inner ? sql_undo(p, c, m->depth) : sql_do(p, c, "rollback");
        if (!ok) c->dead = true;
        memcpy(rv_err, first, sizeof first);
        sql_codev = code;
    }
    m->depth--;
    sql_give(p, c, m);
}
static void sql_rows(bool on) { json_row = on; }

// ---- Xabarnoma ----
// PostgreSQL `listen`: puldan tashqari alohida ulanish, chunki u band turadi.

typedef struct {
    char* relname;
    int be_pid;
    char* extra;
} PgNote;
static void** sql_ears;
static int64_t sql_nears;

static int64_t sql_listen(int64_t id, RvStr* name) {
    SqlPool* p = sql_pool(id);
    SqlPool own = {.kind = SQL_PG};
    if (p) {
        rv_guard.hold++;
        pthread_mutex_lock(&p->mu);
        own.kind = p->kind;
        if (p->open && p->gen == id >> 20) own.url = strdup(p->url);
        pthread_mutex_unlock(&p->mu);
        rv_guard.hold--;
    }
    bool ok = name->len > 0 && name->len < 64;
    for (int64_t i = 0; i < name->len; i++) ok &= name->data[i] == '_' || (isascii(name->data[i]) && isalnum((uint8_t)name->data[i]));
    const char* why = !own.url ? "baza yopilgan" : own.kind != SQL_PG ? "`listen` faqat PostgreSQL'da bor" : !ok ? "kanal nomi harf, son va `_` dan, 63 belgigacha" : NULL;
    if (why) {
        rv_fail("sql", why);
        free(own.url);
        return 0;
    }
    void* h = pg_connect(&own);
    free(own.url);
    if (!h) return 0;
    char q[80];
    snprintf(q, sizeof q, "listen \"%s\"", name->data);
    void* r = pg.exec(h, q);
    ok = r && pg.resultStatus(r) == 1;
    if (!ok) rv_fail("postgres", "kanalga ulanib bo'lmadi");
    if (r) pg.clear(r);
    if (!ok) {
        pg.finish(h);
        return 0;
    }
    rv_guard.hold++;
    pthread_mutex_lock(&sql_mu);
    int64_t i = 0;
    while (i < sql_nears && sql_ears[i]) i++;
    if (i == sql_nears) sql_ears = rv_realloc(sql_ears, (size_t)++sql_nears * sizeof *sql_ears);
    sql_ears[i] = h;
    pthread_mutex_unlock(&sql_mu);
    rv_guard.hold--;
    return i + 1;
}
// Yopilsa, ulanish ro'yxatdan olinadi.
static void* sql_ear(int64_t id, bool take) {
    pthread_mutex_lock(&sql_mu);
    void* h = id > 0 && id <= sql_nears ? sql_ears[id - 1] : NULL;
    if (h && take) sql_ears[id - 1] = NULL;
    pthread_mutex_unlock(&sql_mu);
    return h;
}
static void sql_unlisten(int64_t id) {
    void* h = sql_ear(id, true);
    if (h) pg.finish(h);
}
static _Thread_local RvStr* sql_ear_text;
// Xabar kelsa `true`, matni `sql_heard` da. Vaqt tugasa yoki dasturga signal kelsa `false`.
static bool sql_hear(int64_t id, double seconds) {
    void* h = sql_ear(id, false);
    if (!h) {
        rv_fail("sql", "tinglovchi yopilgan");
        return false;
    }
    struct timespec a, b;
    clock_gettime(CLOCK_MONOTONIC, &a);
    double ms = seconds > 0 ? (seconds < 86400 ? seconds : 86400) * 1000 : 0;
    for (;;) {
        bool live = pg.consumeInput(h) && pg.status(h) == 0;
        PgNote* n = pg.notifies(h);
        if (n) {
            sql_ear_text = rv_from_bytes(n->extra, (int64_t)strlen(n->extra));
            pg.freemem(n);
            return true;
        }
        if (!live) {
            rv_fail("postgres", "tinglovchi ulanishi uzildi");
            return false;
        }
        clock_gettime(CLOCK_MONOTONIC, &b);
        double left = ms - ((double)(b.tv_sec - a.tv_sec) * 1e3 + (double)(b.tv_nsec - a.tv_nsec) / 1e6);
        if (left <= 0) return false;
        struct pollfd f = {.fd = pg.socket(h), .events = POLLIN};
        if (poll(&f, 1, (int)left + 1) < 0) return false;
    }
}
static RvStr* sql_heard(void) {
    RvStr* s = sql_ear_text;
    sql_ear_text = NULL;
    return s ? s : RV_EMPTY;
}
