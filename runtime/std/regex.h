// ---- regex ----
// Namuna -> daraxt -> baytlar ustidagi NFA. Mos kelgan joyni ish vaqtida quriladigan DFA topadi
// (oldinga: oxirini, orqaga: boshini), guruhlarni esa faqat shu bo'lak ichida Pike mashinasi.
// Orqaga qaytish yo'q: bitta qidiruv vaqti doim matn uzunligiga proporsional.

enum {
    RX_INSTS = 50000, // dastur hajmi chegarasi
    RX_WORK = 400000, // bo'sh takrorlar ham shu hisobga kiradi
    RX_DEPTH = 200,
    RX_GROUPS = 1000,
    RX_CACHE = 16,
    RX_TABLE = 1 << 18, // bitta DFA jadvali, int32 hisobida
    RX_MAX = 0x10FFFF,
};

typedef enum { RXN_EMPTY, RXN_CLASS, RXN_ASSERT, RXN_GROUP, RXN_CAT, RXN_ALT, RXN_REP } RxKind;
typedef enum { RXA_BOT, RXA_EOT, RXA_BOL, RXA_EOL, RXA_WORD, RXA_NWORD } RxAssert;
typedef enum { RXO_FAIL, RXO_MATCH, RXO_BYTE, RXO_SET, RXO_SPLIT, RXO_SAVE, RXO_ASSERT } RxOp;
// Qo'shni belgi turi: shartlar (`^ $ \b`) faqat shunga qaraydi.
enum { RXC_EDGE, RXC_LINE, RXC_WORD, RXC_OTHER };

typedef struct {
    uint32_t lo, hi;
} RxRange;
typedef struct {
    RxKind kind;
    bool lazy, nullable;
    // CLASS: oraliqlar; CAT, ALT: bolalar; REP: eng kam va eng ko'p (-1: cheksiz); ASSERT, GROUP: turi yoki raqami.
    int a, b;
    int kid, set;
} RxNode;
typedef struct {
    uint8_t op, lo, hi;
    int x, y;
} RxInst;
typedef struct {
    uint64_t w[4];
} RxSet;

typedef struct {
    RxInst* in;
    int n, cap;
    RxSet* sets;
    int nsets, setcap;
    int start, scan; // scan: istalgan joydan boshlash
    bool asserts, reverse;
    uint8_t cls[256];
    int ncls, rep[257];
} RxProg;

typedef struct {
    int off, len, ctx;
} RxState;
// Holat raqami oldindan `stride` ga ko'paytirilgan, 0: boshqa mos kelmaydi.
// Katak: raqam * 2 + (shu baytdan oldin moslik tugadimi), -1: hali hisoblanmagan.
typedef struct {
    int32_t* tr;
    RxState* st;
    int n, cap, stride;
    int32_t* items;
    int ilen, icap;
    int32_t* ht;
    int hcap;
    int start[8], idle;
} RxDfa;

typedef struct {
    char* key;
    size_t klen;
    uint64_t used;
    int groups;
    RxProg fwd, rev;
    RxDfa df, dr;
    char* pre; // har moslik shu baytlar bilan boshlanadi
    size_t npre;
    bool literal, anchored;
    // Ishchi xotira.
    uint32_t *mark, gen;
    int *stack, *a, *b;
    int64_t *ca, *cb;
} Rx;

#define RX_PUSH(arr, n, cap, v)                                         \
    do {                                                                \
        if ((n) == (cap)) {                                             \
            int rx_c = (cap) ? (cap) * 2 : 16;                          \
            (arr) = rv_realloc((arr), (size_t)rx_c * sizeof *(arr));    \
            (cap) = rx_c;                                               \
        }                                                               \
        (arr)[(n)++] = (v);                                             \
    } while (0)

static bool rx_word(int c) { return (c >= '0' && c <= '9') || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || c == '_'; }
static int rx_ctx(int c) { return c < 0 ? RXC_EDGE : c == '\n' ? RXC_LINE : rx_word(c) ? RXC_WORD : RXC_OTHER; }

static bool rx_holds(RxAssert k, int left, int right) {
    switch (k) {
    case RXA_BOT: return left == RXC_EDGE;
    case RXA_EOT: return right == RXC_EDGE;
    case RXA_BOL: return left <= RXC_LINE;
    case RXA_EOL: return right <= RXC_LINE;
    case RXA_WORD: return (left == RXC_WORD) != (right == RXC_WORD);
    case RXA_NWORD: return (left == RXC_WORD) == (right == RXC_WORD);
    }
    return false;
}

// ---- Namunani o'qish ----

typedef struct {
    const uint8_t* p;
    size_t n, i;
    bool fold, dotall, multi, bad;
    int groups;
    RxNode* nodes;
    int nn, ncap;
    RxRange* rs;
    int nr, rcap;
    int* kids;
    int nk, kcap;
    int* tmp;
    int nt, tcap;
} RxParse;

static int rx_error(RxParse* q, size_t at, const char* msg) {
    if (!q->bad) {
        size_t pos = 1;
        for (size_t i = 0; i < at && i < q->n; i++) pos += (q->p[i] & 0xC0) != 0x80;
        char b[200];
        snprintf(b, sizeof b, "%s (%zu-belgi)", msg, pos);
        rv_fail("regex", b);
    }
    q->bad = true;
    q->i = q->n;
    return 0;
}

static int rx_node(RxParse* q, RxNode x) {
    x.set = -1;
    RX_PUSH(q->nodes, q->nn, q->ncap, x);
    return q->nn - 1;
}

static uint32_t rx_char(RxParse* q) {
    uint8_t c = q->p[q->i++];
    int k = c < 0xC0 ? 0 : c < 0xE0 ? 1 : c < 0xF0 ? 2 : 3;
    uint32_t v = k ? c & (0x3Fu >> k) : c;
    for (; k && q->i < q->n; k--) v = v << 6 | (q->p[q->i++] & 0x3F);
    return v > RX_MAX ? 0xFFFD : v;
}
static bool rx_eat(RxParse* q, char c) {
    if (q->i >= q->n || q->p[q->i] != (uint8_t)c) return false;
    q->i++;
    return true;
}
static void rx_range(RxParse* q, uint32_t lo, uint32_t hi) {
    RxRange r = {lo, hi};
    RX_PUSH(q->rs, q->nr, q->rcap, r);
}

static int rx_cmp(const void* a, const void* b) {
    uint32_t x = ((const RxRange*)a)->lo, y = ((const RxRange*)b)->lo;
    return (x > y) - (x < y);
}
// `off` dan keyingi oraliqlarni tartiblaydi, birlashtiradi va kerak bo'lsa teskarisini oladi.
static void rx_tidy(RxParse* q, int off, bool negate) {
    if (q->fold) {
        for (int i = off, n = q->nr; i < n; i++) {
            for (uint32_t base = 'A'; base <= 'a'; base += 32) {
                uint32_t lo = q->rs[i].lo > base ? q->rs[i].lo : base, hi = q->rs[i].hi < base + 25 ? q->rs[i].hi : base + 25;
                if (lo <= hi) rx_range(q, lo ^ 32, hi ^ 32);
            }
        }
    }
    int n = q->nr - off, m = 0;
    RxRange* r = q->rs + off;
    if (n > 1) qsort(r, (size_t)n, sizeof *r, rx_cmp);
    for (int i = 0; i < n; i++) {
        if (m && r[i].lo <= r[m - 1].hi + 1) {
            if (r[i].hi > r[m - 1].hi) r[m - 1].hi = r[i].hi;
        } else {
            r[m++] = r[i];
        }
    }
    q->nr = off + m;
    if (!negate) return;
    uint32_t from = 0;
    for (int i = 0; i < m; i++) {
        RxRange x = q->rs[off + i];
        if (x.lo > from) rx_range(q, from, x.lo - 1);
        from = x.hi + 1;
    }
    if (from <= RX_MAX) rx_range(q, from, RX_MAX);
    memmove(q->rs + off, q->rs + off + m, (size_t)(q->nr - off - m) * sizeof *q->rs);
    q->nr -= m;
}
static int rx_class(RxParse* q, int off, bool negate) {
    rx_tidy(q, off, negate);
    return rx_node(q, (RxNode){.kind = RXN_CLASS, .a = off, .b = q->nr - off});
}

// `\d \w \s` va katta harflilari. Boshqa harfda false.
static bool rx_perl(RxParse* q, int c) {
    static const RxRange digit[] = {{'0', '9'}}, space[] = {{9, 13}, {' ', ' '}}, word[] = {{'0', '9'}, {'A', 'Z'}, {'_', '_'}, {'a', 'z'}};
    const RxRange* r;
    int n;
    switch (c | 32) {
    case 'd': r = digit, n = 1; break;
    case 's': r = space, n = 2; break;
    case 'w': r = word, n = 4; break;
    default: return false;
    }
    if (c & 32) {
        for (int i = 0; i < n; i++) rx_range(q, r[i].lo, r[i].hi);
        return true;
    }
    uint32_t from = 0;
    for (int i = 0; i < n; i++) {
        rx_range(q, from, r[i].lo - 1);
        from = r[i].hi + 1;
    }
    rx_range(q, from, RX_MAX);
    return true;
}

static int rx_hex(int c) { return c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1; }

// `\` dan keyingi bitta belgini bildiradigan yozuv. `at`: `\` turgan joy.
static uint32_t rx_escape(RxParse* q, size_t at) {
    uint32_t c = rx_char(q);
    if (c == 'n') return '\n';
    if (c == 't') return '\t';
    if (c == 'r') return '\r';
    if (c == 'x') {
        uint32_t v = 0;
        int k = 0;
        if (rx_eat(q, '{')) {
            for (; q->i < q->n && k < 8 && rx_hex(q->p[q->i]) >= 0; k++) v = v << 4 | (uint32_t)rx_hex(q->p[q->i++]);
            if (!k || !rx_eat(q, '}')) return (uint32_t)rx_error(q, at, "`\\x{...}` ichida 16 lik son va `}` kutilgan");
        } else {
            for (; q->i < q->n && k < 2 && rx_hex(q->p[q->i]) >= 0; k++) v = v << 4 | (uint32_t)rx_hex(q->p[q->i++]);
            if (k < 2) return (uint32_t)rx_error(q, at, "`\\x` dan keyin ikkita 16 lik raqam kutilgan");
        }
        if (v > RX_MAX || (v >= 0xD800 && v < 0xE000)) return (uint32_t)rx_error(q, at, "bunday Unicode belgi yo'q");
        return v;
    }
    if (c > ' ' && c < 127 && !rx_word((int)c)) return c;
    if (c >= '1' && c <= '9')
        return (uint32_t)rx_error(q, at, "guruhga qayta havola (`\\1`) yo'q: qidiruv doim chiziqli vaqtda ishlaydi");
    char b[100];
    if (c > ' ' && c < 127) snprintf(b, sizeof b, "noma'lum belgi `\\%c`", (int)c);
    else snprintf(b, sizeof b, "`\\` dan keyin harf yoki tinish belgisi kutilgan");
    return (uint32_t)rx_error(q, at, b);
}

static int rx_brackets(RxParse* q, size_t at) {
    int off = q->nr;
    bool negate = rx_eat(q, '^');
    for (bool first = true;; first = false) {
        if (q->i >= q->n) return rx_error(q, at, "`]` yetishmaydi");
        size_t from = q->i;
        uint32_t lo = rx_char(q), hi;
        if (lo == ']' && !first) break;
        if (lo == '[' && q->i < q->n && q->p[q->i] == ':') {
            size_t j = q->i + 1;
            while (j < q->n && (q->p[j] | 32) >= 'a' && (q->p[j] | 32) <= 'z') j++;
            if (j > q->i + 1 && j + 1 < q->n && q->p[j] == ':' && q->p[j + 1] == ']')
                return rx_error(q, from, "`[:nom:]` yo'q, `\\d \\w \\s` yoki oraliq yozing");
        }
        bool set = false;
        if (lo == '\\') {
            if (q->i >= q->n) return rx_error(q, from, "`\\` dan keyin belgi yo'q");
            set = rx_perl(q, q->p[q->i]);
            if (set) q->i++;
            else lo = rx_escape(q, from);
        }
        if (q->bad) return 0;
        // `-` oxirida yoki `]` oldida oddiy belgi.
        if (q->i + 1 >= q->n || q->p[q->i] != '-' || q->p[q->i + 1] == ']') {
            if (!set) rx_range(q, lo, lo);
            continue;
        }
        q->i++;
        size_t to = q->i;
        hi = rx_char(q);
        if (hi == '\\') {
            if (q->i >= q->n) return rx_error(q, to, "`\\` dan keyin belgi yo'q");
            if (rx_perl(q, q->p[q->i])) set = true;
            else hi = rx_escape(q, to);
        }
        if (q->bad) return 0;
        if (set) return rx_error(q, from, "oraliq chetida `\\d` kabi to'plam turolmaydi, `\\-` yozing");
        if (hi < lo) return rx_error(q, from, "oraliq teskari: boshi oxiridan katta");
        rx_range(q, lo, hi);
    }
    return rx_class(q, off, negate);
}

static bool rx_number(RxParse* q, size_t* j, int* out) {
    size_t from = *j;
    int v = 0;
    for (; *j < q->n && q->p[*j] >= '0' && q->p[*j] <= '9'; ++*j) v = v > RX_INSTS ? v : v * 10 + (q->p[*j] - '0');
    *out = v;
    return *j > from;
}
// `{n}`, `{n,}`, `{n,m}`. Boshqacha `{` oddiy belgi, unda joyidan siljimaydi.
static bool rx_counts(RxParse* q, int* lo, int* hi) {
    if (q->i >= q->n || q->p[q->i] != '{') return false;
    size_t j = q->i + 1;
    bool has = rx_number(q, &j, lo);
    *hi = *lo;
    if (j < q->n && q->p[j] == ',') {
        j++;
        bool top = rx_number(q, &j, hi);
        if (!top) *hi = -1;
        if (!has && !top) return false;
    } else if (!has) {
        return false;
    }
    if (j >= q->n || q->p[j] != '}') return false;
    if (!has) rx_error(q, q->i, "`{,m}` o'rniga `{0,m}` yozing");
    else if (*lo > RX_INSTS || *hi > RX_INSTS) rx_error(q, q->i, "takror soni juda katta");
    else if (*hi >= 0 && *hi < *lo) rx_error(q, q->i, "takror chegarasi teskari: `{n,m}` da n <= m");
    else q->i = j + 1;
    return true;
}
static bool rx_repeat(RxParse* q, int* lo, int* hi) {
    *lo = 0;
    *hi = -1;
    if (rx_eat(q, '*')) return true;
    if (rx_eat(q, '+')) return *lo = 1;
    if (rx_eat(q, '?')) return *hi = 1;
    return rx_counts(q, lo, hi);
}

static int rx_alt(RxParse* q, int depth);

static int rx_group(RxParse* q, size_t at, int depth) {
    if (depth >= RX_DEPTH) return rx_error(q, at, "qavslar juda chuqur");
    int id = 0;
    if (rx_eat(q, '?')) {
        int c = q->i < q->n ? q->p[q->i] : 0, d = q->i + 1 < q->n ? q->p[q->i + 1] : 0;
        if (c == '=' || c == '!' || (c == '<' && (d == '=' || d == '!')))
            return rx_error(q, at, "oldinga va orqaga qarash (`(?=`, `(?<=`) yo'q: qidiruv doim chiziqli vaqtda ishlaydi");
        if (c == 'P' || c == '<') return rx_error(q, at, "nomli guruh yo'q, oddiy `(...)` yozing");
        if (c == 'i' || c == 's' || c == 'm') return rx_error(q, at, "bayroqlar `(?i)` faqat namuna boshida yoziladi");
        if (c != ':') return rx_error(q, at, "`(?` dan keyin `:` kutilgan");
        q->i++;
    } else {
        id = ++q->groups;
        if (id > RX_GROUPS) return rx_error(q, at, "guruhlar juda ko'p");
    }
    int x = rx_alt(q, depth + 1);
    if (q->bad) return 0;
    if (!rx_eat(q, ')')) return rx_error(q, at, "`)` yetishmaydi");
    return id ? rx_node(q, (RxNode){.kind = RXN_GROUP, .a = id, .kid = x, .nullable = q->nodes[x].nullable}) : x;
}

static int rx_atom(RxParse* q, int depth) {
    size_t at = q->i;
    int off = q->nr, kind;
    uint32_t c = rx_char(q);
    switch (c) {
    case '(': return rx_group(q, at, depth);
    case '[': return rx_brackets(q, at);
    case '.':
        if (!q->dotall) rx_range(q, '\n', '\n');
        return rx_class(q, off, true);
    case '^': kind = q->multi ? RXA_BOL : RXA_BOT; break;
    case '$': kind = q->multi ? RXA_EOL : RXA_EOT; break;
    case '\\':
        if (q->i >= q->n) return rx_error(q, at, "`\\` dan keyin belgi yo'q");
        if (rx_perl(q, q->p[q->i])) {
            q->i++;
            return rx_class(q, off, false);
        }
        if (rx_eat(q, 'b')) {
            kind = RXA_WORD;
            break;
        }
        if (rx_eat(q, 'B')) {
            kind = RXA_NWORD;
            break;
        }
        c = rx_escape(q, at);
        // fallthrough
    default:
        rx_range(q, c, c);
        return rx_class(q, off, false);
    }
    return rx_node(q, (RxNode){.kind = RXN_ASSERT, .a = kind, .nullable = true});
}

// `tmp` dagi `from` dan keyingi bolalarni bitta tugunga yig'adi.
static int rx_join(RxParse* q, RxKind kind, int from) {
    int n = q->nt - from, off = q->nk;
    q->nt = from;
    if (n == 0) return rx_node(q, (RxNode){.kind = RXN_EMPTY, .nullable = true});
    if (n == 1) return q->tmp[from];
    bool nullable = kind == RXN_CAT;
    for (int i = 0; i < n; i++) {
        int k = q->tmp[from + i];
        RX_PUSH(q->kids, q->nk, q->kcap, k);
        nullable = kind == RXN_CAT ? nullable && q->nodes[k].nullable : nullable || q->nodes[k].nullable;
    }
    return rx_node(q, (RxNode){.kind = kind, .a = off, .b = n, .nullable = nullable});
}

static int rx_cat(RxParse* q, int depth) {
    int from = q->nt, lo, hi;
    while (q->i < q->n && q->p[q->i] != '|' && q->p[q->i] != ')') {
        size_t at = q->i;
        if (rx_repeat(q, &lo, &hi)) return rx_error(q, at, "takrorlash belgisidan oldin takrorlanadigan narsa yo'q");
        int x = rx_atom(q, depth);
        if (q->bad) return 0;
        size_t was = at;
        at = q->i;
        if (rx_repeat(q, &lo, &hi)) {
            if (q->nodes[x].kind == RXN_ASSERT && q->p[was] != '(') return rx_error(q, at, "`^ $ \\b \\B` takrorlanmaydi");
            bool lazy = rx_eat(q, '?');
            x = rx_node(q, (RxNode){.kind = RXN_REP, .lazy = lazy, .a = lo, .b = hi, .kid = x, .nullable = lo == 0 || q->nodes[x].nullable});
            at = q->i;
            if (rx_repeat(q, &lo, &hi)) return rx_error(q, at, "ikkita takrorlash ketma-ket: birinchisini `(?:...)` ichiga oling");
        }
        if (q->bad) return 0;
        RX_PUSH(q->tmp, q->nt, q->tcap, x);
    }
    return rx_join(q, RXN_CAT, from);
}
static int rx_alt(RxParse* q, int depth) {
    int from = q->nt;
    do {
        int x = rx_cat(q, depth);
        if (q->bad) return 0;
        RX_PUSH(q->tmp, q->nt, q->tcap, x);
    } while (rx_eat(q, '|'));
    return rx_join(q, RXN_ALT, from);
}

static int rx_parse(RxParse* q) {
    while (q->i + 2 < q->n && q->p[q->i] == '(' && q->p[q->i + 1] == '?') {
        size_t j = q->i + 2;
        while (j < q->n && (q->p[j] == 'i' || q->p[j] == 's' || q->p[j] == 'm')) j++;
        if (j == q->i + 2 || j >= q->n || q->p[j] != ')') break;
        for (size_t k = q->i + 2; k < j; k++) {
            if (q->p[k] == 'i') q->fold = true;
            else if (q->p[k] == 's') q->dotall = true;
            else q->multi = true;
        }
        q->i = j + 1;
    }
    int root = rx_alt(q, 0);
    if (!q->bad && q->i < q->n) return rx_error(q, q->i, "ortiqcha `)`, belgining o'zi uchun `\\)` yozing");
    return root;
}

// ---- NFA ----
// Dastur oxiridan boshiga quriladi: har tugun o'zidan keyingi buyruq raqamini oladi va o'z boshini qaytaradi.

typedef struct {
    RxParse* q;
    RxProg* p;
    int work;
    bool big;
} RxBuild;

static int rx_put(RxBuild* b, RxInst x) {
    if (b->p->n >= RX_INSTS) {
        b->big = true;
        return 0;
    }
    RX_PUSH(b->p->in, b->p->n, b->p->cap, x);
    return b->p->n - 1;
}
static int rx_split(RxBuild* b, int x, int y) { return rx_put(b, (RxInst){.op = RXO_SPLIT, .x = x, .y = y}); }

// Bitta to'plam ichidagi bir xil dumlar umumiy bo'ladi.
static int rx_byte(RxBuild* b, int from, int lo, int hi, int next) {
    RxProg* p = b->p;
    for (int i = p->n - 1; i >= from && i >= p->n - 16; i--) {
        RxInst* x = &p->in[i];
        if (x->op == RXO_BYTE && x->lo == lo && x->hi == hi && x->x == next) return i;
    }
    return rx_put(b, (RxInst){.op = RXO_BYTE, .lo = (uint8_t)lo, .hi = (uint8_t)hi, .x = next});
}

static int rx_encode(uint32_t c, uint8_t* o) {
    if (c < 0x80) return o[0] = (uint8_t)c, 1;
    int k = c < 0x800 ? 1 : c < 0x10000 ? 2 : 3;
    static const uint8_t lead[] = {0, 0xC0, 0xE0, 0xF0};
    o[0] = (uint8_t)(lead[k] | c >> (6 * k));
    for (int i = 1; i <= k; i++) o[i] = (uint8_t)(0x80 | (c >> (6 * (k - i)) & 0x3F));
    return k + 1;
}

// ASCII bo'lmagan oraliq: baytlar ketma-ketliklari. `alt`: shu paytgacha yig'ilgan shoxlar, -1: yo'q.
static int rx_utf8(RxBuild* b, int from, uint32_t lo, uint32_t hi, int next, int alt) {
    static const uint32_t top[] = {0x7FF, 0xFFFF};
    for (int i = 0; i < 2; i++)
        if (lo <= top[i] && hi > top[i]) return rx_utf8(b, from, top[i] + 1, hi, next, rx_utf8(b, from, lo, top[i], next, alt));
    uint8_t x[4], y[4];
    int n = rx_encode(lo, x);
    rx_encode(hi, y);
    if ((lo == 0x80 && hi == 0x7FF) || (lo == 0x800 && hi == 0xFFFF) || (lo == 0x10000 && hi == RX_MAX)) {
        // Matn doim to'g'ri UTF-8, shuning uchun to'liq blokda E0, ED, F0, F4 ning alohida qoidalari kerak emas.
        for (int i = 1; i < n; i++) x[i] = 0x80, y[i] = 0xBF;
    } else {
        for (int i = 1; i < n; i++) {
            uint32_t m = (1u << (6 * i)) - 1;
            if ((lo & ~m) == (hi & ~m)) continue;
            if (lo & m) return rx_utf8(b, from, (lo | m) + 1, hi, next, rx_utf8(b, from, lo, lo | m, next, alt));
            if ((hi & m) != m) return rx_utf8(b, from, hi & ~m, hi, next, rx_utf8(b, from, lo, (hi & ~m) - 1, next, alt));
        }
    }
    for (int i = 0; i < n; i++) {
        int k = b->p->reverse ? i : n - 1 - i;
        next = rx_byte(b, from, x[k], y[k], next);
    }
    return alt < 0 ? next : rx_split(b, next, alt);
}

static int rx_emit_class(RxBuild* b, RxNode* x, int next) {
    RxProg* p = b->p;
    RxRange* r = b->q->rs + x->a;
    int from = p->n, alt = -1, low = 0;
    while (low < x->b && r[low].lo < 0x80) low++;
    if (low == 1) {
        alt = rx_byte(b, from, (int)r->lo, r->hi < 0x80 ? (int)r->hi : 0x7F, next);
    } else if (low > 1) {
        if (x->set < 0) {
            RxSet s = {{0}};
            for (int i = 0; i < low; i++)
                for (uint32_t c = r[i].lo; c <= r[i].hi && c < 0x80; c++) s.w[c >> 6] |= 1ull << (c & 63);
            RX_PUSH(p->sets, p->nsets, p->setcap, s);
            x->set = p->nsets - 1;
        }
        alt = rx_put(b, (RxInst){.op = RXO_SET, .x = next, .y = x->set});
    }
    for (int i = 0; i < x->b && !b->big; i++)
        if (r[i].hi >= 0x80) alt = rx_utf8(b, from, r[i].lo < 0x80 ? 0x80 : r[i].lo, r[i].hi, next, alt);
    return alt < 0 ? rx_put(b, (RxInst){.op = RXO_FAIL}) : alt;
}

static int rx_emit(RxBuild* b, int id, int next) {
    if (b->big || ++b->work > RX_WORK) {
        b->big = true;
        return 0;
    }
    RxNode* x = &b->q->nodes[id];
    const int* kids = x->kind == RXN_CAT || x->kind == RXN_ALT ? b->q->kids + x->a : NULL;
    bool rev = b->p->reverse;
    switch (x->kind) {
    case RXN_EMPTY: return next;
    case RXN_CLASS: return rx_emit_class(b, x, next);
    case RXN_ASSERT: b->p->asserts = true; return rx_put(b, (RxInst){.op = RXO_ASSERT, .lo = (uint8_t)x->a, .x = next});
    case RXN_GROUP:
        if (rev) return rx_emit(b, x->kid, next);
        next = rx_put(b, (RxInst){.op = RXO_SAVE, .x = next, .y = 2 * x->a - 1});
        next = rx_emit(b, x->kid, next);
        return rx_put(b, (RxInst){.op = RXO_SAVE, .x = next, .y = 2 * x->a - 2});
    case RXN_CAT:
        for (int i = 0; i < x->b; i++) next = rx_emit(b, kids[rev ? i : x->b - 1 - i], next);
        return next;
    case RXN_ALT: {
        int r = rx_emit(b, kids[x->b - 1], next);
        for (int i = x->b - 2; i >= 0; i--) {
            int k = rx_emit(b, kids[i], next);
            r = rx_split(b, k, r);
        }
        return r;
    }
    case RXN_REP: break;
    }
    int lo = x->a, hi = x->b, r = next;
    if (hi < 0) {
        int s = rx_split(b, 0, 0), body = rx_emit(b, x->kid, s);
        if (b->big) return 0;
        b->p->in[s].x = x->lazy ? next : body;
        b->p->in[s].y = x->lazy ? body : next;
        // Tanasi bo'sh bo'la oladigan `x*` aslida `(x+)?`: bo'sh aylanish guruhlarini yo'qotmasligi kerak.
        r = lo ? body : !x->nullable || !b->q->nodes[x->kid].nullable ? s : x->lazy ? rx_split(b, next, body) : rx_split(b, body, next);
        lo -= lo > 0;
    } else {
        for (int i = lo; i < hi && !b->big; i++) {
            int k = rx_emit(b, x->kid, r);
            r = x->lazy ? rx_split(b, next, k) : rx_split(b, k, next);
        }
    }
    for (int i = 0; i < lo && !b->big; i++) r = rx_emit(b, x->kid, r);
    return r;
}

static bool rx_set_has(const RxSet* s, int c) { return s->w[c >> 6] >> (c & 63) & 1; }

// Dastur bir-biridan farqlamaydigan baytlar bitta sinf: jadval kichik bo'ladi.
static void rx_classes(RxProg* p) {
    bool cut[257] = {0};
    for (int i = 0; i < p->n; i++)
        if (p->in[i].op == RXO_BYTE) cut[p->in[i].lo] = cut[p->in[i].hi + 1] = true;
    for (int i = 0; i < p->nsets; i++)
        for (int c = 1; c < 256; c++)
            if (rx_set_has(&p->sets[i], c) != rx_set_has(&p->sets[i], c - 1)) cut[c] = true;
    for (int c = 1; c < 256 && p->asserts; c++)
        if (rx_ctx(c) != rx_ctx(c - 1)) cut[c] = true;
    for (int c = 0; c < 256; c++) {
        if (c == 0 || cut[c]) p->rep[p->ncls++] = c;
        p->cls[c] = (uint8_t)(p->ncls - 1);
    }
    p->rep[p->ncls] = -1;
}

static bool rx_build(RxParse* q, RxProg* p, int root, bool reverse) {
    RxBuild b = {.q = q, .p = p};
    p->reverse = reverse;
    for (int i = 0; i < q->nn; i++) q->nodes[i].set = -1;
    p->start = rx_emit(&b, root, rx_put(&b, (RxInst){.op = RXO_MATCH}));
    if (!reverse && !b.big) {
        // Boshlash joyi butun belgilar bo'ylab suriladi: moslik belgi o'rtasida boshlanmaydi.
        RxNode any = {.kind = RXN_CLASS, .a = q->nr, .b = 1};
        rx_range(q, 0, RX_MAX);
        p->scan = rx_split(&b, p->start, 0);
        int k = rx_emit_class(&b, &any, p->scan);
        if (!b.big) p->in[p->scan].y = k;
    }
    if (b.big) return false;
    rx_classes(p);
    return true;
}

// Har moslik boshlanadigan o'zgarmas matnni yig'adi. true: tugun shu bilan tugadi.
static bool rx_prefix(RxParse* q, int id, char** s, int* n, int* cap) {
    RxNode* x = &q->nodes[id];
    if (x->kind == RXN_GROUP) return rx_prefix(q, x->kid, s, n, cap);
    if (x->kind == RXN_EMPTY) return true;
    if (x->kind == RXN_CLASS && x->b == 1 && q->rs[x->a].lo == q->rs[x->a].hi) {
        uint8_t u[4];
        int k = rx_encode(q->rs[x->a].lo, u);
        for (int i = 0; i < k; i++) RX_PUSH(*s, *n, *cap, (char)u[i]);
        return true;
    }
    if (x->kind != RXN_CAT) return false;
    for (int i = 0; i < x->b; i++)
        if (!rx_prefix(q, q->kids[x->a + i], s, n, cap)) return false;
    return true;
}
static bool rx_anchored(RxParse* q, int id) {
    RxNode* x = &q->nodes[id];
    if (x->kind == RXN_GROUP) return rx_anchored(q, x->kid);
    if (x->kind == RXN_CAT) return rx_anchored(q, q->kids[x->a]);
    if (x->kind != RXN_ALT) return x->kind == RXN_ASSERT && x->a == RXA_BOT;
    for (int i = 0; i < x->b; i++)
        if (!rx_anchored(q, q->kids[x->a + i])) return false;
    return true;
}

static void rx_free_dfa(RxDfa* d) {
    free(d->tr);
    free(d->st);
    free(d->items);
    free(d->ht);
}
static void rx_free(Rx* r) {
    free(r->key);
    free(r->fwd.in);
    free(r->fwd.sets);
    free(r->rev.in);
    free(r->rev.sets);
    rx_free_dfa(&r->df);
    rx_free_dfa(&r->dr);
    free(r->pre);
    free(r->mark);
    free(r->stack);
    free(r->a);
    free(r->b);
    free(r->ca);
    free(r->cb);
    *r = (Rx){0};
}

// Xatoda false, sababi `rv_fail` da.
static bool rx_compile(Rx* r, RvStr* s) {
    RxParse q = {.p = (const uint8_t*)s->data, .n = (size_t)s->len};
    int root = rx_parse(&q), n = 0, cap = 0;
    bool ok = !q.bad;
    if (ok && (!rx_build(&q, &r->fwd, root, false) || !rx_build(&q, &r->rev, root, true) || (int64_t)r->fwd.n * q.groups > 2000000)) {
        rv_fail("regex", "namuna juda katta: uni yoki takrorlar sonini qisqartiring");
        ok = false;
    }
    if (ok) {
        r->groups = q.groups;
        r->anchored = rx_anchored(&q, root);
        r->literal = rx_prefix(&q, root, &r->pre, &n, &cap) && n > 0 && !q.groups;
        r->npre = (size_t)n;
        size_t m = (size_t)(r->fwd.n > r->rev.n ? r->fwd.n : r->rev.n);
        r->mark = rv_alloc(m * sizeof *r->mark);
        memset(r->mark, 0, m * sizeof *r->mark);
        // Har buyruq bir marta ochiladi va ko'pi bilan ikkita yozuv qo'shadi.
        r->stack = rv_alloc((2 * m + 4) * sizeof *r->stack);
        r->a = rv_alloc(m * sizeof *r->a);
        r->b = rv_alloc(m * sizeof *r->b);
        r->klen = (size_t)s->len;
        r->key = rv_alloc(r->klen + 1);
        memcpy(r->key, s->data, r->klen + 1);
        r->df.stride = r->fwd.ncls + 1;
        r->dr.stride = r->rev.ncls + 1;
    }
    free(q.nodes);
    free(q.rs);
    free(q.kids);
    free(q.tmp);
    if (!ok) rx_free(r);
    return ok;
}

// ---- DFA ----

static void rx_next_gen(Rx* r) {
    if (++r->gen) return;
    memset(r->mark, 0, (size_t)(r->fwd.n > r->rev.n ? r->fwd.n : r->rev.n) * sizeof *r->mark);
    r->gen = 1;
}

// `pc` dan baytsiz yetib boriladigan buyruqlarni ustuvorlik tartibida qo'shadi.
// `left` manfiy bo'lsa, qo'shni belgi hali noma'lum: shartlar ro'yxatda o'zi qoladi.
static int rx_close(Rx* r, const RxProg* p, int* out, int n, int pc, int left, int right) {
    int top = 0;
    r->stack[top++] = pc;
    while (top) {
        pc = r->stack[--top];
        if (r->mark[pc] == r->gen) continue;
        r->mark[pc] = r->gen;
        const RxInst* x = &p->in[pc];
        switch (x->op) {
        case RXO_FAIL: break;
        case RXO_SPLIT:
            r->stack[top++] = x->y;
            r->stack[top++] = x->x;
            break;
        case RXO_SAVE: r->stack[top++] = x->x; break;
        case RXO_ASSERT:
            if (left >= 0) {
                if (rx_holds((RxAssert)x->lo, left, right)) r->stack[top++] = x->x;
                break;
            }
            // fallthrough
        default: out[n++] = pc;
        }
    }
    return n;
}

static void rx_reset(RxDfa* d) {
    d->n = 1;
    d->ilen = 0;
    d->idle = -1;
    for (int i = 0; i < 8; i++) d->start[i] = -1;
    if (d->hcap) memset(d->ht, 0xff, (size_t)d->hcap * sizeof *d->ht);
}

static void rx_hash_in(RxDfa* d, int id) {
    const RxState* s = &d->st[id];
    uint64_t h = rv_hash_bytes((const char*)(d->items + s->off), (int64_t)s->len * 4) + (uint64_t)s->ctx * RV_K1;
    for (h ^= h >> 32;; h++) {
        int32_t* e = &d->ht[h & (uint64_t)(d->hcap - 1)];
        if (*e >= 0) continue;
        *e = id;
        return;
    }
}

// Holatni topadi yoki qo'shadi. Jadval to'lsa, hammasi o'chirilib qaytadan boshlanadi: eski raqamlar yaroqsiz bo'ladi.
static int rx_intern(const RxProg* p, RxDfa* d, const int* list, int n, int ctx) {
    if (n == 0) return 0;
    if (!d->hcap) {
        d->hcap = 64;
        d->ht = rv_alloc((size_t)d->hcap * sizeof *d->ht);
        rx_reset(d);
    }
    uint64_t h = rv_hash_bytes((const char*)list, (int64_t)n * 4) + (uint64_t)ctx * RV_K1;
    for (h ^= h >> 32;; h++) {
        int32_t e = d->ht[h & (uint64_t)(d->hcap - 1)];
        if (e < 0) break;
        const RxState* s = &d->st[e];
        if (s->len == n && s->ctx == ctx && memcmp(d->items + s->off, list, (size_t)n * 4) == 0) return e * d->stride;
    }
    if ((int64_t)(d->n + 1) * d->stride + d->ilen + n > RX_TABLE + 16 * (int64_t)p->n) rx_reset(d);
    if (d->n >= d->cap) {
        int cap = d->cap ? d->cap * 2 : 16;
        d->tr = rv_realloc(d->tr, (size_t)cap * (size_t)d->stride * sizeof *d->tr);
        d->st = rv_realloc(d->st, (size_t)cap * sizeof *d->st);
        d->cap = cap;
    }
    if (d->ilen + n > d->icap) {
        int cap = d->icap * 2 > d->ilen + n ? d->icap * 2 : d->ilen + n;
        d->items = rv_realloc(d->items, (size_t)cap * sizeof *d->items);
        d->icap = cap;
    }
    int id = d->n++;
    d->st[id] = (RxState){d->ilen, n, ctx};
    memcpy(d->items + d->ilen, list, (size_t)n * 4);
    d->ilen += n;
    for (int i = 0; i < d->stride; i++) d->tr[id * d->stride + i] = -1;
    if (d->n * 2 > d->hcap) {
        d->hcap *= 2;
        d->ht = rv_realloc(d->ht, (size_t)d->hcap * sizeof *d->ht);
        memset(d->ht, 0xff, (size_t)d->hcap * sizeof *d->ht);
        for (int i = 1; i < id; i++) rx_hash_in(d, i);
    }
    rx_hash_in(d, id);
    return id * d->stride;
}

// ctx: chap qo'shni (2 bit), 4: bo'sh moslik bu yerda hisobga olinmaydi.
static int rx_start(Rx* r, const RxProg* p, RxDfa* d, int pc, int ctx) {
    if (d->hcap && d->start[ctx] >= 0) return d->start[ctx];
    rx_next_gen(r);
    int n = rx_close(r, p, r->b, 0, pc, -1, 0);
    int s = rx_intern(p, d, r->b, n, ctx);
    if (n) d->start[ctx] = s;
    return s;
}

static RV_COLD int32_t rx_step(Rx* r, const RxProg* p, RxDfa* d, int s, int c) {
    RxState st = d->st[s / d->stride];
    const int32_t* list = d->items + st.off;
    int n = st.len, c0 = p->rep[c], right = rx_ctx(c0), hit = 0, m = 0;
    if (p->asserts) {
        int near = st.ctx & 3, k = 0;
        rx_next_gen(r);
        for (int i = 0; i < n; i++) k = rx_close(r, p, r->a, k, list[i], p->reverse ? right : near, p->reverse ? near : right);
        list = r->a;
        n = k;
    }
    rx_next_gen(r);
    for (int i = 0; i < n; i++) {
        const RxInst* x = &p->in[list[i]];
        if (x->op == RXO_MATCH) {
            if (st.ctx & 4) continue;
            hit = 1;
            // Oldinga: pastroq ustuvorlikdagilar endi keraksiz. Orqaga: eng uzuni kerak, hammasi davom etadi.
            if (!p->reverse) break;
        } else if (c0 >= 0 && (x->op == RXO_BYTE ? c0 >= x->lo && c0 <= x->hi : rx_set_has(&p->sets[x->y], c0))) {
            m = rx_close(r, p, r->b, m, x->x, -1, 0);
            // Ro'yxat oxiridagi MATCH dan keyingilar baribir kesiladi.
            if (!p->reverse && m && p->in[r->b[m - 1]].op == RXO_MATCH) break;
        }
    }
    int was = d->n;
    int32_t v = rx_intern(p, d, r->b, m, p->asserts ? right : RXC_OTHER) * 2 + hit;
    // Jadval tozalangan bo'lsa, `s` endi yo'q.
    if (d->n >= was) d->tr[s + c] = v;
    return v;
}

static inline int rx_near(const RxProg* p, const uint8_t* t, int64_t n, int64_t i) {
    return p->asserts ? rx_ctx(i < 0 || i >= n ? -1 : t[i]) : RXC_OTHER;
}

// `pos` dan keyingi eng chap moslikning oxiri yoki -1. `any`: birinchi uchragan oxir ham bo'ladi.
static int64_t rx_forward(Rx* r, const uint8_t* t, int64_t n, int64_t pos, bool skip_empty, bool any) {
    const RxProg* p = &r->fwd;
    RxDfa* d = &r->df;
    int s = rx_start(r, p, d, r->anchored ? p->start : p->scan, rx_near(p, t, n, pos - 1) | (skip_empty ? 4 : 0));
    if (!s) return -1;
    // Boshlang'ich holatga qaytilsa, keyingi nomzodgacha `memmem` bilan sakraladi.
    int idle = -1;
    if (r->npre && !p->asserts) idle = d->idle = s;
    const int32_t* tr = d->tr;
    const uint8_t* cls = p->cls;
    int64_t last = -1;
    for (int64_t i = pos;; i++) {
        if (s == idle) {
            const uint8_t* q = memmem(t + i, (size_t)(n - i), r->pre, r->npre);
            if (!q) return last;
            i = q - t;
        }
        int c = i < n ? cls[t[i]] : p->ncls;
        int32_t v = tr[s + c];
        if (rv_unlikely(v <= 1)) {
            if (v < 0) {
                v = rx_step(r, p, d, s, c);
                tr = d->tr;
                idle = d->idle;
            }
            if (v <= 1) return v ? i : last;
        }
        if (v & 1) {
            last = i;
            if (any) return i;
        }
        s = v >> 1;
    }
}

// `end` da tugaydigan eng uzun moslikning boshi, `pos` dan chapga o'tmaydi.
static int64_t rx_backward(Rx* r, const uint8_t* t, int64_t n, int64_t pos, int64_t end) {
    const RxProg* p = &r->rev;
    RxDfa* d = &r->dr;
    int s = rx_start(r, p, d, p->start, rx_near(p, t, n, end));
    int64_t last = end;
    for (int64_t i = end; s; i--) {
        int c = i > 0 ? p->cls[t[i - 1]] : p->ncls;
        int32_t v = d->tr[s + c];
        if (v < 0) v = rx_step(r, p, d, s, c);
        if (v & 1) last = i;
        if (i == pos) break;
        s = v >> 1;
    }
    return last;
}

// ---- Guruhlar: Pike mashinasi ----

typedef struct {
    int* pc;
    int64_t* caps; // buyruq raqami bo'yicha
    int n;
} RxList;

static void rx_thread(Rx* r, RxList* l, int pc, int64_t* now, int64_t at, int left, int right) {
    const RxProg* p = &r->fwd;
    size_t slots = (size_t)r->groups * 2;
    int top = 0;
    // Juftlik: (buyruq, 0) yoki SAVE dan qaytish: (-1 - o'rin) va eski qiymat `now` ning davomida turadi.
    int64_t* old = now + slots;
    int nold = 0;
    r->stack[top++] = pc;
    while (top) {
        pc = r->stack[--top];
        if (pc < 0) {
            now[-1 - pc] = old[--nold];
            continue;
        }
        if (r->mark[pc] == r->gen) continue;
        r->mark[pc] = r->gen;
        const RxInst* x = &p->in[pc];
        switch (x->op) {
        case RXO_FAIL: break;
        case RXO_SPLIT:
            r->stack[top++] = x->y;
            r->stack[top++] = x->x;
            break;
        case RXO_SAVE:
            old[nold++] = now[x->y];
            r->stack[top++] = -1 - x->y;
            now[x->y] = at;
            r->stack[top++] = x->x;
            break;
        case RXO_ASSERT:
            if (rx_holds((RxAssert)x->lo, left, right)) r->stack[top++] = x->x;
            break;
        default:
            l->pc[l->n++] = pc;
            memcpy(l->caps + (size_t)pc * slots, now, slots * sizeof *now);
        }
    }
}

// Moslik chegarasi [s, e) ma'lum: aynan `e` da tugaydigan eng ustuvor yo'lning guruhlari olinadi.
static void rx_groups(Rx* r, const uint8_t* t, int64_t n, int64_t s, int64_t e, int64_t* out) {
    const RxProg* p = &r->fwd;
    size_t slots = (size_t)r->groups * 2, m = (size_t)p->n;
    if (!r->ca) {
        // Oxiridagi qo'shimcha joy: joriy qiymatlar va SAVE dan oldingilari.
        r->ca = rv_alloc((m * slots + slots + m) * sizeof *r->ca);
        r->cb = rv_alloc(m * slots * sizeof *r->cb);
    }
    int64_t* now = r->ca + m * slots;
    RxList a = {r->a, r->ca, 0}, b = {r->b, r->cb, 0};
    for (size_t i = 0; i < slots; i++) now[i] = out[i] = -1;
    int near = rx_near(p, t, n, s - 1), right = rx_near(p, t, n, s);
    rx_next_gen(r);
    rx_thread(r, &a, p->start, now, s, near, right);
    for (int64_t i = s; i < e && a.n; i++) {
        int c = t[i];
        near = right;
        right = rx_near(p, t, n, i + 1);
        rx_next_gen(r);
        b.n = 0;
        for (int k = 0; k < a.n; k++) {
            const RxInst* x = &p->in[a.pc[k]];
            if (x->op == RXO_MATCH || !(x->op == RXO_BYTE ? c >= x->lo && c <= x->hi : rx_set_has(&p->sets[x->y], c))) continue;
            memcpy(now, a.caps + (size_t)a.pc[k] * slots, slots * sizeof *now);
            rx_thread(r, &b, x->x, now, i + 1, near, right);
        }
        RxList x = a;
        a = b;
        b = x;
    }
    for (int k = 0; k < a.n; k++) {
        if (p->in[a.pc[k]].op != RXO_MATCH) continue;
        memcpy(out, a.caps + (size_t)a.pc[k] * slots, slots * sizeof *out);
        return;
    }
}

// `pos` dan keyingi birinchi moslik. cap: [boshi, oxiri, guruhlar...], guruhlar faqat `groups` bo'lsa.
static bool rx_find(Rx* r, const uint8_t* t, int64_t n, int64_t pos, bool skip_empty, bool groups, int64_t* cap) {
    if (r->anchored && pos > 0) return false;
    int64_t from = pos;
    if (r->npre) {
        const uint8_t* q = memmem(t + pos, (size_t)(n - pos), r->pre, r->npre);
        if (!q) return false;
        from = q - t;
        skip_empty = false;
    }
    if (r->literal) {
        cap[0] = from;
        cap[1] = from + (int64_t)r->npre;
        return true;
    }
    int64_t e = rx_forward(r, t, n, from, skip_empty, false);
    if (e < 0) return false;
    cap[0] = r->anchored ? 0 : rx_backward(r, t, n, from, e);
    cap[1] = e;
    if (groups && r->groups) rx_groups(r, t, n, cap[0], e, cap + 2);
    return true;
}

// ---- Har oqimning yig'ilgan namunalari ----

typedef struct {
    Rx rx[RX_CACHE];
    uint64_t tick;
    int64_t* out; // oxirgi `regex_scan` natijasi
    size_t olen, ocap;
    int groups;
} RxCache;
static _Thread_local RxCache* rx_cache;
static pthread_once_t rx_once = PTHREAD_ONCE_INIT;
static pthread_key_t rx_key;

static void rx_exit(void* p) {
    RxCache* c = p;
    for (int i = 0; i < RX_CACHE; i++) rx_free(&c->rx[i]);
    free(c->out);
    free(c);
    rx_cache = NULL;
}
static void rx_init(void) { pthread_key_create(&rx_key, rx_exit); }

static Rx* rx_get(RvStr* s) {
    RxCache* c = rx_cache;
    if (!c) {
        pthread_once(&rx_once, rx_init);
        c = rv_alloc(sizeof *c);
        memset(c, 0, sizeof *c);
        rx_cache = c;
        pthread_setspecific(rx_key, c);
    }
    Rx* old = &c->rx[0];
    for (int i = 0; i < RX_CACHE; i++) {
        Rx* r = &c->rx[i];
        if (r->key && r->klen == (size_t)s->len && memcmp(r->key, s->data, r->klen) == 0) {
            r->used = ++c->tick;
            return r;
        }
        if (r->used < old->used) old = r;
    }
    Rx fresh = {0};
    if (!rx_compile(&fresh, s)) return NULL;
    rx_free(old);
    *old = fresh;
    old->used = ++c->tick;
    return old;
}

// ---- Raven tomoni ----
// `rv_guard.hold`: xotira yetmasa, keshni yarim holatda qoldirib sakrab ketilmaydi.

#define regex_error rv_error

static bool regex_check(RvStr* pattern) {
    rv_guard.hold++;
    bool ok = rx_get(pattern) != NULL;
    rv_guard.hold--;
    return ok;
}

static bool regex_test(RvStr* pattern, RvStr* s) {
    int64_t cap[2];
    rv_guard.hold++;
    Rx* r = rx_get(pattern);
    bool ok = false;
    if (r && r->literal) ok = rx_find(r, (const uint8_t*)s->data, s->len, 0, false, false, cap);
    else if (r) ok = rx_forward(r, (const uint8_t*)s->data, s->len, 0, false, true) >= 0;
    rv_guard.hold--;
    return ok;
}

// Mosliklar soni (ko'pi bilan `most`), o'zi `regex_at` bilan olinadi. Namuna xato bo'lsa -1.
static int64_t regex_scan(RvStr* pattern, RvStr* s, int64_t most, bool groups) {
    rv_guard.hold++;
    Rx* r = rx_get(pattern);
    int64_t count = r ? 0 : -1, pos = 0;
    RxCache* c = rx_cache;
    c->olen = 0;
    c->groups = r && groups ? r->groups : 0;
    size_t each = (size_t)c->groups * 2 + 2;
    for (bool empty = false; r && count < most; count++) {
        if (c->olen + each > c->ocap) {
            size_t cap = c->ocap * 2 > each ? c->ocap * 2 : each;
            c->out = rv_realloc(c->out, rv_size(0, (int64_t)cap, sizeof *c->out));
            c->ocap = cap;
        }
        int64_t* m = c->out + c->olen;
        if (!rx_find(r, (const uint8_t*)s->data, s->len, pos, empty, groups, m)) break;
        c->olen += each;
        pos = m[1];
        empty = m[0] == m[1];
    }
    rv_guard.hold--;
    return count;
}
static int64_t regex_groups(void) { return rx_cache->groups; }
static int64_t regex_at(int64_t i) { return rx_cache->out[i]; }
// Katta natijaning joyi darhol qaytariladi.
static void regex_done(void) {
    if (rx_cache->ocap < 4096) return;
    free(rx_cache->out);
    rx_cache->out = NULL;
    rx_cache->ocap = rx_cache->olen = 0;
}

// `with` ning keyingi bo'lagi: oddiy matn [*a, *b) yoki guruh raqami. Tugasa false.
static bool rx_piece(RvStr* with, int64_t* i, int64_t* a, int64_t* b, int* group) {
    const char* w = with->data;
    int64_t n = with->len, k = *i;
    *group = -1;
    if (k >= n) return false;
    *a = k;
    if (w[k] == '$' && k + 1 < n) {
        bool brace = w[k + 1] == '{';
        int64_t j = k + 1 + brace, g = 0, from = j;
        for (; j < n && w[j] >= '0' && w[j] <= '9'; j++) g = g > RX_GROUPS ? g : g * 10 + (w[j] - '0');
        bool ok = j > from && (!brace || (j < n && w[j] == '}'));
        if (ok || brace) {
            *group = ok ? (int)g : -2;
            *i = j + brace;
            return true;
        }
        // `$$`: bitta `$`, boshqa belgi oldida `$` ning o'zi.
        *b = k + 1;
        *i = k + 1 + (w[k + 1] == '$');
        return true;
    }
    const char* q = memchr(w + k + 1, '$', (size_t)(n - k - 1));
    *b = *i = q ? q - w : n;
    return true;
}

static RvStr* regex_replace(RvStr* pattern, RvStr* s, RvStr* with) {
    rv_guard.hold++;
    Rx* r = rx_get(pattern);
    int64_t i = 0, a, b, pos = 0, done = 0;
    int g, top = 0;
    bool bad = !r;
    while (!bad && rx_piece(with, &i, &a, &b, &g)) {
        if (g > top) top = g;
        bad = g == -2 || g > r->groups;
        if (g == -2) rv_fail("regex: replace", "`${` dan keyin guruh raqami va `}` kutilgan, `$` ning o'zi uchun `$$` yozing");
        if (g > r->groups) {
            char m[100];
            snprintf(m, sizeof m, "namunada %d-guruh yo'q", g);
            rv_fail("regex: replace", m);
        }
    }
    if (bad) {
        rv_guard.hold--;
        return RV_EMPTY;
    }
    RvStr* out = RV_EMPTY;
    int64_t* cap = rv_alloc(((size_t)r->groups * 2 + 2) * sizeof *cap);
    bool any = false;
    for (bool empty = false; rx_find(r, (const uint8_t*)s->data, s->len, pos, empty, top > 0, cap); any = true) {
        rv_put(&out, s->data + done, cap[0] - done);
        for (i = 0; rx_piece(with, &i, &a, &b, &g);) {
            if (g < 0) rv_put(&out, with->data + a, b - a);
            else if (cap[2 * g] >= 0) rv_put(&out, s->data + cap[2 * g], cap[2 * g + 1] - cap[2 * g]);
        }
        done = pos = cap[1];
        empty = cap[0] == cap[1];
    }
    free(cap);
    if (any) rv_put(&out, s->data + done, s->len - done);
    rv_guard.hold--;
    return any ? out : retain_str(s);
}

static RvStr* regex_escape(RvStr* s) {
    RvStr* r = RV_EMPTY;
    for (int64_t i = 0; i < s->len; i++) {
        if (s->data[i] && strchr("\\.+*?()|[]{}^$-", s->data[i])) rv_putc(&r, '\\');
        rv_putc(&r, s->data[i]);
    }
    return r;
}
