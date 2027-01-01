// WebSocket (RFC 6455), oqimli javoblar (Server-Sent Events ham) va mavzular. Har ulanish o'z oqimida ishlaydi: o'qish faqat o'sha oqimda kutadi,
// yozish istalgan oqimdan, sig'magani navbatda turadi va uni ulanish egasi yuboradi.

#include <poll.h>
#include <sys/eventfd.h>

// O'qimayotgan mijozga yig'iladigan eng katta navbat.
#define WS_QUEUE (1 << 20)
// `send` navbat shundan kichrayguncha kutadi.
#define WS_ROOM (64 << 10)
// Mijoz shuncha vaqt jim tursa ping yuboriladi, yana shuncha javob bo'lmasa ulanish uziladi (ms).
#ifndef WS_PING
#define WS_PING 20000
#endif
#define WS_STALL 10000
#define WS_LINGER 2000
#define WS_BUCKETS 4096

enum { WS_MORE, WS_TEXT = 1, WS_RAW, WS_CLOSE = 8, WS_PING_OP, WS_PONG };
// WS_BYTES: tanasi bo'laklab ketadigan javob, WS_EVENTS: shuning SSE ko'rinishi.
enum { WS_SOCKET, WS_BYTES, WS_EVENTS };

typedef struct Ws Ws;
typedef struct WsTopic {
    char* name;
    size_t n;
    Ws** who;
    int len, cap;
    struct WsTopic* next;
} WsTopic;

struct Ws {
    WebApp* app;
    int64_t id, max;
    int fd, ev, refs, mode;
    // Oqim: `chunked` HTTP/1.1 bo'laklari, `stop` server to'xtayapti.
    bool chunked, stop;
    // Yozish tomoni. `closing`: Close yuborilgan, undan keyin hech narsa yozilmaydi.
    pthread_mutex_t mu;
    HtBuf out;
    size_t sent;
    int64_t gone;
    bool dead, closing;
    // O'qish tomoni. `ready`: `msg` da to'liq xabar turibdi, `ended`: boshqa xabar bo'lmaydi.
    pthread_mutex_t rd;
    HtBuf in, msg;
    size_t at;
    bool part, ready, ended, bye;
    int64_t pinged, heard;
    // `ws_mu` ostida.
    WsTopic** topics;
    int ntopics;
};

static pthread_mutex_t ws_mu = PTHREAD_MUTEX_INITIALIZER;
// Raqam: joy va avlod. Yopilgan ulanish raqami boshqasiniki bo'lib qolmaydi.
static struct {
    Ws* w;
    uint32_t gen;
}* ws_all;
static int64_t ws_len;
static WsTopic* ws_topics[WS_BUCKETS];
static _Thread_local RvStr* ws_got;

static void ws_lock(pthread_mutex_t* m) {
    rv_guard.hold++;
    pthread_mutex_lock(m);
}
static void ws_unlock(pthread_mutex_t* m) {
    pthread_mutex_unlock(m);
    rv_guard.hold--;
}

static Ws* ws_ref(int64_t id) {
    Ws* w = NULL;
    int64_t i = id & UINT32_MAX;
    ws_lock(&ws_mu);
    if (id >= 0 && i < ws_len && ws_all[i].gen == (uint32_t)(id >> 32)) w = ws_all[i].w;
    if (w) __atomic_add_fetch(&w->refs, 1, __ATOMIC_RELAXED);
    ws_unlock(&ws_mu);
    return w;
}
static void ws_unref(Ws* w) {
    if (__atomic_sub_fetch(&w->refs, 1, __ATOMIC_ACQ_REL)) return;
    close(w->fd);
    close(w->ev);
    pthread_mutex_destroy(&w->mu);
    pthread_mutex_destroy(&w->rd);
    free(w->out.p);
    free(w->in.p);
    free(w->msg.p);
    free(w->topics);
    free(w);
}

static void ws_wake(Ws* w) {
    uint64_t one = 1;
    if (write(w->ev, &one, sizeof one) < 0) {}
}

// ---- Yozish (`mu` ostida) ----

static void ws_kill(Ws* w) {
    w->dead = true;
    w->out.len = w->sent = 0;
    // Deskriptor hali ishlatilayotgan bo'lishi mumkin: oxirgi egasi yopadi.
    shutdown(w->fd, SHUT_RDWR);
}
static void ws_flush(Ws* w) {
    while (!w->dead && w->sent < w->out.len) {
        ssize_t n = send(w->fd, w->out.p + w->sent, w->out.len - w->sent, MSG_DONTWAIT | MSG_NOSIGNAL);
        if (n >= 0) {
            w->sent += (size_t)n;
            w->gone += n;
        } else if (errno == EAGAIN || errno == EWOULDBLOCK) {
            if (w->sent > w->out.len / 2) {
                w->out.len -= w->sent;
                memmove(w->out.p, w->out.p + w->sent, w->out.len);
                w->sent = 0;
            }
            return;
        } else if (errno != EINTR) {
            ws_kill(w);
        }
    }
    w->out.len = w->sent = 0;
    // Bir martalik katta xabar xotirani band qilib turmasin.
    if (w->out.cap > WS_ROOM) {
        free(w->out.p);
        w->out = (HtBuf){0};
    }
}

// Navbat `room` dan kichrayguncha kutadi. Mijoz WS_STALL davomida hech narsa o'qimasa, uziladi.
static void ws_drain(Ws* w, size_t room) {
    int64_t gone = w->gone, until = ht_now() + WS_STALL;
    while (!w->dead && w->out.len - w->sent > room) {
        int64_t left = until - ht_now();
        if (left <= 0) {
            ws_kill(w);
            break;
        }
        ws_unlock(&w->mu);
        struct pollfd f = {.fd = w->fd, .events = POLLOUT};
        poll(&f, 1, (int)left);
        ws_lock(&w->mu);
        ws_flush(w);
        if (w->gone != gone) gone = w->gone, until = ht_now() + WS_STALL;
    }
}

static void ws_event_line(HtBuf* b, const char* field, const char* p, size_t n) {
    ht_add(b, field, strlen(field));
    ht_add(b, p, n);
    ht_add(b, "\n", 1);
}
// SSE xabari: har qator alohida `data:`, `\r` ham qator oxiri hisoblanadi.
static void ws_event(HtBuf* b, const char* p, size_t n) {
    for (const char* end = p + n;;) {
        const char* q = p;
        while (q < end && *q != '\n' && *q != '\r') q++;
        ws_event_line(b, "data: ", p, (size_t)(q - p));
        if (q == end) break;
        p = q + (*q == '\r' && q + 1 < end && q[1] == '\n' ? 2 : 1);
    }
    ht_add(b, "\n", 1);
}

// Xabarni ulanish turiga mos ko'rinishda navbatga qo'yadi.
static void ws_frame(Ws* w, int op, const char* p, size_t n) {
    HtBuf b = {0};
    char h[24] = {(char)(0x80 | op)};
    size_t nh = 2;
    if (w->mode) {
        if (w->mode == WS_EVENTS && op == WS_TEXT) {
            ws_event(&b, p, n);
            p = b.p, n = b.len;
        }
        // Nol uzunlikdagi bo'lak javob tugaganini bildiradi.
        nh = w->chunked && (n || op == WS_CLOSE) ? (size_t)snprintf(h, sizeof h, "%zx\r\n", n) : 0;
    } else if (n < 126) {
        h[1] = (char)n;
    } else {
        nh = n < 65536 ? 4 : 10;
        h[1] = n < 65536 ? 126 : 127;
        for (size_t i = nh; i-- > 2;) h[i] = (char)(n >> 8 * (nh - 1 - i));
    }
    ht_room(&w->out, nh + n + 2);
    ht_add(&w->out, h, nh);
    ht_add(&w->out, p, n);
    if (w->mode && nh) ht_add(&w->out, "\r\n", 2);
    free(b.p);
}

// Bitta kadr yuboradi. `wait`: mijoz o'qib ulgurguncha kutadi, aks holda sekin mijoz uziladi.
static void ws_put(Ws* w, int op, const char* p, size_t n, bool wait) {
    ws_lock(&w->mu);
    if (!w->dead && !w->closing) {
        bool had = w->sent < w->out.len;
        w->closing = op == WS_CLOSE;
        ws_frame(w, op, p, n);
        // Navbat bor bo'lsa ham: handler band paytda uni boshqa hech kim bo'shatmaydi.
        ws_flush(w);
        if (!wait && had && w->out.len - w->sent > WS_QUEUE) ws_kill(w);
        if (wait) ws_drain(w, WS_ROOM);
        if (w->dead || w->closing || w->sent < w->out.len) ws_wake(w);
    }
    ws_unlock(&w->mu);
}

static void ws_bye(Ws* w, int code, const char* why, size_t n) {
    char b[125] = {(char)(code >> 8), (char)code};
    if (n > 123) {
        n = 123;
        while (n && ((uint8_t)why[n] & 0xC0) == 0x80) n--;
    }
    memcpy(b + 2, why, n);
    ws_put(w, WS_CLOSE, b, code ? n + 2 : 0, false);
}

// ---- O'qish (`rd` ostida) ----

static bool ws_utf8(const char* s, size_t n) {
    const uint8_t *p = (const uint8_t*)s, *end = p + n;
    while (p < end) {
        uint8_t c = *p++;
        if (c < 0x80) continue;
        int more = c >= 0xC2 && c <= 0xDF ? 1 : (c & 0xF0) == 0xE0 ? 2 : c >= 0xF0 && c <= 0xF4 ? 3 : 0;
        if (!more || end - p < more) return false;
        // Ortiqcha uzun yozuv, surrogat va U+10FFFF dan kattasi.
        if ((c == 0xE0 && *p < 0xA0) || (c == 0xED && *p > 0x9F) || (c == 0xF0 && *p < 0x90) || (c == 0xF4 && *p > 0x8F)) return false;
        while (more--) {
            if ((*p++ & 0xC0) != 0x80) return false;
        }
    }
    return true;
}

static void ws_fail(Ws* w, int code) {
    ws_bye(w, code, "", 0);
    w->ended = true;
}

// O'qilgan baytlardan navbatdagi xabarni yig'adi. Baytlar yetmasa, false.
static bool ws_parse(Ws* w) {
    // Oqim mijozi yozgani o'qib tashlanadi, faqat ketgani muhim.
    if (w->mode) w->in.len = w->at = 0;
    if (w->mode) return w->ended;
    while (!w->ready && !w->ended) {
        size_t have = w->in.len - w->at;
        if (have < 2) return false;
        uint8_t* p = (uint8_t*)w->in.p + w->at;
        int op = p[0] & 15;
        bool fin = p[0] & 0x80, control = op >= 8;
        uint64_t n = p[1] & 127;
        size_t head = n == 126 ? 4 : n == 127 ? 10 : 2;
        if (p[0] & 0x70 || !(p[1] & 0x80) || op > WS_PONG || (!control && op > 2) || (control && (!fin || n > 125)) ||
            (!control && (op == 0) != w->part)) {
            ws_fail(w, 1002);
            break;
        }
        if (op == 2) {
            ws_fail(w, 1003);
            break;
        }
        if (have < head + 4) return false;
        if (head > 2) {
            n = 0;
            for (size_t i = 2; i < head; i++) n = n << 8 | p[i];
            if (n < 126 || (head == 10 && n < 65536) || n >> 63) {
                ws_fail(w, 1002);
                break;
            }
        }
        // Katta xabar tanasi o'qilmasdan rad etiladi.
        if (!control && n > (uint64_t)w->max - w->msg.len) {
            ws_fail(w, 1009);
            break;
        }
        if (have < head + 4 + n) return false;
        uint8_t *key = p + head, *d = key + 4;
        for (uint64_t i = 0; i < n; i++) d[i] ^= key[i & 3];
        w->at += head + 4 + n;
        if (op == WS_PING_OP) {
            ws_put(w, WS_PONG, (char*)d, n, false);
        } else if (op == WS_CLOSE) {
            int code = n >= 2 ? d[0] << 8 | d[1] : 0;
            bool known = (code >= 1000 && code <= 1014 && (code < 1004 || code > 1006)) || (code >= 3000 && code <= 4999);
            if (n && !known) ws_fail(w, 1002);
            else if (n > 2 && !ws_utf8((char*)d + 2, n - 2)) ws_fail(w, 1007);
            else ws_fail(w, code);
            w->bye = true;
        } else if (!control) {
            ht_add(&w->msg, (char*)d, n);
            w->part = !fin;
            if (fin && !ws_utf8(w->msg.p, w->msg.len)) ws_fail(w, 1007);
            else w->ready = fin;
        }
    }
    return true;
}

static void ws_read(Ws* w) {
    if (w->at) {
        w->in.len -= w->at;
        memmove(w->in.p, w->in.p + w->at, w->in.len);
        w->at = 0;
    }
    ht_room(&w->in, 4096);
    ssize_t n = recv(w->fd, w->in.p + w->in.len, w->in.cap - w->in.len, MSG_DONTWAIT);
    if (n > 0) {
        w->in.len += (size_t)n;
        w->heard = ht_now();
        w->pinged = 0;
    } else if (n == 0 || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) {
        w->ended = w->bye = true;
    }
}

// Tarmoqda biror narsa bo'lguncha kutadi va uni bajaradi.
static void ws_step(Ws* w, int64_t ms) {
    ws_lock(&w->mu);
    bool left = w->sent < w->out.len;
    ws_unlock(&w->mu);
    struct pollfd f[2] = {{.fd = w->fd, .events = (short)(POLLIN | (left ? POLLOUT : 0))}, {.fd = w->ev, .events = POLLIN}};
    if (poll(f, 2, ms < 0 ? 0 : (int)ms) < 0) return;
    if (f[1].revents) {
        uint64_t n;
        if (read(w->ev, &n, sizeof n) < 0) {}
    }
    if (f[0].revents & POLLOUT) {
        ws_lock(&w->mu);
        ws_flush(w);
        ws_unlock(&w->mu);
    }
    if (f[0].revents & (POLLIN | POLLHUP | POLLERR)) ws_read(w);
}

static bool ws_shut(Ws* w) {
    ws_lock(&w->mu);
    bool x = w->dead || w->closing;
    ws_unlock(&w->mu);
    return x;
}

static bool web_ws_next(int64_t id) {
    Ws* w = ws_ref(id);
    if (!w) return false;
    ws_lock(&w->rd);
    while (!ws_parse(w)) {
        if (ws_shut(w)) break;
        int64_t from = w->pinged ? w->pinged : w->heard;
        ws_step(w, from + WS_PING - ht_now());
        // Handler uzoq band bo'lgan bo'lishi mumkin: o'qilgan narsa bo'lsa, `heard` yangilangan.
        if ((w->pinged ? w->pinged : w->heard) != from || w->ended || ht_now() < from + WS_PING) continue;
        if (w->pinged) {
            ws_lock(&w->mu);
            ws_kill(w);
            ws_unlock(&w->mu);
            w->ended = w->bye = true;
        } else {
            w->pinged = ht_now();
            ws_put(w, WS_PING_OP, "", 0, false);
        }
    }
    bool ok = w->ready && !ws_shut(w);
    if (ok) {
        if (ws_got) release_str(ws_got);
        ws_got = rv_from_bytes(w->msg.p ? w->msg.p : "", (int64_t)w->msg.len);
        w->ready = false;
        w->msg.len = 0;
    }
    ws_unlock(&w->rd);
    ws_unref(w);
    return ok;
}
static RvStr* web_ws_text(void) {
    RvStr* s = ws_got;
    ws_got = NULL;
    return s ? s : retain_str(RV_EMPTY);
}

static bool web_ws_is_open(int64_t id) {
    Ws* w = ws_ref(id);
    if (!w) return false;
    bool open = !ws_shut(w) && !__atomic_load_n(&w->stop, __ATOMIC_RELAXED);
    // Boshqa oqim `recv` da kutayotgan bo'lsa, u hammasini o'zi kuzatadi.
    rv_guard.hold++;
    if (open && pthread_mutex_trylock(&w->rd) == 0) {
        if (!ws_parse(w)) {
            ws_step(w, 0);
            ws_parse(w);
        }
        open = !w->ended && !ws_shut(w);
        pthread_mutex_unlock(&w->rd);
    }
    rv_guard.hold--;
    ws_unref(w);
    return open;
}

static void web_ws_send(int64_t id, RvStr* text) {
    Ws* w = ws_ref(id);
    if (!w) return;
    ws_put(w, WS_TEXT, text->data, (size_t)text->len, true);
    ws_unref(w);
}
static void web_ws_close(int64_t id) {
    Ws* w = ws_ref(id);
    if (!w) return;
    ws_bye(w, 1000, "", 0);
    ws_unref(w);
}

// ---- Mavzular (`ws_mu` ostida) ----

static WsTopic** ws_topic(const char* p, size_t n) {
    uint32_t h = 2166136261u;
    for (size_t i = 0; i < n; i++) h = (h ^ (uint8_t)p[i]) * 16777619u;
    WsTopic** t = &ws_topics[h % WS_BUCKETS];
    while (*t && ((*t)->n != n || memcmp((*t)->name, p, n))) t = &(*t)->next;
    return t;
}
static void ws_leave(Ws* w, WsTopic** at) {
    WsTopic* t = *at;
    for (int i = 0; i < w->ntopics; i++) {
        if (w->topics[i] == t) w->topics[i--] = w->topics[--w->ntopics];
    }
    for (int i = 0; i < t->len; i++) {
        if (t->who[i] == w) t->who[i--] = t->who[--t->len];
    }
    if (t->len) return;
    *at = t->next;
    free(t->name);
    free(t->who);
    free(t);
}

static void web_ws_join(int64_t id, RvStr* name) {
    Ws* w = ws_ref(id);
    if (!w) return;
    ws_lock(&ws_mu);
    WsTopic** at = ws_topic(name->data, (size_t)name->len);
    bool in = false;
    for (int i = 0; i < w->ntopics; i++) in |= w->topics[i] == *at;
    if (!in && ws_all[id & UINT32_MAX].w == w) {
        if (!*at) {
            WsTopic* t = rv_alloc(sizeof *t);
            *t = (WsTopic){.name = rv_alloc((size_t)name->len + 1), .n = (size_t)name->len};
            memcpy(t->name, name->data, t->n);
            *at = t;
        }
        WsTopic* t = *at;
        if (t->len == t->cap) t->who = rv_realloc(t->who, (size_t)(t->cap = t->cap ? t->cap * 2 : 4) * sizeof *t->who);
        t->who[t->len++] = w;
        w->topics = rv_realloc(w->topics, (size_t)(w->ntopics + 1) * sizeof *w->topics);
        w->topics[w->ntopics++] = t;
    }
    ws_unlock(&ws_mu);
    ws_unref(w);
}
static void web_ws_leave(int64_t id, RvStr* name) {
    Ws* w = ws_ref(id);
    if (!w) return;
    ws_lock(&ws_mu);
    WsTopic** at = ws_topic(name->data, (size_t)name->len);
    if (*at) ws_leave(w, at);
    ws_unlock(&ws_mu);
    ws_unref(w);
}

static void web_ws_publish(RvStr* name, RvStr* text) {
    ws_lock(&ws_mu);
    WsTopic* t = *ws_topic(name->data, (size_t)name->len);
    int n = t ? t->len : 0;
    Ws** who = n ? rv_alloc((size_t)n * sizeof *who) : NULL;
    for (int i = 0; i < n; i++) {
        who[i] = t->who[i];
        __atomic_add_fetch(&who[i]->refs, 1, __ATOMIC_RELAXED);
    }
    ws_unlock(&ws_mu);
    for (int i = 0; i < n; i++) {
        ws_put(who[i], WS_TEXT, text->data, (size_t)text->len, false);
        ws_unref(who[i]);
    }
    free(who);
}

// ---- Ulanishni ochish va yopish ----

static bool ws_has(const char* name, const char* word) {
    size_t n = strlen(word);
    for (int i = 0; i < web_cur.nheads; i++) {
        WebHead* h = &web_cur.heads[i];
        if (!web_same(h->name, h->nname, name)) continue;
        const char *p = h->value, *end = p + h->nvalue;
        while (p < end) {
            const char* q = memchr(p, ',', (size_t)(end - p));
            if (!q) q = end;
            const char* e = q;
            while (p < e && (*p == ' ' || *p == '\t')) p++;
            while (e > p && (e[-1] == ' ' || e[-1] == '\t')) e--;
            if ((size_t)(e - p) == n && !strncasecmp(p, word, n)) return true;
            p = q + 1;
        }
    }
    return false;
}

// 0: ulansa bo'ladi, aks holda javob kodi.
static int64_t web_ws_check(void) {
    if (web_cur.local) return 426;
    if (!web_same(web_cur.t.in, web_cur.t.method_len, "GET") || !ws_has("upgrade", "websocket") || !ws_has("connection", "upgrade")) return 426;
    WebHead *v = web_find("sec-websocket-version"), *k = web_find("sec-websocket-key"), *o = web_find("origin");
    if (!v || !web_same(v->value, v->nvalue, "13")) return 426;
    // 16 baytning base64 yozuvi.
    if (!k || k->nvalue != 24 || memcmp(k->value + 22, "==", 2)) return 400;
    for (int i = 0; i < 22; i++) {
        char c = k->value[i];
        if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '+' || c == '/')) return 400;
    }
    // Brauzer WebSocket'ga begona saytdan ham cookie qo'shib yuboradi.
    if (o && !web_same_host(o) && !web_listed(o) && !(web_cur.app->cors_any && !web_find("cookie"))) return 403;
    return 0;
}

static void ws_left(WebApp* a) {
    web_lock();
    a->sockets--;
    pthread_cond_broadcast(&web_cv);
    web_unlock();
}

// Ulanishni serverdan ajratib, `head` ni yuboradi. -1: ulanishlar to'lgan yoki server to'xtayapti, -2: mijoz ketgan.
static int64_t ws_open(int mode, int64_t most, int64_t max, const char* head, int status) {
    WebApp* a = web_cur.app;
    web_lock();
    bool full = a->sockets >= most || a->stopping || ht_signal;
    if (!full) a->sockets++;
    web_unlock();
    int ev = full ? -1 : eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);
    if (ev < 0) {
        if (!full) ws_left(a);
        web_cur.out.len = 0;
        web_cur.set = 0;
        return -1;
    }
    HtBuf rest = {0};
    int fd = ht_detach(a->ht, web_cur.t.id, &rest);
    if (fd < 0) {
        close(ev);
        ws_left(a);
        return -2;
    }
    Ws* w = rv_alloc(sizeof *w);
    *w = (Ws){.app = a, .max = max, .fd = fd, .ev = ev, .refs = 1, .mode = mode, .in = rest, .heard = ht_now()};
    w->chunked = mode && web_cur.t.in[web_cur.t.target + web_cur.t.target_len + 8] != '0';
    pthread_mutex_init(&w->mu, NULL);
    pthread_mutex_init(&w->rd, NULL);
    ht_add(&w->out, head, strlen(head));
    ht_add(&w->out, web_cur.out.p, web_cur.out.len);
    if (w->chunked) ht_add(&w->out, "Transfer-Encoding: chunked\r\n", 28);
    ht_add(&w->out, "\r\n", 2);
    ws_flush(w);
    ws_lock(&ws_mu);
    int64_t i = 0;
    while (i < ws_len && ws_all[i].w) i++;
    if (i == ws_len) {
        ws_all = rv_realloc(ws_all, (size_t)++ws_len * sizeof *ws_all);
        ws_all[i].gen = 0;
    }
    ws_all[i].w = w;
    ws_all[i].gen = (ws_all[i].gen + 1) & 0x7FFFFFFF;
    w->id = (int64_t)ws_all[i].gen << 32 | i;
    int64_t id = w->id;
    ws_unlock(&ws_mu);
    web_log(status);
    return id;
}

static int64_t web_ws_open(int64_t most, int64_t max) {
    WebHead* k = web_find("sec-websocket-key");
    char key[61], accept[32], head[160];
    int nk = snprintf(key, sizeof key, "%.24s258EAFA5-E914-47DA-95CA-C5AB0DC85B11", k->value);
    uint8_t sha[20];
    cr_sha1(key, (size_t)nk, sha);
    accept[rv_b64(sha, 20, accept, false)] = 0;
    snprintf(head, sizeof head, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: %s\r\n", accept);
    return ws_open(WS_SOCKET, most, max, head, 101);
}

// ---- Oqimli javob ----

// Ulanishsiz oqim (`App.call`): yozilgani shu yerda yig'iladi.
#define WS_LOCAL (-1)
static _Thread_local HtBuf ws_local;
static _Thread_local int ws_local_mode, ws_local_left;

static bool web_stream_local(void) { return web_cur.local; }
static bool web_stream_bare(int64_t status) { return web_same(web_cur.t.in, web_cur.t.method_len, "HEAD") || status == 204 || status == 304; }
static void web_stream_begin(bool events) {
    free(ws_local.p);
    ws_local = (HtBuf){0};
    ws_local_mode = events ? WS_EVENTS : WS_BYTES;
    ws_local_left = 1;
}
static RvStr* web_stream_end(void) {
    RvStr* s = rv_str_of(ws_local.p ? ws_local.p : "", (int64_t)ws_local.len);
    free(ws_local.p);
    ws_local = (HtBuf){0};
    return s;
}

static int64_t web_stream_open(int64_t status, bool events, int64_t most) {
    web_common(false);
    char head[200];
    snprintf(head, sizeof head, "HTTP/1.1 %d %s\r\nDate: %s\r\nConnection: close\r\n", (int)status, ht_reason(status), ht_date());
    int64_t id = ws_open(events ? WS_EVENTS : WS_BYTES, most, 0, head, (int)status);
    Ws* w = id < 0 ? NULL : ws_ref(id);
    if (!w) return id;
    // Aloqasi jimgina uzilgan mijozni TCP o'zi payqaydi.
    int ms = WS_PING * 2;
    if (web_stream_bare(status)) w->chunked = false;
    setsockopt(w->fd, IPPROTO_TCP, TCP_USER_TIMEOUT, &ms, sizeof ms);
    ws_unref(w);
    return id;
}

static void web_stream_put(int64_t id, RvStr* text, bool raw) {
    if (!text->len && raw) return;
    if (id == WS_LOCAL) {
        if (!raw && ws_local_mode == WS_EVENTS) ws_event(&ws_local, text->data, (size_t)text->len);
        else ht_add(&ws_local, text->data, (size_t)text->len);
        return;
    }
    Ws* w = ws_ref(id);
    if (!w) return;
    ws_put(w, raw ? WS_RAW : WS_TEXT, text->data, (size_t)text->len, true);
    ws_unref(w);
}

// Nom va raqamdagi qator oxirlari tushirib qoldiriladi: aks holda matn orqali soxta xabar qo'shsa bo'lardi.
static void ws_event_word(HtBuf* b, const char* field, RvStr* s) {
    if (!s->len) return;
    ht_add(b, field, strlen(field));
    for (int64_t i = 0; i < s->len; i++) {
        if (s->data[i] != '\n' && s->data[i] != '\r' && s->data[i]) ht_add(b, s->data + i, 1);
    }
    ht_add(b, "\n", 1);
}
static void web_stream_event(int64_t id, RvStr* name, RvStr* text, RvStr* mark) {
    HtBuf b = {0};
    ws_event_word(&b, "id: ", mark);
    ws_event_word(&b, "event: ", name);
    ws_event(&b, text->data, (size_t)text->len);
    if (id == WS_LOCAL) {
        ht_add(&ws_local, b.p, b.len);
    } else {
        Ws* w = ws_ref(id);
        if (w) ws_put(w, WS_RAW, b.p, b.len, true);
        if (w) ws_unref(w);
    }
    free(b.p);
}

static bool web_stream_is_open(int64_t id) {
    // `while out.is_open()` sikli testda bir marta aylanadi.
    return id == WS_LOCAL ? ws_local_left-- > 0 : web_ws_is_open(id);
}

// Mijoz ketguncha yoki server to'xtaguncha kutadi, SSE ulanishini oradagi proksilar uzib qo'ymasligi uchun tirik saqlaydi.
static void web_stream_wait(int64_t id) {
    Ws* w = id == WS_LOCAL ? NULL : ws_ref(id);
    if (!w) return;
    ws_lock(&w->rd);
    int64_t at = ht_now();
    while (!ws_parse(w) && !ws_shut(w) && !__atomic_load_n(&w->stop, __ATOMIC_RELAXED)) {
        ws_step(w, at + WS_PING - ht_now());
        if (ht_now() < at + WS_PING) continue;
        at = ht_now();
        if (w->mode == WS_EVENTS) ws_put(w, WS_RAW, ": ping\n\n", 8, false);
    }
    ws_unlock(&w->rd);
    ws_unref(w);
}

// Ulanish oqimi boshlandi.
static void web_ws_begin(int64_t id) {
    Ws* w = ws_ref(id);
    web_home = w->app;
    ws_unref(w);
}

// Handler tugadi: qolgan xabarlar va Close yuboriladi, mijozning javobi biroz kutiladi.
static void web_ws_end(int64_t id, int64_t code, RvStr* why) {
    int n = sq_abandon(false);
    if (n) fputs("ogohlantirish: WebSocket yoki oqim tranzaksiyani yopmadi, u bekor qilindi\n", stderr);
    Ws* w = ws_ref(id);
    ws_lock(&ws_mu);
    while (w->ntopics) {
        WsTopic* t = w->topics[0];
        ws_leave(w, ws_topic(t->name, t->n));
    }
    ws_all[id & UINT32_MAX].w = NULL;
    ws_unlock(&ws_mu);
    if (w->mode) {
        ws_lock(&w->mu);
        if (code != 1000 && !w->dead) {
            // Oxirgi bo'laksiz uziladi: mijoz javob chala qolganini biladi.
            struct linger now = {.l_onoff = 1};
            if (!w->chunked) setsockopt(w->fd, SOL_SOCKET, SO_LINGER, &now, sizeof now);
            w->closing = true;
        }
        ws_unlock(&w->mu);
        ws_put(w, WS_CLOSE, "", 0, false);
        ws_lock(&w->mu);
        ws_drain(w, 0);
        ws_unlock(&w->mu);
    } else {
        ws_bye(w, (int)code, why->data, (size_t)why->len);
    }
    ws_lock(&w->rd);
    if (w->mode) w->ended = true;
    int64_t until = ht_now() + WS_LINGER;
    bool cut = false, torn = w->mode && !w->chunked && code != 1000;
    for (;;) {
        ws_lock(&w->mu);
        bool left = w->sent < w->out.len, dead = w->dead;
        ws_unlock(&w->mu);
        int64_t ms = until - ht_now();
        if (dead || torn || ms <= 0 || (w->bye && !left)) break;
        // Mijoz qoidani buzgan: qolgan baytlari tashlanadi, aks holda Close unga yetmay qolishi mumkin.
        if (w->ended) {
            w->in.len = w->at = 0;
            if (!left && !cut) cut = shutdown(w->fd, SHUT_WR) == 0;
        } else {
            w->ready = false;
            w->msg.len = 0;
            if (ws_parse(w)) continue;
        }
        ws_step(w, ms);
    }
    ws_unlock(&w->rd);
    WebApp* a = w->app;
    ws_unref(w);
    ws_unref(w);
    if (ws_got) release_str(ws_got);
    ws_got = NULL;
    ws_left(a);
}

// Server to'xtayapti: hamma mijozga 1001, `recv` none qaytaradi. Oqim esa boshlagan javobini tugatib oladi.
static void ws_stop_app(WebApp* a) {
    ws_lock(&ws_mu);
    int n = 0;
    Ws** who = rv_alloc((size_t)(ws_len + 1) * sizeof *who);
    for (int64_t i = 0; i < ws_len; i++) {
        Ws* w = ws_all[i].w;
        if (!w || w->app != a) continue;
        __atomic_add_fetch(&w->refs, 1, __ATOMIC_RELAXED);
        who[n++] = w;
    }
    ws_unlock(&ws_mu);
    for (int i = 0; i < n; i++) {
        if (who[i]->mode) {
            __atomic_store_n(&who[i]->stop, true, __ATOMIC_RELAXED);
            ws_wake(who[i]);
        } else {
            ws_bye(who[i], 1001, "", 0);
        }
        ws_unref(who[i]);
    }
    free(who);
}
