// ---- time ----
#include <fcntl.h>
#include <pthread.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define time_error rv_error

// Zona qoidalari TZif fayldan (RFC 9636) o'qiladi: `localtime_r` faqat bitta zonani biladi, `setenv("TZ")` esa oqimlarda xavfli.
#define TM_NONE INT64_MIN
#define TM_FILE_MAX 65536
#define TM_NAME_MAX 128
#define TM_CACHE 8

// Yiliga bir marta bo'ladigan o'tish: 'J' (29-fevral sanalmaydigan kun), 'N' (yil kuni, noldan), 'M' (oy, hafta, hafta kuni).
typedef struct {
    char kind;
    int m, w, d, time;
} TmDay;
typedef struct {
    bool on, dst;
    int std_off, dst_off;
    TmDay start, end;
} TmRule;
typedef struct {
    char name[TM_NAME_MAX + 1];
    TmRule rule;  // oxirgi o'tishdan keyin
    int n;
    int32_t* off;  // n + 1 ta: off[i] farq at[i] gacha, off[n] oxirgi o'tishdan keyin
    int64_t at[];
} TmZone;
typedef struct {
    TmZone* zone[TM_CACHE];
    unsigned next;
} TmCache;
static _Thread_local TmCache* tm_cache;
static pthread_key_t tm_key;
static pthread_once_t tm_once = PTHREAD_ONCE_INIT;

static int64_t time_now(void) { return (int64_t)time(NULL); }

static int64_t tm_be(const uint8_t* p, int n) {
    uint64_t v = p[0] & 0x80 ? UINT64_MAX : 0;
    for (int i = 0; i < n; i++) v = v << 8 | p[i];
    return (int64_t)v;
}
static bool tm_leap(int64_t y) { return y % 4 == 0 && (y % 100 != 0 || y % 400 == 0); }
// 1970-01-01 dan `y` yilning 1-yanvarigacha kunlar.
static int64_t tm_year(int64_t y) {
    int64_t p = y - 1 + 400 * 1000;
    return p * 365 + p / 4 - p / 100 + p / 400 - 719162 - 146097 * 1000;
}

// ---- POSIX TZ satri: `EST5EDT,M3.2.0,M11.1.0`, `<+05>-5` ----
static bool tm_num(const char** p, int lo, int hi, int* out) {
    int v = 0, k = 0;
    for (; **p >= '0' && **p <= '9' && k < 4; k++) v = v * 10 + *(*p)++ - '0';
    *out = v;
    return k > 0 && v >= lo && v <= hi;
}
static bool tm_hms(const char** p, int hours, int* out) {
    int sign = **p == '-' ? -1 : 1, h, m = 0, s = 0;
    if (**p == '-' || **p == '+') ++*p;
    if (!tm_num(p, 0, hours, &h)) return false;
    if (**p == ':') {
        ++*p;
        if (!tm_num(p, 0, 59, &m)) return false;
        if (**p == ':') {
            ++*p;
            if (!tm_num(p, 0, 59, &s)) return false;
        }
    }
    *out = sign * (h * 3600 + m * 60 + s);
    return true;
}
static bool tm_alpha(char c) { return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'); }
static bool tm_abbr(const char** p) {
    const char* q = *p;
    bool quoted = *q == '<';
    if (quoted) q++;
    const char* from = q;
    while (tm_alpha(*q) || (quoted && ((*q >= '0' && *q <= '9') || *q == '+' || *q == '-'))) q++;
    if (q - from < 3 || (quoted && *q != '>')) return false;
    *p = q + quoted;
    return true;
}
static bool tm_day(const char** p, TmDay* r) {
    *r = (TmDay){.time = 7200};
    if (*(*p)++ != ',') return false;
    if (**p == 'M') {
        r->kind = 'M';
        ++*p;
        if (!tm_num(p, 1, 12, &r->m) || *(*p)++ != '.') return false;
        if (!tm_num(p, 1, 5, &r->w) || *(*p)++ != '.') return false;
        if (!tm_num(p, 0, 6, &r->d)) return false;
    } else {
        r->kind = **p == 'J' ? 'J' : 'N';
        if (**p == 'J') ++*p;
        if (!tm_num(p, r->kind == 'J', 365, &r->d)) return false;
    }
    if (**p != '/') return true;
    ++*p;
    return tm_hms(p, 167, &r->time);
}
static bool tm_rule(const char* p, TmRule* r) {
    *r = (TmRule){.on = true};
    if (!tm_abbr(&p) || !tm_hms(&p, 24, &r->std_off)) return false;
    r->std_off = -r->std_off;
    if (!*p) return true;
    if (!tm_abbr(&p)) return false;
    r->dst = true;
    r->dst_off = r->std_off + 3600;
    if (*p && *p != ',') {
        if (!tm_hms(&p, 24, &r->dst_off)) return false;
        r->dst_off = -r->dst_off;
    }
    // Qoidasiz `EST5EDT` ni glibc ham shunday tushunadi.
    if (!*p) p = ",M3.2.0,M11.1.0";
    return tm_day(&p, &r->start) && tm_day(&p, &r->end) && !*p;
}
// Qoidaning `y` yildagi o'tish vaqti, devor soatida.
static int64_t tm_when(const TmDay* r, int64_t y) {
    static const int before[] = {0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365};
    int64_t day = tm_year(y);
    bool leap = tm_leap(y);
    if (r->kind == 'J') {
        day += r->d - 1 + (leap && r->d >= 60);
    } else if (r->kind == 'N') {
        day += r->d;
    } else {
        int64_t next = day + before[r->m] + (leap && r->m >= 2);
        day += before[r->m - 1] + (leap && r->m > 2);
        // 1970-01-01 payshanba (4).
        day += ((r->d - (day + 4)) % 7 + 7) % 7 + (r->w - 1) * 7;
        if (day >= next) day -= 7;
    }
    return day * 86400 + r->time;
}
static int tm_rule_off(const TmRule* r, int64_t x, bool wall) {
    if (!r->dst) return r->std_off;
    int64_t y = x / 31556952 + 1970, best = INT64_MIN;
    while (tm_year(y) * 86400 > x) y--;
    while (tm_year(y + 1) * 86400 <= x) y++;
    int off = r->std_off, most = r->std_off > r->dst_off ? r->std_off : r->dst_off;
    // Oxirgi bo'lib o'tgani. Teng bo'lsa keyingi yilning boshlanishi yutadi: yil bo'yi yozgi vaqt shunday yoziladi.
    for (int64_t i = y - 1; i <= y + 1; i++) {
        int64_t s = tm_when(&r->start, i) - r->std_off, e = tm_when(&r->end, i) - r->dst_off;
        int64_t key = x - (wall ? most : 0);
        if (s <= key && s >= best) best = s, off = r->dst_off;
        if (e <= key && e >= best && e != s) best = e, off = r->std_off;
    }
    return off;
}

// ---- TZif ----
typedef struct {
    int64_t isut, isstd, leap, time, type, chars;
} TmHead;
static bool tm_head(const uint8_t* p, size_t n, TmHead* h) {
    if (n < 44 || memcmp(p, "TZif", 4) != 0) return false;
    int64_t v[6];
    for (int i = 0; i < 6; i++) {
        v[i] = tm_be(p + 20 + i * 4, 4);
        if (v[i] < 0 || v[i] > TM_FILE_MAX) return false;
    }
    *h = (TmHead){v[0], v[1], v[2], v[3], v[4], v[5]};
    return true;
}
static size_t tm_body(const TmHead* h, int w) {
    return (size_t)(h->time * (w + 1) + h->type * 6 + h->chars + h->leap * (w + 4) + h->isstd + h->isut);
}
static TmZone* tm_new(const char* name, int n) {
    TmZone* z = rv_alloc(sizeof *z + (size_t)n * sizeof(int64_t) + ((size_t)n + 1) * sizeof(int32_t));
    memset(z, 0, sizeof *z);
    snprintf(z->name, sizeof z->name, "%s", name);
    z->n = n;
    z->off = (int32_t*)(z->at + n);
    z->off[0] = 0;
    return z;
}
// `p` ning oxirida nol bayt bor. Fayl buzuq bo'lsa NULL: har son ishlatishdan oldin tekshiriladi.
static TmZone* tm_parse(const char* name, const uint8_t* p, size_t n) {
    TmHead h;
    int w = 4;
    if (!tm_head(p, n, &h)) return NULL;
    bool v2 = p[4] >= '2';
    if (v2) {
        size_t skip = 44 + tm_body(&h, 4);
        if (skip > n || !tm_head(p + skip, n - skip, &h)) return NULL;
        p += skip;
        n -= skip;
        w = 8;
    }
    size_t body = tm_body(&h, w);
    // `right/` zonalari sakrama soniyani sanaydi, Unix vaqti esa sanamaydi.
    if (h.type < 1 || h.type > 256 || h.leap != 0 || body > n - 44) return NULL;
    p += 44;
    const uint8_t *idx = p + h.time * w, *types = idx + h.time;
    for (int64_t i = 0; i < h.type; i++) {
        int64_t off = tm_be(types + i * 6, 4);
        if (off < -93599 || off > 93599) return NULL;
    }
    TmZone* z = tm_new(name, (int)h.time);
    z->off[0] = (int32_t)tm_be(types, 4);
    for (int64_t i = 0; i < h.time; i++) {
        int64_t at = tm_be(p + i * w, w);
        // Chegara keyingi qo'shishlar to'lib ketmasligi uchun.
        if (idx[i] >= h.type || at < -((int64_t)1 << 60) || at > (int64_t)1 << 60 || (i > 0 && at <= z->at[i - 1])) goto bad;
        z->at[i] = at;
        z->off[i + 1] = (int32_t)tm_be(types + idx[i] * 6, 4);
    }
    if (v2) {
        const char* f = (const char*)p + body;
        size_t left = n - 44 - body;
        const char* end = left > 1 && *f == '\n' ? memchr(f + 1, '\n', left - 1) : NULL;
        char tz[256];
        if (!end || (size_t)(end - f) > sizeof tz) goto bad;
        size_t k = (size_t)(end - f - 1);
        memcpy(tz, f + 1, k);
        tz[k] = 0;
        if (k && (strlen(tz) != k || !tm_rule(tz, &z->rule))) goto bad;
    }
    return z;
bad:
    free(z);
    return NULL;
}
// Fayl yo'q bo'lsa `*found` false bo'lib qoladi.
static TmZone* tm_load(const char* name, const char* path, bool* found) {
    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return NULL;
    struct stat st;
    TmZone* z = NULL;
    if (fstat(fd, &st) == 0 && S_ISREG(st.st_mode)) {
        *found = true;
        uint8_t* b = rv_alloc(TM_FILE_MAX + 1);
        size_t n = 0;
        ssize_t k;
        while (n <= TM_FILE_MAX && ((k = read(fd, b + n, TM_FILE_MAX + 1 - n)) > 0 || (k < 0 && errno == EINTR)))
            if (k > 0) n += (size_t)k;
        if (n <= TM_FILE_MAX) z = tm_parse(name, b, n);
        free(b);
    }
    close(fd);
    return z;
}
static TmZone* tm_open(const char* name, bool* found) {
    static const char* const dirs[] = {"/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo", "/etc/zoneinfo"};
    const char* own = getenv("TZDIR");
    char path[4096];
    for (size_t i = 0; i < (own && *own ? 1 : sizeof dirs / sizeof *dirs) && !*found; i++) {
        int k = snprintf(path, sizeof path, "%s/%s", own && *own ? own : dirs[i], name);
        if (k < 0 || (size_t)k >= sizeof path) continue;
        TmZone* z = tm_load(name, path, found);
        if (z) return z;
    }
    return NULL;
}
// Nom foydalanuvchidan keladi: har bo'lagi harf, raqam, `_ - +` va nuqtadan iborat, nuqta bilan boshlanmaydi.
static bool tm_name_ok(const char* s, size_t n) {
    if (n == 0 || n > TM_NAME_MAX) return false;
    for (size_t i = 0; i < n; i++) {
        char c = s[i];
        bool first = i == 0 || s[i - 1] == '/';
        if (tm_alpha(c) || (c >= '0' && c <= '9') || c == '_' || c == '-' || c == '+') continue;
        if (first || (c != '.' && c != '/')) return false;
    }
    return s[n - 1] != '/';
}

// ---- Kesh: har oqimniki alohida ----
static void tm_free(void* p) {
    TmCache* c = p;
    for (int i = 0; i < TM_CACHE; i++) free(c->zone[i]);
    free(c);
    tm_cache = NULL;
}
static void tm_init(void) { pthread_key_create(&tm_key, tm_free); }
static TmZone* tm_cached(const char* name) {
    if (!tm_cache) {
        pthread_once(&tm_once, tm_init);
        tm_cache = rv_alloc(sizeof *tm_cache);
        memset(tm_cache, 0, sizeof *tm_cache);
        pthread_setspecific(tm_key, tm_cache);
    }
    for (int i = 0; i < TM_CACHE && tm_cache->zone[i]; i++)
        if (strcmp(tm_cache->zone[i]->name, name) == 0) return tm_cache->zone[i];
    return NULL;
}
static TmZone* tm_keep(TmZone* z) {
    TmZone** at = &tm_cache->zone[tm_cache->next++ % TM_CACHE];
    free(*at);
    return *at = z;
}

// `wall` da `x` devor soati: takrorlangan soatda birinchi farq, sakralgan soatda sakrashdan oldingi farq chiqadi.
static int64_t tm_offset(const TmZone* z, int64_t x, bool wall) {
    int lo = 0, hi = z->n;
    while (lo < hi) {
        int mid = lo + (hi - lo) / 2;
        int32_t a = z->off[mid], b = z->off[mid + 1];
        if (z->at[mid] + (wall ? (a > b ? a : b) : 0) <= x)
            lo = mid + 1;
        else
            hi = mid;
    }
    return lo == z->n && z->rule.on ? tm_rule_off(&z->rule, x, wall) : z->off[lo];
}

static int64_t time_offset(RvStr* zone, int64_t x, bool wall) {
    if (!tm_name_ok(zone->data, (size_t)zone->len)) {
        rv_fail("", "vaqt zonasi nomi noto'g'ri");
        return TM_NONE;
    }
    TmZone* z = tm_cached(zone->data);
    if (!z) {
        bool found = false;
        z = tm_open(zone->data, &found);
        if (!z) {
            rv_fail(zone->data, found ? "vaqt zonasi fayli buzuq" : "bunday vaqt zonasi yo'q");
            return TM_NONE;
        }
        tm_keep(z);
    }
    return tm_offset(z, x, wall);
}

// Tizim zonasi keshda bo'sh nom bilan turadi. Hech narsa topilmasa UTC.
static int64_t time_local_offset(int64_t x) {
    TmZone* z = tm_cached("");
    if (!z) {
        const char* tz = getenv("TZ");
        bool found = false;
        if (tz && *tz == ':') tz++;
        if (!tz) {
            z = tm_load("", "/etc/localtime", &found);
        } else if (*tz == '/') {
            z = tm_load("", tz, &found);
        } else if (*tz) {
            if (tm_name_ok(tz, strlen(tz))) z = tm_open(tz, &found);
            TmRule r;
            if (!z && tm_rule(tz, &r)) {
                z = tm_new("", 0);
                z->rule = r;
            }
        }
        if (!z) z = tm_new("", 0);
        z->name[0] = 0;
        tm_keep(z);
    }
    return tm_offset(z, x, false);
}
