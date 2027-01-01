// `web` moduli: yo'llar jadvali, so'rovni tekshirish va javobni yuborish.
// Har ishchi oqimda bittadan joriy so'rov bor (`web_cur`), Raven kodi uni raqami orqali taniydi.

#include <sched.h>
#include <stdarg.h>
#include <signal.h>
#include <sys/random.h>
#include <sys/resource.h>

#define web_error rv_error
#define web_guard() rv_enter()
#define web_unguard() rv_leave()

#define WEB_SEGS 256
#define WEB_PARTS 1000
// To'xtash so'ralganda boshlangan so'rovlarga beriladigan vaqt (ms).
#define WEB_GRACE 10000

// ---- Yo'llar ----

// Bo'lak turi: aniq so'z, `:nom` yoki `*nom`. Aniqrog'i oldin turadi.
enum { WEB_WORD, WEB_PARAM, WEB_REST };
typedef struct {
    int kind, len;
    char* p;
} WebSeg;
typedef struct {
    WebSeg* segs;
    int n;
} WebPath;

// Bitta yo'lning hisobi. Yadrolar bitta katakni talashmasin: har oqim o'z bo'lagiga yozadi.
#define WEB_SHARDS 16
static const double web_le[] = {0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10};
#define WEB_LE ((int)(sizeof web_le / sizeof *web_le))
typedef struct {
    _Alignas(64) uint64_t code[5], le[sizeof web_le / sizeof *web_le + 1], ns;
} WebStat;

enum { WEB_CALL, WEB_STATIC, WEB_NONE, WEB_METHOD, WEB_OPTIONS, WEB_SOCKET };
typedef struct {
    WebPath path;
    char method[24];
    int kind;
    int64_t at;
    // Yo'lning yozilgan ko'rinishi: metrikada shu chiqadi.
    char* text;
    WebStat* stat;
} WebRoute;

// Yo'llar daraxtining tuguni: shu yerda tugaydigan yo'llar va keyingi bo'laklar.
typedef struct WebNode {
    WebRoute** at;
    int nat;
    // `words` uzunligi va baytlari bo'yicha tartiblangan.
    struct WebWord {
        int len;
        char* p;
        struct WebNode* to;
    } * words;
    int nwords;
    struct WebNode *param, *rest;
} WebNode;

typedef struct {
    WebNode root;
    // Hamma yo'l, qo'shilgan tartibda.
    WebRoute** routes;
    int nroutes;
    // Statik papkalar deskriptorlari.
    int* dirs;
    int ndirs;
    char **cors, **proxies;
    int ncors, nproxies;
    bool cors_any, log, log_json, metrics, dev, gzip;
    // `Content-Security-Policy` qiymati, yo'q bo'lsa NULL. `hsts`: soniya.
    char* csp;
    int64_t hsts;
    WebStat* lost;
    int64_t srv;
    HtSrv* ht;
    int workers, sockets;
    bool stopping;
} WebApp;

static WebApp** web_apps;
static int64_t web_napps;
static pthread_mutex_t web_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t web_cv = PTHREAD_COND_INITIALIZER;

static void web_lock(void) {
    rv_guard.hold++;
    pthread_mutex_lock(&web_mu);
}
static void web_unlock(void) {
    pthread_mutex_unlock(&web_mu);
    rv_guard.hold--;
}

static bool web_dev(void) {
    const char* w = getenv("RAVEN_WATCH");
    return w && *w;
}

static int64_t web_new(void) {
    WebApp* a = rv_alloc(sizeof *a);
    *a = (WebApp){.dev = web_dev(), .srv = 0};
    web_lock();
    web_apps = rv_realloc(web_apps, (size_t)(web_napps + 1) * sizeof *web_apps);
    web_apps[web_napps] = a;
    int64_t id = web_napps++;
    web_unlock();
    return id;
}
static WebApp* web_app_of(int64_t id) {
    web_lock();
    WebApp* a = web_apps[id];
    web_unlock();
    return a;
}

static bool web_name(const char* p, size_t n) {
    for (size_t i = 0; i < n; i++) {
        char c = p[i];
        if (!(c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (i && c >= '0' && c <= '9'))) return false;
    }
    return n > 0;
}

static void web_free_path(WebPath* w) {
    for (int i = 0; i < w->n; i++) free(w->segs[i].p);
    free(w->segs);
}

// `/notes/:id` ko'rinishidagi yo'lni bo'laklaydi. Xato bo'lsa, sababini qaytaradi.
static const char* web_split(RvStr* s, WebPath* out) {
    *out = (WebPath){0};
    const char *p = s->data, *end = p + s->len;
    const char* why = NULL;
    if (s->len == 0 || *p != '/') return "yo'l `/` bilan boshlanishi kerak";
    p++;
    while (p < end && !why) {
        const char* q = memchr(p, '/', (size_t)(end - p));
        if (!q) q = end;
        size_t n = (size_t)(q - p);
        int kind = *p == ':' ? WEB_PARAM : *p == '*' ? WEB_REST : WEB_WORD;
        if (kind != WEB_WORD) p++, n--;
        if (kind != WEB_WORD && !web_name(p, n)) why = "`:` va `*` dan keyin nom bo'lishi kerak";
        else if (n == 0) why = "ketma-ket ikkita `/`";
        else if (kind == WEB_WORD && (memchr(p, '%', n) || memchr(p, '?', n) || memchr(p, '#', n))) why = "`%`, `?` va `#` yozilmaydi";
        else if (kind == WEB_REST && q < end) why = "`*nom` faqat oxirida turadi";
        else if (out->n == WEB_SEGS) why = "bo'laklari juda ko'p";
        for (int i = 0; !why && kind != WEB_WORD && i < out->n; i++) {
            WebSeg* o = &out->segs[i];
            if (o->kind != WEB_WORD && (size_t)o->len == n && !memcmp(o->p, p, n)) why = "bitta nom ikki marta ishlatilgan";
        }
        if (why) break;
        out->segs = rv_realloc(out->segs, (size_t)(out->n + 1) * sizeof(WebSeg));
        char* t = rv_alloc(n + 1);
        memcpy(t, p, n);
        t[n] = 0;
        out->segs[out->n++] = (WebSeg){kind, (int)n, t};
        p = q < end ? q + 1 : end;
    }
    if (why) web_free_path(out);
    return why;
}

static bool web_running(WebApp* a) {
    // Ishchilar ro'yxatlarni qulfsiz o'qiydi.
    if (a->ht) rv_fail("", "ilova allaqachon ishga tushgan");
    return a->ht;
}

static bool web_bad_route(const char* method, RvStr* path, const char* why) {
    char b[200];
    snprintf(b, sizeof b, "%s %.150s", method, path->data);
    rv_fail(b, why);
    return false;
}

// So'zning `words` dagi o'rni yoki qo'yiladigan joyi.
static int web_word_at(const WebNode* n, const char* p, int len, bool* found) {
    int a = 0, b = n->nwords;
    while (a < b) {
        int m = (a + b) / 2;
        const struct WebWord* w = &n->words[m];
        int c = w->len != len ? w->len - len : memcmp(w->p, p, (size_t)len);
        if (c == 0) {
            *found = true;
            return m;
        }
        if (c < 0) a = m + 1;
        else b = m;
    }
    *found = false;
    return a;
}
static WebNode* web_node(void) {
    WebNode* n = rv_alloc(sizeof *n);
    *n = (WebNode){0};
    return n;
}
static WebNode* web_step_to(WebNode* n, const WebSeg* s) {
    if (s->kind != WEB_WORD) {
        WebNode** to = s->kind == WEB_PARAM ? &n->param : &n->rest;
        if (!*to) *to = web_node();
        return *to;
    }
    bool found;
    int i = web_word_at(n, s->p, s->len, &found);
    if (found) return n->words[i].to;
    n->words = rv_realloc(n->words, (size_t)(n->nwords + 1) * sizeof *n->words);
    memmove(n->words + i + 1, n->words + i, (size_t)(n->nwords - i) * sizeof *n->words);
    n->nwords++;
    char* t = strdup(s->p);
    if (!t) rv_oom();
    n->words[i] = (struct WebWord){s->len, t, web_node()};
    return n->words[i].to;
}

static bool web_route(int64_t id, RvStr* method, RvStr* path, int64_t kind, int64_t at) {
    WebApp* a = web_app_of(id);
    if (web_running(a)) return false;
    WebRoute r = {.kind = (int)kind, .at = at};
    snprintf(r.method, sizeof r.method, "%.23s", method->data);
    const char* why = web_split(path, &r.path);
    if (why) return web_bad_route(r.method, path, why);
    WebNode* n = &a->root;
    for (int i = 0; i < r.path.n; i++) n = web_step_to(n, &r.path.segs[i]);
    for (int i = 0; i < n->nat; i++) {
        if (strcmp(n->at[i]->method, r.method)) continue;
        web_free_path(&r.path);
        return web_bad_route(r.method, path, "bu yo'l avval qo'shilgan");
    }
    r.text = strdup(path->data);
    if (!r.text) rv_oom();
    WebRoute* own = rv_alloc(sizeof r);
    *own = r;
    n->at = rv_realloc(n->at, (size_t)(n->nat + 1) * sizeof *n->at);
    n->at[n->nat++] = own;
    a->routes = rv_realloc(a->routes, (size_t)(a->nroutes + 1) * sizeof *a->routes);
    a->routes[a->nroutes++] = own;
    return true;
}

// Start'dan keyin ham, portsiz so'rovda ham bir xil sozlamalar.
static bool web_options(int64_t id, bool log_json, bool metrics, bool gzip, RvStr* csp, int64_t hsts) {
    WebApp* a = web_app_of(id);
    for (int64_t i = 0; i < csp->len; i++) {
        uint8_t c = (uint8_t)csp->data[i];
        if (c >= 32 && c < 127) continue;
        rv_fail("csp", "qoidada faqat oddiy belgilar va bo'sh joy bo'ladi, yangi qatorsiz");
        return false;
    }
    web_lock();
    if (!a->ht) {
        a->log_json = log_json;
        a->metrics = metrics;
        a->gzip = gzip;
        a->hsts = hsts;
        if (strcmp(a->csp ? a->csp : "", csp->data)) {
            free(a->csp);
            a->csp = csp->len ? strdup(csp->data) : NULL;
        }
    }
    web_unlock();
    return true;
}

static RvStr* web_asset_find(RvStr* path, const char** why);
static int64_t web_dir(int64_t id, RvStr* path) {
    WebApp* a = web_app_of(id);
    if (web_running(a)) return -1;
    int fd = strlen(path->data) == (size_t)path->len ? open(path->data, O_PATH | O_DIRECTORY | O_CLOEXEC) : (errno = ENOENT, -1);
    if (fd < 0) {
        rv_fail(path->data, strerror(errno));
        return -1;
    }
    a->dirs = rv_realloc(a->dirs, (size_t)(a->ndirs + 1) * sizeof(int));
    a->dirs[a->ndirs] = fd;
    __atomic_store_n(&tp_asset, web_asset_find, __ATOMIC_RELAXED);
    return a->ndirs++;
}

static void web_add(char*** list, int* n, const char* p, size_t len) {
    *list = rv_realloc(*list, (size_t)(*n + 1) * sizeof(char*));
    char* t = rv_alloc(len + 1);
    memcpy(t, p, len);
    t[len] = 0;
    (*list)[(*n)++] = t;
}

// `host[:port]` qismi `https://sayt.uz` dan: Origin shu shaklda keladi.
static bool web_origin_ok(const char* s) {
    const char* p = strstr(s, "://");
    return p && p != s && p[3] && !strpbrk(p + 3, "/?#@ *");
}
static bool web_allow_origin(int64_t id, RvStr* s) {
    WebApp* a = web_app_of(id);
    if (web_running(a)) return false;
    if (s->len == 1 && s->data[0] == '*') a->cors_any = true;
    else if (web_origin_ok(s->data)) web_add(&a->cors, &a->ncors, s->data, (size_t)s->len);
    else {
        rv_fail(s->data, "cors ro'yxatida sayt `https://sayt.uz` ko'rinishida yoziladi");
        return false;
    }
    return true;
}

static bool web_trust(int64_t id, RvStr* s) {
    WebApp* a = web_app_of(id);
    if (web_running(a)) return false;
    bool valid;
    ht_net(s->data, NULL, &valid);
    if (!valid) {
        rv_fail(s->data, "proxies ro'yxatida IP yoki `10.0.0.0/8` ko'rinishidagi tarmoq yoziladi");
        return false;
    }
    web_add(&a->proxies, &a->nproxies, s->data, (size_t)s->len);
    return true;
}
static bool web_trusted(WebApp* a, const char* ip) {
    HtIp v;
    bool valid;
    if (!ht_addr(ip, &v)) return false;
    for (int i = 0; i < a->nproxies; i++) {
        if (ht_net(a->proxies[i], &v, &valid)) return true;
    }
    return false;
}

// ---- Ishga tushirish va to'xtatish ----

static int web_wake_fd = -1;
// Signallarni tutib turgan ilova.
static WebApp* web_main_app;
static void web_on_signal(int sig) {
    int e = errno;
    // Ikkinchi signal kutmaydi.
    if (ht_signal) _exit(128 + sig);
    ht_signal = 1;
    uint64_t one = 1;
    if (web_wake_fd >= 0 && write(web_wake_fd, &one, sizeof one) < 0) {}
    errno = e;
}

static bool web_start(int64_t id, RvStr* host, int64_t port, int64_t workers, int64_t max_body, int64_t max_upload, bool log) {
    WebApp* a = web_app_of(id);
    if (web_running(a)) return false;
    // Har WebSocket ikkita deskriptor oladi, odatdagi chegara esa 1024.
    struct rlimit lim;
    if (getrlimit(RLIMIT_NOFILE, &lim) == 0 && lim.rlim_cur < 65536 && lim.rlim_cur < lim.rlim_max) {
        lim.rlim_cur = lim.rlim_max < 65536 ? lim.rlim_max : 65536;
        setrlimit(RLIMIT_NOFILE, &lim);
    }
    int64_t srv = http_listen(host, port);
    if (rv_err[0]) return false;
    a->srv = srv;
    a->log = log;
    web_lock();
    a->ht = ht_srv(srv);
    a->ht->max_body = max_body;
    a->ht->max_file = max_upload > 0 ? max_upload : max_body;
    a->workers = (int)workers;
    web_unlock();
    return true;
}
static int64_t web_port(int64_t id) {
    WebApp* a = web_app_of(id);
    return a->ht ? http_port(a->srv) : 0;
}
static void web_signals(int64_t id) {
    WebApp* a = web_app_of(id);
    ht_signal_ms = a->dev ? 1000 : WEB_GRACE;
    // Nusxa: server yopilganda `ev` raqami boshqa faylga o'tishi mumkin.
    if (web_wake_fd >= 0) close(web_wake_fd);
    web_wake_fd = fcntl(a->ht->ev, F_DUPFD_CLOEXEC, 0);
    web_main_app = a;
    struct sigaction sa = {.sa_handler = web_on_signal, .sa_flags = SA_RESTART};
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGINT, &sa, NULL);
}
static void web_free_buffers(void);
static void web_worker_end(int64_t id) {
    WebApp* a = web_app_of(id);
    web_free_buffers();
    web_lock();
    a->workers--;
    pthread_cond_broadcast(&web_cv);
    web_unlock();
}
static void web_stop(int64_t id) {
    WebApp* a = web_app_of(id);
    if (!a->ht) return;
    web_lock();
    a->stopping = true;
    web_unlock();
    ht_lock(a->ht);
    ht_stop(a->ht, ht_signal ? ht_signal_ms : WEB_GRACE);
    // Tarmoqni hech kim kuzatmayotgan bo'lsa ham kutayotganlar uyg'onadi.
    pthread_cond_broadcast(&a->ht->cv);
    ht_unlock(a->ht);
}

// ---- Siqish (zlib) ----

// Kichik javob siqilsa, foydasi sarlavhasiga yetmaydi, katta fayl esa ishchini uzoq band qiladi.
#define GZ_MIN 1024
#define GZ_MAX (8 << 20)
#define GZ_CACHE (64 << 20)
#define GZ_SLOTS 256

// `z_stream`: zlib.h kerak bo'lmasligi uchun. Tuzilishi 1.x da o'zgarmaydi, zlib uni hajmi bilan tekshiradi.
typedef struct {
    const uint8_t* in;
    unsigned nin;
    unsigned long allin;
    uint8_t* out;
    unsigned nout;
    unsigned long allout;
    const char* msg;
    void *state, *alloc, *release, *opaque;
    int type;
    unsigned long adler, reserved;
} GzStream;
static struct {
    int (*init)(GzStream*, int, int, int, int, int, const char*, int);
    int (*reset)(GzStream*);
    int (*run)(GzStream*, int);
    int (*end)(GzStream*);
} gz;
static pthread_once_t gz_once = PTHREAD_ONCE_INIT;
static void gz_load(void) {
    void* h = dlopen("libz.so.1", RTLD_NOW | RTLD_LOCAL);
    if (!h) return;
    *(void**)&gz.reset = dlsym(h, "deflateReset");
    *(void**)&gz.run = dlsym(h, "deflate");
    *(void**)&gz.end = dlsym(h, "deflateEnd");
    if (gz.reset && gz.run && gz.end) *(void**)&gz.init = dlsym(h, "deflateInit2_");
}
// Har oqimda bitta: uni qayta yaratish siqishning o'zidan qimmat.
static _Thread_local GzStream gz_own;
static void gz_free(void) {
    if (gz_own.state) gz.end(&gz_own);
    gz_own = (GzStream){0};
}
// Siqilgan nusxa yoki NULL: kutubxona yo'q yoki siqish foyda bermadi.
static char* gz_pack(const char* p, size_t n, size_t* len) {
    pthread_once(&gz_once, gz_load);
    if (!gz.init) return NULL;
    if (gz_own.state ? gz.reset(&gz_own) : gz.init(&gz_own, 5, 8, 15 + 16, 8, 0, "1", (int)sizeof gz_own)) return NULL;
    char* out = rv_alloc(n);
    gz_own.in = (const uint8_t*)p;
    gz_own.nin = (unsigned)n;
    gz_own.out = (uint8_t*)out;
    gz_own.nout = (unsigned)n;
    // 4: Z_FINISH, 1: Z_STREAM_END.
    bool ok = gz.run(&gz_own, 4) == 1;
    *len = n - gz_own.nout;
    if (ok) return out;
    free(out);
    return NULL;
}
static bool gz_type(const char* t) {
    size_t n = strcspn(t, "; ");
    return !strncasecmp(t, "text/", 5) || ht_is(t, n, "application/json") || ht_is(t, n, "application/javascript") || ht_is(t, n, "application/xml") ||
           ht_is(t, n, "application/wasm") || ht_is(t, n, "image/svg+xml") || ht_is(t, n, "font/ttf") || ht_is(t, n, "font/otf") ||
           (n > 5 && (!strncasecmp(t + n - 5, "+json", 5) || !strncasecmp(t + n - 4, "+xml", 4)));
}

// Siqilgan fayl. Bir necha oqim birga o'qiydi, Raven satrining hisobi esa bitta oqimga mo'ljallangan.
typedef struct {
    int refs;
    size_t len;
    char* p;
} GzData;
static void gz_drop(GzData* d) {
    if (!d || __atomic_sub_fetch(&d->refs, 1, __ATOMIC_ACQ_REL)) return;
    free(d->p);
    free(d);
}
// Siqilgan statik fayllar. Kalit: faylning o'zi va o'zgargan vaqti. Topilmasa `data` NULL.
typedef struct {
    dev_t dev;
    ino_t ino;
    off_t size;
    struct timespec at;
    GzData* data;
} GzFile;
static GzFile gz_files[GZ_SLOTS];
static int64_t gz_held;
static pthread_mutex_t gz_mu = PTHREAD_MUTEX_INITIALIZER;
static bool gz_same(GzFile* f, struct stat* s) {
    return f->data && f->dev == s->st_dev && f->ino == s->st_ino && f->size == s->st_size && f->at.tv_sec == s->st_mtim.tv_sec &&
           f->at.tv_nsec == s->st_mtim.tv_nsec;
}

// Ochiq faylning siqilgan ko'rinishi yoki NULL.
static GzData* gz_file(int fd, struct stat* s) {
    GzFile* f = &gz_files[(uint64_t)s->st_ino % GZ_SLOTS];
    rv_guard.hold++;
    pthread_mutex_lock(&gz_mu);
    GzData* r = gz_same(f, s) ? f->data : NULL;
    if (r) __atomic_add_fetch(&r->refs, 1, __ATOMIC_RELAXED);
    pthread_mutex_unlock(&gz_mu);
    rv_guard.hold--;
    if (r) return r;
    size_t n = (size_t)s->st_size, have = 0, len = 0;
    char* p = rv_alloc(n);
    for (ssize_t k; have < n && (k = pread(fd, p + have, n - have, (off_t)have)) > 0;) have += (size_t)k;
    char* z = have == n ? gz_pack(p, n, &len) : NULL;
    free(p);
    if (!z) return NULL;
    r = rv_alloc(sizeof *r);
    *r = (GzData){1, len, rv_realloc(z, len)};
    rv_guard.hold++;
    pthread_mutex_lock(&gz_mu);
    if (f->data) {
        gz_held -= (int64_t)f->data->len;
        gz_drop(f->data);
        f->data = NULL;
    }
    if (gz_held + (int64_t)len <= GZ_CACHE) {
        r->refs++;
        *f = (GzFile){s->st_dev, s->st_ino, s->st_size, s->st_mtim, r};
        gz_held += (int64_t)len;
    }
    pthread_mutex_unlock(&gz_mu);
    rv_guard.hold--;
    return r;
}

// ---- Joriy so'rov ----

typedef struct {
    const char *name, *value;
    size_t nname, nvalue;
} WebHead;

// Yuborilgan formaning bitta qismi. `file`: fayl nomi berilgan.
typedef struct {
    RvStr *name, *file, *type;
    const char* p;
    size_t n;
} WebPart;

static _Thread_local struct {
    WebApp* app;
    HtReq t;
    int64_t serial;
    bool active;
    struct timespec at;
    RvStr *method, *path, *rest, *query, *lines;
    char ip[INET6_ADDRSTRLEN];
    bool https, html, proxied;
    char rid[65], nonce[25];
    const char* refused;
    WebHead* heads;
    int nheads, cap_heads;
    RvStr* segs[WEB_SEGS];
    int nsegs;
    bool slash, lost;
    int kind;
    WebRoute* route;
    char allow[256];
    char origin[256];
    bool preflight;
    HtBuf out;
    unsigned set;
    WebPart* parts;
    int nparts;
    int parsed;
    int file;
    struct stat st;
    const char* mime;
    // Ochilgan fayl statik papkadan: unda maxfiy narsa yo'q.
    bool open;
    // Portsiz so'rov (`app.call`): javob tarmoqqa emas, shu yerga yoziladi.
    bool local, held;
    int status;
    RvStr *head, *body;
    // Shu so'rov davomida eslab turiladigan qiymatlar.
    struct WebNote {
        RvStr *key, *value;
    } * notes;
    int nnotes;
} web_cur;
static int64_t web_serial;

// Shu oqim xizmat qilayotgan WebSocket'ning ilovasi.
static _Thread_local WebApp* web_home;
static void ws_stop_app(WebApp* a);
static bool web_inside(void) { return web_cur.active || web_home; }

// Signal hamma ilovani to'xtatadi: `main` tugasa, boshqasining so'rovlari ham uzilardi.
static int web_left(WebApp* a) {
    if (!ht_signal || web_inside()) return a->workers + a->sockets;
    int n = 0;
    for (int64_t i = 0; i < web_napps; i++) n += web_apps[i]->workers + web_apps[i]->sockets;
    return n;
}
// Hamma ishchi va WebSocket tugashini kutadi. To'xtash boshlangach, osilib qolgan so'rov uchun abadiy kutilmaydi.
static void web_wait(int64_t id) {
    rv_flush();
    WebApp* a = web_app_of(id);
    // Handler o'z ilovasini yopsa, o'zini kutib qolmaydi: javobi ketgach, server o'zi to'xtaydi.
    if ((web_cur.active && web_cur.app == a) || web_home == a) {
        ws_stop_app(a);
        return;
    }
    int64_t until = 0;
    bool all = false;
    web_lock();
    while (web_left(a) > 0) {
        if (ht_signal || a->stopping || a->workers == 0) {
            bool first = ht_signal && !all;
            if (first) all = true;
            if (first || !until) until = ht_now() + (ht_signal ? ht_signal_ms : WEB_GRACE) + 500;
            int64_t n = web_napps;
            web_unlock();
            for (int64_t i = 0; all && i < n; i++) {
                if (first) web_stop(i);
                ws_stop_app(web_app_of(i));
            }
            if (!all) ws_stop_app(a);
            web_lock();
            if (web_left(a) == 0) break;
        }
        if (until && ht_now() >= until) break;
        struct timespec ts;
        clock_gettime(CLOCK_REALTIME, &ts);
        ts.tv_nsec += 200000000;
        if (ts.tv_nsec >= 1000000000) ts.tv_sec++, ts.tv_nsec -= 1000000000;
        pthread_cond_timedwait(&web_cv, &web_mu, &ts);
    }
    // `close()` bilan to'xtagan: endi signal dasturning o'zini tugatishi kerak.
    if (!ht_signal && web_main_app == a) {
        signal(SIGTERM, SIG_DFL);
        signal(SIGINT, SIG_DFL);
        web_main_app = NULL;
    }
    web_unlock();
}

static WebHead* web_find(const char* name) {
    size_t n = strlen(name);
    for (int i = 0; i < web_cur.nheads; i++) {
        WebHead* h = &web_cur.heads[i];
        if (h->nname == n && !memcmp(h->name, name, n)) return h;
    }
    return NULL;
}
// Bir nomli sarlavhaning oxirgisi: ishonchli proksi o'zinikini oxiriga qo'shadi.
static WebHead* web_find_last(const char* name) {
    size_t n = strlen(name);
    for (int i = web_cur.nheads; i-- > 0;) {
        WebHead* h = &web_cur.heads[i];
        if (h->nname == n && !memcmp(h->name, name, n)) return h;
    }
    return NULL;
}
static bool web_same(const char* a, size_t n, const char* b) { return strlen(b) == n && !strncasecmp(a, b, n); }

static void web_split_heads(void) {
    size_t n = ht_lines(&web_cur.t);
    char *p = web_cur.t.in + web_cur.t.lines, *end = p + n;
    web_cur.lines = rv_from_bytes(p, (int64_t)n);
    web_cur.nheads = 0;
    while (p < end) {
        char* q = memchr(p, '\n', (size_t)(end - p));
        char* c = memchr(p, ':', (size_t)(q - p));
        if (web_cur.nheads == web_cur.cap_heads) {
            web_cur.cap_heads = web_cur.cap_heads ? web_cur.cap_heads * 2 : 32;
            web_cur.heads = rv_realloc(web_cur.heads, (size_t)web_cur.cap_heads * sizeof(WebHead));
        }
        web_cur.heads[web_cur.nheads++] = (WebHead){p, c + 1, (size_t)(c - p), (size_t)(q - c - 1)};
        p = q + 1;
    }
}

// Mijozning haqiqiy IP'si va HTTPS: faqat ishonchli proksi yozganiga qaraladi.
static void web_client(void) {
    memcpy(web_cur.ip, web_cur.t.ip, sizeof web_cur.ip);
    web_cur.https = false;
    web_cur.proxied = web_trusted(web_cur.app, web_cur.ip);
    if (!web_cur.proxied) return;
    WebHead* h = web_find_last("x-forwarded-proto");
    if (h) {
        const char* c = memrchr(h->value, ',', h->nvalue);
        const char *p = c ? c + 1 : h->value, *end = h->value + h->nvalue;
        while (p < end && *p == ' ') p++;
        web_cur.https = web_same(p, (size_t)(end - p), "https");
    }
    // O'ngdan chapga: birinchi ishonchsiz manzil mijozniki.
    for (int i = web_cur.nheads; i-- > 0;) {
        h = &web_cur.heads[i];
        if (!web_same(h->name, h->nname, "x-forwarded-for")) continue;
        const char *b = h->value, *e = b + h->nvalue;
        for (;;) {
            const char* c = memrchr(b, ',', (size_t)(e - b));
            const char *p = c ? c + 1 : b, *q = e;
            while (p < q && *p == ' ') p++;
            while (q > p && q[-1] == ' ') q--;
            char one[INET6_ADDRSTRLEN];
            HtIp v;
            if (q - p >= (int64_t)sizeof one) return;
            memcpy(one, p, (size_t)(q - p));
            one[q - p] = 0;
            if (!ht_addr(one, &v)) return;
            memcpy(web_cur.ip, one, sizeof one);
            if (!web_trusted(web_cur.app, one)) return;
            if (!c) break;
            e = c;
        }
    }
}

static bool web_same_host(WebHead* origin) {
    WebHead* host = web_find("host");
    const char* p = memmem(origin->value, origin->nvalue, "://", 3);
    if (!p || !host) return false;
    p += 3;
    size_t n = (size_t)(origin->value + origin->nvalue - p);
    return n == host->nvalue && !strncasecmp(p, host->value, n);
}
static bool web_listed(WebHead* origin) {
    for (int i = 0; i < web_cur.app->ncors; i++) {
        if (web_same(origin->value, origin->nvalue, web_cur.app->cors[i])) return true;
    }
    return false;
}

// Begona sayt sahifasidan kelgan yozuvchi so'rovni rad etadi (Go 1.25 `CrossOriginProtection` qoidasi).
static bool web_cross_site(void) {
    const char* m = web_cur.t.in;
    size_t n = web_cur.t.method_len;
    if ((n == 3 && !memcmp(m, "GET", 3)) || (n == 4 && !memcmp(m, "HEAD", 4)) || (n == 7 && !memcmp(m, "OPTIONS", 7))) return false;
    WebHead *site = web_find("sec-fetch-site"), *origin = web_find("origin");
    if (origin && web_listed(origin)) return false;
    // `*` cookie'siz so'rovlarga ochiq: ularda o'g'irlanadigan kirish yo'q.
    if (web_cur.app->cors_any && !web_find("cookie")) return false;
    if (site && site->nvalue) return !web_same(site->value, site->nvalue, "same-origin") && !web_same(site->value, site->nvalue, "none");
    return origin && origin->nvalue && !web_same_host(origin);
}

static void web_drop_segs(void) {
    for (int i = 0; i < web_cur.nsegs; i++) release_str(web_cur.segs[i]);
    web_cur.nsegs = 0;
}

// Bo'laklarni qayta ulaydi. Bo'lak ichidagi `/` `%2F` bo'lib qoladi, aks holda u yo'l tuzilishini o'zgartirardi.
static RvStr* web_join(int from, bool lead) {
    RvStr* b = retain_str(RV_EMPTY);
    for (int i = from; i < web_cur.nsegs; i++) {
        if (i > from || lead) rv_putc(&b, '/');
        RvStr* s = web_cur.segs[i];
        for (const char *p = s->data, *end = p + s->len; p < end;) {
            const char* q = memchr(p, '/', (size_t)(end - p));
            rv_put(&b, p, (q ? q : end) - p);
            if (q) rv_puts(&b, "%2F");
            p = q ? q + 1 : end;
        }
    }
    if (web_cur.slash || (lead && web_cur.nsegs == 0)) rv_putc(&b, '/');
    return b;
}

static void web_target(void) {
    const char *p = web_cur.t.in + web_cur.t.target, *end = p + web_cur.t.target_len;
    web_drop_segs();
    web_cur.lost = web_cur.slash = false;
    if (end - p > 7 && !strncasecmp(p, "http://", 7)) {
        p = memchr(p + 7, '/', (size_t)(end - p - 7));
        if (!p) p = end;
    }
    const char* q = memchr(p, '?', (size_t)(end - p));
    web_cur.query = q ? rv_from_bytes(q + 1, end - q - 1) : retain_str(RV_EMPTY);
    if (q) end = q;
    if (p == end || *p != '/') {
        web_cur.lost = true;
        web_cur.path = rv_from_bytes(p, end - p);
        return;
    }
    p++;
    while (p < end) {
        q = memchr(p, '/', (size_t)(end - p));
        if (!q) q = end;
        if (web_cur.nsegs == WEB_SEGS) {
            web_cur.lost = true;
            break;
        }
        RvStr* raw = rv_from_bytes(p, q - p);
        web_cur.segs[web_cur.nsegs] = http_decode(raw, false);
        web_cur.nsegs++;
        release_str(raw);
        web_cur.slash = q < end && q + 1 == end;
        p = q < end ? q + 1 : end;
    }
    web_cur.path = web_join(0, true);
}

static bool web_match(const WebPath* w, bool prefix) {
    for (int i = 0; i < w->n; i++) {
        const WebSeg* s = &w->segs[i];
        if (s->kind == WEB_REST) return true;
        if (i >= web_cur.nsegs) return false;
        RvStr* v = web_cur.segs[i];
        if (s->kind == WEB_PARAM ? v->len == 0 : v->len != s->len || memcmp(v->data, s->p, (size_t)v->len)) return false;
    }
    return prefix || w->n == web_cur.nsegs;
}

// Aniqroq yo'l oldin: so'z, `:nom`, keyin `*nom`. Usuli mos kelmaganlari `allow` ga yoziladi.
typedef struct {
    size_t n, w;
    bool head;
} WebWalk;
static bool web_ends(const WebNode* x, WebWalk* k) {
    const char* m = web_cur.t.in;
    for (int i = 0; x && i < x->nat; i++) {
        WebRoute* r = x->at[i];
        if ((strlen(r->method) == k->n && !memcmp(r->method, m, k->n)) || (k->head && r->kind != WEB_SOCKET && !strcmp(r->method, "GET"))) {
            web_cur.route = r;
            web_cur.kind = r->kind;
            return true;
        }
        char one[32];
        int c = snprintf(one, sizeof one, "%s, ", r->method);
        if (!strstr(web_cur.allow, one) && k->w + (size_t)c + 24 < sizeof web_cur.allow) {
            k->w += (size_t)snprintf(web_cur.allow + k->w, sizeof web_cur.allow - k->w, "%s%s", one, !strcmp(r->method, "GET") ? "HEAD, " : "");
        }
    }
    return false;
}
// Har tugunga ko'pi bilan bir marta kiriladi.
static bool web_walk(const WebNode* x, int i, WebWalk* k) {
    if (i == web_cur.nsegs) return web_ends(x, k) || web_ends(x->rest, k);
    RvStr* v = web_cur.segs[i];
    if (x->nwords && v->len <= INT32_MAX) {
        bool found;
        int w = web_word_at(x, v->data, (int)v->len, &found);
        if (found && web_walk(x->words[w].to, i + 1, k)) return true;
    }
    if (x->param && v->len && web_walk(x->param, i + 1, k)) return true;
    return web_ends(x->rest, k);
}

static void web_find_route(void) {
    const char* m = web_cur.t.in;
    size_t n = web_cur.t.method_len;
    WebWalk k = {.n = n, .head = n == 4 && !memcmp(m, "HEAD", 4)};
    web_cur.kind = WEB_NONE;
    web_cur.route = NULL;
    web_cur.allow[0] = 0;
    if (web_cur.lost || web_walk(&web_cur.app->root, 0, &k) || !k.w) return;
    snprintf(web_cur.allow + k.w, sizeof web_cur.allow - k.w, "OPTIONS");
    web_cur.kind = n == 7 && !memcmp(m, "OPTIONS", 7) ? WEB_OPTIONS : WEB_METHOD;
}

// Mijoz ko'rsatadigan va log'dagi raqam. Sir emas, faqat takrorlanmasligi kerak.
static void web_number(void) {
    static uint64_t base;
    web_cur.rid[0] = 0;
    WebHead* h = web_cur.proxied ? web_find_last("x-request-id") : NULL;
    if (h && h->nvalue && h->nvalue < sizeof web_cur.rid) {
        size_t i = 0;
        for (; i < h->nvalue; i++) {
            char c = h->value[i];
            if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '-' || c == '_' || c == '.')) break;
        }
        if (i == h->nvalue) {
            memcpy(web_cur.rid, h->value, i);
            web_cur.rid[i] = 0;
            return;
        }
    }
    uint64_t b = __atomic_load_n(&base, __ATOMIC_RELAXED);
    if (!b) {
        uint64_t zero = 0;
        if (getrandom(&b, sizeof b, 0) != sizeof b || !b) b = (uint64_t)ht_now() << 20 | (uint64_t)getpid() | 1;
        if (!__atomic_compare_exchange_n(&base, &zero, b, false, __ATOMIC_RELAXED, __ATOMIC_RELAXED)) b = zero;
    }
    // splitmix64: bir-biriga teskari amallar, shuning uchun takror chiqmaydi.
    uint64_t z = b + (uint64_t)web_cur.serial * 0x9E3779B97F4A7C15u;
    z = (z ^ z >> 30) * 0xBF58476D1CE4E5B9u;
    z = (z ^ z >> 27) * 0x94D049BB133111EBu;
    z ^= z >> 31;
    for (int i = 0; i < 16; i++) web_cur.rid[i] = "0123456789abcdef"[z >> (60 - 4 * i) & 15];
    web_cur.rid[16] = 0;
}
static RvStr* web_request_id(void) { return rv_str_of(web_cur.active ? web_cur.rid : "", web_cur.active ? (int64_t)strlen(web_cur.rid) : 0); }

// Shu javobning CSP nonce'i. Qoida berilmagan bo'lsa, bo'sh.
static RvStr* web_nonce(void) {
    if (!web_cur.active || !web_cur.app->csp) return retain_str(RV_EMPTY);
    if (!web_cur.nonce[0]) {
        uint8_t b[18];
        if (getrandom(b, sizeof b, 0) != sizeof b) return retain_str(RV_EMPTY);
        web_cur.nonce[rv_b64(b, sizeof b, web_cur.nonce, true)] = 0;
    }
    return rv_str_of(web_cur.nonce, (int64_t)strlen(web_cur.nonce));
}

static int web_note_at(RvStr* key) {
    for (int i = 0; web_cur.active && i < web_cur.nnotes; i++) {
        RvStr* k = web_cur.notes[i].key;
        if (k->len == key->len && !memcmp(k->data, key->data, (size_t)key->len)) return i;
    }
    return -1;
}
static void web_drop_note(RvStr* key) {
    int i = web_note_at(key);
    if (i < 0) return;
    struct WebNote n = web_cur.notes[i];
    web_cur.notes[i] = web_cur.notes[--web_cur.nnotes];
    release_str(n.key);
    release_str(n.value);
}
static void web_keep_note(RvStr* key, RvStr* value) {
    if (!web_cur.active || web_cur.kind == WEB_SOCKET) return;
    web_drop_note(key);
    web_cur.notes = rv_realloc(web_cur.notes, (size_t)(web_cur.nnotes + 1) * sizeof *web_cur.notes);
    web_cur.notes[web_cur.nnotes++] = (struct WebNote){retain_str(key), retain_str(value)};
}
static bool web_has_note(RvStr* key) { return web_note_at(key) >= 0; }
static RvStr* web_note(RvStr* key) {
    int i = web_note_at(key);
    return retain_str(i < 0 ? RV_EMPTY : web_cur.notes[i].value);
}

static void web_forget(void) {
    for (int i = 0; i < web_cur.nnotes; i++) {
        release_str(web_cur.notes[i].key);
        release_str(web_cur.notes[i].value);
    }
    free(web_cur.notes);
    web_cur.notes = NULL;
    web_cur.nnotes = 0;
    for (int i = 0; i < web_cur.nparts; i++) {
        release_str(web_cur.parts[i].name);
        if (web_cur.parts[i].file) release_str(web_cur.parts[i].file);
        release_str(web_cur.parts[i].type);
    }
    free(web_cur.parts);
    web_cur.parts = NULL;
    web_cur.nparts = web_cur.parsed = 0;
    if (web_cur.file) close(web_cur.file - 1);
    web_cur.file = 0;
}

// `web_cur.t` dagi so'rovni Raven kodiga tayyorlaydi.
static void web_begin(void) {
    clock_gettime(CLOCK_MONOTONIC, &web_cur.at);
    web_cur.serial = __atomic_add_fetch(&web_serial, 1, __ATOMIC_RELAXED);
    web_cur.active = true;
    web_cur.method = rv_from_bytes(web_cur.t.in, (int64_t)web_cur.t.method_len);
    web_target();
    web_split_heads();
    web_client();
    web_number();
    web_cur.nonce[0] = 0;
    web_find_route();
    WebHead* accept = web_find("accept");
    web_cur.html = accept && memmem(accept->value, accept->nvalue, "text/html", 9);
    web_cur.refused = web_cross_site() ? "So'rov boshqa saytdan yuborilgan" : NULL;
    web_cur.origin[0] = 0;
    WebHead* o = web_find("origin");
    if (o && o->nvalue < sizeof web_cur.origin && (web_listed(o) || web_cur.app->cors_any)) {
        memcpy(web_cur.origin, o->value, o->nvalue);
        web_cur.origin[o->nvalue] = 0;
        if (!web_listed(o)) strcpy(web_cur.origin, "*");
    }
    web_cur.preflight = web_cur.origin[0] && o && web_find("access-control-request-method") && web_cur.t.method_len == 7 &&
                        !memcmp(web_cur.t.in, "OPTIONS", 7);
    web_cur.out.len = 0;
    web_cur.set = 0;
    json_soft = false;
    json_row = 0;
    rv_err[0] = 0;
}
// Keyingi so'rovni kutadi. Ilova to'xtagan bo'lsa, false.
static bool web_take(int64_t id) {
    web_cur.app = web_app_of(id);
    if (!ht_take(web_cur.app->ht, &web_cur.t)) return false;
    web_begin();
    return true;
}
static void web_log_error(RvStr* text);
static void web_done(void) {
    int n = sq_abandon(web_cur.held);
    if (n) {
        static const char why[] = "tranzaksiya yopilmagan edi, bekor qilindi";
        RvStr* s = rv_str_of(why, sizeof why - 1);
        web_log_error(s);
        release_str(s);
    }
    web_forget();
    web_drop_segs();
    release_str(web_cur.method);
    release_str(web_cur.path);
    release_str(web_cur.query);
    release_str(web_cur.lines);
    web_cur.active = false;
    json_soft = false;
    rv_err[0] = 0;
    if (web_cur.local) free(web_cur.t.in);
    else ht_done(web_cur.app->ht, &web_cur.t);
}

// Portsiz so'rov: matnini HTTP ko'rinishida yig'adi, shuning uchun qolgan hamma kod tarmoqdagidek ishlaydi.
static bool web_call(int64_t id, RvStr* method, RvStr* url, RvStr* lines, RvStr* body) {
    if (web_inside()) return rv_fail("call", "so'rov ichidan chaqirib bo'lmaydi"), false;
    if (!ht_token(method->data, (size_t)method->len)) return rv_fail("call", "metod noto'g'ri"), false;
    for (int64_t i = 0; i < url->len; i++) {
        if ((uint8_t)url->data[i] <= 32 || url->data[i] == 127) return rv_fail("call", "manzilda bo'sh joy yoki boshqaruv belgisi bor"), false;
    }
    HtBuf b = {0};
    HtReq* t = &web_cur.t;
    *t = (HtReq){.id = -1, .ip = "127.0.0.1"};
    ht_add(&b, method->data, (size_t)method->len);
    t->method_len = b.len;
    ht_add(&b, " ", 1);
    t->target = b.len;
    ht_add(&b, url->data, (size_t)url->len);
    t->target_len = b.len - t->target;
    ht_add(&b, " HTTP/1.1\r\n", 11);
    t->lines = b.len;
    ht_add(&b, lines->data, (size_t)lines->len);
    ht_add(&b, "\r\n", 2);
    t->head = b.len;
    ht_add(&b, body->data, (size_t)body->len);
    t->body = b.len;
    t->in = b.p;
    t->cap = b.cap;
    web_cur.app = web_app_of(id);
    web_cur.local = true;
    web_cur.status = 0;
    web_cur.head = web_cur.body = NULL;
    // Chaqiruvchining ochiq tranzaksiyasi unga qoladi, handler yopmagani esa bekor bo'ladi.
    web_cur.held = sq_floor();
    web_begin();
    return true;
}
// Chaqiruvchi oqim tugab ketishi mumkin: buferlar unda qolmaydi.
static void web_free_buffers(void) {
    gz_free();
    free(web_cur.out.p);
    free(web_cur.heads);
    web_cur.out = (HtBuf){0};
    web_cur.heads = NULL;
    web_cur.cap_heads = web_cur.nheads = 0;
}
static int64_t web_call_end(void) {
    web_done();
    web_free_buffers();
    web_cur.local = false;
    web_cur.held = false;
    return web_cur.status;
}
static RvStr* web_call_part(bool body) {
    RvStr** s = body ? &web_cur.body : &web_cur.head;
    RvStr* r = *s ? *s : retain_str(RV_EMPTY);
    *s = NULL;
    return r;
}

static int64_t web_id(void) { return web_cur.serial; }
static int64_t web_kind(void) { return web_cur.kind; }
static int64_t web_at(void) { return web_cur.route ? web_cur.route->at : -1; }
static bool web_https(void) { return web_cur.https; }
static bool web_wants_html(void) { return web_cur.html; }
static bool web_is_dev(void) { return web_cur.app->dev; }
static bool web_preflight(void) { return web_cur.preflight; }
static RvStr* web_refused(void) { return rv_str_of(web_cur.refused ? web_cur.refused : "", web_cur.refused ? (int64_t)strlen(web_cur.refused) : 0); }
static bool web_is_multipart(void) {
    WebHead* h = web_find("content-type");
    return h && h->nvalue >= 19 && !strncasecmp(h->value, "multipart/form-data", 19);
}

enum { WEB_P_METHOD, WEB_P_PATH, WEB_P_QUERY, WEB_P_LINES, WEB_P_BODY, WEB_P_IP, WEB_P_ALLOW };
static RvStr* web_part(int64_t i) {
    switch (i) {
    case WEB_P_METHOD: return retain_str(web_cur.method);
    case WEB_P_PATH: return retain_str(web_cur.path);
    case WEB_P_QUERY: return retain_str(web_cur.query);
    case WEB_P_LINES: return retain_str(web_cur.lines);
    // Fayl baytlari satrga sig'maydi: ular faqat `r.file` orqali olinadi.
    case WEB_P_BODY: return web_is_multipart() ? retain_str(RV_EMPTY) : rv_from_bytes(web_cur.t.in + web_cur.t.head, (int64_t)(web_cur.t.body - web_cur.t.head));
    case WEB_P_IP: return rv_str_of(web_cur.ip, (int64_t)strlen(web_cur.ip));
    case WEB_P_ALLOW: return rv_str_of(web_cur.allow, (int64_t)strlen(web_cur.allow));
    }
    return retain_str(RV_EMPTY);
}

// Yo'ldagi `:nom` lar: `i` ning nomi yoki qiymati. Tugasa, nomi bo'sh.
static RvStr* web_param(int64_t i, bool value) {
    WebPath* w = web_cur.route ? &web_cur.route->path : NULL;
    for (int k = 0; w && k < w->n; k++) {
        WebSeg* s = &w->segs[k];
        if (s->kind == WEB_WORD || i-- > 0) continue;
        if (!value) return rv_str_of(s->p, s->len);
        return s->kind == WEB_REST ? web_join(k, false) : retain_str(web_cur.segs[k]);
    }
    return retain_str(RV_EMPTY);
}

// `web.file` ochadigan yo'l bo'yicha: diskda `/a/./b`, `/a//b` va `/a%2Fb` ham `/a/b` ning o'zi.
static bool web_under_disk(const WebPath* w) {
    int k = 0;
    for (int i = 0; i < web_cur.nsegs; i++) {
        const char *p = web_cur.segs[i]->data, *end = p + web_cur.segs[i]->len;
        for (const char* q; p <= end; p = q + 1) {
            q = memchr(p, '/', (size_t)(end - p));
            if (!q) q = end;
            size_t n = (size_t)(q - p);
            if (n == 0 || (n == 1 && *p == '.')) continue;
            if (k == w->n || w->segs[k].kind == WEB_REST) return true;
            if (w->segs[k].kind == WEB_WORD && (n != (size_t)w->segs[k].len || memcmp(p, w->segs[k].p, n))) return false;
            k++;
        }
    }
    return k == w->n;
}
// So'rov shu yo'l ostidami: middleware uchun.
static bool web_under(RvStr* prefix) {
    WebPath w;
    if (web_split(prefix, &w)) return false;
    bool ok = !web_cur.lost && (web_match(&w, true) || web_under_disk(&w));
    web_free_path(&w);
    return ok;
}
static bool web_prefix_ok(RvStr* prefix) {
    WebPath w;
    const char* why = web_split(prefix, &w);
    if (why) return web_bad_route("use_at", prefix, why);
    web_free_path(&w);
    return true;
}

// ---- Forma ----

static bool web_mine(int64_t id) {
    if (web_cur.active && web_cur.serial == id) return true;
    rv_fail("", "yuborilgan fayllar faqat so'rovga javob berayotgan funksiya ichida o'qiladi");
    return false;
}

// Brauzer nom ichidagi `"` va yangi qatorni `%22`, `%0D`, `%0A` qilib yozadi, curl esa `\"`.
static RvStr* web_quoted(const char* p, const char* end) {
    RvStr* b = retain_str(RV_EMPTY);
    while (p < end && *p != '"') {
        if (*p == '\\' && p + 1 < end && (p[1] == '"' || p[1] == '\\')) {
            rv_putc(&b, p[1]);
            p += 2;
        } else if (*p == '%' && end - p > 2 && (!strncasecmp(p, "%22", 3) || !strncasecmp(p, "%0d", 3) || !strncasecmp(p, "%0a", 3))) {
            rv_putc(&b, p[1] == '2' ? '"' : (p[2] | 32) == 'd' ? '\r' : '\n');
            p += 3;
        } else {
            rv_putc(&b, *p++);
        }
    }
    RvStr* s = rv_from_bytes(b->data, b->len);
    release_str(b);
    return s;
}
static RvStr* web_attr(const char* p, const char* end, const char* key) {
    size_t n = strlen(key);
    while (p < end) {
        // Qo'shtirnoq ichidagi `;` ajratuvchi emas.
        bool in = false;
        const char* q = p;
        for (; q < end && (in || *q != ';'); q++) {
            if (in && *q == '\\' && q + 1 < end) q++;
            else if (*q == '"') in = !in;
        }
        while (p < q && (*p == ' ' || *p == '\t')) p++;
        if ((size_t)(q - p) > n && !strncasecmp(p, key, n) && p[n] == '=') {
            p += n + 1;
            return p < q && *p == '"' ? web_quoted(p + 1, q) : rv_from_bytes(p, q - p);
        }
        p = q + 1;
    }
    return NULL;
}

static const char* web_multipart(void) {
    WebHead* h = web_find("content-type");
    RvStr* mark = web_attr(h->value, h->value + h->nvalue, "boundary");
    if (!mark || mark->len == 0 || mark->len > 200) {
        if (mark) release_str(mark);
        return "chegarasi (boundary) yo'q";
    }
    char sep[210];
    size_t ns = (size_t)snprintf(sep, sizeof sep, "\r\n--%s", mark->data);
    release_str(mark);
    const char *p = web_cur.t.in + web_cur.t.head, *end = web_cur.t.in + web_cur.t.body;
    if ((size_t)(end - p) < ns - 2 || memcmp(p, sep + 2, ns - 2)) return "boshlanishi noto'g'ri";
    p += ns - 2;
    int cap = 0;
    for (;;) {
        if (end - p >= 2 && p[0] == '-' && p[1] == '-') return NULL;
        while (p < end && (*p == ' ' || *p == '\t')) p++;
        if (end - p < 2 || memcmp(p, "\r\n", 2)) return "chegarasi buzilgan";
        p += 2;
        WebPart part = {0};
        const char* why = NULL;
        while (!why) {
            const char* q = memmem(p, (size_t)(end - p), "\r\n", 2);
            if (!q) {
                why = "qism sarlavhasi tugamagan";
                break;
            }
            if (q == p) {
                p += 2;
                break;
            }
            const char* c = memchr(p, ':', (size_t)(q - p));
            if (!c) why = "qism sarlavhasi noto'g'ri";
            else if (web_same(p, (size_t)(c - p), "content-disposition") && !part.name && !part.file) {
                part.name = web_attr(c + 1, q, "name");
                part.file = web_attr(c + 1, q, "filename");
            } else if (web_same(p, (size_t)(c - p), "content-type") && !part.type) {
                for (c++; c < q && *c == ' ';) c++;
                part.type = rv_from_bytes(c, q - c);
            }
            p = q + 2;
        }
        const char* q = why ? NULL : memmem(p - 2, (size_t)(end - p + 2), sep, ns);
        // Fayl ichida chegara bilan boshlanadigan boshqa so'z ham uchrashi mumkin.
        while (q && q + ns < end && !(q[ns] && strchr("\r- \t", q[ns]))) q = memmem(q + ns, (size_t)(end - q - (int64_t)ns), sep, ns);
        if (!why && !q) why = "oxiri yo'q";
        if (!why && !part.name) why = "qism nomi yo'q";
        if (!why && web_cur.nparts == WEB_PARTS) why = "maydonlari juda ko'p";
        if (why) {
            if (part.name) release_str(part.name);
            if (part.file) release_str(part.file);
            if (part.type) release_str(part.type);
            return why;
        }
        part.p = p;
        part.n = q > p ? (size_t)(q - p) : 0;
        if (!part.type) part.type = retain_str(RV_EMPTY);
        // Eski brauzerlar to'liq yo'lni yuboradi: faqat oxirgi qismi olinadi.
        if (part.file) {
            const char *b = part.file->data, *e = b + part.file->len;
            for (const char* s = b; s < e; s++) {
                if (*s == '/' || *s == '\\') b = s + 1;
            }
            RvStr* base = rv_from_bytes(b, e - b);
            release_str(part.file);
            part.file = base;
        }
        if (web_cur.nparts == cap) {
            cap = cap ? cap * 2 : 8;
            web_cur.parts = rv_realloc(web_cur.parts, (size_t)cap * sizeof(WebPart));
        }
        web_cur.parts[web_cur.nparts++] = part;
        p = q + ns;
    }
}

// Formani bir marta ajratadi. Xato bo'lsa, `rv_err` to'ldiriladi.
static bool web_form_ready(int64_t id) {
    if (!web_mine(id)) return false;
    if (!web_cur.parsed) {
        web_cur.parsed = 1;
        const char* why = web_is_multipart() ? web_multipart() : NULL;
        if (why) {
            web_cur.parsed = 2;
            rv_fail("yuborilgan forma", why);
            return false;
        }
    }
    if (web_cur.parsed == 2) rv_fail("", "yuborilgan forma noto'g'ri");
    return web_cur.parsed == 1;
}

static void web_put_field(@JM** m, RvStr* key, RvStr* value) {
    @J* old = json_field(*m, key);
    if (!old) {
        set_@JM(m, key, mk_@J_4(value));
        return;
    }
    // Takror nom ro'yxat bo'ladi.
    @JL* list;
    if (old->tag == 5) {
        list = retain_@JL(old->u.v5.f0);
    } else {
        list = new_@JL(2);
        push_@JL(&list, retain_@J(*old));
    }
    // Xaritadagi nusxa bo'shatiladi, aks holda har qo'shishda ro'yxat ko'chirilardi.
    set_@JM(m, key, mk_@J_0());
    push_@JL(&list, mk_@J_4(value));
    set_@JM(m, key, mk_@J_5(list));
}

// `a=1&b=2` matnidan yoki faylli formaning matn maydonlaridan JSON obyekt.
static @J web_form(RvStr* text) {
    @JM* m = retain_@JM(&empty_@JM);
    const char *p = text->data, *end = p + text->len;
    int n = 0;
    while (p < end) {
        const char* q = memchr(p, '&', (size_t)(end - p));
        if (!q) q = end;
        if (q > p) {
            if (++n > WEB_PARTS) {
                rv_fail("yuborilgan forma", "maydonlari juda ko'p");
                break;
            }
            const char* e = memchr(p, '=', (size_t)(q - p));
            RvStr *k = rv_from_bytes(p, (e ? e : q) - p), *v = e ? rv_from_bytes(e + 1, q - e - 1) : retain_str(RV_EMPTY);
            RvStr *dk = http_decode(k, true), *dv = http_decode(v, true);
            web_put_field(&m, dk, dv);
            release_str(k);
            release_str(v);
            release_str(dk);
        }
        p = q + 1;
    }
    return mk_@J_6(m);
}
static @J web_fields(int64_t id) {
    @JM* m = retain_@JM(&empty_@JM);
    if (web_form_ready(id)) {
        for (int i = 0; i < web_cur.nparts; i++) {
            WebPart* p = &web_cur.parts[i];
            if (!p->file) web_put_field(&m, p->name, rv_from_bytes(p->p, (int64_t)p->n));
        }
    }
    return mk_@J_6(m);
}
static void web_soft(bool on) { json_soft = on; }

// ---- Fayllar ----

static const struct {
    const char *ext, *type;
} web_types[] = {
    {"html", "text/html; charset=utf-8"},
    {"htm", "text/html; charset=utf-8"},
    {"css", "text/css; charset=utf-8"},
    {"js", "text/javascript; charset=utf-8"},
    {"mjs", "text/javascript; charset=utf-8"},
    {"json", "application/json"},
    {"map", "application/json"},
    {"webmanifest", "application/manifest+json"},
    {"txt", "text/plain; charset=utf-8"},
    {"md", "text/markdown; charset=utf-8"},
    {"csv", "text/csv; charset=utf-8"},
    {"xml", "text/xml; charset=utf-8"},
    {"svg", "image/svg+xml"},
    {"png", "image/png"},
    {"jpg", "image/jpeg"},
    {"jpeg", "image/jpeg"},
    {"gif", "image/gif"},
    {"webp", "image/webp"},
    {"avif", "image/avif"},
    {"ico", "image/x-icon"},
    {"bmp", "image/bmp"},
    {"woff", "font/woff"},
    {"woff2", "font/woff2"},
    {"ttf", "font/ttf"},
    {"otf", "font/otf"},
    {"mp3", "audio/mpeg"},
    {"wav", "audio/wav"},
    {"ogg", "audio/ogg"},
    {"m4a", "audio/mp4"},
    {"mp4", "video/mp4"},
    {"webm", "video/webm"},
    {"pdf", "application/pdf"},
    {"zip", "application/zip"},
    {"gz", "application/gzip"},
    {"wasm", "application/wasm"},
    {"docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"},
    {"xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"},
};
static const char* web_mime(const char* name) {
    const char* dot = strrchr(name, '.');
    for (size_t i = 0; dot && i < sizeof web_types / sizeof *web_types; i++) {
        if (!strcasecmp(dot + 1, web_types[i].ext)) return web_types[i].type;
    }
    return "application/octet-stream";
}

static bool web_hold_file(int fd, const char* name) {
    if (fd < 0) return false;
    if (web_cur.file) close(web_cur.file - 1);
    web_cur.file = 0;
    if (fstat(fd, &web_cur.st) || !S_ISREG(web_cur.st.st_mode)) {
        close(fd);
        return false;
    }
    web_cur.file = fd + 1;
    web_cur.mime = web_mime(name);
    web_cur.open = false;
    return true;
}

// Papka ichida bitta qadam. Symlink ochilmaydi: papkadan tashqariga chiqib ketishi mumkin.
static int web_step(int dir, const char* name, bool last) {
    // O_NONBLOCK: nomli quvur (FIFO) ishchini osiltirib qo'ymasin.
    return openat(dir, name, (last ? O_RDONLY | O_NONBLOCK : O_PATH | O_DIRECTORY) | O_NOFOLLOW | O_CLOEXEC);
}

// Statik faylni topadi. 0: yo'q, 1: ochildi, 2: papka, oxiriga `/` qo'shib qayta so'ralsin.
static int64_t web_static_file(void) {
    WebRoute* r = web_cur.route;
    int fd = web_cur.app->dirs[r->at];
    bool own = false;
    const char* name = "index.html";
    int from = r->path.n - 1;
    for (int i = from; i < web_cur.nsegs; i++) {
        RvStr* s = web_cur.segs[i];
        bool ok = s->len > 0 && s->len < 256 && !memchr(s->data, 0, (size_t)s->len) && !strpbrk(s->data, "/\\") &&
                  (s->data[0] != '.' || !strcmp(s->data, ".well-known"));
        int next = -1;
        if (ok && i + 1 == web_cur.nsegs && !web_cur.slash) {
            struct stat st;
            if (fstatat(fd, s->data, &st, AT_SYMLINK_NOFOLLOW) == 0 && S_ISDIR(st.st_mode)) {
                if (own) close(fd);
                return 2;
            }
            next = web_step(fd, name = s->data, true);
            if (own) close(fd);
            return web_cur.open = web_hold_file(next, name);
        }
        if (ok) next = web_step(fd, s->data, false);
        if (own) close(fd);
        if (next < 0) return 0;
        fd = next;
        own = true;
    }
    if (web_cur.nsegs == from && !web_cur.slash && from > 0) return 2;
    int f = web_step(fd, name, true);
    if (own) close(fd);
    return web_cur.open = web_hold_file(f, name);
}

// ---- Statik fayl manzili ----
// `/app.css?v=xesh`: mazmun o'zgarsa manzil ham o'zgaradi, shuning uchun brauzer faylni qayta so'ramaydi.

#define WEB_HASHES 1024
#define WEB_ASSET_MAX (64 << 20)
typedef struct {
    dev_t dev;
    ino_t ino;
    off_t size;
    struct timespec at;
    char hex[17];
} WebHash;
typedef struct WebAsset {
    struct WebAsset* next;
    WebApp* app;
    RvStr *path, *url;
    time_t seen;
} WebAsset;
static WebHash web_hashes[WEB_HASHES];
static WebAsset* web_assets[256];
static pthread_mutex_t web_asset_mu = PTHREAD_MUTEX_INITIALIZER;

// Ochiq fayl mazmunining xeshi. Fayl o'zgarmagan bo'lsa, qayta o'qilmaydi.
static bool web_hash(int fd, struct stat* s, char hex[17]) {
    WebHash* f = &web_hashes[(uint64_t)s->st_ino % WEB_HASHES];
    rv_guard.hold++;
    pthread_mutex_lock(&web_asset_mu);
    bool same = f->hex[0] && f->dev == s->st_dev && f->ino == s->st_ino && f->size == s->st_size && f->at.tv_sec == s->st_mtim.tv_sec && f->at.tv_nsec == s->st_mtim.tv_nsec;
    if (same) memcpy(hex, f->hex, 17);
    pthread_mutex_unlock(&web_asset_mu);
    rv_guard.hold--;
    if (same) return true;
    if (s->st_size > WEB_ASSET_MAX) return false;
    CrSha c;
    cr_sha_init(&c);
    char b[16384];
    off_t at = 0;
    for (ssize_t k; at < s->st_size && (k = pread(fd, b, sizeof b, at)) > 0; at += k) cr_sha_add(&c, b, (size_t)k);
    if (at != s->st_size) return false;
    uint8_t h[32];
    cr_sha_end(&c, h);
    for (int i = 0; i < 8; i++) snprintf(hex + 2 * i, 3, "%02x", h[i]);
    rv_guard.hold++;
    pthread_mutex_lock(&web_asset_mu);
    *f = (WebHash){.dev = s->st_dev, .ino = s->st_ino, .size = s->st_size, .at = s->st_mtim};
    memcpy(f->hex, hex, 17);
    pthread_mutex_unlock(&web_asset_mu);
    rv_guard.hold--;
    return true;
}

// Manzil qaysi statik papkaga tushsa, o'shandagi faylni ochadi: eng uzun `prefix` ustun.
static int web_asset_open(WebApp* a, RvStr* path) {
    size_t most = 0;
    int dir = -1;
    for (int i = 0; i < a->nroutes; i++) {
        WebRoute* r = a->routes[i];
        if (r->kind != WEB_STATIC) continue;
        size_t n = (size_t)(strrchr(r->text, '*') - r->text);
        if (n > most && (size_t)path->len > n && !memcmp(path->data, r->text, n)) most = n, dir = a->dirs[r->at];
    }
    if (dir < 0 || memchr(path->data, 0, (size_t)path->len)) return -1;
    int fd = dir;
    for (const char *p = path->data + most, *q; p; p = q) {
        q = strchr(p, '/');
        size_t n = q ? (size_t)(q - p) : strlen(p);
        char name[256];
        if (!n || n >= sizeof name) n = 0;
        memcpy(name, p, n);
        name[n] = 0;
        int next = n && (name[0] != '.' || !strcmp(name, ".well-known")) && !strchr(name, '\\') ? web_step(fd, name, !q) : -1;
        if (fd != dir) close(fd);
        if (next < 0) return -1;
        fd = next;
        if (q) q++;
    }
    return fd;
}

static RvStr* web_escape(RvStr* s);
// Qaytgan satr hech qachon o'chmaydi va oqimlarga umumiy. Eskisi fayl o'zgargandagina qoladi.
static RvStr* web_asset_find(RvStr* path, const char** why) {
    WebApp* a = web_cur.app;
    if (!a) {
        web_lock();
        for (int64_t i = web_napps; i-- > 0 && !a;)
            if (web_apps[i]->ndirs) a = web_apps[i];
        web_unlock();
    }
    if (!a || !a->ndirs) return NULL;
    *why = "bunday fayl yo'q";
    uint64_t h = 1469598103934665603u;
    for (int64_t i = 0; i < path->len; i++) h = (h ^ (uint8_t)path->data[i]) * 1099511628211u;
    WebAsset** box = &web_assets[(h ^ h >> 32) % 256];
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC_COARSE, &now);
    RvStr* url = NULL;
    rv_guard.hold++;
    pthread_mutex_lock(&web_asset_mu);
    WebAsset* e = *box;
    while (e && (e->app != a || !eq_str(e->path, path))) e = e->next;
    // Ishlab chiqishda har safar, serverda soniyasiga bir marta tekshiriladi.
    if (e && !a->dev && e->seen == now.tv_sec) url = e->url;
    pthread_mutex_unlock(&web_asset_mu);
    rv_guard.hold--;
    if (url) return url;
    int fd = web_asset_open(a, path);
    struct stat s;
    char hex[17];
    if (fd < 0) return NULL;
    bool ok = fstat(fd, &s) == 0 && S_ISREG(s.st_mode);
    if (ok && !web_hash(fd, &s, hex)) ok = false, *why = s.st_size > WEB_ASSET_MAX ? "fayl 64 MB dan katta" : "fayl o'qilmadi";
    close(fd);
    if (!ok) return NULL;
    RvStr* to = web_escape(path);
    rv_puts(&to, "?v=");
    rv_puts(&to, hex);
    rv_guard.hold++;
    pthread_mutex_lock(&web_asset_mu);
    // Shu orada boshqa oqim qo'shgan bo'lishi mumkin. Eski yozuv ro'yxatda qoladi, yangisi oldida turadi.
    for (e = *box; e && (e->app != a || !eq_str(e->path, path));) e = e->next;
    if (e && eq_str(e->url, to)) release_str(to);
    else {
        e = rv_alloc(sizeof *e);
        *e = (WebAsset){.next = *box, .app = a, .path = rv_str_of(path->data, path->len), .url = to};
        *box = e;
    }
    e->seen = now.tv_sec;
    url = e->url;
    pthread_mutex_unlock(&web_asset_mu);
    rv_guard.hold--;
    return url;
}
static RvStr* web_asset(RvStr* path) {
    const char* why = "statik papka yo'q: avval `app.static` ni chaqiring";
    RvStr* url = web_asset_find(path, &why);
    if (url) return rv_str_of(url->data, url->len);
    rv_fail(path->len ? path->data : "asset", why);
    return RV_EMPTY;
}

// So'rovdagi `?v=` ochilgan faylning hozirgi mazmuniga mosmi.
static bool web_asset_fresh(void) {
    char hex[17];
    RvStr* q = web_cur.query;
    return web_cur.open && q->len == 18 && !memcmp(q->data, "v=", 2) && web_hash(web_cur.file - 1, &web_cur.st, hex) && !memcmp(q->data + 2, hex, 16);
}

// `web.file` yo'li: `..` bilan papkadan chiqib bo'lmaydi.
static bool web_safe_path(RvStr* path) {
    if (path->len == 0 || memchr(path->data, 0, (size_t)path->len)) return false;
    for (const char* p = path->data; p;) {
        const char* q = strchr(p, '/');
        size_t n = q ? (size_t)(q - p) : strlen(p);
        if (n == 2 && !memcmp(p, "..", 2)) return false;
        p = q ? q + 1 : NULL;
    }
    return true;
}
static bool web_file_ok(RvStr* path) {
    struct stat st;
    return web_safe_path(path) && stat(path->data, &st) == 0 && S_ISREG(st.st_mode);
}
// Bo'sh yo'l: statik fayl shu so'rovda ochilganmi. Saqlab qo'yilgan javob boshqa so'rovga tushishi mumkin.
static bool web_open(RvStr* path) {
    if (path->len == 0) return web_cur.file != 0;
    return web_safe_path(path) && web_hold_file(open(path->data, O_RDONLY | O_NONBLOCK | O_CLOEXEC), path->data);
}

// ---- Javob ----

enum { WEB_S_TYPE = 1, WEB_S_CACHE = 2, WEB_S_SNIFF = 4, WEB_S_FRAME = 8, WEB_S_REFERRER = 16, WEB_S_ETAG = 32, WEB_S_JSON = 64, WEB_S_HTML = 128, WEB_S_CSP = 256, WEB_S_HSTS = 512, WEB_S_PACK = 1024, WEB_S_CODED = 2048, WEB_S_COOKIE = 4096 };

static void web_puts(const char* s) { ht_add(&web_cur.out, s, strlen(s)); }

static void web_header(RvStr* name, RvStr* value) {
    static const struct {
        const char* name;
        unsigned bit;
    } own[] = {{"content-type", WEB_S_TYPE},         {"cache-control", WEB_S_CACHE},      {"x-content-type-options", WEB_S_SNIFF},
               {"x-frame-options", WEB_S_FRAME},     {"referrer-policy", WEB_S_REFERRER}, {"etag", WEB_S_ETAG},
               {"content-security-policy", WEB_S_CSP}, {"strict-transport-security", WEB_S_HSTS},
               {"content-encoding", WEB_S_CODED},    {"set-cookie", WEB_S_COOKIE}};
    if (!ht_token(name->data, (size_t)name->len)) return;
    for (size_t i = 0; i < sizeof own / sizeof *own; i++) {
        if (web_same(name->data, (size_t)name->len, own[i].name)) web_cur.set |= own[i].bit;
    }
    if (web_same(name->data, (size_t)name->len, "content-type")) {
        if (!strncasecmp(value->data, "application/json", 16)) web_cur.set |= WEB_S_JSON;
        if (!strncasecmp(value->data, "text/html", 9)) web_cur.set |= WEB_S_HTML;
        if (gz_type(value->data)) web_cur.set |= WEB_S_PACK;
    }
    ht_add(&web_cur.out, name->data, (size_t)name->len);
    web_puts(": ");
    size_t at = web_cur.out.len;
    ht_add(&web_cur.out, value->data, (size_t)value->len);
    // Qiymatdagi yangi qator yangi sarlavha ochib yubormasin.
    for (size_t i = at; i < web_cur.out.len; i++) {
        char c = web_cur.out.p[i];
        if (c == '\r' || c == '\n' || c == 0) web_cur.out.p[i] = ' ';
    }
    web_puts("\r\n");
}

static _Thread_local int web_shard;
static WebStat* web_stat_of(WebStat** at) {
    WebStat* s = __atomic_load_n(at, __ATOMIC_ACQUIRE);
    if (s) return s;
    size_t n = WEB_SHARDS * sizeof *s;
    s = aligned_alloc(64, n);
    if (!s) rv_oom();
    memset(s, 0, n);
    WebStat* old = NULL;
    if (__atomic_compare_exchange_n(at, &old, s, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) return s;
    free(s);
    return old;
}
static void web_count(int status, uint64_t ns) {
    static int next;
    if (!web_shard) web_shard = __atomic_fetch_add(&next, 1, __ATOMIC_RELAXED) % WEB_SHARDS + 1;
    // Yo'li yo'q so'rovlar bitta joyga: aks holda har xil manzil so'rab, xotirani to'ldirish mumkin.
    WebStat* s = web_stat_of(web_cur.route ? &web_cur.route->stat : &web_cur.app->lost) + web_shard - 1;
    int i = 0;
    while (i < WEB_LE && (double)ns > web_le[i] * 1e9) i++;
    __atomic_fetch_add(&s->code[status / 100 - 1], 1, __ATOMIC_RELAXED);
    __atomic_fetch_add(&s->le[i], 1, __ATOMIC_RELAXED);
    __atomic_fetch_add(&s->ns, ns, __ATOMIC_RELAXED);
}

// JSON satri, qo'shtirnoqlari bilan.
static void web_json_put(RvStr** b, const char* p, int64_t n) {
    rv_putc(b, '"');
    for (int64_t i = 0; i < n; i++) {
        uint8_t c = (uint8_t)p[i];
        char u[8];
        if (c == '"' || c == '\\') rv_putc(b, '\\');
        if (c >= 32 && c != 127) {
            rv_putc(b, (char)c);
        } else {
            snprintf(u, sizeof u, "\\u%04x", c);
            rv_puts(b, u);
        }
    }
    rv_putc(b, '"');
}
static void web_json_line(RvStr** b, const char* level) {
    char t[96];
    struct timespec now;
    struct tm tm;
    clock_gettime(CLOCK_REALTIME, &now);
    size_t n = strftime(t, sizeof t, "{\"time\":\"%Y-%m-%dT%H:%M:%S", gmtime_r(&now.tv_sec, &tm));
    snprintf(t + n, sizeof t - n, ".%03ldZ\",\"level\":\"%s\"", now.tv_nsec / 1000000, level);
    rv_puts(b, t);
}
static void web_json_add(RvStr** b, const char* key, const char* p, int64_t n) {
    rv_puts(b, ",\"");
    rv_puts(b, key);
    rv_puts(b, "\":");
    web_json_put(b, p, n);
}

static void web_log(int status) {
    if (!web_cur.app->log && !web_cur.app->metrics) return;
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    int64_t ns = (int64_t)(now.tv_sec - web_cur.at.tv_sec) * 1000000000 + (now.tv_nsec - web_cur.at.tv_nsec);
    double ms = (double)ns / 1e6;
    if (web_cur.app->metrics) web_count(status, (uint64_t)ns);
    if (!web_cur.app->log) return;
    // Manzil xom holda: `?` dan keyingisi yozilmaydi, unda token bo'lishi mumkin.
    const char* p = web_cur.t.in + web_cur.t.target;
    const char* q = memchr(p, '?', web_cur.t.target_len);
    size_t n = q ? (size_t)(q - p) : web_cur.t.target_len;
    // Mijoz terminalga buyruq baytlarini yozdira olmasligi kerak.
    char path[1604];
    size_t k = 0;
    for (size_t i = 0; i < n && i < 400; i++) {
        uint8_t c = (uint8_t)p[i];
        k += (size_t)snprintf(path + k, sizeof path - k, c > 32 && c < 127 ? "%c" : "\\x%02x", c);
    }
    path[k] = 0;
    if (web_cur.app->log_json) {
        RvStr* b = retain_str(RV_EMPTY);
        char end[96];
        web_json_line(&b, status >= 500 ? "error" : "info");
        web_json_add(&b, "id", web_cur.rid, (int64_t)strlen(web_cur.rid));
        web_json_add(&b, "method", web_cur.method->data, web_cur.method->len);
        web_json_add(&b, "path", path, (int64_t)k);
        if (web_cur.route) web_json_add(&b, "route", web_cur.route->text, (int64_t)strlen(web_cur.route->text));
        web_json_add(&b, "ip", web_cur.ip, (int64_t)strlen(web_cur.ip));
        snprintf(end, sizeof end, ",\"status\":%d,\"ms\":%.3f}\n", status, ms);
        rv_puts(&b, end);
        fputs(b->data, stderr);
        release_str(b);
        return;
    }
    char when[32];
    time_t t = time(NULL);
    struct tm tm;
    strftime(when, sizeof when, "%Y-%m-%d %H:%M:%S", localtime_r(&t, &tm));
    fprintf(stderr, "%s %s %s %d %.1fms %s\n", when, web_cur.method->data, path, status, ms, web_cur.ip);
}

// Xatoni log'ga bitta qatorda yozadi.
static void web_log_at(RvStr* method, RvStr* path, RvStr* text) {
    RvStr* b = retain_str(RV_EMPTY);
    WebApp* a = web_cur.active ? web_cur.app : web_home;
    if (a && a->log_json) {
        web_json_line(&b, "error");
        if (web_cur.active) web_json_add(&b, "id", web_cur.rid, (int64_t)strlen(web_cur.rid));
        web_json_add(&b, "method", method->data, method->len);
        web_json_add(&b, "path", path->data, path->len);
        web_json_add(&b, "error", text->data, text->len);
        rv_putc(&b, '}');
    } else {
        rv_puts(&b, "xato: ");
        rv_put(&b, method->data, method->len);
        rv_putc(&b, ' ');
        rv_put(&b, path->data, path->len);
        rv_puts(&b, ": ");
        rv_put(&b, text->data, text->len);
    }
    for (int64_t i = 0; i < b->len; i++) {
        uint8_t c = (uint8_t)b->data[i];
        if (c < 32 || c == 127) b->data[i] = ' ';
        // U+0080..U+009F ham terminal buyruqlari.
        if (c == 0xc2 && (uint8_t)b->data[i + 1] < 0xa0) b->data[i] = b->data[i + 1] = ' ';
    }
    fprintf(stderr, "%s\n", b->data);
    release_str(b);
}

static void web_log_error(RvStr* text) { web_log_at(web_cur.method, web_cur.path, text); }

// `'nonce'` o'rniga shu javobniki. Sahifa uni so'ramagan bo'lsa, olib tashlanadi: qoida faqat qattiqlashadi.
static void web_policy(void) {
    web_puts("Content-Security-Policy: ");
    const char *p = web_cur.app->csp, *q;
    while ((q = strstr(p, "'nonce'"))) {
        ht_add(&web_cur.out, p, (size_t)(q - p));
        if (web_cur.nonce[0]) {
            web_puts("'nonce-");
            web_puts(web_cur.nonce);
            web_puts("'");
        }
        p = q + 7;
    }
    web_puts(p);
    web_puts("\r\n");
}

static void web_common(bool json) {
    web_puts("X-Request-Id: ");
    web_puts(web_cur.rid);
    web_puts("\r\n");
    bool page = web_cur.set & WEB_S_HTML || (web_cur.file && !(web_cur.set & WEB_S_TYPE) && (!strncmp(web_cur.mime, "text/html", 9) || !strcmp(web_cur.mime, "image/svg+xml")));
    if (page && web_cur.app->csp && !(web_cur.set & WEB_S_CSP)) web_policy();
    if (web_cur.https && web_cur.app->hsts > 0 && !(web_cur.set & WEB_S_HSTS)) {
        char b[64];
        ht_add(&web_cur.out, b, (size_t)snprintf(b, sizeof b, "Strict-Transport-Security: max-age=%lld\r\n", (long long)web_cur.app->hsts));
    }
    if (!(web_cur.set & WEB_S_SNIFF)) web_puts("X-Content-Type-Options: nosniff\r\n");
    if (!(web_cur.set & WEB_S_FRAME)) web_puts("X-Frame-Options: SAMEORIGIN\r\n");
    if (!(web_cur.set & WEB_S_REFERRER)) web_puts("Referrer-Policy: strict-origin-when-cross-origin\r\n");
    if (!(web_cur.set & WEB_S_CACHE)) {
        web_puts(json ? "Cache-Control: no-store\r\n" : web_cur.file ? "Cache-Control: no-cache\r\n" : "Cache-Control: private, no-cache\r\n");
    }
    if (web_cur.app->ncors) web_puts("Vary: Origin\r\n");
    if (web_cur.origin[0]) {
        web_puts("Access-Control-Allow-Origin: ");
        web_puts(web_cur.origin);
        web_puts("\r\n");
        if (strcmp(web_cur.origin, "*")) web_puts("Access-Control-Allow-Credentials: true\r\n");
    }
}

// Portsiz so'rovning javobi. Tarmoqdagidek, `HEAD`, 204 va 304 da tana bo'lmaydi.
static void web_keep(int64_t status, const char* body, size_t n, int file, off_t off) {
    char* p = NULL;
    if (file) {
        p = rv_alloc(n + 1);
        size_t k = 0;
        for (ssize_t r; k < n && (r = pread(file - 1, p + k, n - k, off + (off_t)k)) > 0;) k += (size_t)r;
        close(file - 1);
        body = p, n = k;
    }
    if (!strcmp(web_cur.method->data, "HEAD") || status == 204 || status == 304) n = 0;
    web_cur.status = (int)status;
    if (web_cur.head) release_str(web_cur.head);
    if (web_cur.body) release_str(web_cur.body);
    web_cur.head = rv_from_bytes(web_cur.out.p ? web_cur.out.p : "", (int64_t)web_cur.out.len);
    web_cur.body = rv_from_bytes(body, (int64_t)n);
    free(p);
    web_log((int)status);
}

static void web_out(int64_t status, const char* body, size_t n, int file, off_t off) {
    if (web_cur.local) {
        web_keep(status, body, n, file, off);
        return;
    }
    ht_reply(web_cur.app->ht, web_cur.t.id, status, web_cur.out.p, web_cur.out.len, body, n, file, off);
    web_log((int)status);
}

// Mijoz gzip'ni tushunadimi: `gzip;q=0` rad etishni bildiradi.
static bool web_gzip_ok(void) {
    WebHead* h = web_find("accept-encoding");
    const char *p = h ? h->value : NULL, *end = h ? p + h->nvalue : NULL;
    while (p < end) {
        const char* q = memchr(p, ',', (size_t)(end - p));
        if (!q) q = end;
        while (p < q && (*p == ' ' || *p == '\t')) p++;
        size_t n = 0;
        while (p + n < q && !strchr("; \t", p[n])) n++;
        if (ht_is(p, n, "gzip")) {
            const char* v = memmem(p, (size_t)(q - p), "q=0", 3);
            if (!v) return true;
            for (v += 3; v < q && (*v == '.' || *v == '0'); v++) {}
            return v < q && *v >= '1' && *v <= '9';
        }
        p = q + 1;
    }
    return false;
}

// Cookie'li sahifa siqilmaydi: unda maxfiy qiymat va mijoz yozgan matn yonma-yon tursa, hajmidan maxfiy qismini
// topib olish mumkin (BREACH). `Authorization` ni esa brauzer begona sayt so'roviga o'zi qo'shmaydi.
static void web_send(int64_t status, RvStr* body) {
    web_common(web_cur.set & WEB_S_JSON);
    if (web_cur.app->gzip && !web_cur.local && body->len >= GZ_MIN && body->len <= GZ_MAX && (web_cur.set & (WEB_S_PACK | WEB_S_CODED | WEB_S_ETAG)) == WEB_S_PACK) {
        web_puts("Vary: Accept-Encoding\r\n");
        size_t n;
        char* z = !(web_cur.set & WEB_S_COOKIE) && !web_find("cookie") && web_gzip_ok() ? gz_pack(body->data, (size_t)body->len, &n) : NULL;
        if (z) {
            web_puts("Content-Encoding: gzip\r\n");
            web_out(status, z, n, 0, 0);
            free(z);
            return;
        }
    }
    web_out(status, body->data, (size_t)body->len, 0, 0);
}

// `bytes=a-b` bitta oralig'i. 0: e'tiborsiz (to'liq javob), 1: oraliq, -1: chegaradan tashqarida.
static int web_range(const char* p, size_t n, int64_t size, int64_t* a, int64_t* b) {
    if (n < 7 || strncasecmp(p, "bytes=", 6) || memchr(p, ',', n)) return 0;
    const char* end = p + n;
    p += 6;
    int64_t v[2] = {-1, -1};
    for (int i = 0; i < 2; i++) {
        for (; p < end && *p >= '0' && *p <= '9'; p++) {
            if (v[i] < 0) v[i] = 0;
            if (v[i] > INT64_MAX / 10 - 1) return 0;
            v[i] = v[i] * 10 + (*p - '0');
        }
        if (i == 0 && (p == end || *p++ != '-')) return 0;
    }
    if (p != end || (v[0] < 0 && v[1] < 0) || (v[0] >= 0 && v[1] >= 0 && v[1] < v[0])) return 0;
    if (v[0] < 0) {
        if (v[1] == 0 || size == 0) return -1;
        *a = v[1] >= size ? 0 : size - v[1];
        *b = size - 1;
        return 1;
    }
    if (v[0] >= size) return -1;
    *a = v[0];
    *b = v[1] < 0 || v[1] >= size ? size - 1 : v[1];
    return 1;
}

// `web_static_file` yoki `web_open` ochgan faylni yuboradi.
static void web_send_file(int64_t status) {
    char tag[64], b[200];
    int64_t size = web_cur.st.st_size, from = 0, to = size - 1;
    bool pack = web_cur.open && web_cur.app->gzip && !web_cur.local && status == 200 && size >= GZ_MIN && size <= GZ_MAX && !(web_cur.set & (WEB_S_CODED | WEB_S_ETAG)) &&
                gz_type(web_cur.mime);
    GzData* z = pack && !web_find("range") && web_gzip_ok() ? gz_file(web_cur.file - 1, &web_cur.st) : NULL;
    if (pack) web_puts("Vary: Accept-Encoding\r\n");
    if (status == 200 && !(web_cur.set & WEB_S_CACHE) && web_asset_fresh()) {
        web_puts("Cache-Control: public, max-age=31536000, immutable\r\n");
        web_cur.set |= WEB_S_CACHE;
    }
    size_t nt = (size_t)snprintf(tag, sizeof tag, "\"%llx%09lx-%llx%s\"", (unsigned long long)web_cur.st.st_mtim.tv_sec, web_cur.st.st_mtim.tv_nsec, (unsigned long long)size, z ? "-gz" : "");
    bool get = !strcmp(web_cur.method->data, "GET");
    bool plain = status == 200 && !(web_cur.set & WEB_S_ETAG) && (get || !strcmp(web_cur.method->data, "HEAD"));
    WebHead* match = plain ? web_find("if-none-match") : NULL;
    web_common(false);
    if (plain) web_puts("Accept-Ranges: bytes\r\n");
    if (!(web_cur.set & WEB_S_ETAG)) {
        web_puts("ETag: ");
        web_puts(tag);
        web_puts("\r\n");
    }
    if (match && (memmem(match->value, match->nvalue, tag, nt) || web_same(match->value, match->nvalue, "*"))) {
        gz_drop(z);
        web_out(304, "", 0, 0, 0);
        return;
    }
    WebHead *range = plain && get ? web_find("range") : NULL, *cond = web_find("if-range");
    // Bo'laklab yuklash orasida fayl o'zgargan bo'lsa, boshidan yuboriladi.
    if (range && cond && !web_same(cond->value, cond->nvalue, tag)) range = NULL;
    int r = range ? web_range(range->value, range->nvalue, size, &from, &to) : 0;
    if (r < 0) {
        ht_add(&web_cur.out, b, (size_t)snprintf(b, sizeof b, "Content-Range: bytes */%lld\r\n", (long long)size));
        web_out(416, "", 0, 0, 0);
        return;
    }
    if (r > 0) {
        ht_add(&web_cur.out, b, (size_t)snprintf(b, sizeof b, "Content-Range: bytes %lld-%lld/%lld\r\n", (long long)from, (long long)to, (long long)size));
        status = 206;
    }
    if (!(web_cur.set & WEB_S_TYPE)) {
        web_puts("Content-Type: ");
        web_puts(web_cur.mime);
        web_puts("\r\n");
    }
    if (z) {
        web_puts("Content-Encoding: gzip\r\n");
        web_out(status, z->p, z->len, 0, 0);
        gz_drop(z);
        return;
    }
    int file = web_cur.file;
    web_cur.file = 0;
    web_out(status, "", (size_t)(to - from + 1), file, from);
}

// CORS oldindan so'rovi: middleware'gacha javob beriladi, unda cookie bo'lmaydi.
static void web_send_preflight(void) {
    web_puts("Access-Control-Allow-Methods: ");
    web_puts(web_cur.allow[0] ? web_cur.allow : "OPTIONS");
    web_puts("\r\nAccess-Control-Max-Age: 7200\r\n");
    WebHead* h = web_find("access-control-request-headers");
    if (h && h->nvalue < 1000) {
        web_puts("Access-Control-Allow-Headers: ");
        ht_add(&web_cur.out, h->value, h->nvalue);
        web_puts("\r\n");
    }
    web_common(false);
    web_out(204, "", 0, 0, 0);
}

// ---- Yuklangan fayllar ----

static bool web_is_file(WebPart* p, RvStr* name) {
    // Fayl tanlanmasa, brauzer nomsiz bo'sh qism yuboradi.
    return p->file && (p->file->len || p->n) && eq_str(p->name, name);
}
// `name` li `nth`-fayl qismining raqami yoki -1.
static int64_t web_upload(int64_t id, RvStr* name, int64_t nth) {
    if (!web_form_ready(id)) return -1;
    for (int i = 0; i < web_cur.nparts; i++) {
        if (web_is_file(&web_cur.parts[i], name) && nth-- == 0) return i;
    }
    return -1;
}
static RvStr* web_upload_name(int64_t i) { return retain_str(web_cur.parts[i].file); }
static RvStr* web_upload_type(int64_t i) { return retain_str(web_cur.parts[i].type); }
static int64_t web_upload_size(int64_t i) { return (int64_t)web_cur.parts[i].n; }
static WebPart* web_upload_at(int64_t id, int64_t i) { return web_form_ready(id) && i >= 0 && i < web_cur.nparts ? &web_cur.parts[i] : NULL; }
static RvStr* web_upload_text(int64_t id, int64_t i) {
    WebPart* p = web_upload_at(id, i);
    return p ? rv_from_bytes(p->p, (int64_t)p->n) : retain_str(RV_EMPTY);
}

static RvStr* web_upload_part(int64_t id, int64_t i, int64_t from, int64_t len) {
    WebPart* p = web_upload_at(id, i);
    if (!p || from < 0 || len <= 0 || (size_t)from >= p->n) return retain_str(RV_EMPTY);
    return rv_str_of(p->p + from, (size_t)len > p->n - (size_t)from ? (int64_t)p->n - from : len);
}

// Fayl turi uning boshidagi baytlardan: mijoz yozgan nom va turga ishonib bo'lmaydi. Noma'lum bo'lsa, bo'sh.
static RvStr* web_sniff(RvStr* s) {
    static const struct {
        int at, n;
        const char *sign, *type;
    } all[] = {{0, 8, "\x89PNG\r\n\x1a\n", "image/png"}, {0, 3, "\xff\xd8\xff", "image/jpeg"}, {0, 6, "GIF87a", "image/gif"}, {0, 6, "GIF89a", "image/gif"},
               {8, 4, "WEBP", "image/webp"},            {8, 4, "WAVE", "audio/wav"},          {0, 5, "%PDF-", "application/pdf"},
               {0, 4, "PK\x03\x04", "application/zip"}, {0, 4, "PK\x05\x06", "application/zip"}, {0, 2, "\x1f\x8b", "application/gzip"},
               {4, 8, "ftypavif", "image/avif"},        {4, 8, "ftypheic", "image/heic"},     {4, 8, "ftypM4A ", "audio/mp4"},
               {4, 8, "ftypqt  ", "video/quicktime"},   {4, 4, "ftyp", "video/mp4"},          {0, 4, "\x1a\x45\xdf\xa3", "video/webm"},
               {0, 4, "OggS", "audio/ogg"},             {0, 3, "ID3", "audio/mpeg"},          {0, 2, "\xff\xfb", "audio/mpeg"}};
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) {
        if (s->len < all[i].at + all[i].n || memcmp(s->data + all[i].at, all[i].sign, (size_t)all[i].n)) continue;
        if (all[i].at == 8 && memcmp(s->data, "RIFF", 4)) continue;
        return rv_str_of(all[i].type, (int64_t)strlen(all[i].type));
    }
    return retain_str(RV_EMPTY);
}

// Tasodifiy nom bilan saqlaydi: mijoz bergan nom yo'lga aralashmaydi. Yangi nomni qaytaradi.
static RvStr* web_upload_save(int64_t id, int64_t i, RvStr* dir, RvStr* ext) {
    WebPart* p = web_upload_at(id, i);
    if (!p) return retain_str(RV_EMPTY);
    uint8_t r[16];
    char name[64], full[4200];
    if (!cr_random(r, sizeof r)) {
        rv_fail("", "tasodifiy son olinmadi");
        return retain_str(RV_EMPTY);
    }
    for (int k = 0; k < 16; k++) snprintf(name + 2 * k, 3, "%02x", r[k]);
    snprintf(name + 32, sizeof name - 32, "%s", ext->data);
    if (snprintf(full, sizeof full, "%s/%s", dir->data, name) >= (int)sizeof full) {
        rv_fail(dir->data, strerror(ENAMETOOLONG));
        return retain_str(RV_EMPTY);
    }
    if (mkdir(dir->data, 0755) && errno != EEXIST) {
        rv_fail(dir->data, strerror(errno));
        return retain_str(RV_EMPTY);
    }
    int fd = open(full, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0644);
    size_t done = 0;
    while (fd >= 0 && done < p->n) {
        ssize_t k = write(fd, p->p + done, p->n - done);
        if (k < 0 && errno == EINTR) continue;
        if (k < 0) break;
        done += (size_t)k;
    }
    int e = errno;
    if (fd >= 0 && close(fd) && done == p->n) {
        e = errno;
        done = 0;
    }
    if (fd < 0 || done < p->n) {
        if (fd >= 0) unlink(full);
        rv_fail(full, strerror(e));
        return retain_str(RV_EMPTY);
    }
    return rv_str_of(name, (int64_t)strlen(name));
}

// ---- Urinishlar cheklovi ----

#define WEB_LIMITS (1 << 16)
static struct {
    uint64_t key;
    int64_t until;
    int64_t count;
} web_limits[WEB_LIMITS];

// `key` bo'yicha `secs` soniyada ko'pi bilan `n` marta true qaytaradi.
static bool web_limit(RvStr* key, int64_t n, int64_t secs) {
    static uint8_t salt[16];
    static bool ready;
    uint8_t h[32];
    int64_t now = ht_now();
    HtBuf b = {0};
    web_lock();
    if (!ready) ready = cr_random(salt, sizeof salt);
    ht_add(&b, (char*)salt, sizeof salt);
    ht_add(&b, key->data, (size_t)key->len);
    cr_sha256((uint8_t*)b.p, b.len, h);
    free(b.p);
    uint64_t k;
    memcpy(&k, h, 8);
    k |= 1;
    // To'la bo'lsa, eng kam uringan o'chiriladi: hujumchining o'z yozuvi saqlanib qoladi.
    int64_t at = -1, worst = -1;
    for (int64_t i = 0; i < 8; i++) {
        int64_t j = (int64_t)((k >> 16) + (uint64_t)i) & (WEB_LIMITS - 1);
        if (web_limits[j].key == k) {
            at = j;
            break;
        }
        int64_t c = web_limits[j].until <= now ? 0 : web_limits[j].count;
        if (worst < 0 || c < (web_limits[worst].until <= now ? 0 : web_limits[worst].count)) worst = j;
    }
    if (at < 0 || web_limits[at].until <= now) {
        if (at < 0) at = worst;
        web_limits[at].key = k;
        web_limits[at].count = 0;
        web_limits[at].until = now + (secs < 1000000000 ? secs : 1000000000) * 1000;
    }
    bool ok = web_limits[at].count < n;
    if (ok) web_limits[at].count++;
    web_unlock();
    return ok;
}

// Cookie qiymati: ruxsat etilmagan belgilar `%XX` bo'ladi.
static RvStr* web_escape(RvStr* s) {
    RvStr* b = retain_str(RV_EMPTY);
    for (int64_t i = 0; i < s->len; i++) {
        uint8_t c = (uint8_t)s->data[i];
        char x[4];
        if (c > 32 && c < 127 && !strchr("\",;\\%?#", c)) rv_putc(&b, (char)c);
        else rv_put(&b, x, snprintf(x, sizeof x, "%%%02X", c));
    }
    return b;
}
static bool web_token(RvStr* s) { return ht_token(s->data, (size_t)s->len); }
static RvStr* web_html(RvStr* s) {
    RvStr* b = retain_str(RV_EMPTY);
    for (int64_t i = 0; i < s->len; i++) {
        char c = s->data[i];
        const char* e = c == '<' ? "&lt;" : c == '>' ? "&gt;" : c == '&' ? "&amp;" : c == '"' ? "&quot;" : c == '\'' ? "&#39;" : NULL;
        if (e) rv_puts(&b, e);
        else rv_putc(&b, c);
    }
    return b;
}

// ---- Metrika ----

static void web_say(RvStr** b, const char* fmt, ...) __attribute__((format(printf, 2, 3)));
static void web_say(RvStr** b, const char* fmt, ...) {
    char t[256];
    va_list a;
    va_start(a, fmt);
    vsnprintf(t, sizeof t, fmt, a);
    va_end(a);
    rv_puts(b, t);
}
// Prometheus yorlig'i: `\`, `"` va yangi qator ekranlanadi.
static void web_labels(RvStr** b, const WebRoute* r) {
    rv_puts(b, "{method=\"");
    rv_puts(b, r ? r->method : "");
    rv_puts(b, "\",route=\"");
    for (const char* p = r ? r->text : ""; *p; p++) {
        if (*p == '"' || *p == '\\') rv_putc(b, '\\');
        if (*p == '\n') rv_puts(b, "\\n");
        else rv_putc(b, *p);
    }
    rv_putc(b, '"');
}
static bool web_sum(WebStat* from, WebStat* to) {
    *to = (WebStat){0};
    uint64_t all = 0;
    for (int k = 0; from && k < WEB_SHARDS; k++) {
        for (int i = 0; i < 5; i++) to->code[i] += __atomic_load_n(&from[k].code[i], __ATOMIC_RELAXED);
        for (int i = 0; i <= WEB_LE; i++) to->le[i] += __atomic_load_n(&from[k].le[i], __ATOMIC_RELAXED);
        to->ns += __atomic_load_n(&from[k].ns, __ATOMIC_RELAXED);
    }
    for (int i = 0; i < 5; i++) all += to->code[i];
    return all;
}
static void web_process(RvStr** b) {
    char t[1024];
    FILE* f = fopen("/proc/self/stat", "re");
    size_t n = f ? fread(t, 1, sizeof t - 1, f) : 0;
    if (f) fclose(f);
    t[n] = 0;
    // Dastur nomida qavs va bo'sh joy bo'lishi mumkin: oxirgi qavsdan keyin sanaladi.
    char* p = strrchr(t, ')');
    unsigned long long user, sys, start;
    long pages;
    if (!p || sscanf(p + 2, "%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %llu %llu %*d %*d %*d %*d %*d %*d %llu %*u %ld", &user, &sys, &start, &pages) != 4) return;
    double hz = (double)sysconf(_SC_CLK_TCK);
    struct timespec now, up;
    clock_gettime(CLOCK_REALTIME, &now);
    clock_gettime(CLOCK_BOOTTIME, &up);
    double began = (double)now.tv_sec - (double)up.tv_sec + (double)start / hz;
    web_say(b, "# HELP process_cpu_seconds_total Protsessor vaqti.\n# TYPE process_cpu_seconds_total counter\nprocess_cpu_seconds_total %.2f\n", (double)(user + sys) / hz);
    web_say(b, "# HELP process_resident_memory_bytes Band xotira.\n# TYPE process_resident_memory_bytes gauge\nprocess_resident_memory_bytes %lld\n", (long long)pages * sysconf(_SC_PAGESIZE));
    web_say(b, "# HELP process_start_time_seconds Ishga tushgan vaqt.\n# TYPE process_start_time_seconds gauge\nprocess_start_time_seconds %.0f\n", began);
}
// Joriy so'rov ilovasining hisobi, Prometheus matni ko'rinishida.
static RvStr* web_metrics(void) {
    RvStr* b = retain_str(RV_EMPTY);
    WebApp* a = web_cur.active ? web_cur.app : web_home;
    if (!a) return b;
    size_t n = (size_t)a->nroutes + 1;
    WebStat* all = aligned_alloc(64, n * sizeof *all);
    if (!all) rv_oom();
    bool* any = rv_alloc(n);
#define WEB_AT(i) ((i) < (size_t)a->nroutes ? a->routes[i] : NULL)
    for (size_t i = 0; i < n; i++) any[i] = web_sum(__atomic_load_n(WEB_AT(i) ? &WEB_AT(i)->stat : &a->lost, __ATOMIC_ACQUIRE), &all[i]);
    rv_puts(&b, "# HELP http_requests_total Javob berilgan so'rovlar.\n# TYPE http_requests_total counter\n");
    for (size_t i = 0; i < n; i++) {
        for (int c = 0; any[i] && c < 5; c++) {
            if (!all[i].code[c]) continue;
            rv_puts(&b, "http_requests_total");
            web_labels(&b, WEB_AT(i));
            web_say(&b, ",status=\"%dxx\"} %llu\n", c + 1, (unsigned long long)all[i].code[c]);
        }
    }
    rv_puts(&b, "# HELP http_request_duration_seconds Javob vaqti.\n# TYPE http_request_duration_seconds histogram\n");
    for (size_t i = 0; i < n; i++) {
        uint64_t sum = 0;
        for (int k = 0; any[i] && k <= WEB_LE; k++) {
            sum += all[i].le[k];
            rv_puts(&b, "http_request_duration_seconds_bucket");
            web_labels(&b, WEB_AT(i));
            if (k < WEB_LE) web_say(&b, ",le=\"%g\"} %llu\n", web_le[k], (unsigned long long)sum);
            else web_say(&b, ",le=\"+Inf\"} %llu\n", (unsigned long long)sum);
        }
        if (!any[i]) continue;
        rv_puts(&b, "http_request_duration_seconds_sum");
        web_labels(&b, WEB_AT(i));
        web_say(&b, "} %.9f\n", (double)all[i].ns / 1e9);
        rv_puts(&b, "http_request_duration_seconds_count");
        web_labels(&b, WEB_AT(i));
        web_say(&b, "} %llu\n", (unsigned long long)sum);
    }
#undef WEB_AT
    free(all);
    free(any);
    web_lock();
    int workers = a->workers, sockets = a->sockets;
    web_unlock();
    int idle = workers;
    if (a->ht) {
        ht_lock(a->ht);
        idle = a->ht->waiting;
        ht_unlock(a->ht);
    }
    web_say(&b, "# HELP http_workers Ishchi oqimlar.\n# TYPE http_workers gauge\nhttp_workers{state=\"busy\"} %d\nhttp_workers{state=\"idle\"} %d\n", workers > idle ? workers - idle : 0, idle);
    web_say(&b, "# HELP websocket_connections Ochiq WebSocket va oqimlar.\n# TYPE websocket_connections gauge\nwebsocket_connections %d\n", sockets);
    web_process(&b);
    return b;
}
