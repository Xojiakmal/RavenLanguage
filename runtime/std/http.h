// ---- http ----
#include <arpa/inet.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <netdb.h>
#include <netinet/tcp.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/sendfile.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <time.h>

#define http_error rv_error

#define HT_MAX_HEAD (64 << 10)
#define HT_MAX_BODY (10 << 20)
#define HT_MAX_CONNS 10000
// Barcha so'rov buferlari uchun umumiy xotira.
#define HT_MAX_MEM ((int64_t)256 << 20)
// Shu hajmgacha bo'lgan so'rov xotira to'lganda ham o'qiladi.
#define HT_SMALL (16 << 10)
// `sendfile` server qulfi ostida ishlaydi, shuning uchun bir martada shuncha bayt ketadi.
#define HT_FILE_STEP (256 << 10)
// Millisekundda.
#define HT_IDLE 75000
#define HT_HEAD 30000
#define HT_STALL 30000
#define HT_BODY 300000
#define HT_REPLY 600000
#define HT_RECV 65536
// Tana shundan katta bo'lsa, xotirada emas, vaqtinchalik faylda yig'iladi.
#define HT_SPILL (1 << 20)
// Hamma yuklanayotgan fayllar diskda egallaydigan eng ko'p joy.
#define HT_MAX_DISK ((int64_t)4 << 30)

// Oxirgi so'rov yoki javob bo'laklari: usul, manzil, sarlavhalar, tana, matn bo'lmagan tananing asl baytlari.
static _Thread_local RvStr* ht_parts[5];
static RvStr* http_part(int64_t i) {
    RvStr* s = ht_parts[i];
    ht_parts[i] = NULL;
    return s ? s : retain_str(RV_EMPTY);
}
static void ht_part(int i, RvStr* s) {
    if (ht_parts[i]) release_str(ht_parts[i]);
    ht_parts[i] = s;
}
static void ht_body(const char* p, size_t n) {
    RvStr* s = rv_from_bytes(p, (int64_t)n);
    // Har noto'g'ri bayt uch baytga almashadi.
    ht_part(4, s->len == (int64_t)n ? NULL : rv_str_of(p, (int64_t)n));
    ht_part(3, s);
}

static int64_t ht_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

static bool ht_token(const char* p, size_t n) {
    for (size_t i = 0; i < n; i++) {
        unsigned char c = (unsigned char)p[i];
        bool al = (c | 32) >= 'a' && (c | 32) <= 'z';
        if (!al && !(c >= '0' && c <= '9') && (c == 0 || !strchr("!#$%&'*+-.^_`|~", c))) return false;
    }
    return n > 0;
}
static bool ht_is(const char* p, size_t n, const char* word) { return strlen(word) == n && strncasecmp(p, word, n) == 0; }

static int ht_hex(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    c |= 32;
    return c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
}
static RvStr* http_decode(RvStr* s, bool plus) {
    if (!memchr(s->data, '%', (size_t)s->len) && !(plus && memchr(s->data, '+', (size_t)s->len))) return retain_str(s);
    char* b = rv_alloc((size_t)s->len + 1);
    int64_t n = 0;
    for (int64_t i = 0; i < s->len; i++) {
        char c = s->data[i];
        if (c == '%' && i + 2 < s->len && ht_hex(s->data[i + 1]) >= 0 && ht_hex(s->data[i + 2]) >= 0) {
            c = (char)(ht_hex(s->data[i + 1]) << 4 | ht_hex(s->data[i + 2]));
            i += 2;
        } else if (c == '+' && plus) {
            c = ' ';
        }
        b[n++] = c;
    }
    RvStr* r = rv_from_bytes(b, n);
    free(b);
    return r;
}

// ---- Server ----

typedef struct {
    char* p;
    size_t len, cap;
    // Vaqtinchalik fayl deskriptori + 1, 0: xotirada. Bunday bufer faqat `ht_grow` bilan o'sadi.
    int file;
} HtBuf;
static void ht_room(HtBuf* b, size_t n) {
    if (b->cap - b->len >= n) return;
    b->cap = b->cap * 2 > b->len + n ? b->cap * 2 : b->len + n;
    b->p = rv_realloc(b->p, b->cap);
}
static void ht_add(HtBuf* b, const char* p, size_t n) {
    if (!n) return;
    ht_room(b, n);
    memcpy(b->p + b->len, p, n);
    b->len += n;
}

static void ht_free(HtBuf* b) {
    if (b->file) {
        munmap(b->p, b->cap);
        close(b->file - 1);
    } else {
        free(b->p);
    }
    *b = (HtBuf){0};
}

// Nomsiz fayl: dastur yiqilsa ham diskda qolmaydi.
static int ht_temp(void) {
    const char* dirs[] = {getenv("TMPDIR"), "/var/tmp", "/tmp"};
    for (int i = 0; i < 3; i++) {
        if (!dirs[i] || !*dirs[i]) continue;
        int fd = open(dirs[i], O_TMPFILE | O_RDWR | O_CLOEXEC, 0600);
        if (fd >= 0) return fd;
        char name[4200];
        if (snprintf(name, sizeof name, "%s/raven-XXXXXX", dirs[i]) >= (int)sizeof name) continue;
        fd = mkostemp(name, O_CLOEXEC);
        if (fd >= 0) {
            unlink(name);
            return fd;
        }
    }
    return -1;
}

// Buferni faylga ko'chiradi yoki fayldagisini kengaytiradi. Joy oldindan band qilinadi: aks holda disk to'lganda
// yozish SIGBUS bilan yiqiladi. Joy yetmasa, false.
static bool ht_grow(HtBuf* b) {
    size_t cap = b->cap + (b->cap < (64u << 20) ? b->cap : 64u << 20);
    cap = (cap + 65535) & ~(size_t)65535;
    int fd = b->file ? b->file - 1 : ht_temp();
    if (fd < 0) return false;
    void* p = posix_fallocate(fd, 0, (off_t)cap) ? MAP_FAILED
              : b->file                          ? mremap(b->p, b->cap, cap, MREMAP_MAYMOVE)
                                                 : mmap(NULL, cap, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (p == MAP_FAILED) {
        if (!b->file) close(fd);
        return false;
    }
    if (!b->file) {
        memcpy(p, b->p, b->len);
        free(b->p);
    }
    *b = (HtBuf){.p = p, .len = b->len, .cap = cap, .file = fd + 1};
    return true;
}

// READ: so'rov o'qilmoqda. WORK: dastur javob tayyorlamoqda. WRITE: javob yuborilmoqda.
// SEND: javobni bitta oqim qulfsiz yuboryapti, u tugatmaguncha ulanishga boshqalar tegmaydi.
// DRAIN: javob ketdi, mijoz uni o'qib olguncha qolgan baytlar tashlab yuboriladi.
enum { HT_FREE, HT_READ, HT_WORK, HT_SEND, HT_WRITE, HT_DRAIN };

typedef struct {
    int fd, state;
    // Har so'rovda oshadi: eskirgan raqam boshqa so'rovga javob bo'lib ketmaydi.
    uint32_t gen;
    uint32_t events;
    HtBuf in, out;
    size_t sent;
    // Sarlavha tahlilidan keyin: `head` tana boshi, `body` uning tayyor qismi oxiri, `raw` o'qilmagan baytlar boshi.
    size_t scan, head, body, raw, left;
    // Shu so'rov tanasiga ruxsat etilgan hajm.
    int64_t max;
    int chunk;
    bool chunked, close, is_head, http10;
    int64_t start, deadline;
    // `in` ichidagi joylar.
    size_t method_len, target, target_len, lines;
    // Javob tanasi fayl bo'lsa: deskriptor + 1 (0: fayl yo'q), joriy o'rin va qolgan baytlar.
    int file;
    off_t off;
    int64_t file_left;
    char ip[INET6_ADDRSTRLEN];
} HtConn;

// Ulanishdan ajratib olingan so'rov: tana nusxalanmaydi. Joylar `HtConn` dagidek, `ht_done` bilan bo'shatiladi.
typedef struct {
    int64_t id;
    char* in;
    bool disk;
    size_t cap, method_len, target, target_len, lines, head, body;
    char ip[INET6_ADDRSTRLEN];
} HtReq;

typedef struct {
    int64_t* p;
    size_t head, len, cap;
} HtReady;

typedef struct {
    pthread_mutex_t mu;
    pthread_cond_t cv, sent;
    int fd, ep, ev, port;
    bool closed, polling, paused, stopping;
    // `sending`: hozir qulfsiz javob yuborayotgan oqimlar.
    int waiting, live, sending;
    // `max_file`: faylli forma (`multipart/form-data`) hajmi. `mem`, `disk`: so'rovlar egallagan joy.
    int64_t max_body, max_file, mem, disk, stop_at;
    int64_t swept;
    HtConn** conns;
    int64_t len;
    int64_t* free;
    int64_t nfree;
    HtReady ready;
} HtSrv;

static HtSrv** ht_srvs;
static int64_t ht_nsrv;
static pthread_mutex_t ht_mu = PTHREAD_MUTEX_INITIALIZER;

static HtSrv* ht_srv(int64_t id) {
    pthread_mutex_lock(&ht_mu);
    HtSrv* s = id > 0 && id <= ht_nsrv ? ht_srvs[id - 1] : NULL;
    pthread_mutex_unlock(&ht_mu);
    return s;
}

static void ht_lock(HtSrv* s) {
    pthread_mutex_lock(&s->mu);
    rv_guard.hold++;
}
static void ht_unlock(HtSrv* s) {
    rv_guard.hold--;
    pthread_mutex_unlock(&s->mu);
}

#define HT_LISTEN UINT64_MAX
#define HT_WAKE (UINT64_MAX - 1)

static int64_t http_listen(RvStr* host, int64_t port) {
    if (port < 0 || port > 65535) {
        rv_fail("http", "port 0..65535 oralig'ida bo'lishi kerak");
        return 0;
    }
    if (strlen(host->data) != (size_t)host->len) {
        rv_fail("http", "manzilda nol bayt bor");
        return 0;
    }
    char name[16], where[300];
    snprintf(name, sizeof name, "%d", (int)port);
    snprintf(where, sizeof where, "%.250s:%d", host->data, (int)port);
    struct addrinfo hint = {.ai_flags = AI_PASSIVE | AI_NUMERICSERV, .ai_socktype = SOCK_STREAM}, *all = NULL;
    int e = getaddrinfo(host->data, name, &hint, &all);
    if (e != 0) {
        rv_fail(where, gai_strerror(e));
        return 0;
    }
    int fd = -1, why = 0;
    for (struct addrinfo* a = all; a && fd < 0; a = a->ai_next) {
        int f = socket(a->ai_family, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0), on = 1;
        if (f < 0) {
            why = errno;
            continue;
        }
        setsockopt(f, SOL_SOCKET, SO_REUSEADDR, &on, sizeof on);
        if (bind(f, a->ai_addr, a->ai_addrlen) == 0 && listen(f, SOMAXCONN) == 0) {
            fd = f;
        } else {
            why = errno;
            close(f);
        }
    }
    freeaddrinfo(all);
    if (fd < 0) {
        rv_fail(where, strerror(why));
        return 0;
    }
    struct rlimit rl;
    if (getrlimit(RLIMIT_NOFILE, &rl) == 0 && rl.rlim_cur < HT_MAX_CONNS + 100) {
        rl.rlim_cur = rl.rlim_max < HT_MAX_CONNS + 100 ? rl.rlim_max : HT_MAX_CONNS + 100;
        setrlimit(RLIMIT_NOFILE, &rl);
    }
    // `sendfile` uzilgan ulanishda SIGPIPE yuboradi.
    signal(SIGPIPE, SIG_IGN);
    HtSrv* s = rv_alloc(sizeof *s);
    *s = (HtSrv){.max_body = HT_MAX_BODY, .max_file = HT_MAX_BODY, .fd = fd, .ep = epoll_create1(EPOLL_CLOEXEC), .ev = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC)};
    struct epoll_event el = {EPOLLIN, {.u64 = HT_LISTEN}}, ew = {EPOLLIN, {.u64 = HT_WAKE}};
    if (s->ep < 0 || s->ev < 0 || epoll_ctl(s->ep, EPOLL_CTL_ADD, fd, &el) != 0 || epoll_ctl(s->ep, EPOLL_CTL_ADD, s->ev, &ew) != 0) {
        rv_fail(where, strerror(errno));
        close(fd);
        if (s->ep >= 0) close(s->ep);
        if (s->ev >= 0) close(s->ev);
        free(s);
        return 0;
    }
    struct sockaddr_storage sa;
    socklen_t sl = sizeof sa;
    getsockname(fd, (struct sockaddr*)&sa, &sl);
    s->port = ntohs(sa.ss_family == AF_INET6 ? ((struct sockaddr_in6*)&sa)->sin6_port : ((struct sockaddr_in*)&sa)->sin_port);
    pthread_mutex_init(&s->mu, NULL);
    pthread_cond_init(&s->cv, NULL);
    pthread_cond_init(&s->sent, NULL);
    rv_guard.hold++;
    pthread_mutex_lock(&ht_mu);
    ht_srvs = rv_realloc(ht_srvs, (size_t)(ht_nsrv + 1) * sizeof *ht_srvs);
    ht_srvs[ht_nsrv++] = s;
    int64_t id = ht_nsrv;
    pthread_mutex_unlock(&ht_mu);
    rv_guard.hold--;
    return id;
}

static int64_t http_port(int64_t id) {
    HtSrv* s = ht_srv(id);
    return s ? s->port : 0;
}

static void ht_want(HtSrv* s, int64_t i, uint32_t events) {
    HtConn* c = s->conns[i];
    if (c->events == events) return;
    struct epoll_event e = {events, {.u64 = (uint64_t)c->fd << 32 | (uint64_t)i}};
    epoll_ctl(s->ep, EPOLL_CTL_MOD, c->fd, &e);
    c->events = events;
}

static void ht_mem(HtSrv* s, int64_t n) { __atomic_add_fetch(&s->mem, n, __ATOMIC_RELAXED); }
static void ht_disk(HtSrv* s, int64_t n) { __atomic_add_fetch(&s->disk, n, __ATOMIC_RELAXED); }

static void ht_file(HtConn* c, int file) {
    if (c->file) close(c->file - 1);
    c->file = file;
}

static void ht_drop(HtSrv* s, int64_t i) {
    HtConn* c = s->conns[i];
    if (c->fd >= 0) close(c->fd);
    ht_file(c, 0);
    (c->in.file ? ht_disk : ht_mem)(s, -(int64_t)c->in.cap);
    ht_free(&c->in);
    free(c->out.p);
    *c = (HtConn){.fd = -1, .gen = c->gen + 1};
    s->free[s->nfree++] = i;
    s->live--;
}

static void ht_wake(HtSrv* s) {
    if (s->waiting > 0) {
        pthread_cond_signal(&s->cv);
    } else if (s->polling) {
        uint64_t one = 1;
        ssize_t r = write(s->ev, &one, sizeof one);
        (void)r;
    }
}

static const char* ht_reason(int64_t st) {
    switch (st) {
    case 200: return "OK";
    case 201: return "Created";
    case 202: return "Accepted";
    case 204: return "No Content";
    case 206: return "Partial Content";
    case 301: return "Moved Permanently";
    case 302: return "Found";
    case 303: return "See Other";
    case 304: return "Not Modified";
    case 307: return "Temporary Redirect";
    case 308: return "Permanent Redirect";
    case 400: return "Bad Request";
    case 401: return "Unauthorized";
    case 403: return "Forbidden";
    case 404: return "Not Found";
    case 405: return "Method Not Allowed";
    case 408: return "Request Timeout";
    case 409: return "Conflict";
    case 410: return "Gone";
    case 413: return "Content Too Large";
    case 415: return "Unsupported Media Type";
    case 416: return "Range Not Satisfiable";
    case 422: return "Unprocessable Content";
    case 426: return "Upgrade Required";
    case 429: return "Too Many Requests";
    case 431: return "Request Header Fields Too Large";
    case 500: return "Internal Server Error";
    case 501: return "Not Implemented";
    case 502: return "Bad Gateway";
    case 503: return "Service Unavailable";
    case 504: return "Gateway Timeout";
    case 505: return "HTTP Version Not Supported";
    default: return "Unknown";
    }
}

static void ht_parse(HtSrv* s, int64_t i);

// Javob to'liq ketgach: ulanish yopiladi yoki keyingi so'rovga o'tadi.
static void ht_sent(HtSrv* s, int64_t i) {
    HtConn* c = s->conns[i];
    c->out.len = c->sent = 0;
    if (c->out.cap > HT_MAX_HEAD) {
        free(c->out.p);
        c->out = (HtBuf){0};
    }
    if (c->close) {
        shutdown(c->fd, SHUT_WR);
        c->state = HT_DRAIN;
        c->deadline = ht_now() + 2000;
        ht_want(s, i, EPOLLIN);
        return;
    }
    // Navbatdagi so'rov boshlangan bo'lishi mumkin.
    size_t rest = c->in.len - c->raw;
    if (rest) memmove(c->in.p, c->in.p + c->raw, rest);
    c->in.len = rest;
    if (c->in.cap > HT_MAX_HEAD && rest < HT_MAX_HEAD / 2) {
        ht_mem(s, (int64_t)(rest + 4096) - (int64_t)c->in.cap);
        c->in.cap = rest + 4096;
        c->in.p = rv_realloc(c->in.p, c->in.cap);
    }
    c->scan = c->head = c->body = c->raw = c->left = 0;
    c->chunk = 0;
    c->chunked = c->is_head = c->http10 = false;
    c->state = HT_READ;
    c->start = ht_now();
    c->deadline = c->start + (rest ? HT_HEAD : HT_IDLE);
    ht_want(s, i, EPOLLIN);
    if (rest) ht_parse(s, i);
}

static void ht_flush(HtSrv* s, int64_t i) {
    HtConn* c = s->conns[i];
    while (c->sent < c->out.len) {
        ssize_t n = send(c->fd, c->out.p + c->sent, c->out.len - c->sent, MSG_NOSIGNAL);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && errno == EAGAIN) {
            c->state = HT_WRITE;
            ht_want(s, i, EPOLLOUT);
            return;
        }
        if (n < 0) {
            ht_drop(s, i);
            return;
        }
        c->sent += (size_t)n;
        c->deadline = ht_now() + HT_STALL;
    }
    int64_t step = HT_FILE_STEP;
    while (c->file && c->file_left > 0) {
        ssize_t n = step ? sendfile(c->fd, c->file - 1, &c->off, (size_t)(c->file_left < step ? c->file_left : step)) : -1;
        if (n < 0 && step && errno == EINTR) continue;
        if (!step || (n < 0 && errno == EAGAIN)) {
            c->state = HT_WRITE;
            ht_want(s, i, EPOLLOUT);
            return;
        }
        // 0: fayl javob o'rtasida qisqargan, va'da qilingan uzunlik chiqmaydi.
        if (n <= 0) {
            ht_drop(s, i);
            return;
        }
        step -= n;
        c->file_left -= n;
        c->deadline = ht_now() + HT_STALL;
    }
    ht_file(c, 0);
    ht_sent(s, i);
}

// `Date` qiymati: har oqimda soniyasiga bir marta yoziladi.
static const char* ht_date(void) {
    static _Thread_local time_t at;
    static _Thread_local char text[64];
    time_t t = time(NULL);
    struct tm tm;
    if (t != at || !text[0]) strftime(text, sizeof text, "%a, %d %b %Y %H:%M:%S GMT", gmtime_r(&t, &tm));
    at = t;
    return text;
}

// Javobni yig'ib, birinchi bo'lagini yuboradi. Ulanish `c` faqat chaqiruvchiniki bo'lishi kerak: qulf ostida yoki HT_SEND da.
// `file` berilsa (deskriptor + 1), tana shu faylning `off` dan boshlab `nbody` bayti. Deskriptor bu yerda yopiladi.
// Yopish kerakmi: `*close`. Ulanish uzilgan bo'lsa, false.
static bool ht_write(HtConn* c, bool* close, int64_t status, const char* lines, size_t nlines, const char* body, size_t nbody,
                     int file, off_t off) {
    HtBuf h = c->out;
    char b[200];
    ht_add(&h, b, (size_t)snprintf(b, sizeof b, "HTTP/1.1 %d %s\r\nDate: %s\r\n", (int)status, ht_reason(status), ht_date()));
    for (const char *p = lines, *end = lines + nlines, *q; p < end; p = q + 2) {
        q = memmem(p, (size_t)(end - p), "\r\n", 2);
        const char* colon = memchr(p, ':', (size_t)(q - p));
        size_t n = (size_t)(colon - p);
        // Bularni server o'zi yozadi.
        if (ht_is(p, n, "content-length") || ht_is(p, n, "transfer-encoding")) continue;
        if (ht_is(p, n, "connection")) {
            if (memmem(p, (size_t)(q - p), "close", 5)) *close = true;
            continue;
        }
        if (ht_token(p, n)) ht_add(&h, p, (size_t)(q - p) + 2);
    }
    bool bare = status == 204 || status == 304;
    if (!bare) ht_add(&h, b, (size_t)snprintf(b, sizeof b, "Content-Length: %zu\r\n", nbody));
    if (*close) ht_add(&h, "Connection: close\r\n", 19);
    else if (c->http10) ht_add(&h, "Connection: keep-alive\r\n", 24);
    ht_add(&h, "\r\n", 2);
    if (bare || c->is_head) nbody = 0;
    ht_file(c, file);
    c->off = off;
    c->file_left = (int64_t)nbody;
    if (file) nbody = 0;
    c->sent = 0;
    // Tana odatda nusxasiz ketadi, faqat sig'magan qismi saqlanadi.
    struct iovec v[2] = {{h.p, h.len}, {(void*)body, nbody}};
    struct msghdr m = {.msg_iov = v, .msg_iovlen = nbody ? 2 : 1};
    ssize_t n;
    do n = sendmsg(c->fd, &m, MSG_NOSIGNAL | (file && c->file_left ? MSG_MORE : 0));
    while (n < 0 && errno == EINTR);
    c->out = h;
    if (n < 0 && errno != EAGAIN) return false;
    size_t done = n < 0 ? 0 : (size_t)n;
    if (done < h.len + nbody) {
        size_t skip = done > h.len ? done - h.len : 0;
        ht_add(&c->out, body + skip, nbody - skip);
        c->sent = done < h.len ? done : h.len;
    } else {
        c->sent = c->out.len;
    }
    return true;
}

// Yozilgan javobning qolgani va keyingi holat. Qulf ostida.
static void ht_wrote(HtSrv* s, int64_t i, bool ok) {
    HtConn* c = s->conns[i];
    if (!ok) {
        ht_drop(s, i);
        return;
    }
    c->state = HT_WRITE;
    c->deadline = ht_now() + HT_STALL;
    ht_flush(s, i);
}

// Noto'g'ri so'rov: dasturga berilmaydi, ulanish yopiladi.
static void ht_bad(HtSrv* s, int64_t i, int status) {
    s->conns[i]->close = true;
    const char* why = ht_reason(status);
    static const char type[] = "Content-Type: text/plain\r\n";
    bool close = true;
    ht_wrote(s, i, ht_write(s->conns[i], &close, status, type, sizeof type - 1, why, strlen(why), 0, 0));
}

// Sarlavhani tekshiradi. 0: joyida, aks holda xato kodi.
static int ht_head(HtConn* c, char* p, size_t n, int64_t max, int64_t max_file) {
    char *end = p + n, *q = memmem(p, n, "\r\n", 2);
    if (memchr(p, 0, n)) return 400;
    char* a = memchr(p, ' ', (size_t)(q - p));
    char* b = a ? memchr(a + 1, ' ', (size_t)(q - a - 1)) : NULL;
    if (!b || !ht_token(p, (size_t)(a - p)) || q - b != 9 || memcmp(b + 1, "HTTP/", 5) != 0) return 400;
    if (memcmp(b + 6, "1.1", 3) != 0 && memcmp(b + 6, "1.0", 3) != 0) return b[7] == '.' ? 505 : 400;
    c->http10 = b[8] == '0';
    c->close = c->http10;
    c->method_len = (size_t)(a - p);
    c->is_head = c->method_len == 4 && memcmp(p, "HEAD", 4) == 0;
    char* t = a + 1;
    for (char* k = t; k < b; k++)
        if ((unsigned char)*k <= ' ' || *k == 127) return 400;
    // `GET http://host/yol` ko'rinishi: host qismi tashlanadi.
    if (b - t > 7 && strncasecmp(t, "http://", 7) == 0) {
        char* sl = memchr(t + 7, '/', (size_t)(b - t - 7));
        if (!sl) return 400;
        t = sl;
    }
    if (*t != '/' && !(b - t == 1 && *t == '*')) return 400;
    c->target = (size_t)(t - c->in.p);
    c->target_len = (size_t)(b - t);
    c->lines = (size_t)(q + 2 - c->in.p);

    bool has_len = false, expect = false;
    int hosts = 0;
    uint64_t len = 0;
    for (p = q + 2; p < end; p = q + 2) {
        q = memmem(p, (size_t)(end - p), "\r\n", 2);
        char* col = memchr(p, ':', (size_t)(q - p));
        if (!col || !ht_token(p, (size_t)(col - p)) || memchr(p, '\n', (size_t)(q - p)) || memchr(p, '\r', (size_t)(q - p))) return 400;
        size_t k = (size_t)(col - p);
        char *v = col + 1, *e = q;
        while (v < e && (*v == ' ' || *v == '\t')) v++;
        while (e > v && (e[-1] == ' ' || e[-1] == '\t')) e--;
        size_t m = (size_t)(e - v);
        if (ht_is(p, k, "host")) {
            hosts++;
        } else if (ht_is(p, k, "content-length")) {
            uint64_t x = 0;
            if (m == 0 || m > 18) return 400;
            for (size_t j = 0; j < m; j++) {
                if (v[j] < '0' || v[j] > '9') return 400;
                x = x * 10 + (uint64_t)(v[j] - '0');
            }
            if (has_len && x != len) return 400;
            has_len = true;
            len = x;
        } else if (ht_is(p, k, "transfer-encoding")) {
            if (c->chunked || c->http10) return 400;
            if (!ht_is(v, m, "chunked")) return 501;
            c->chunked = true;
        } else if (ht_is(p, k, "connection")) {
            for (char* w = v; w < e;) {
                char* z = memchr(w, ',', (size_t)(e - w));
                char* x = z ? z : e;
                char* y = x;
                while (w < y && (*w == ' ' || *w == '\t')) w++;
                while (y > w && (y[-1] == ' ' || y[-1] == '\t')) y--;
                if (ht_is(w, (size_t)(y - w), "close")) c->close = true;
                else if (c->http10 && ht_is(w, (size_t)(y - w), "keep-alive")) c->close = false;
                w = x + 1;
            }
        } else if (ht_is(p, k, "expect")) {
            expect = ht_is(v, m, "100-continue");
        } else if (m >= 19 && ht_is(p, k, "content-type") && !strncasecmp(v, "multipart/form-data", 19)) {
            max = max_file;
        }
    }
    if (hosts > 1 || (hosts == 0 && !c->http10)) return 400;
    if (c->chunked && has_len) return 400;
    if (len > (uint64_t)max) return 413;
    c->max = max;
    c->left = len;
    if (expect && !c->http10 && (c->chunked || len > 0) && c->in.len == c->head) {
        static const char go[] = "HTTP/1.1 100 Continue\r\n\r\n";
        send(c->fd, go, sizeof go - 1, MSG_NOSIGNAL);
    }
    return 0;
}

// Tana bo'laklarini joyida yig'adi. 1: tugadi, 0: yana bayt kerak, aks holda xato kodi.
static int ht_chunks(HtConn* c, uint64_t max) {
    int r = 0;
    while (!r) {
        char* p = c->in.p + c->raw;
        size_t n = c->in.len - c->raw;
        if (c->chunk == 1) {
            size_t k = n < c->left ? n : c->left;
            memmove(c->in.p + c->body, p, k);
            c->body += k;
            c->raw += k;
            c->left -= k;
            if (c->left) break;
            c->chunk = 2;
            continue;
        }
        if (c->chunk == 2) {
            if (n < 2) break;
            if (p[0] != '\r' || p[1] != '\n') return 400;
            c->raw += 2;
            c->chunk = 0;
            continue;
        }
        // Hajm qatori yoki (3) oxiridagi qo'shimcha sarlavhalar.
        char* q = memmem(p, n, "\r\n", 2);
        if (!q) {
            if (n > 4096) return 400;
            break;
        }
        c->raw += (size_t)(q - p) + 2;
        if (c->chunk == 3) {
            c->left += (size_t)(q - p);
            if (c->left > HT_MAX_HEAD) return 431;
            if (q == p) r = 1;
            continue;
        }
        uint64_t x = 0;
        char* d = p;
        for (; d < q && ht_hex(*d) >= 0; d++) {
            x = x << 4 | (uint64_t)ht_hex(*d);
            if (x > max) return 413;
        }
        if (d == p || (d < q && *d != ';' && *d != ' ' && *d != '\t') || memchr(p, '\n', (size_t)(q - p)) || memchr(p, '\r', (size_t)(q - p))) return 400;
        if (c->body - c->head + x > max) return 413;
        c->left = x;
        c->chunk = x ? 1 : 3;
    }
    // Hajm qatorlari bufer hajmini oshirmasligi uchun qoldiq suriladi.
    size_t rest = c->in.len - c->raw;
    memmove(c->in.p + c->body, c->in.p + c->raw, rest);
    c->raw = c->body;
    c->in.len = c->raw + rest;
    return r;
}

static void ht_parse(HtSrv* s, int64_t i) {
    HtConn* c = s->conns[i];
    if (!c->head) {
        // So'rov oldidagi bo'sh qatorlarga ruxsat bor.
        size_t skip = 0;
        while (skip + 1 < c->in.len && c->in.p[skip] == '\r' && c->in.p[skip + 1] == '\n') skip += 2;
        if (skip) {
            c->in.len -= skip;
            memmove(c->in.p, c->in.p + skip, c->in.len);
            c->scan = 0;
        }
        size_t from = c->scan > 3 ? c->scan - 3 : 0;
        char* e = c->in.len ? memmem(c->in.p + from, c->in.len - from, "\r\n\r\n", 4) : NULL;
        size_t n = e ? (size_t)(e - c->in.p) + 2 : c->in.len;
        if (n > HT_MAX_HEAD) {
            ht_bad(s, i, 431);
            return;
        }
        if (!e) {
            c->scan = c->in.len;
            return;
        }
        c->head = c->body = c->raw = n + 2;
        int st = ht_head(c, c->in.p, n, s->max_body, s->max_file);
        if (st) {
            ht_bad(s, i, st);
            return;
        }
    }
    if (c->chunked) {
        int r = ht_chunks(c, (uint64_t)c->max);
        if (r > 1) ht_bad(s, i, r);
        if (r != 1) return;
    } else {
        if (c->in.len - c->head < c->left) return;
        c->body = c->raw = c->head + c->left;
    }
    c->state = HT_WORK;
    c->deadline = ht_now() + HT_REPLY;
    c->gen++;
    HtReady* q = &s->ready;
    if (q->len == q->cap) {
        size_t cap = q->cap ? q->cap * 2 : 64;
        int64_t* p = rv_alloc(cap * sizeof *p);
        for (size_t k = 0; k < q->len; k++) p[k] = q->p[(q->head + k) % q->cap];
        free(q->p);
        q->p = p;
        q->head = 0;
        q->cap = cap;
    }
    q->p[(q->head + q->len++) % q->cap] = (int64_t)(c->gen & 0x7FFFFFFF) << 32 | i;
}

// Katta tananing navbatdagi bo'lagi. Diskka yozish sekin bo'lishi mumkin, shuning uchun qulfsiz: HT_SEND da bo'lgan
// ulanishga boshqalar tegmaydi, `polling` esa tarmoqni ikkinchi oqim kuzatishiga yo'l qo'ymaydi.
// Natija `recv` dagidek, -2: joy yetmadi, -3: server yopildi.
static ssize_t ht_recv_disk(HtSrv* s, HtConn* c) {
    size_t was = c->in.file ? c->in.cap : 0, mem = c->in.cap;
    c->state = HT_SEND;
    s->sending++;
    s->polling = true;
    if (s->waiting && s->ready.len) pthread_cond_signal(&s->cv);
    ht_unlock(s);
    rv_guard.hold++;
    int64_t most = s->max_file * 2 > HT_MAX_DISK ? s->max_file * 2 : HT_MAX_DISK;
    ssize_t n = -2;
    if ((was && c->in.cap - c->in.len >= 4096) || (__atomic_load_n(&s->disk, __ATOMIC_RELAXED) < most && ht_grow(&c->in))) {
        size_t room = c->in.cap - c->in.len;
        n = recv(c->fd, c->in.p + c->in.len, room < HT_RECV ? room : HT_RECV, 0);
    }
    int e = errno;
    rv_guard.hold--;
    ht_lock(s);
    if (!was && c->in.file) ht_mem(s, -(int64_t)mem);
    if (c->in.file) ht_disk(s, (int64_t)(c->in.cap - was));
    s->polling = false;
    s->sending--;
    c->state = HT_READ;
    errno = e;
    if (!s->closed) return n;
    if (!s->sending) pthread_cond_signal(&s->sent);
    return -3;
}

static void ht_read(HtSrv* s, int64_t i) {
    HtConn* c = s->conns[i];
    if (c->state == HT_WORK || c->state == HT_SEND) {
        // Keyingi so'rov erta keldi: javob ketguncha o'qilmaydi.
        ht_want(s, i, 0);
        return;
    }
    if (c->state == HT_DRAIN) {
        char b[16384];
        ssize_t n = recv(c->fd, b, sizeof b, 0);
        if (n == 0 || (n < 0 && errno != EAGAIN && errno != EINTR)) ht_drop(s, i);
        return;
    }
    if (c->state != HT_READ) return;
    ssize_t n;
    if (c->in.file || (c->head && c->in.len > HT_SPILL)) {
        n = ht_recv_disk(s, c);
        if (n == -3) return;
        if (n == -2) {
            ht_bad(s, i, 503);
            return;
        }
    } else {
        size_t cap = c->in.cap;
        ht_room(&c->in, 4096);
        if (c->in.cap != cap) ht_mem(s, (int64_t)(c->in.cap - cap));
        if (c->in.cap > HT_SMALL && __atomic_load_n(&s->mem, __ATOMIC_RELAXED) > HT_MAX_MEM) {
            ht_bad(s, i, 503);
            return;
        }
        // Ortiqcha o'qilgan qism keyingi so'rovlarniki va har javobda suriladi, shuning uchun u kichik bo'lishi kerak.
        size_t room = c->in.cap - c->in.len;
        n = recv(c->fd, c->in.p + c->in.len, room < HT_RECV ? room : HT_RECV, 0);
    }
    if (n < 0 && (errno == EAGAIN || errno == EINTR)) return;
    if (n <= 0) {
        ht_drop(s, i);
        return;
    }
    int64_t now = ht_now();
    if (c->in.len == 0) c->start = now;
    c->in.len += (size_t)n;
    ht_parse(s, i);
    if (c->state != HT_READ) return;
    c->deadline = c->start + HT_HEAD;
    // Katta faylga qo'shimcha vaqt: soniyasiga kamida 64 KB.
    int64_t until = c->start + HT_BODY + (int64_t)(c->in.len >> 6);
    if (c->head) c->deadline = now + HT_STALL < until ? now + HT_STALL : until;
}

static void ht_ip(const struct sockaddr_storage* sa, char* out) {
    const struct in6_addr* six = &((const struct sockaddr_in6*)sa)->sin6_addr;
    out[0] = 0;
    if (sa->ss_family == AF_INET) inet_ntop(AF_INET, &((const struct sockaddr_in*)sa)->sin_addr, out, INET6_ADDRSTRLEN);
    else if (sa->ss_family == AF_INET6 && IN6_IS_ADDR_V4MAPPED(six)) inet_ntop(AF_INET, six->s6_addr + 12, out, INET6_ADDRSTRLEN);
    else if (sa->ss_family == AF_INET6) inet_ntop(AF_INET6, six, out, INET6_ADDRSTRLEN);
}

static void ht_accept(HtSrv* s) {
    if (s->fd < 0) return;
    for (int k = 0; k < 64; k++) {
        struct sockaddr_storage sa;
        socklen_t sl = sizeof sa;
        int fd = s->live < HT_MAX_CONNS ? accept4(s->fd, (struct sockaddr*)&sa, &sl, SOCK_NONBLOCK | SOCK_CLOEXEC) : -2;
        if (fd == -1 && (errno == EINTR || errno == ECONNABORTED)) continue;
        if (fd == -1 && errno == EAGAIN) return;
        if (fd < 0) {
            // Deskriptor yoki joy yetmadi: tozalashgacha qabul to'xtaydi.
            epoll_ctl(s->ep, EPOLL_CTL_DEL, s->fd, NULL);
            s->paused = true;
            return;
        }
        int on = 1;
        setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
        if (s->nfree == 0) {
            s->conns = rv_realloc(s->conns, (size_t)(s->len + 1) * sizeof *s->conns);
            s->free = rv_realloc(s->free, (size_t)(s->len + 1) * sizeof *s->free);
            s->conns[s->len] = rv_alloc(sizeof(HtConn));
            *s->conns[s->len] = (HtConn){0};
            s->free[s->nfree++] = s->len++;
        }
        int64_t i = s->free[--s->nfree];
        HtConn* c = s->conns[i];
        c->fd = fd;
        ht_ip(&sa, c->ip);
        c->state = HT_READ;
        c->events = EPOLLIN;
        c->start = ht_now();
        c->deadline = c->start + HT_HEAD;
        s->live++;
        struct epoll_event e = {EPOLLIN, {.u64 = (uint64_t)fd << 32 | (uint64_t)i}};
        if (epoll_ctl(s->ep, EPOLL_CTL_ADD, fd, &e) != 0) ht_drop(s, i);
    }
}

static void ht_sweep(HtSrv* s) {
    int64_t now = ht_now();
    if (now - s->swept < 1000) return;
    s->swept = now;
    for (int64_t i = 0; i < s->len; i++) {
        HtConn* c = s->conns[i];
        if (c->state == HT_FREE || c->state == HT_SEND || now < c->deadline) continue;
        if (c->state == HT_WORK) ht_bad(s, i, 504);
        else if (c->state == HT_READ && c->in.len) ht_bad(s, i, 408);
        else ht_drop(s, i);
    }
    if (s->paused && s->fd >= 0 && s->live < HT_MAX_CONNS) {
        struct epoll_event e = {EPOLLIN, {.u64 = HT_LISTEN}};
        s->paused = epoll_ctl(s->ep, EPOLL_CTL_ADD, s->fd, &e) != 0;
    }
}

static void ht_poll(HtSrv* s) {
    struct epoll_event es[128];
    s->polling = true;
    int wait = s->stopping ? 100 : s->live || s->paused ? 1000 : -1;
    ht_unlock(s);
    int n = epoll_wait(s->ep, es, 128, wait);
    ht_lock(s);
    s->polling = false;
    if (s->closed) return;
    bool fresh = false;
    for (int k = 0; k < n; k++) {
        uint64_t u = es[k].data.u64;
        if (u == HT_LISTEN) {
            fresh = true;
            continue;
        }
        if (u == HT_WAKE) {
            uint64_t x;
            ssize_t r = read(s->ev, &x, sizeof x);
            (void)r;
            continue;
        }
        int64_t i = (int64_t)(u & UINT32_MAX);
        HtConn* c = s->conns[i];
        // Shu to'plam ichida yopilgan ulanish.
        if (c->state == HT_FREE || c->fd != (int)(u >> 32)) continue;
        // Uzilgan bo'lsa, yuborayotgan oqim o'zi biladi yoki hodisa keyin yana keladi.
        if (c->state == HT_SEND && es[k].events & (EPOLLERR | EPOLLHUP)) continue;
        if (es[k].events & EPOLLERR || (es[k].events & EPOLLHUP && c->state != HT_READ)) ht_drop(s, i);
        else if (es[k].events & EPOLLOUT && c->state == HT_WRITE) ht_flush(s, i);
        else if (es[k].events & (EPOLLIN | EPOLLHUP)) ht_read(s, i);
        if (s->closed) return;
    }
    // Yangi ulanish shu to'plamdagi eski hodisaning raqamini olib qo'ymasligi uchun oxirida.
    if (fresh) ht_accept(s);
    ht_sweep(s);
}

static void ht_free_fds(HtSrv* s) {
    if (s->ep < 0) return;
    close(s->ep);
    close(s->ev);
    s->ep = s->ev = -1;
}

// Barcha ulanishlarni uzadi. Qulf ostida chaqiriladi.
static void ht_shut(HtSrv* s) {
    if (s->closed) return;
    s->closed = true;
    while (s->sending) pthread_cond_wait(&s->sent, &s->mu);
    if (s->fd >= 0) close(s->fd);
    s->fd = -1;
    for (int64_t i = 0; i < s->len; i++) {
        if (s->conns[i]->state != HT_FREE) ht_drop(s, i);
        free(s->conns[i]);
    }
    free(s->conns);
    free(s->free);
    free(s->ready.p);
    s->conns = NULL;
    s->free = NULL;
    s->ready = (HtReady){0};
    s->len = 0;
    uint64_t one = 1;
    if (!s->polling) ht_free_fds(s);
    else if (write(s->ev, &one, sizeof one) < 0) {}
    pthread_cond_broadcast(&s->cv);
}

// Yangi ulanish qabul qilinmaydi, boshlangan so'rovlarga `ms` gacha vaqt beriladi. Qulf ostida chaqiriladi.
static void ht_stop(HtSrv* s, int64_t ms) {
    if (s->stopping || s->closed) return;
    s->stopping = true;
    s->stop_at = ht_now() + ms;
    // Boshqa oqim shu paytda epoll'da bo'lishi mumkin: yopilgan deskriptor undan o'zi chiqadi.
    close(s->fd);
    s->fd = -1;
    for (int64_t i = 0; i < s->len; i++) {
        HtConn* c = s->conns[i];
        if (c->state == HT_READ && !c->in.len) ht_drop(s, i);
        else c->close = true;
    }
    uint64_t one = 1;
    if (s->polling && write(s->ev, &one, sizeof one) < 0) {}
}
static bool ht_stopped(HtSrv* s) {
    if (ht_now() >= s->stop_at) return true;
    for (int64_t i = 0; i < s->len; i++) {
        if (s->conns[i]->state != HT_FREE) return false;
    }
    return true;
}

// Dasturni to'xtatish signali kelganmi: `web` qo'yadi, tarmoqni kuzatayotgan oqim tekshiradi.
static _Atomic int ht_signal;
static int64_t ht_signal_ms;

// Tayyor so'rovni kutadi va ulanishdan ajratib oladi. Bir vaqtda bitta oqim tarmoqni kuzatadi, qolganlari
// navbatda turadi. Server yopilgan bo'lsa, false.
static bool ht_take(HtSrv* s, HtReq* t) {
    rv_flush();
    ht_lock(s);
    HtConn* c = NULL;
    while (!s->closed) {
        if (ht_signal && ht_signal_ms) ht_stop(s, ht_signal_ms);
        if (s->ready.len) {
            HtReady* q = &s->ready;
            t->id = q->p[q->head];
            q->head = (q->head + 1) % q->cap;
            q->len--;
            c = s->conns[t->id & UINT32_MAX];
            // Mijoz kutmay ketib qolgan bo'lishi mumkin.
            if (c->state == HT_WORK && (c->gen & 0x7FFFFFFF) == (uint32_t)(t->id >> 32)) break;
            continue;
        }
        if (s->stopping && ht_stopped(s)) {
            ht_shut(s);
        } else if (s->polling) {
            s->waiting++;
            pthread_cond_wait(&s->cv, &s->mu);
            s->waiting--;
        } else {
            ht_poll(s);
        }
    }
    if (s->closed) {
        if (!s->polling) ht_free_fds(s);
        ht_unlock(s);
        return false;
    }
    if (s->waiting) pthread_cond_signal(&s->cv);
    // Navbatdagi so'rovning erta kelgan baytlari ulanishda qoladi.
    HtBuf rest = {0};
    if (c->in.len > c->raw) ht_add(&rest, c->in.p + c->raw, c->in.len - c->raw);
    ht_mem(s, (int64_t)rest.cap);
    t->in = c->in.p;
    t->cap = c->in.cap;
    t->disk = c->in.file;
    if (t->disk) close(c->in.file - 1);
    t->method_len = c->method_len;
    t->target = c->target;
    t->target_len = c->target_len;
    t->lines = c->lines;
    t->head = c->head;
    t->body = c->body;
    memcpy(t->ip, c->ip, sizeof t->ip);
    c->in = rest;
    c->raw = c->head = c->body = 0;
    ht_unlock(s);
    return true;
}
static void ht_done(HtSrv* s, HtReq* t) {
    (t->disk ? ht_disk : ht_mem)(s, -(int64_t)t->cap);
    if (t->disk) munmap(t->in, t->cap);
    else free(t->in);
    t->in = NULL;
    t->disk = false;
    t->cap = 0;
}

// Sarlavhalarni joyida `nom:qiymat\n` qatorlariga ixchamlaydi. Uzunligini qaytaradi.
static size_t ht_lines(HtReq* t) {
    char *w = t->in + t->lines, *from = w, *end = t->in + t->head - 2;
    for (char *p = w, *q; p < end; p = q + 2) {
        q = memmem(p, (size_t)(end - p), "\r\n", 2);
        while (*p != ':') {
            char h = *p++;
            *w++ = h >= 'A' && h <= 'Z' ? (char)(h | 32) : h;
        }
        *w++ = *p++;
        char* e = q;
        while (p < e && (*p == ' ' || *p == '\t')) p++;
        while (e > p && (e[-1] == ' ' || e[-1] == '\t')) e--;
        memmove(w, p, (size_t)(e - p));
        w += e - p;
        *w++ = '\n';
    }
    return (size_t)(w - from);
}

static int64_t http_next(int64_t id) {
    HtSrv* s = ht_srv(id);
    HtReq t;
    if (!s || !ht_take(s, &t)) return 0;
    ht_part(0, rv_from_bytes(t.in, (int64_t)t.method_len));
    ht_part(1, rv_from_bytes(t.in + t.target, (int64_t)t.target_len));
    ht_body(t.in + t.head, (size_t)(t.body - t.head));
    ht_part(2, rv_from_bytes(t.in + t.lines, (int64_t)ht_lines(&t)));
    ht_done(s, &t);
    return t.id;
}

// So'rov kutib turgan ulanish yoki NULL: eskirgan raqam (ikkinchi javob yoki ketib qolgan mijoz) e'tiborsiz qoladi.
static HtConn* ht_waiting(HtSrv* s, int64_t id) {
    int64_t i = id & UINT32_MAX;
    HtConn* c = !s->closed && i < s->len ? s->conns[i] : NULL;
    return c && c->state == HT_WORK && (c->gen & 0x7FFFFFFF) == (uint32_t)(id >> 32) ? c : NULL;
}

static void ht_reply(HtSrv* s, int64_t id, int64_t status, const char* lines, size_t nlines, const char* body, size_t nbody,
                     int file, off_t off) {
    int64_t i = id & UINT32_MAX;
    ht_lock(s);
    HtConn* c = ht_waiting(s, id);
    if (!c) {
        ht_unlock(s);
        if (file) close(file - 1);
        return;
    }
    c->state = HT_SEND;
    s->sending++;
    bool close = c->close || s->stopping;
    ht_unlock(s);
    rv_guard.hold++;
    bool ok = ht_write(c, &close, status, lines, nlines, body, nbody, file, off);
    rv_guard.hold--;
    ht_lock(s);
    s->sending--;
    if (s->closed) {
        // `ht_shut` shu oqimni kutyapti, ulanishni o'zi yopadi.
        if (!s->sending) pthread_cond_signal(&s->sent);
    } else {
        if (close) c->close = true;
        ht_wrote(s, i, ok);
        if (s->ready.len) ht_wake(s);
    }
    ht_unlock(s);
}
static void http_reply(int64_t srv, int64_t id, int64_t status, RvStr* lines, RvStr* body) {
    HtSrv* s = ht_srv(srv);
    if (s) ht_reply(s, id, status, lines->data, (size_t)lines->len, body->data, (size_t)body->len, 0, 0);
}

// Ulanishni serverdan butunlay ajratadi (WebSocket). `rest`: o'qilgan, lekin ishlatilmagan baytlar. -1: mijoz ketgan.
static int ht_detach(HtSrv* s, int64_t id, HtBuf* rest) {
    ht_lock(s);
    HtConn* c = ht_waiting(s, id);
    int fd = c ? c->fd : -1;
    if (c) {
        epoll_ctl(s->ep, EPOLL_CTL_DEL, fd, NULL);
        *rest = c->in;
        ht_mem(s, -(int64_t)rest->cap);
        c->in = (HtBuf){0};
        c->fd = -1;
        ht_drop(s, id & UINT32_MAX);
    }
    ht_unlock(s);
    return fd;
}

static void http_close(int64_t id) {
    HtSrv* s = ht_srv(id);
    if (!s) return;
    ht_lock(s);
    ht_shut(s);
    ht_unlock(s);
}

// ---- Mijoz (libcurl) ----

#define HT_MAX_REPLY (100 << 20)

static struct {
    int (*global_init)(long);
    void* (*easy_init)(void);
    void (*easy_cleanup)(void*);
    void (*easy_reset)(void*);
    int (*easy_setopt)(void*, int, ...);
    int (*easy_getinfo)(void*, int, ...);
    int (*easy_perform)(void*);
    const char* (*easy_strerror)(int);
    void* (*slist_append)(void*, const char*);
    void (*slist_free_all)(void*);
} cu;
static const char* const cu_names[] = {"global_init",  "easy_init",    "easy_cleanup",  "easy_reset",   "easy_setopt",
                                       "easy_getinfo", "easy_perform", "easy_strerror", "slist_append", "slist_free_all"};
// Oqimli o'qish uchun, eski libcurl'da bo'lmasligi mumkin.
static struct {
    void* (*init)(void);
    int (*add_handle)(void*, void*);
    int (*remove_handle)(void*, void*);
    int (*cleanup)(void*);
    int (*perform)(void*, int*);
    int (*poll)(void*, void*, unsigned, int, int*);
    void* (*info_read)(void*, int*);
} cm;
static const char* const cm_names[] = {"init", "add_handle", "remove_handle", "cleanup", "perform", "poll", "info_read"};
static bool cm_ok;
static char cu_why[200];
static bool cu_obey;
static pthread_once_t cu_once = PTHREAD_ONCE_INIT;
static pthread_key_t cu_key;

// curl ichidan panic sakrab chiqmasin: uning holati yarim yo'lda qoladi.
static int cu_perform(void* h) {
    rv_guard.hold++;
    int e = cu.easy_perform(h);
    rv_guard.hold--;
    return e;
}

static void cu_load(void) {
    void* h = dlopen("libcurl.so.4", RTLD_NOW);
    if (!h) h = dlopen("libcurl.so", RTLD_NOW);
    if (!h) {
        snprintf(cu_why, sizeof cu_why, "libcurl topilmadi, uni tizimga o'rnating");
        return;
    }
    _Static_assert(sizeof cu == sizeof cu_names, "nomlar soni mos emas");
    for (size_t i = 0; i < sizeof cu_names / sizeof *cu_names; i++) {
        char n[64];
        snprintf(n, sizeof n, "curl_%s", cu_names[i]);
        void* f = dlsym(h, n);
        if (!f) {
            snprintf(cu_why, sizeof cu_why, "libcurl eski: `%s` yo'q", n);
            return;
        }
        memcpy((char*)&cu + i * sizeof f, &f, sizeof f);
    }
    _Static_assert(sizeof cm == sizeof cm_names, "nomlar soni mos emas");
    cm_ok = true;
    for (size_t i = 0; i < sizeof cm_names / sizeof *cm_names; i++) {
        char n[64];
        snprintf(n, sizeof n, "curl_multi_%s", cm_names[i]);
        void* f = dlsym(h, n);
        cm_ok &= f != NULL;
        memcpy((char*)&cm + i * sizeof f, &f, sizeof f);
    }
    const char* (*version)(void) = (const char* (*)(void))dlsym(h, "curl_version");
    int major = 0, minor = 0;
    if (version && sscanf(version(), "libcurl/%d.%d", &major, &minor) == 2) cu_obey = major > 8 || (major == 8 && minor >= 13);
    // Uzilgan ulanishga yozish dasturni o'ldirmasin.
    signal(SIGPIPE, SIG_IGN);
    if (cu.global_init(3) != 0 || pthread_key_create(&cu_key, cu.easy_cleanup) != 0) snprintf(cu_why, sizeof cu_why, "libcurl ishga tushmadi");
}

static size_t cu_body(char* p, size_t a, size_t n, void* to) {
    HtBuf* b = to;
    if (b->len + a * n > HT_MAX_REPLY) return 0;
    ht_add(b, p, a * n);
    return a * n;
}
static size_t cu_head(char* p, size_t a, size_t n, void* to) {
    HtBuf* b = to;
    n *= a;
    // Yo'naltirishda faqat oxirgi javob sarlavhalari qoladi.
    if (n > 5 && memcmp(p, "HTTP/", 5) == 0) b->len = 0;
    char *c = memchr(p, ':', n), *e = p + n;
    if (!c) return n;
    if (b->len + n > (1 << 20)) return 0;
    for (char* k = p; k < c; k++) *k = *k >= 'A' && *k <= 'Z' ? (char)(*k | 32) : *k;
    ht_add(b, p, (size_t)(c - p) + 1);
    c++;
    while (c < e && (*c == ' ' || *c == '\t')) c++;
    while (e > c && (e[-1] == ' ' || e[-1] == '\t' || e[-1] == '\r' || e[-1] == '\n')) e--;
    ht_add(b, c, (size_t)(e - c));
    ht_add(b, "\n", 1);
    return n;
}

// `sxema://host:port` bir xilmi.
static bool cu_same_origin(const char* a, const char* b) {
    const char *x = strstr(a, "://"), *y = strstr(b, "://");
    if (!x || !y) return false;
    size_t n = (size_t)(x - a) + 3 + strcspn(x + 3, "/?#"), k = (size_t)(y - b) + 3 + strcspn(y + 3, "/?#");
    return n == k && strncasecmp(a, b, n) == 0;
}

static double cu_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec * 1000 + (double)t.tv_nsec / 1e6;
}

// Umumiy tekshiruv, xatoda false.
static bool cu_ready(RvStr* method, RvStr* url, double timeout) {
    pthread_once(&cu_once, cu_load);
    const char* bad = cu_why[0] ? cu_why : !ht_token(method->data, (size_t)method->len) ? "usul nomi noto'g'ri"
        : memchr(url->data, 0, (size_t)url->len)                                       ? "manzilda nol bayt bor"
        : !(timeout > 0)                                                               ? "`timeout` musbat bo'lishi kerak"
                                                                                       : NULL;
    if (bad) rv_fail("http", bad);
    return !bad;
}
static long cu_ms(double timeout) { return timeout > 1e6 ? 1000000000L : (long)(timeout * 1000) + 1; }

// So'rovning umumiy sozlamalari. Sarlavhalar ro'yxati `list` da, uni chaqiruvchi bo'shatadi.
// `ms`: ulanish uchun eng ko'p vaqt. `custom`: GET, HEAD va POST dan boshqa usul. Libcurl xatosini qaytaradi.
static int cu_setup(void* h, RvStr* method, RvStr* url, RvStr* lines, RvStr* body, long ms, char* why, void** out_list, bool* custom) {
    const char* m = method->data;
    bool post = strcmp(m, "POST") == 0;
    // Katta tanada `100-continue` kutilmasin.
    void* list = cu.slist_append(NULL, "Expect:");
    for (char *p = lines->data, *end = p + lines->len, *q; p < end; p = q + 2) {
        q = memmem(p, (size_t)(end - p), "\r\n", 2);
        char* col = memchr(p, ':', (size_t)(q - p));
        if (!ht_token(p, (size_t)(col - p))) continue;
        size_t n = (size_t)(q - p);
        char* line = rv_alloc(n + 1);
        memcpy(line, p, n);
        // Bo'sh qiymatli sarlavha libcurl'da `nom;` deb yoziladi.
        while (n && line[n - 1] == ' ') n--;
        if (n == (size_t)(col - p) + 1) line[n - 1] = ';';
        line[n] = 0;
        list = cu.slist_append(list, line);
        free(line);
    }
    cu.easy_setopt(h, 99, 1L);                         // NOSIGNAL
    cu.easy_setopt(h, 10010, why);                     // ERRORBUFFER
    cu.easy_setopt(h, 10002, url->data);               // URL
    cu.easy_setopt(h, 156, ms < 15000 ? ms : 15000L);  // CONNECTTIMEOUT_MS
    cu.easy_setopt(h, 68, 10L);                        // MAXREDIRS
    cu.easy_setopt(h, 10018, "raven");                 // USERAGENT
    cu.easy_setopt(h, 10023, list);                    // HTTPHEADER
    // Faqat http va https: 7.85 dan eski libcurl'da bitli ko'rinishi bor.
    int e = cu.easy_setopt(h, 10318, "http,https") ? cu.easy_setopt(h, 181, 3L) : 0;
    if (!e) e = cu.easy_setopt(h, 10319, "http,https") ? cu.easy_setopt(h, 182, 3L) : 0;
    if (body->len || post) {
        cu.easy_setopt(h, 30120, (int64_t)body->len);  // POSTFIELDSIZE_LARGE
        cu.easy_setopt(h, 10015, body->data);          // POSTFIELDS
    }
    *custom = false;
    if (strcmp(m, "HEAD") == 0) cu.easy_setopt(h, 44, 1L);                              // NOBODY
    else if (!post && (body->len || strcmp(m, "GET") != 0)) *custom = true;
    if (*custom) cu.easy_setopt(h, 10036, m);  // CUSTOMREQUEST
    // FOLLOWLOCATION. 2: 303 dan keyin DELETE emas, GET ketadi. 8.13 dan eski libcurl buni bilmaydi.
    cu.easy_setopt(h, 52, !*custom ? 1L : cu_obey ? 2L : 0L);
    *out_list = list;
    return e;
}

typedef struct {
    int len;
    uint8_t b[16];
} HtIp;
static bool ht_addr(const char* s, HtIp* o) {
    if (inet_pton(AF_INET, s, o->b) == 1) return o->len = 4, true;
    if (inet_pton(AF_INET6, s, o->b) != 1) return false;
    static const uint8_t v4[12] = {[10] = 0xFF, [11] = 0xFF};
    o->len = 16;
    if (!memcmp(o->b, v4, 12)) {
        memmove(o->b, o->b + 12, 4);
        o->len = 4;
    }
    return true;
}
// `10.0.0.1` yoki `10.0.0.0/8`.
static bool ht_net(const char* net, const HtIp* ip, bool* valid) {
    char b[64];
    snprintf(b, sizeof b, "%s", net);
    char* slash = strchr(b, '/');
    if (slash) *slash++ = 0;
    HtIp n;
    *valid = false;
    if (!ht_addr(b, &n)) return false;
    int bits = n.len * 8;
    if (slash) {
        char* e;
        long v = strtol(slash, &e, 10);
        if (*e || e == slash || v < 0 || v > bits) return false;
        bits = (int)v;
    }
    *valid = true;
    if (!ip || ip->len != n.len || memcmp(ip->b, n.b, (size_t)bits / 8)) return false;
    return bits % 8 == 0 || ((ip->b[bits / 8] ^ n.b[bits / 8]) >> (8 - bits % 8)) == 0;
}

// ---- Xavfsiz tashqi so'rov ----

// Manzilni foydalanuvchi bergan: ichki tarmoqqa ulanib bo'lmaydi. `allow`: istisnolar, vergul bilan.
typedef struct {
    const char* allow;
    char refused[INET6_ADDRSTRLEN];
} CuGuard;
// curl.h dagi `curl_sockaddr`.
typedef struct {
    int family, socktype, protocol;
    unsigned addrlen;
    struct sockaddr addr;
} CuAddr;

// Internetdagi oddiy manzilmi (IANA'ning maxsus manzillar ro'yxati).
static bool ht_public(const HtIp* ip) {
    static const char* const inner[] = {
        "0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16", "172.16.0.0/12", "192.0.0.0/24", "192.0.2.0/24",
        "192.88.99.0/24", "192.168.0.0/16", "198.18.0.0/15", "198.51.100.0/24", "203.0.113.0/24", "224.0.0.0/4", "240.0.0.0/4",
        "2001::/23", "2001:db8::/32", "2002::/16", "3fff::/20",
    };
    bool valid;
    if (ip->len == 16) {
        // NAT64: ichida IPv4 manzil bor.
        if (ht_net("64:ff9b::/96", ip, &valid)) {
            HtIp v4 = {.len = 4};
            memcpy(v4.b, ip->b + 12, 4);
            return ht_public(&v4);
        }
        if (!ht_net("2000::/3", ip, &valid)) return false;
    }
    for (size_t i = 0; i < sizeof inner / sizeof *inner; i++) {
        if (ht_net(inner[i], ip, &valid)) return false;
    }
    return true;
}
static bool cu_allowed(const char* list, const HtIp* ip, bool* valid) {
    bool found = false;
    *valid = true;
    for (const char *p = list, *q; *p; p = *q ? q + 1 : q) {
        q = p + strcspn(p, ",");
        char one[64];
        bool good = false;
        if (q - p < (int)sizeof one) {
            snprintf(one, sizeof one, "%.*s", (int)(q - p), p);
            found |= ht_net(one, ip, &good);
        }
        *valid &= good;
    }
    return found;
}
// Nom emas, ulanilayotgan manzilning o'zi tekshiriladi: DNS javobi keyin o'zgarsa ham, yo'naltirishda ham shu yerdan o'tadi.
static int cu_socket(void* to, int purpose, CuAddr* a) {
    CuGuard* g = to;
    HtIp ip;
    bool valid;
    (void)purpose;
    void* raw = a->family == AF_INET ? (void*)&((struct sockaddr_in*)&a->addr)->sin_addr
                : a->family == AF_INET6 ? (void*)&((struct sockaddr_in6*)&a->addr)->sin6_addr : NULL;
    char text[INET6_ADDRSTRLEN] = "?";
    if (!raw || !inet_ntop(a->family, raw, text, sizeof text) || !ht_addr(text, &ip) || !(ht_public(&ip) || cu_allowed(g->allow, &ip, &valid))) {
        memcpy(g->refused, text, sizeof text);
        return -1;
    }
    return socket(a->family, a->socktype | SOCK_CLOEXEC, a->protocol);
}

static int64_t cu_fetch(RvStr* method, RvStr* url, RvStr* lines, RvStr* body, double timeout, CuGuard* guard);
static int64_t http_fetch(RvStr* method, RvStr* url, RvStr* lines, RvStr* body, double timeout) {
    return cu_fetch(method, url, lines, body, timeout, NULL);
}
static int64_t http_fetch_safe(RvStr* method, RvStr* url, RvStr* lines, RvStr* body, double timeout, RvStr* allow) {
    CuGuard g = {.allow = allow->data};
    bool valid;
    cu_allowed(allow->data, NULL, &valid);
    if (!valid) {
        rv_fail("http", "istisno `10.0.0.1` yoki `10.0.0.0/8` ko'rinishida yoziladi");
        return 0;
    }
    return cu_fetch(method, url, lines, body, timeout, &g);
}

static int64_t cu_fetch(RvStr* method, RvStr* url, RvStr* lines, RvStr* body, double timeout, CuGuard* guard) {
    if (!cu_ready(method, url, timeout)) return 0;
    rv_flush();
    // Har oqimda bitta tutqich: ulanishlar qayta ishlatiladi.
    // Xavfsiz so'rovniki alohida: oddiy so'rov ochgan ichki ulanish qayta ishlatilmasin.
    void* h = guard ? NULL : pthread_getspecific(cu_key);
    if (h) {
        cu.easy_reset(h);
    } else {
        h = cu.easy_init();
        if (!h) {
            rv_fail("http", "libcurl ishga tushmadi");
            return 0;
        }
        if (!guard) pthread_setspecific(cu_key, h);
    }
    HtBuf out = {0}, head = {0};
    char why[256] = "";
    void* list;
    bool custom;
    long ms = cu_ms(timeout);
    int e = cu_setup(h, method, url, lines, body, ms, why, &list, &custom);
    cu.easy_setopt(h, 155, ms);         // TIMEOUT_MS
    cu.easy_setopt(h, 10102, "");       // ACCEPT_ENCODING
    cu.easy_setopt(h, 20011, cu_body);  // WRITEFUNCTION
    cu.easy_setopt(h, 10001, &out);     // WRITEDATA
    cu.easy_setopt(h, 20079, cu_head);  // HEADERFUNCTION
    cu.easy_setopt(h, 10029, &head);    // HEADERDATA
    if (guard) {
        // Proksi o'rnatilgan bo'lsa, manzilni u ochadi va tekshiruv foydasiz bo'lardi.
        cu.easy_setopt(h, 10004, "");         // PROXY
        cu.easy_setopt(h, 10177, "*");        // NOPROXY
        cu.easy_setopt(h, 20163, cu_socket);  // OPENSOCKETFUNCTION
        cu.easy_setopt(h, 10164, guard);      // OPENSOCKETDATA
    }
    double until = cu_now() + (double)ms;
    if (!e) e = cu_perform(h);
    long status = 0;
    cu.easy_getinfo(h, 0x200002, &status);  // RESPONSE_CODE
    // Eski libcurl'da shu ish qo'lda. Faqat o'sha serverda: `Authorization` begonaga ketmasin.
    char* at = NULL;
    for (int hop = 0; !e && custom && !cu_obey; hop++) {
        char* to = NULL;
        cu.easy_getinfo(h, 0x10001F, &to);  // REDIRECT_URL
        if (!to || !cu_same_origin(at ? at : url->data, to)) break;
        if (hop == 10) {
            e = 47;  // TOO_MANY_REDIRECTS
            break;
        }
        to = strdup(to);
        if (!to) rv_oom();
        free(at);
        at = to;
        if (status == 303) {
            custom = false;
            cu.easy_setopt(h, 10036, NULL);  // CUSTOMREQUEST
            cu.easy_setopt(h, 80, 1L);       // HTTPGET
            cu.easy_setopt(h, 52, 1L);       // FOLLOWLOCATION
        }
        double left = until - cu_now();
        cu.easy_setopt(h, 155, left > 1 ? (long)left : 1L);  // TIMEOUT_MS
        cu.easy_setopt(h, 10002, at);                        // URL
        out.len = 0;
        e = cu_perform(h);
        cu.easy_getinfo(h, 0x200002, &status);
    }
    free(at);
    // Tutqichda lokal o'zgaruvchilarga ko'rsatkich qolmasin.
    if (guard) cu.easy_cleanup(h);
    else cu.easy_reset(h);
    cu.slist_free_all(list);
    if (e && guard && guard->refused[0]) {
        char t[128];
        snprintf(t, sizeof t, "ichki manzilga ulanish taqiqlangan: %s", guard->refused);
        rv_fail("http", t);
    } else if (e) {
        rv_fail("http", e == 23 ? "javob juda katta" : why[0] ? why : cu.easy_strerror(e));
    } else {
        ht_part(2, rv_from_bytes(head.p ? head.p : "", (int64_t)head.len));
        ht_body(out.p ? out.p : "", out.len);
    }
    free(out.p);
    free(head.p);
    return status;
}

// ---- Oqimli javob ----

typedef struct HtStream {
    struct HtStream* next;
    int64_t id;
    void *easy, *multi, *list;
    // `out` ning `at` gacha qismi berilgan, `scan` gacha qismida yangi qator yo'q.
    HtBuf out, head;
    size_t at, scan;
    long status, ms;
    // `ready`: sarlavhalar keldi. `done`: javob tugadi, `error`: libcurl xatosi bilan.
    bool ready, done, busy, closed;
    int error;
    char why[256];
} HtStream;
static pthread_mutex_t st_mu = PTHREAD_MUTEX_INITIALIZER;
static HtStream* st_all;
static int64_t st_last;

static size_t st_body(char* p, size_t a, size_t n, void* to) {
    HtStream* s = to;
    ht_add(&s->out, p, a * n);
    s->ready = true;
    return a * n;
}
static size_t st_head(char* p, size_t a, size_t n, void* to) {
    HtStream* s = to;
    if (a * n <= 2) {
        // Yo'naltirish va 1xx dan keyin yana sarlavha keladi.
        cu.easy_getinfo(s->easy, 0x200002, &s->status);  // RESPONSE_CODE
        if (s->status >= 200 && (s->status < 300 || s->status >= 400)) s->ready = true;
    }
    return cu_head(p, a, n, &s->head);
}

static void st_free(HtStream* s) {
    rv_guard.hold++;
    if (s->multi) {
        cm.remove_handle(s->multi, s->easy);
        cm.cleanup(s->multi);
    }
    if (s->easy) cu.easy_cleanup(s->easy);
    cu.slist_free_all(s->list);
    rv_guard.hold--;
    free(s->out.p);
    free(s->head.p);
    free(s);
}
// Oqimni band qiladi: bir vaqtda faqat bitta o'quvchi bo'ladi.
static HtStream* st_take(int64_t id) {
    pthread_mutex_lock(&st_mu);
    HtStream* s = st_all;
    while (s && s->id != id) s = s->next;
    bool busy = s && s->busy;
    if (s) s->busy = true;
    pthread_mutex_unlock(&st_mu);
    if (!busy) return s;
    rv_fail("http", "bu javobni boshqa oqim o'qiyapti");
    return NULL;
}
static void st_give(HtStream* s, bool end) {
    pthread_mutex_lock(&st_mu);
    s->busy = false;
    end |= s->closed;
    if (end) {
        HtStream** p = &st_all;
        while (*p != s) p = &(*p)->next;
        *p = s->next;
    }
    pthread_mutex_unlock(&st_mu);
    if (end) st_free(s);
}
static void http_stream_close(int64_t id) {
    pthread_mutex_lock(&st_mu);
    HtStream** p = &st_all;
    while (*p && (*p)->id != id) p = &(*p)->next;
    HtStream* s = *p;
    // O'qiyotgan oqim bo'lsa, u tugatgach o'zi yopadi.
    if (s && s->busy) s->closed = true, s = NULL;
    if (s) *p = s->next;
    pthread_mutex_unlock(&st_mu);
    if (s) st_free(s);
}

// Yangi bayt kelguncha yoki javob tugaguncha kutadi. `head`: sarlavhalar kelguncha. Jimlik `ms` dan oshsa xato.
static void st_wait(HtStream* s, bool head) {
    size_t had = s->out.len;
    double until = cu_now() + (double)s->ms;
    rv_guard.hold++;
    while (!s->done && !s->closed && (head ? !s->ready : s->out.len == had)) {
        int running = 0, e = cm.perform(s->multi, &running);
        struct {
            int msg;
            void* easy;
            union {
                void* p;
                int result;
            } data;
        }* m;
        int left;
        if (!e && running == 0) {
            s->done = true;
            while ((m = cm.info_read(s->multi, &left)))
                if (m->msg == 1) s->error = m->data.result;  // CURLMSG_DONE
        } else if (e) {
            s->done = true;
            s->error = 2;  // FAILED_INIT
        } else if (head ? !s->ready : s->out.len == had) {
            double rest = until - cu_now();
            if (rest <= 0) {
                s->done = true;
                s->error = 28;  // OPERATION_TIMEDOUT
                snprintf(s->why, sizeof s->why, "server %.1f soniya jim turdi", (double)s->ms / 1000);
            } else {
                // `close` boshqa oqimdan chaqirilsa ham tez sezilsin.
                cm.poll(s->multi, NULL, 0, rest < 200 ? (int)rest + 1 : 200, NULL);
            }
        }
    }
    rv_guard.hold--;
}
static void st_fail(HtStream* s) { rv_fail("http", s->why[0] ? s->why : cu.easy_strerror(s->error)); }

// Javob sarlavhalari kelguncha kutadi. Oqim raqami, xatoda 0.
static int64_t http_stream_open(RvStr* method, RvStr* url, RvStr* lines, RvStr* body, double timeout) {
    if (!cu_ready(method, url, timeout)) return 0;
    if (!cm_ok) {
        rv_fail("http", "oqimli o'qish uchun libcurl 7.66 yoki yangisi kerak");
        return 0;
    }
    rv_flush();
    HtStream* s = rv_alloc(sizeof *s);
    memset(s, 0, sizeof *s);
    s->easy = cu.easy_init();
    void* multi = s->easy ? cm.init() : NULL;
    s->ms = cu_ms(timeout);
    bool custom;
    s->error = multi ? cu_setup(s->easy, method, url, lines, body, s->ms, s->why, &s->list, &custom) : 2;
    if (!s->error) {
        if (body->len) cu.easy_setopt(s->easy, 10165, body->data);  // COPYPOSTFIELDS
        cu.easy_setopt(s->easy, 20011, st_body);                    // WRITEFUNCTION
        cu.easy_setopt(s->easy, 10001, s);                          // WRITEDATA
        cu.easy_setopt(s->easy, 20079, st_head);                    // HEADERFUNCTION
        cu.easy_setopt(s->easy, 10029, s);                          // HEADERDATA
        cu.easy_setopt(s->easy, 265, 1L);                           // SUPPRESS_CONNECT_HEADERS
        if (cm.add_handle(multi, s->easy) == 0) s->multi = multi;
        else s->error = 2;
    }
    if (multi && !s->multi) cm.cleanup(multi);
    if (!s->error) st_wait(s, true);
    if (s->error && !s->ready) {
        st_fail(s);
        st_free(s);
        return 0;
    }
    cu.easy_getinfo(s->easy, 0x200002, &s->status);
    ht_part(2, rv_from_bytes(s->head.p ? s->head.p : "", (int64_t)s->head.len));
    pthread_mutex_lock(&st_mu);
    int64_t id = s->id = ++st_last;
    s->next = st_all;
    st_all = s;
    pthread_mutex_unlock(&st_mu);
    return id;
}
static int64_t http_stream_status(int64_t id) {
    HtStream* s = st_take(id);
    if (!s) return 0;
    int64_t n = s->status;
    st_give(s, false);
    return n;
}

// Navbatdagi bo'lak yoki qator `part` ga tushadi: qator matn (3), bo'lak baytlar (4). Javob tugasa false.
static bool http_stream_next(int64_t id, bool line) {
    HtStream* s = st_take(id);
    if (!s) return false;
    for (;;) {
        char* p = s->out.p ? s->out.p + s->at : NULL;
        size_t n = s->out.len - s->at, take = n, skip = 0;
        if (line && n) {
            char* q = memchr(s->out.p + s->scan, '\n', s->out.len - s->scan);
            s->scan = s->out.len;
            if (q) take = (size_t)(q - p), skip = 1;
            else if (!s->done && n <= HT_MAX_REPLY) take = 0;
            if (skip && take && p[take - 1] == '\r') take--, skip++;
        }
        if (line && n > HT_MAX_REPLY && !skip) {
            rv_fail("http", "qator juda uzun");
            st_give(s, true);
            return false;
        }
        if (take || skip) {
            if (line) ht_part(3, rv_from_bytes(p, (int64_t)take));
            else ht_part(4, rv_str_of(p, (int64_t)take));
            s->at += take + skip;
            s->scan = s->at;
            if (s->at == s->out.len) s->at = s->scan = s->out.len = 0;
            st_give(s, false);
            return true;
        }
        if (s->done) {
            if (s->error) st_fail(s);
            st_give(s, true);
            return false;
        }
        if (s->at) {
            s->out.len -= s->at;
            memmove(s->out.p, s->out.p + s->at, s->out.len);
            s->scan -= s->at;
            s->at = 0;
        }
        st_wait(s, false);
        if (s->closed) {
            st_give(s, true);
            return false;
        }
    }
}
