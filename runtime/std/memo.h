// ---- memo ----
#include <pthread.h>
#include <time.h>

// Kalit bo'yicha 16 bo'lak: oqimlar bitta qulfda to'planib qolmaydi. Har bo'lakda zanjirli jadval va LRU ro'yxati.
#define MM_PARTS 16
typedef struct MmItem {
    struct MmItem *next, *newer, *older;
    uint64_t hash;
    double until;  // 0: muddatsiz
    size_t klen, vlen;
    char data[];  // kalit, keyin qiymat
} MmItem;
typedef struct {
    pthread_mutex_t lock;
    MmItem** slots;
    size_t cap, n, bytes;
    MmItem *newest, *oldest;
    char pad[64];
} MmPart;
static MmPart mm_parts[MM_PARTS] = {[0 ... MM_PARTS - 1] = {.lock = PTHREAD_MUTEX_INITIALIZER}};
static size_t mm_limit = (64 << 20) / MM_PARTS;
static _Thread_local bool mm_found;

static double mm_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec * 1e-9;
}
static uint64_t mm_hash(const char* p, size_t n) {
    uint64_t h = 0xcbf29ce484222325u;
    for (size_t i = 0; i < n; i++) h = (h ^ (uint8_t)p[i]) * 0x100000001b3u;
    h ^= h >> 32;
    h *= 0xd6e8feb86659fd93u;
    return h ^ h >> 32;
}
static size_t mm_size(const MmItem* x) { return sizeof *x + x->klen + x->vlen + 2 * sizeof(void*); }
static MmPart* mm_lock(uint64_t h) {
    MmPart* p = &mm_parts[h >> 60];
    pthread_mutex_lock(&p->lock);
    return p;
}
static void mm_unlink(MmPart* p, MmItem* x) {
    *(x->newer ? &x->newer->older : &p->newest) = x->older;
    *(x->older ? &x->older->newer : &p->oldest) = x->newer;
}
static void mm_front(MmPart* p, MmItem* x) {
    x->newer = NULL;
    x->older = p->newest;
    *(p->newest ? &p->newest->newer : &p->oldest) = x;
    p->newest = x;
}
static void mm_drop(MmPart* p, MmItem* x) {
    MmItem** at = &p->slots[x->hash & (p->cap - 1)];
    while (*at != x) at = &(*at)->next;
    *at = x->next;
    mm_unlink(p, x);
    p->n--;
    p->bytes -= mm_size(x);
    free(x);
}
// Muddati o'tgani topilmagan hisoblanadi va shu yerda o'chadi.
static MmItem* mm_find(MmPart* p, uint64_t h, RvStr* key) {
    if (!p->cap) return NULL;
    MmItem* x = p->slots[h & (p->cap - 1)];
    while (x && (x->hash != h || x->klen != (size_t)key->len || memcmp(x->data, key->data, x->klen) != 0)) x = x->next;
    if (x && x->until && x->until <= mm_now()) {
        mm_drop(p, x);
        return NULL;
    }
    return x;
}
static void mm_trim(MmPart* p, size_t most) {
    while (p->bytes > most && p->oldest) mm_drop(p, p->oldest);
}
static void mm_insert(MmPart* p, uint64_t h, RvStr* key, const char* v, size_t n, double until) {
    if (p->n >= p->cap) {
        size_t cap = p->cap ? p->cap * 2 : 64;
        MmItem** s = rv_alloc(cap * sizeof *s);
        memset(s, 0, cap * sizeof *s);
        for (MmItem* x = p->newest; x; x = x->older) {
            x->next = s[x->hash & (cap - 1)];
            s[x->hash & (cap - 1)] = x;
        }
        free(p->slots);
        p->slots = s;
        p->cap = cap;
    }
    MmItem* x = rv_alloc(sizeof *x + (size_t)key->len + n);
    *x = (MmItem){.hash = h, .until = until, .klen = (size_t)key->len, .vlen = n};
    memcpy(x->data, key->data, x->klen);
    memcpy(x->data + x->klen, v, n);
    // Bo'lakka sig'maydigani saqlanmaydi: u hammani siqib chiqarar edi.
    size_t most = __atomic_load_n(&mm_limit, __ATOMIC_RELAXED);
    if (mm_size(x) > most) {
        free(x);
        return;
    }
    mm_trim(p, most - mm_size(x));
    x->next = p->slots[h & (p->cap - 1)];
    p->slots[h & (p->cap - 1)] = x;
    mm_front(p, x);
    p->n++;
    p->bytes += mm_size(x);
}
static double mm_until(double seconds) { return seconds > 0 ? mm_now() + seconds : 0; }

static RvStr* memo_get(RvStr* key) {
    uint64_t h = mm_hash(key->data, (size_t)key->len);
    MmPart* p = mm_lock(h);
    MmItem* x = mm_find(p, h, key);
    mm_found = x != NULL;
    RvStr* s = RV_EMPTY;
    if (x) {
        if (p->newest != x) {
            mm_unlink(p, x);
            mm_front(p, x);
        }
        s = rv_str_of(x->data + x->klen, (int64_t)x->vlen);
    }
    pthread_mutex_unlock(&p->lock);
    return s;
}
static bool memo_hit(void) { return mm_found; }
static bool memo_put(RvStr* key, RvStr* value, double seconds, bool fresh) {
    uint64_t h = mm_hash(key->data, (size_t)key->len);
    MmPart* p = mm_lock(h);
    MmItem* x = mm_find(p, h, key);
    bool go = !x || !fresh;
    if (x && go) mm_drop(p, x);
    if (go) mm_insert(p, h, key, value->data, (size_t)value->len, mm_until(seconds));
    pthread_mutex_unlock(&p->lock);
    return go;
}
static bool mm_take(RvStr* key, RvStr* value) {
    uint64_t h = mm_hash(key->data, (size_t)key->len);
    MmPart* p = mm_lock(h);
    MmItem* x = mm_find(p, h, key);
    bool go = x && (!value || (x->vlen == (size_t)value->len && memcmp(x->data + x->klen, value->data, x->vlen) == 0));
    if (go) mm_drop(p, x);
    pthread_mutex_unlock(&p->lock);
    return go;
}
static bool memo_remove(RvStr* key) { return mm_take(key, NULL); }
static bool memo_remove_if(RvStr* key, RvStr* value) { return mm_take(key, value); }
static int64_t memo_add(RvStr* key, int64_t by, double seconds) {
    uint64_t h = mm_hash(key->data, (size_t)key->len);
    MmPart* p = mm_lock(h);
    MmItem* x = mm_find(p, h, key);
    double until = x ? x->until : mm_until(seconds);
    int64_t n = 0;
    char b[32];
    // Son bo'lmagan qiymat nol hisoblanadi, chegaradan oshgani chegarada qoladi.
    if (x && x->vlen < sizeof b) {
        memcpy(b, x->data + x->klen, x->vlen);
        b[x->vlen] = 0;
        n = strtoll(b, NULL, 10);
    }
    if (__builtin_add_overflow(n, by, &n)) n = by > 0 ? INT64_MAX : INT64_MIN;
    if (x) mm_drop(p, x);
    int len = snprintf(b, sizeof b, "%lld", (long long)n);
    mm_insert(p, h, key, b, (size_t)len, until);
    pthread_mutex_unlock(&p->lock);
    return n;
}
static void memo_clear(void) {
    for (int i = 0; i < MM_PARTS; i++) {
        pthread_mutex_lock(&mm_parts[i].lock);
        mm_trim(&mm_parts[i], 0);
        pthread_mutex_unlock(&mm_parts[i].lock);
    }
}
static void memo_limit(int64_t bytes) {
    size_t most = bytes > 0 ? (size_t)bytes / MM_PARTS : 0;
    __atomic_store_n(&mm_limit, most, __ATOMIC_RELAXED);
    for (int i = 0; i < MM_PARTS; i++) {
        pthread_mutex_lock(&mm_parts[i].lock);
        mm_trim(&mm_parts[i], most);
        pthread_mutex_unlock(&mm_parts[i].lock);
    }
}
