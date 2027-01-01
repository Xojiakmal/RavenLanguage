// ---- template ----
// HTML andozalar: papka bir marta o'qiladi, tekshiriladi va har sahifa tekis daraxtga yoyiladi.
// Oqimlar bir vaqtda o'qiydi, hisoblagichlar esa atomar emas: bu daraxtdagi satrlar hech qachon
// `retain`/`release` qilinmaydi.
#include <dirent.h>
#include <stdarg.h>
#include <stddef.h>
#include <sys/stat.h>

#define web_error rv_error

#define TP_DEPTH 100
#define TP_OPS 500
#define TP_NODES 200000
#define TP_FOREIGN 9

typedef struct TpFile TpFile;
typedef struct TpNode TpNode;
typedef struct TpExpr TpExpr;

enum { TP_LIT, TP_NAME, TP_FIELD, TP_NOT, TP_AND, TP_OR, TP_EQ, TP_NE, TP_LT, TP_LE, TP_GT, TP_GE, TP_ASSET };
struct TpExpr {
    uint8_t op;
    int line;
    // Sikl o'zgaruvchisi: 0 dan boshlab. Tashqi nom: -1 - (shu joyda ko'rinadigan o'zgaruvchilar).
    int slot;
    TpExpr *a, *b;
    RvStr* key;
    @J lit;
};

enum { TP_TEXT, TP_OUT, TP_IF, TP_BRANCH, TP_FOR, TP_BLOCK, TP_INCLUDE };
struct TpNode {
    uint8_t type, esc;
    bool raw;
    int line, slot;
    TpFile *file, *ref;
    const char* s;
    size_t n;
    RvStr *k, *v;
    TpExpr* e;
    TpNode *body, *next;
    // Shu fayldagi keyingi blok yoki `include`.
    TpNode* more;
};

struct TpFile {
    const char *name, *path, *text;
    size_t len, hint;
    TpNode *body, *blocks, *includes, *page;
    RvStr* parent_name;
    TpFile* parent;
    int parent_line;
    bool active;
};

typedef struct TpChunk {
    struct TpChunk* next;
    size_t used, cap;
} TpChunk;

typedef struct TpSet {
    TpChunk* mem;
    TpFile* files;
    size_t n, cap;
    const char* dir;
    struct TpSet* old;
} TpSet;

static TpSet* tp_set;
// Statik fayl manzili, `web.h` beradi. Topilmasa NULL, sababi `*why` da. Qiymat oqimlarga umumiy: hisoblagichiga tegilmaydi.
static RvStr* (*tp_asset)(RvStr* path, const char** why);
static bool tp_watch;
static pthread_rwlock_t tp_lock = PTHREAD_RWLOCK_INITIALIZER;

// ---- Xotira va xatolar ----

// To'plamdagi hamma narsa birga ozod bo'ladi, xatoda ham.
static void* tp_new(TpSet* t, size_t n) {
    n = (n + 15) & ~(size_t)15;
    TpChunk* c = t->mem;
    if (!c || c->cap - c->used < n) {
        size_t cap = n > 1 << 14 ? n : 1 << 14;
        c = rv_alloc(rv_size(32, (int64_t)cap, 1));
        memset(c, 0, 32 + cap);
        c->cap = cap;
        c->next = t->mem;
        t->mem = c;
    }
    void* p = (char*)c + 32 + c->used;
    c->used += n;
    return p;
}
static void tp_free(TpSet* t) {
    for (TpChunk *c = t->mem, *next; c; c = next) {
        next = c->next;
        free(c);
    }
    free(t);
}
static char* tp_copy(TpSet* t, const char* s, size_t n) {
    char* p = tp_new(t, n + 1);
    memcpy(p, s, n);
    return p;
}
static RvStr* tp_str(TpSet* t, const char* s, size_t n) {
    RvStr* r = tp_new(t, sizeof(RvStr) + n + 1);
    r->rc = RV_IMM;
    r->len = r->cap = (int64_t)n;
    memcpy(r->data, s, n);
    return r;
}

static RV_COLD _Noreturn __attribute__((format(printf, 4, 5))) void tp_err(jmp_buf* at, TpFile* f, int line, const char* fmt, ...) {
    char what[300], why[200];
    snprintf(what, sizeof what, "%.280s:%d", f->path, line);
    va_list a;
    va_start(a, fmt);
    vsnprintf(why, sizeof why, fmt, a);
    va_end(a);
    rv_fail(what, why);
    _longjmp(*at, 1);
}

// Vergul bilan ro'yxat; sig'magani `...` bo'ladi.
static void tp_list_add(char* b, size_t cap, const char* s) {
    size_t n = strlen(b), k = strlen(s);
    if (n >= 3 && strcmp(b + n - 3, "...") == 0) return;
    if (n + k + 8 > cap) s = "...";
    snprintf(b + n, cap - n, "%s%s", n ? ", " : "", s);
}

// ---- O'qish: `{{ }}`, `{% %}` va `{# #}` ----

typedef struct {
    jmp_buf* at;
    TpSet* set;
    TpFile* file;
    const char *p, *end;
    // Ochiq tegning yopuvchi belgisi.
    const char* stop;
    int line, ops;
    // bol: qator boshi. solo: qatorda faqat teglar bor, bo'sh joyi va oxiri tashlanadi.
    bool bol, solo, begun;
    TpExpr* cond;
} TpIn;
#define TP_BAD(in, ...) tp_err((in)->at, (in)->file, (in)->line, __VA_ARGS__)

static bool tp_space(char c) { return c == ' ' || c == '\t' || c == '\r' || c == '\f' || c == '\n'; }
static bool tp_letter(char c) { return ((c | 32) >= 'a' && (c | 32) <= 'z') || c == '_'; }
static bool tp_digit(char c) { return c >= '0' && c <= '9'; }

// `p`: ochuvchi `{`. Yopuvchi belgining joyi, yopilmagan bo'lsa NULL.
static const char* tp_find_stop(const char* p, const char* end) {
    char kind = p[1], close = kind == '{' ? '}' : kind;
    char quote = 0;
    for (p += 2; end - p >= 2; p++) {
        if (quote) {
            if (*p == '\n') return NULL;
            if (*p == quote) quote = 0;
        } else if (kind != '#' && (*p == '"' || *p == '\'')) quote = *p;
        else if (p[0] == close && p[1] == '}') return p;
        else if (kind != '#' && p[0] == '{' && (p[1] == '{' || p[1] == '%')) return NULL;
    }
    return NULL;
}
static bool tp_opens(const char* p, const char* end) {
    return end - p >= 2 && p[0] == '{' && (p[1] == '{' || p[1] == '%' || p[1] == '#');
}
static bool tp_solo(const char* p, const char* end) {
    bool any = false;
    for (;;) {
        while (p < end && *p != '\n' && tp_space(*p)) p++;
        if (p == end || *p == '\n') return any;
        if (!tp_opens(p, end) || p[1] == '{' || !(p = tp_find_stop(p, end))) return false;
        p += 2;
        any = true;
    }
}

enum { TP_EOF, TP_CHARS, TP_EXPR, TP_TAG };
// Keyingi bo'lak. Matn `*s`, `*n` da, teg ichi `in->p` va `in->stop` orasida.
static int tp_next(TpIn* in, const char** s, size_t* n) {
    for (;;) {
        if (in->bol) in->solo = tp_solo(in->p, in->end);
        in->bol = false;
        if (in->solo) {
            while (in->p < in->end && *in->p != '\n' && tp_space(*in->p)) in->p++;
            if (in->p < in->end && *in->p == '\n') {
                in->p++;
                in->line++;
                in->bol = true;
                continue;
            }
        }
        if (in->p == in->end) return TP_EOF;
        if (tp_opens(in->p, in->end)) {
            char c = in->p[1];
            const char* stop = tp_find_stop(in->p, in->end);
            if (!stop && c == '#') TP_BAD(in, "`{#` izohi yopilmagan: oxiriga `#}` yozing");
            if (!stop) TP_BAD(in, "`{%c` yopilmagan: oxiriga `%c}` yozing, qo'shtirnoqlarni ham tekshiring", c, c == '{' ? '}' : c);
            if (c == '#') {
                for (; in->p < stop; in->p++) in->line += *in->p == '\n';
                in->p += 2;
                continue;
            }
            in->p += 2;
            in->stop = stop;
            in->ops = 0;
            return c == '{' ? TP_EXPR : TP_TAG;
        }
        *s = in->p++;
        while (in->p < in->end && in->p[-1] != '\n' && !tp_opens(in->p, in->end)) in->p++;
        *n = (size_t)(in->p - *s);
        if (in->p[-1] == '\n') {
            in->line++;
            in->bol = true;
        }
        return TP_CHARS;
    }
}

static void tp_ws(TpIn* in) {
    for (; in->p < in->stop && tp_space(*in->p); in->p++) in->line += *in->p == '\n';
}
static bool tp_is(TpIn* in, const char* op) {
    size_t n = strlen(op);
    tp_ws(in);
    if ((size_t)(in->stop - in->p) < n || memcmp(in->p, op, n) != 0) return false;
    in->p += n;
    return true;
}
static size_t tp_ident(TpIn* in, const char** s) {
    tp_ws(in);
    *s = in->p;
    if (in->p < in->stop && tp_letter(*in->p))
        while (in->p < in->stop && (tp_letter(*in->p) || tp_digit(*in->p))) in->p++;
    return (size_t)(in->p - *s);
}
static bool tp_eq_word(const char* s, size_t n, const char* w) { return strlen(w) == n && memcmp(s, w, n) == 0; }
static bool tp_word(TpIn* in, const char* w) {
    const char* s;
    size_t n = tp_ident(in, &s);
    if (tp_eq_word(s, n, w)) return true;
    in->p = s;
    return false;
}
static RV_COLD _Noreturn void tp_want(TpIn* in, const char* want) {
    tp_ws(in);
    int n = (int)(in->stop - in->p);
    while (n && tp_space(in->p[n - 1])) n--;
    if (!n) TP_BAD(in, "teg tugab qoldi: %s kerak", want);
    if (n > 24)
        for (n = 24; (in->p[n] & 0xC0) == 0x80; n--) {}
    TP_BAD(in, "`%.*s` tushunarsiz: %s kerak", n, in->p, want);
}
static void tp_done(TpIn* in) {
    tp_ws(in);
    if (in->p != in->stop) tp_want(in, in->stop[0] == '}' ? "shu yerda `}}`" : "shu yerda `%}`");
    in->p += 2;
}
static RvStr* tp_quoted(TpIn* in) {
    tp_ws(in);
    if (in->p == in->stop || (*in->p != '"' && *in->p != '\'')) return NULL;
    const char* s = in->p + 1;
    in->p = (const char*)memchr(s, *in->p, (size_t)(in->stop - s)) + 1;
    return tp_str(in->set, s, (size_t)(in->p - 1 - s));
}

// ---- Ifodalar ----

static TpExpr* tp_expr(TpIn* in);

static TpExpr* tp_op(TpIn* in, int op, TpExpr* a, TpExpr* b) {
    if (++in->ops > TP_OPS) TP_BAD(in, "ifoda juda uzun: uni Raven kodida hisoblang");
    TpExpr* e = tp_new(in->set, sizeof *e);
    e->op = (uint8_t)op;
    e->line = in->line;
    e->a = a;
    e->b = b;
    return e;
}
static TpExpr* tp_lit(TpIn* in, @J v) {
    TpExpr* e = tp_op(in, TP_LIT, NULL, NULL);
    e->lit = v;
    return e;
}
static bool tp_reserved(const char* s, size_t n) {
    static const char* const words[] = {"true", "false", "null", "not", "and", "or", "in"};
    for (size_t i = 0; i < sizeof words / sizeof *words; i++)
        if (tp_eq_word(s, n, words[i])) return true;
    return false;
}
static RvStr* tp_name(TpIn* in, const char* what) {
    const char* s;
    size_t n = tp_ident(in, &s);
    if (!n || tp_reserved(s, n)) {
        in->p = s;
        tp_want(in, what);
    }
    return tp_str(in->set, s, n);
}

static TpExpr* tp_number(TpIn* in) {
    const char *s = in->p, *p = s + (*s == '-');
    bool whole = true, bad = false;
    int64_t v = 0;
    for (; p < in->stop && tp_digit(*p); p++)
        bad |= __builtin_mul_overflow(v, 10, &v) || __builtin_sub_overflow(v, *p - '0', &v);
    if (in->stop - p >= 2 && *p == '.' && tp_digit(p[1])) {
        whole = false;
        for (p++; p < in->stop && tp_digit(*p); p++) {}
    }
    if (p < in->stop && (*p | 32) == 'e') {
        const char* q = p + 1;
        if (q < in->stop && (*q == '+' || *q == '-')) q++;
        if (q < in->stop && tp_digit(*q)) {
            whole = false;
            for (p = q; p < in->stop && tp_digit(*p); p++) {}
        }
    }
    if (p < in->stop && (tp_letter(*p) || *p == '.')) tp_want(in, "to'g'ri yozilgan son");
    if (whole && (bad || (*s != '-' && v == INT64_MIN))) TP_BAD(in, "son `int` ga sig'maydi");
    in->p = p;
    // Matn oxirida nol bayt bor, `strtod` undan o'tmaydi.
    return tp_lit(in, whole ? mk_@J_2(*s == '-' ? v : -v) : mk_@J_3(strtod(s, NULL)));
}

static TpExpr* tp_unary(TpIn* in) {
    if (tp_word(in, "not")) {
        // Chuqurlik hisobi avval oshadi: `not not not ...` rekursiyani to'ldirmaydi.
        TpExpr* e = tp_op(in, TP_NOT, NULL, NULL);
        e->a = tp_unary(in);
        return e;
    }
    if (tp_is(in, "(")) {
        if (++in->ops > TP_OPS) TP_BAD(in, "ifoda juda uzun: uni Raven kodida hisoblang");
        TpExpr* e = tp_expr(in);
        if (!tp_is(in, ")")) tp_want(in, "`)`");
        // Qavs ichidagi `not` ni qavssizidan ajratadi.
        if (e->op == TP_NOT) e->slot = 1;
        return e;
    }
    RvStr* q = tp_quoted(in);
    if (q) return tp_lit(in, mk_@J_4(q));
    if (in->p < in->stop && (tp_digit(*in->p) || (*in->p == '-' && in->stop - in->p >= 2 && tp_digit(in->p[1])))) return tp_number(in);
    if (tp_word(in, "true")) return tp_lit(in, mk_@J_1(true));
    if (tp_word(in, "false")) return tp_lit(in, mk_@J_1(false));
    if (tp_word(in, "null")) return tp_lit(in, mk_@J_0());
    RvStr* k = tp_name(in, "nom, satr yoki son");
    if (tp_eq_word(k->data, (size_t)k->len, "asset") && tp_is(in, "(")) {
        TpExpr* e = tp_op(in, TP_ASSET, NULL, NULL);
        e->a = tp_expr(in);
        if (!tp_is(in, ")")) tp_want(in, "`)`");
        return e;
    }
    TpExpr* e = tp_op(in, TP_NAME, NULL, NULL);
    e->key = k;
    while (tp_is(in, ".")) {
        const char* s;
        size_t n = tp_ident(in, &s);
        if (!n) tp_want(in, "nuqtadan keyin maydon nomi");
        e = tp_op(in, TP_FIELD, e, NULL);
        e->key = tp_str(in->set, s, n);
    }
    return e;
}

static int tp_cmp_op(TpIn* in) {
    static const char* const ops[] = {"==", "!=", "<=", ">=", "<", ">"};
    static const uint8_t codes[] = {TP_EQ, TP_NE, TP_LE, TP_GE, TP_LT, TP_GT};
    for (int i = 0; i < 6; i++)
        if (tp_is(in, ops[i])) return codes[i];
    return 0;
}
static TpExpr* tp_compare(TpIn* in) {
    TpExpr* a = tp_unary(in);
    int op = tp_cmp_op(in);
    if (!op) return a;
    if (a->op == TP_NOT && !a->slot) TP_BAD(in, "`not a == b` ikki xil o'qiladi: `not (a == b)` yozing");
    a = tp_op(in, op, a, tp_unary(in));
    if (tp_cmp_op(in)) TP_BAD(in, "solishtirish zanjirlanmaydi: `a < b and b < c` yozing");
    return a;
}
static TpExpr* tp_and(TpIn* in) {
    TpExpr* a = tp_compare(in);
    while (tp_word(in, "and")) a = tp_op(in, TP_AND, a, tp_compare(in));
    return a;
}
static TpExpr* tp_expr(TpIn* in) {
    TpExpr* a = tp_and(in);
    while (tp_word(in, "or")) a = tp_op(in, TP_OR, a, tp_and(in));
    return a;
}

// ---- Teglar ----

static TpNode* tp_node(TpIn* in, int type) {
    TpNode* d = tp_new(in->set, sizeof *d);
    d->type = (uint8_t)type;
    d->file = in->file;
    d->line = in->line;
    return d;
}

static const char* const tp_tags[] = {"", "", "if", "", "for", "block", "include"};
enum { TP_END, TP_ELSE, TP_ELIF };

// `open` yopilguncha o'qiydi, qaysi teg to'xtatgani `*how` da.
static TpNode* tp_body(TpIn* in, TpNode* open, int depth, int* how) {
    TpNode *head = NULL, **tail = &head, *d;
    if (depth > TP_DEPTH) TP_BAD(in, "teglar %d dan ortiq ichma-ich", TP_DEPTH);
    for (;; *tail = d, tail = &d->next) {
        const char* s;
        size_t n;
        int line = in->line, kind = tp_next(in, &s, &n);
        // Farzand faylda bloklardan tashqari hech narsa chiqmaydi.
        bool outside = in->file->parent_name && !open;
        if (kind == TP_EOF) {
            if (open) tp_err(in->at, in->file, open->line, "`{%% %s %%}` yopilmagan: `{%% end %%}` qo'ying", tp_tags[open->type]);
            return head;
        }
        if (kind == TP_CHARS) {
            bool blank = true;
            for (size_t i = 0; blank && i < n; i++) blank = tp_space(s[i]);
            if (!blank) in->begun = true;
            if (!blank && outside) tp_err(in->at, in->file, line, "`extends` bor faylda matn faqat `{%% block %%}` ichida bo'ladi");
            d = tp_node(in, TP_TEXT);
            d->line = line;
            d->s = s;
            d->n = n;
            if (outside) d->n = 0;
            continue;
        }
        if (kind == TP_EXPR) {
            if (outside) TP_BAD(in, "`extends` bor faylda `{{ }}` faqat `{%% block %%}` ichida bo'ladi");
            in->begun = true;
            d = tp_node(in, TP_OUT);
            d->e = tp_expr(in);
            if (tp_is(in, "|")) {
                if (!tp_word(in, "raw")) tp_want(in, "`raw` (boshqa filtr yo'q)");
                d->raw = true;
            }
            tp_done(in);
            continue;
        }
        n = tp_ident(in, &s);
        if (tp_eq_word(s, n, "end")) {
            if (!open) TP_BAD(in, "ortiqcha `{%% end %%}`: ochiq teg yo'q");
            tp_done(in);
            *how = TP_END;
            return head;
        }
        if (tp_eq_word(s, n, "else")) {
            if (!open || open->type != TP_IF) TP_BAD(in, "`{%% else %%}` faqat `{%% if %%}` ichida bo'ladi");
            *how = tp_word(in, "if") ? TP_ELIF : TP_ELSE;
            if (*how == TP_ELIF) in->cond = tp_expr(in);
            tp_done(in);
            return head;
        }
        if (tp_eq_word(s, n, "extends")) {
            if (in->file->parent_name || in->begun) TP_BAD(in, "`{%% extends %%}` bitta va faylning eng boshida bo'lishi kerak");
            in->file->parent_line = in->line;
            if (!(in->file->parent_name = tp_quoted(in))) tp_want(in, "qo'shtirnoq ichida fayl nomi");
            tp_done(in);
            in->begun = true;
            d = tp_node(in, TP_TEXT);
            continue;
        }
        int type = 0;
        for (int i = TP_IF; i <= TP_INCLUDE; i++)
            if (n && tp_eq_word(s, n, tp_tags[i])) type = i;
        if (!type) {
            if (n > 3 && memcmp(s, "end", 3) == 0) TP_BAD(in, "`%.*s` tegi yo'q: `{%% end %%}` yozing", n > 24 ? 24 : (int)n, s);
            if (tp_eq_word(s, n, "elif") || tp_eq_word(s, n, "elseif")) TP_BAD(in, "`%.*s` tegi yo'q: `{%% else if %%}` yozing", (int)n, s);
            in->p = s;
            tp_want(in, "if, for, block, include, extends, else yoki end");
        }
        if (outside && type != TP_BLOCK) TP_BAD(in, "`extends` bor faylda `{%% %s %%}` faqat `{%% block %%}` ichida bo'ladi", tp_tags[type]);
        in->begun = true;
        d = tp_node(in, type);
        int stop;
        if (type == TP_IF) {
            TpNode** last = &d->body;
            TpExpr* cond = tp_expr(in);
            tp_done(in);
            for (stop = TP_ELIF; stop != TP_END; cond = stop == TP_ELIF ? in->cond : NULL) {
                if (!cond) stop = TP_ELSE;
                TpNode* b = *last = tp_node(in, TP_BRANCH);
                last = &b->next;
                b->e = cond;
                b->body = tp_body(in, d, depth + 1, &stop);
                if (!cond && stop != TP_END) TP_BAD(in, "`{%% else %%}` dan keyin yana `else` bo'lmaydi");
            }
        } else if (type == TP_FOR) {
            d->k = tp_name(in, "sikl o'zgaruvchisi nomi");
            if (tp_is(in, ",")) d->v = tp_name(in, "ikkinchi o'zgaruvchi nomi");
            if (d->v && eq_str(d->k, d->v)) TP_BAD(in, "ikkala o'zgaruvchi ham `%.60s`: nomlari har xil bo'lsin", d->k->data);
            if (!tp_word(in, "in")) tp_want(in, "`in`");
            d->e = tp_expr(in);
            tp_done(in);
            d->body = tp_body(in, d, depth + 1, &stop);
        } else if (type == TP_BLOCK) {
            d->k = tp_name(in, "blok nomi");
            tp_done(in);
            for (TpNode* b = in->file->blocks; b; b = b->more)
                if (eq_str(b->k, d->k)) TP_BAD(in, "`%.60s` bloki ikki marta yozilgan (birinchisi %d-qatorda)", d->k->data, b->line);
            d->more = in->file->blocks;
            in->file->blocks = d;
            d->body = tp_body(in, d, depth + 1, &stop);
        } else {
            if (!(d->k = tp_quoted(in))) tp_want(in, "qo'shtirnoq ichida fayl nomi");
            tp_done(in);
            d->more = in->file->includes;
            in->file->includes = d;
        }
    }
}

// ---- HTML o'rinlari ----
// Brauzerning tokenizatori kabi: har `{{ }}` qaysi joyda turgani shu holatdan bilinadi.

enum {
    TP_S_TEXT,
    TP_S_LT,
    TP_S_LTS,
    TP_S_BANG,
    TP_S_BANG1,
    TP_S_BOGUS,
    TP_S_NAME,
    TP_S_TAG,
    TP_S_SLASH,
    TP_S_ANAME,
    TP_S_ANAMED,
    TP_S_BREAK, // `{% end %}` dan keyin: nom davom etmasligi kerak.
    TP_S_EQ,
    TP_S_UNQ,
    TP_S_VAL,
    TP_S_C0,
    TP_S_C0D,
    TP_S_C,
    TP_S_C1,
    TP_S_C2,
    TP_S_C2B,
    TP_S_CX, // C0 yoki C: oldingi qiymat bo'sh bo'lishi mumkin.
    TP_S_CX1,
    TP_S_RAW,
    TP_S_RLT,
    TP_S_RBANG,
    TP_S_RBANG1,
    TP_S_REND,
    TP_S_ROPEN
};
enum { TP_K_PLAIN, TP_K_URL, TP_K_SRCSET, TP_K_STYLE, TP_K_EVENT, TP_K_SRCDOC, TP_K_TYPE };
enum {
    TP_P_START,
    TP_P_PRE, // Matn bor, sxema hali noma'lum.
    TP_P_VAL, // Qiymat bor, sxema hali noma'lum: `:` xato.
    TP_P_VAMP, // VAL dan keyingi `&`: `&colon;` bo'lishi mumkin.
    TP_P_PATH,
    TP_P_QUERY,
    TP_P_AMP,
    TP_P_BAD,
    TP_P_MIX
};
enum { TP_JS_NONE, TP_JS_JSON, TP_JS_CODE };
enum { TP_E_TEXT, TP_E_RAW, TP_E_COMMENT, TP_E_URL, TP_E_SRCSET, TP_E_PATH, TP_E_QUERY, TP_E_STYLE, TP_E_JSON };

typedef struct {
    uint8_t st, quote, end, js, kind, part;
    // `<script>` ichidagi `<!--`: 1, uning ichidagi `<script>`: 2.
    uint8_t esc, dash, n;
    // `<svg>`/`<math>` chuqurligi: ularda `<title>`, `<style>`, `<script>` ichi oddiy HTML kabi o'qiladi.
    uint8_t foreign;
    char tag[16], attr[16], buf[64];
    // Holat ochilgan joy, solishtirishga kirmaydi.
    int line;
    TpFile* file;
} TpAt;

typedef struct {
    jmp_buf* at;
    TpSet* set;
    TpFile* file;
    int line, count;
} TpBuild;
#define TP_FAIL(b, ...) tp_err((b)->at, (b)->file, (b)->line, __VA_ARGS__)

static bool tp_in(const char* s, const char* const* list) {
    for (; *list; list++)
        if (strcmp(s, *list) == 0) return true;
    return false;
}
static bool tp_is_raw(const char* tag) {
    static const char* const list[] = {"script", "style", "textarea", "title", "iframe", "noscript", "xmp", "noembed", "noframes", "plaintext", NULL};
    return tp_in(tag, list);
}
static bool tp_same(const TpAt* a, const TpAt* b) { return memcmp(a, b, offsetof(TpAt, line)) == 0; }

static void tp_grow(char* b, size_t cap, char c) {
    size_t n = strlen(b);
    if (n + 1 < cap) b[n] = c;
}
// Sig'masa 255 bo'ladi: hech qaysi nomga teng emas.
static void tp_buf(TpAt* s, char c) {
    if (s->n >= sizeof s->buf - 1) s->n = 255;
    else s->buf[s->n++] = c;
}
static void tp_buf_clear(TpAt* s) {
    memset(s->buf, 0, sizeof s->buf);
    s->n = 0;
}

static void tp_attr_named(TpAt* s) {
    static const char* const urls[] = {"href", "src", "action", "formaction", "poster", "cite", "data", "background", "ping", "manifest", "xlink:href", NULL};
    static const char* const sets[] = {"srcset", "imagesrcset", NULL};
    // `<animate attributeName="href" to="...">` havolani almashtiradi. `values` da `;` bilan bir nechta havola turadi.
    static const char* const moves[] = {"animate", "set", NULL};
    static const char* const ends[] = {"to", "from", "by", NULL};
    const char* a = s->attr;
    bool move = tp_in(s->tag, moves);
    s->kind = tp_in(a, urls) || (move && tp_in(a, ends)) ? TP_K_URL
        : tp_in(a, sets) ? TP_K_SRCSET
        : strcmp(a, "style") == 0 ? TP_K_STYLE
        : strcmp(a, "srcdoc") == 0 ? TP_K_SRCDOC
        : (a[0] == 'o' && a[1] == 'n') || (move && strcmp(a, "values") == 0) ? TP_K_EVENT
        : strcmp(a, "type") == 0 && strcmp(s->tag, "script") == 0 && !s->end && !s->js ? TP_K_TYPE
        : TP_K_PLAIN;
}
static void tp_attr_end(TpAt* s) {
    if (s->kind == TP_K_TYPE) {
        int a = 0, n = s->n == 255 ? 0 : s->n;
        while (a < n && tp_space(s->buf[a])) a++;
        while (n > a && tp_space(s->buf[n - 1])) n--;
        bool json = tp_eq_word(s->buf + a, (size_t)(n - a), "application/json") || (n - a >= 5 && memcmp(s->buf + n - 5, "+json", 5) == 0);
        s->js = json ? TP_JS_JSON : TP_JS_CODE;
    }
    memset(s->attr, 0, sizeof s->attr);
    tp_buf_clear(s);
    s->kind = s->part = s->quote = 0;
}
static void tp_tag_end(TpAt* s) {
    TpAt t = {0};
    t.line = s->line;
    t.file = s->file;
    t.foreign = s->foreign;
    if (strcmp(s->tag, "svg") == 0 || strcmp(s->tag, "math") == 0) {
        if (!s->end && t.foreign < TP_FOREIGN) t.foreign++;
        else if (s->end == 1 && t.foreign && t.foreign < TP_FOREIGN) t.foreign--;
    }
    if (!s->end && tp_is_raw(s->tag)) {
        t.st = TP_S_RAW;
        t.js = s->js;
        memcpy(t.tag, s->tag, sizeof t.tag);
    }
    memcpy(s, &t, sizeof t);
}

static bool tp_is_data(const TpAt* s) { return s->part == TP_P_PRE && memcmp(s->buf, "data:", 5) == 0; }

// Atribut qiymatidagi bitta belgi.
static void tp_val_char(TpBuild* b, TpAt* s, char c) {
    char lc = c >= 'A' && c <= 'Z' ? c | 32 : c;
    if (s->kind == TP_K_TYPE) tp_buf(s, lc);
    if (s->kind != TP_K_URL && s->kind != TP_K_SRCSET) return;
    if (s->kind == TP_K_SRCSET && c == ',') {
        s->part = TP_P_START;
        tp_buf_clear(s);
        return;
    }
    if (s->part == TP_P_VAMP) {
        // `{{ a }}&colon;` va `{{ a }}&#58;` brauzer uchun `:`.
        if (c == ';' ? s->n == 255 || strcmp(s->buf, "colon") == 0 : c == '#' && (!s->n || s->n == 255))
            TP_FAIL(b, "havolada `{{ }}` dan keyingi `&...;` belgisi `:` bo'lishi mumkin: belgining o'zini yoki `&amp;` yozing");
        if (tp_letter(c)) {
            tp_buf(s, lc);
            return;
        }
        s->part = TP_P_VAL;
        tp_buf_clear(s);
    }
    switch (s->part) {
    case TP_P_START:
        if ((uint8_t)c <= ' ') return;
        s->part = TP_P_PRE;
        break;
    case TP_P_PATH:
        if (c == '?' || c == '#') s->part = TP_P_QUERY;
        return;
    case TP_P_QUERY:
    case TP_P_AMP:
    case TP_P_BAD:
        return;
    }
    if (c == '\t' || c == '\n' || c == '\r') return;
    bool pre = s->part == TP_P_PRE;
    int next = s->part;
    if (c == ':') {
        if (!pre) TP_FAIL(b, "havolada `{{ }}` dan keyin `:` turibdi: sxemani matnning o'zida yozing, masalan `https://{{ x }}`");
        // `data:` dan faqat rasm o'tadi: `data:text/html` ichida skript ishlaydi.
        if (strcmp(s->buf, "data") == 0) tp_buf(s, c);
        else next = strcmp(s->buf, "javascript") == 0 || strcmp(s->buf, "vbscript") == 0 ? TP_P_BAD : TP_P_PATH;
    } else if (c == '/') next = tp_is_data(s) && strcmp(s->buf, "data:image") != 0 ? TP_P_BAD : TP_P_PATH;
    else if (c == '?' || c == '#') next = TP_P_QUERY;
    else if (c == '&') next = pre ? TP_P_AMP : TP_P_VAMP;
    else if (pre) tp_buf(s, lc);
    else if ((uint8_t)c > ' ') next = TP_P_VAL;
    if (next != s->part) tp_buf_clear(s);
    s->part = (uint8_t)next;
}

static RV_COLD _Noreturn void tp_foreign(TpBuild* b, TpAt* s) {
    TP_FAIL(b, "`<svg>` yoki `<math>` ichidagi `<%s>` da `<` teg ochadi: `&lt;` yozing yoki `<%s>` ni tashqariga chiqaring", s->tag, s->tag);
}

static void tp_step(TpBuild* b, TpAt* s, char c) {
    bool ws = tp_space(c), az = tp_letter(c) && c != '_';
    char lc = c >= 'A' && c <= 'Z' ? c | 32 : c;
    bool script = strcmp(s->tag, "script") == 0;
again:
    switch (s->st) {
    case TP_S_TEXT:
        if (c != '<') return;
        s->st = TP_S_LT;
        s->line = b->line;
        s->file = b->file;
        return;
    case TP_S_LT:
        s->st = c == '!' ? TP_S_BANG : c == '/' ? TP_S_LTS : c == '?' ? TP_S_BOGUS : az ? TP_S_NAME : TP_S_TEXT;
        if (c == '!' || c == '/' || c == '?') return;
        goto again;
    case TP_S_LTS:
        s->st = az ? TP_S_NAME : c == '>' ? TP_S_TEXT : TP_S_BOGUS;
        if (!az) return;
        s->end = 1;
        goto again;
    case TP_S_BANG:
        if (c == '[') TP_FAIL(b, "HTML da `<![CDATA[` ishlatilmaydi: matnni oddiy yozing");
        s->st = c == '-' ? TP_S_BANG1 : TP_S_BOGUS;
        if (c == '-') return;
        goto again;
    case TP_S_BANG1:
        s->st = c == '-' ? TP_S_C0 : TP_S_BOGUS;
        if (c == '-') return;
        goto again;
    case TP_S_BOGUS:
        if (c == '>') s->st = TP_S_TEXT;
        return;

    case TP_S_NAME:
        if (ws) s->st = TP_S_TAG;
        else if (c == '/') s->st = TP_S_SLASH;
        else if (c == '>') tp_tag_end(s);
        else tp_grow(s->tag, sizeof s->tag, lc);
        return;
    case TP_S_SLASH:
        if (c == '>' && !s->end && tp_is_raw(s->tag)) TP_FAIL(b, "`<%s/>` yopilmagan hisoblanadi: `<%s></%s>` yozing", s->tag, s->tag, s->tag);
        // 2: `<svg/>` ham ochiq qolmaydi.
        if (c == '>' && !s->end) s->end = 2;
        s->st = TP_S_TAG;
        goto again;
    case TP_S_BREAK:
        if (ws) s->st = TP_S_TAG;
        else if (c == '>') tp_tag_end(s);
        else if (c != '/') TP_FAIL(b, "`<%s` tegi ichida `{%% end %%}` dan keyin bo'sh joy qo'ying", s->tag);
        return;
    case TP_S_TAG:
        if (ws) return;
        if (c == '/') s->st = TP_S_SLASH;
        else if (c == '>') tp_tag_end(s);
        else {
            s->st = TP_S_ANAME;
            if (c == '=') TP_FAIL(b, "`<%s` tegi ichida `=` dan oldin atribut nomi yo'q", s->tag);
            goto again;
        }
        return;
    case TP_S_ANAME:
        if (c == '"' || c == '\'' || c == '<')
            TP_FAIL(b, "`<%s` tegi ichida kutilmagan `%c`: oldingi qo'shtirnoq yoki `>` yopilganini tekshiring", s->tag, c);
        if (!ws && c != '/' && c != '>' && c != '=') {
            tp_grow(s->attr, sizeof s->attr, lc);
            return;
        }
        tp_attr_named(s);
        s->st = TP_S_ANAMED;
        goto again;
    case TP_S_ANAMED:
        if (ws) return;
        if (c == '=') {
            s->st = TP_S_EQ;
            return;
        }
        tp_attr_end(s);
        s->st = TP_S_TAG;
        goto again;
    case TP_S_EQ:
        if (ws) return;
        if (c == '"' || c == '\'') {
            s->st = TP_S_VAL;
            s->quote = (uint8_t)c;
            return;
        }
        s->st = TP_S_UNQ;
        goto again;
    case TP_S_UNQ:
    case TP_S_VAL:
        if (s->st == TP_S_VAL ? c != (char)s->quote : !ws && c != '>') {
            tp_val_char(b, s, c);
            return;
        }
        tp_attr_end(s);
        s->st = TP_S_TAG;
        if (c == '>') tp_tag_end(s);
        return;

    case TP_S_C0:
    case TP_S_C0D:
        s->st = c == '>' ? TP_S_TEXT : c != '-' ? TP_S_C : s->st == TP_S_C0 ? TP_S_C0D : TP_S_C2;
        return;
    case TP_S_C:
        if (c == '-') s->st = TP_S_C1;
        return;
    case TP_S_C1:
        s->st = c == '-' ? TP_S_C2 : TP_S_C;
        return;
    case TP_S_C2:
        s->st = c == '>' ? TP_S_TEXT : c == '!' ? TP_S_C2B : c == '-' ? TP_S_C2 : TP_S_C;
        return;
    case TP_S_C2B:
        s->st = c == '>' ? TP_S_TEXT : c == '-' ? TP_S_C1 : TP_S_C;
        return;
    case TP_S_CX:
    case TP_S_CX1:
        if (c == '>') TP_FAIL(b, "bu `>` izohni yopishi ham, yopmasligi ham mumkin: `<!--` dan keyin bo'sh joy qo'ying");
        s->st = c != '-' ? TP_S_C : s->st == TP_S_CX ? TP_S_CX1 : TP_S_C2;
        return;

    case TP_S_RAW:
        if (s->esc) {
            if (c == '-') {
                if (s->dash < 2) s->dash++;
                return;
            }
            if (c == '>' && s->dash == 2) s->esc = 0;
            s->dash = 0;
        }
        if (c == '<' && strcmp(s->tag, "plaintext") != 0) s->st = TP_S_RLT;
        return;
    case TP_S_RLT:
        if (s->foreign && (az || c == '!' || c == '?')) tp_foreign(b, s);
        s->st = c == '/' ? TP_S_REND : c == '!' && script && !s->esc ? TP_S_RBANG : az && s->esc == 1 ? TP_S_ROPEN : TP_S_RAW;
        if (s->st == TP_S_REND || s->st == TP_S_RBANG) return;
        goto again;
    case TP_S_RBANG:
        s->st = c == '-' ? TP_S_RBANG1 : TP_S_RAW;
        if (c == '-') return;
        goto again;
    case TP_S_RBANG1:
        s->st = TP_S_RAW;
        if (c != '-') goto again;
        s->esc = 1;
        s->dash = 2;
        return;
    case TP_S_REND:
    case TP_S_ROPEN: {
        // `esc` faqat `<script>` da bo'ladi, shuning uchun qidirilgan nom doim `tag`.
        if (s->tag[s->n]) {
            if (lc == s->tag[s->n]) {
                s->n++;
                return;
            }
        } else if (ws || c == '/' || c == '>') {
            s->n = 0;
            if (s->st == TP_S_ROPEN || s->esc == 2) {
                s->esc = s->st == TP_S_ROPEN ? 2 : 1;
                s->st = TP_S_RAW;
                return;
            }
            s->esc = s->js = 0;
            s->end = 1;
            s->st = TP_S_TAG;
            goto again;
        }
        if (s->foreign) tp_foreign(b, s);
        s->n = 0;
        s->st = TP_S_RAW;
        goto again;
    }
    }
}

static void tp_where(const TpAt* s, char* o, size_t cap) {
    if (s->st == TP_S_TEXT) snprintf(o, cap, "oddiy matn");
    else if (s->st == TP_S_RAW) snprintf(o, cap, "`<%s>` ochiq", s->tag);
    else if (s->st == TP_S_VAL) snprintf(o, cap, "`%s=%c` qo'shtirnog'i ochiq", s->attr, s->quote);
    else if (s->st >= TP_S_C0 && s->st <= TP_S_CX1) snprintf(o, cap, "`<!--` izohi ochiq");
    else if (s->st >= TP_S_NAME && s->st <= TP_S_UNQ) snprintf(o, cap, "`<%s%s` tegi ochiq", s->end ? "/" : "", s->tag);
    else snprintf(o, cap, "`<` ochiq");
}

// Teg ichida, qo'shtirnoqdan tashqarida: keyingi bo'sh joydan so'ng farqi qolmaydi.
static bool tp_loosen(TpAt* s) {
    if (s->st < TP_S_NAME || s->st > TP_S_UNQ || s->st == TP_S_EQ) return false;
    bool hard = s->st == TP_S_NAME || s->st == TP_S_ANAME || s->st == TP_S_UNQ || s->st == TP_S_BREAK;
    if (s->st == TP_S_ANAME) tp_attr_named(s);
    if (s->attr[0]) tp_attr_end(s);
    s->st = hard ? TP_S_BREAK : TP_S_TAG;
    return true;
}
static int tp_join_part(const TpAt* a, const TpAt* b) {
    int p = a->part, q = b->part;
    #define TP_ANY(x) (p == (x) || q == (x))
    if (TP_ANY(TP_P_BAD) || TP_ANY(TP_P_AMP)) {
        // Birida qiymat, boshqasida matn xavfli: ikkalasini qamraydigan holat yo'q.
        if (TP_ANY(TP_P_VAL) || TP_ANY(TP_P_VAMP) || TP_ANY(TP_P_MIX)) return -1;
        return TP_ANY(TP_P_BAD) ? TP_P_BAD : TP_P_AMP;
    }
    if (TP_ANY(TP_P_VAMP)) return TP_P_VAMP;
    if (p == TP_P_START || q == TP_P_START || p == TP_P_MIX || q == TP_P_MIX) return TP_P_MIX;
    return p >= TP_P_PATH && q >= TP_P_PATH ? TP_P_QUERY : TP_P_VAL;
}
// Ikki yo'l birlashadi: `a` ikkalasiga ham mos holat bo'ladi. Mumkin bo'lmasa false.
static bool tp_join(TpAt* a, const TpAt* other) {
    TpAt x = *a, y = *other;
    if (tp_same(&x, &y)) return true;
    if (x.js != y.js) x.js = y.js = TP_JS_CODE;
    if (x.foreign != y.foreign) x.foreign = y.foreign = x.foreign > y.foreign ? x.foreign : y.foreign;
    if (x.st == TP_S_VAL && y.st == TP_S_VAL && x.kind == y.kind) {
        bool same = x.part == y.part && x.n == y.n && memcmp(x.buf, y.buf, sizeof x.buf) == 0;
        if (x.kind == TP_K_TYPE) x.n = y.n = 255;
        else if (!same) {
            int part = x.kind == TP_K_URL || x.kind == TP_K_SRCSET ? tp_join_part(&x, &y) : 0;
            if (part < 0) return false;
            x.part = y.part = (uint8_t)part;
            x.n = y.n = part == TP_P_VAMP ? 255 : 0;
        }
        if (!same) {
            memset(x.buf, 0, sizeof x.buf);
            memset(y.buf, 0, sizeof y.buf);
        }
    } else if (tp_loosen(&x) && tp_loosen(&y)) {
        if (x.js != y.js) x.js = y.js = TP_JS_CODE;
        if (x.st != y.st) x.st = y.st = TP_S_BREAK;
    } else {
        #define TP_CSTART(s) ((s) == TP_S_C0 || (s) == TP_S_C || (s) == TP_S_CX)
        if (TP_CSTART(x.st) && TP_CSTART(y.st)) x.st = y.st = TP_S_CX;
    }
    if (!tp_same(&x, &y)) return false;
    *a = x;
    return true;
}

// `{{ }}` shu yerda: qochirish turini tanlaydi va holatni qiymatdan keyingisiga o'tkazadi.
static void tp_out(TpBuild* b, TpAt* s, TpNode* d) {
    int esc = TP_E_TEXT;
    switch (s->st) {
    case TP_S_TEXT:
        d->esc = d->raw ? TP_E_RAW : TP_E_TEXT;
        return;
    case TP_S_RAW:
        if (strcmp(s->tag, "style") == 0) TP_FAIL(b, "`<style>` ichida `{{ }}` mumkin emas: `style=\"...\"` atributi yoki tayyor klass ishlating");
        if (strcmp(s->tag, "script") == 0) {
            if (s->js != TP_JS_JSON)
                TP_FAIL(b, "`<script>` ichida `{{ }}` mumkin emas: qiymatni `data-` atributda yoki `<script type=\"application/json\">` da bering");
            esc = TP_E_JSON;
            s->dash = 0;
        }
        break;
    case TP_S_C0:
    case TP_S_C:
    case TP_S_CX:
        esc = TP_E_COMMENT;
        if (s->st == TP_S_C0) s->st = TP_S_CX;
        break;
    case TP_S_C0D:
    case TP_S_C1:
    case TP_S_C2:
    case TP_S_C2B:
    case TP_S_CX1:
        TP_FAIL(b, "izohda `-` va `{{ }}` orasiga bo'sh joy qo'ying");
    case TP_S_EQ:
    case TP_S_UNQ:
        TP_FAIL(b, "`%s=` qiymatini qo'shtirnoqqa oling: `%s=\"{{ ... }}\"`", s->attr, s->attr);
    case TP_S_NAME:
    case TP_S_TAG:
    case TP_S_SLASH:
    case TP_S_ANAME:
    case TP_S_ANAMED:
    case TP_S_BREAK:
        TP_FAIL(b, "teg yoki atribut nomida `{{ }}` mumkin emas: `{%% if %%}` bilan tayyor nomlardan tanlang");
    case TP_S_VAL:
        switch (s->kind) {
        case TP_K_EVENT:
            TP_FAIL(b, "`%s` atributida `{{ }}` mumkin emas: qiymatni `data-` atributda bering va skriptda o'qing", s->attr);
        case TP_K_SRCDOC:
            TP_FAIL(b, "`srcdoc` atributida `{{ }}` mumkin emas: alohida sahifa qilib, `src` bering");
        case TP_K_STYLE:
            esc = TP_E_STYLE;
            break;
        case TP_K_TYPE:
            s->n = 255;
            memset(s->buf, 0, sizeof s->buf);
            break;
        case TP_K_URL:
        case TP_K_SRCSET:
            if (s->part == TP_P_BAD || tp_is_data(s)) TP_FAIL(b, "`javascript:` yoki `data:` havolasida `{{ }}` mumkin emas: qiymatni `data-` atributda bering");
            if (s->part == TP_P_AMP) TP_FAIL(b, "`%s` havolasi boshidagi `&` sxemani yashirishi mumkin: `&` ni `?` dan keyin yozing", s->attr);
            if (s->part == TP_P_MIX) TP_FAIL(b, "`{{ }}` havola boshidami yoki o'rtasidami noma'lum: butun havolani bitta `{{ }}` da bering");
            esc = s->part == TP_P_START ? (s->kind == TP_K_SRCSET ? TP_E_SRCSET : TP_E_URL) : s->part == TP_P_QUERY ? TP_E_QUERY : TP_E_PATH;
            if (s->part == TP_P_VAMP) s->n = 255;
            else if (s->part < TP_P_PATH) {
                s->part = TP_P_VAL;
                tp_buf_clear(s);
            }
        }
        break;
    default:
        TP_FAIL(b, "`<` dan keyin `{{ }}` mumkin emas: oddiy belgi bo'lsa `&lt;` yozing");
    }
    if (d->raw) TP_FAIL(b, "`| raw` faqat oddiy matnda ishlaydi, atribut, izoh yoki maxsus teg ichida emas");
    d->esc = (uint8_t)esc;
}

static RV_COLD _Noreturn void tp_apart(TpBuild* b, TpNode* d, const char* fmt, const TpAt* s, const TpAt* t) {
    char x[80], y[80];
    tp_where(s, x, sizeof x);
    tp_where(t, y, sizeof y);
    if (strcmp(x, y) == 0) tp_err(b->at, d->file, d->line, "%s, lekin havola har yo'lda boshqacha boshlanadi: butun havolani bitta `{{ }}` da bering", x);
    tp_err(b->at, d->file, d->line, fmt, x, y);
}

static void tp_walk(TpBuild* b, TpNode* d, TpAt* s) {
    for (; d; d = d->next) {
        b->file = d->file;
        b->line = d->line;
        if (d->type == TP_TEXT) {
            if (s->st == TP_S_VAL && s->kind == TP_K_URL && d->n && (*d->s == '/' || *d->s == '\\')) d->esc = 1;
            for (size_t i = 0; i < d->n; i++) {
                tp_step(b, s, d->s[i]);
                b->line += d->s[i] == '\n';
            }
        } else if (d->type == TP_OUT) tp_out(b, s, d);
        else if (d->type == TP_IF) {
            TpAt from = *s;
            bool any = false, last = false;
            for (TpNode* r = d->body; r || !last; r = r ? r->next : NULL) {
                // `else` yo'q bo'lsa, hech narsa chiqmasligi ham bitta yo'l.
                TpAt t = from;
                last = !r || !r->e;
                if (r) tp_walk(b, r->body, &t);
                if (!any) *s = t;
                else if (!tp_join(s, &t)) tp_apart(b, d, "`if` shoxlari turli joyda tugaydi: birida %s, boshqasida %s", s, &t);
                any = true;
                if (!r) break;
            }
        } else {
            // Keyingi aylanish oldingisi tugagan joydan boshlanadi.
            for (;;) {
                TpAt t = *s, was = *s;
                tp_walk(b, d->body, &t);
                if (!tp_join(s, &t)) tp_apart(b, d, "`for` tanasi boshlangan joyida tugamaydi: boshida %s, oxirida %s", &was, &t);
                if (tp_same(s, &was)) break;
            }
        }
    }
}

// ---- Sahifani yoyish ----

typedef struct TpVar {
    RvStr* name;
    int slot;
    struct TpVar* up;
} TpVar;

static void tp_count(TpBuild* b, TpNode* at, int depth) {
    if (depth > TP_DEPTH) tp_err(b->at, at->file, at->line, "teglar va `include`lar %d dan ortiq ichma-ich", TP_DEPTH);
    if (++b->count > TP_NODES) tp_err(b->at, at->file, at->line, "sahifa juda katta: `include`lar ko'payib ketgan");
}

static TpExpr* tp_bind(TpBuild* b, TpExpr* e, TpVar* vars) {
    if (!e) return NULL;
    TpExpr* r = tp_new(b->set, sizeof *r);
    *r = *e;
    r->a = tp_bind(b, e->a, vars);
    r->b = tp_bind(b, e->b, vars);
    if (e->op == TP_NAME) {
        r->slot = -1 - (vars ? vars->slot + 1 : 0);
        for (; vars; vars = vars->up)
            if (eq_str(vars->name, e->key)) {
                r->slot = vars->slot;
                break;
            }
    }
    return r;
}

static TpNode* tp_block(TpFile* f, RvStr* name) {
    for (; f; f = f->parent)
        for (TpNode* d = f->blocks; d; d = d->more)
            if (eq_str(d->k, name)) return d;
    return NULL;
}

static TpNode** tp_file(TpBuild* b, TpFile* f, TpNode* at, TpNode** tail, int depth, TpVar* vars);

// `leaf`: bloklar shu fayldan boshlab yuqoriga qidiriladi.
static TpNode** tp_flat(TpBuild* b, TpFile* leaf, TpNode* d, TpNode** tail, int depth, TpVar* vars) {
    for (; d; d = d->next) {
        tp_count(b, d, depth);
        if (d->type == TP_BLOCK) {
            tail = tp_flat(b, leaf, tp_block(leaf, d->k)->body, tail, depth + 1, vars);
            continue;
        }
        if (d->type == TP_INCLUDE) {
            tail = tp_file(b, d->ref, d, tail, depth + 1, vars);
            continue;
        }
        if (d->type == TP_TEXT && !d->n) continue;
        TpNode* r = *tail = tp_new(b->set, sizeof *r);
        *r = *d;
        r->next = r->body = NULL;
        r->e = tp_bind(b, d->e, vars);
        tail = &r->next;
        if (d->type == TP_FOR) {
            r->slot = vars ? vars->slot + 1 : 0;
            TpVar k = {d->k, r->slot, vars}, v = {d->v, r->slot + 1, &k};
            tp_flat(b, leaf, d->body, &r->body, depth + 1, d->v ? &v : &k);
        } else if (d->body) tp_flat(b, leaf, d->body, &r->body, d->type == TP_IF ? depth : depth + 1, vars);
    }
    return tail;
}

static TpNode** tp_file(TpBuild* b, TpFile* f, TpNode* at, TpNode** tail, int depth, TpVar* vars) {
    TpFile *root = f, *from = at ? at->file : f;
    int line = at ? at->line : 0;
    for (TpFile* x = f; x; from = x, line = x->parent_line, x = x->parent) {
        if (x->active) tp_err(b->at, from, line, "halqa: `%.80s` o'zini o'zi chaqiradi (`extends` yoki `include` orqali)", x->name);
        x->active = true;
        root = x;
    }
    for (TpFile* x = f; x->parent; x = x->parent)
        for (TpNode* d = x->body; d; d = d->next)
            if (d->type == TP_BLOCK && !tp_block(x->parent, d->k)) {
                char names[90] = "";
                for (TpFile* p = x->parent; p; p = p->parent)
                    for (TpNode* q = p->blocks; q; q = q->more) tp_list_add(names, sizeof names, q->k->data);
                tp_err(b->at, x, d->line, "`%.40s` da `%.30s` bloki yo'q, bor: %s", x->parent->name, d->k->data, names[0] ? names : "hech qaysi");
            }
    tail = tp_flat(b, f, root->body, tail, depth, vars);
    for (TpFile* x = f; x; x = x->parent) x->active = false;
    return tail;
}

// Yonma-yon matnlar bitta bo'ladi.
static size_t tp_glue(TpSet* t, TpNode* d) {
    size_t all = 0;
    for (; d; d = d->next) {
        if (d->type != TP_TEXT) {
            all += tp_glue(t, d->body);
            continue;
        }
        size_t n = 0;
        TpNode* e = d;
        for (; e && e->type == TP_TEXT; e = e->next) n += e->n;
        if (e != d->next) {
            char* p = tp_new(t, n + 1);
            size_t k = 0;
            for (TpNode* x = d; x != e; k += x->n, x = x->next) memcpy(p + k, x->s, x->n);
            d->s = p;
            d->n = n;
            d->next = e;
        }
        all += n;
    }
    return all;
}

// ---- Papkani yuklash ----

static void tp_scan(TpSet* t, jmp_buf* at, const char* path, const char* prefix, int depth) {
    typedef struct Sub {
        struct Sub* next;
        const char *path, *prefix;
    } Sub;
    Sub* subs = NULL;
    DIR* d = opendir(path);
    if (!d || depth > 32) {
        int e = errno;
        if (d) closedir(d);
        rv_fail(path, d ? "papkalar juda chuqur: o'ziga qaytadigan havola bormi?" : strerror(e));
        _longjmp(*at, 1);
    }
    struct dirent* e;
    while ((e = readdir(d))) {
        // Nuqtadan boshlangani muharrirning vaqtinchalik fayli bo'ladi.
        size_t n = strlen(e->d_name), pn = strlen(path), kn = strlen(prefix);
        if (e->d_name[0] == '.') continue;
        char* full = tp_new(t, pn + n + 2);
        snprintf(full, pn + n + 2, "%s%s%s", path, path[pn - 1] == '/' ? "" : "/", e->d_name);
        char* name = tp_new(t, kn + n + 2);
        snprintf(name, kn + n + 2, "%s%s", prefix, e->d_name);
        struct stat st;
        if (stat(full, &st) == 0 && S_ISDIR(st.st_mode)) {
            name[kn + n] = '/';
            Sub* s = tp_new(t, sizeof *s);
            *s = (Sub){subs, full, name};
            subs = s;
        } else if (n > 5 && strcmp(e->d_name + n - 5, ".html") == 0) {
            if (t->n == t->cap) {
                TpFile* old = t->files;
                t->cap = t->cap ? t->cap * 2 : 16;
                t->files = tp_new(t, t->cap * sizeof(TpFile));
                if (old) memcpy(t->files, old, t->n * sizeof(TpFile));
            }
            t->files[t->n++] = (TpFile){.name = name, .path = full};
        }
    }
    closedir(d);
    for (; subs; subs = subs->next) tp_scan(t, at, subs->path, subs->prefix, depth + 1);
}

static void tp_read(TpSet* t, jmp_buf* at, TpFile* f) {
    FILE* h = fopen(f->path, "rbe");
    char* b = NULL;
    size_t n = 0, cap = 0;
    while (h && !feof(h) && !ferror(h)) {
        if (n == cap) b = rv_realloc(b, cap = cap ? cap * 2 : 1 << 14);
        n += fread(b + n, 1, cap - n, h);
    }
    int e = !h || ferror(h) ? errno : 0;
    if (h) fclose(h);
    const char* why = e ? strerror(e) : NULL;
    if (!why) {
        // Har noto'g'ri bayt uch baytga almashadi.
        RvStr* s = rv_from_bytes(b, (int64_t)n);
        if (s->len != (int64_t)n) why = "fayl UTF-8 emas";
        else if (n && memchr(b, 0, n)) why = "faylda nol bayt bor: bu matn emas";
        release_str(s);
    }
    size_t bom = !why && n >= 3 && memcmp(b, "\xEF\xBB\xBF", 3) == 0 ? 3 : 0;
    if (!why) f->text = tp_copy(t, b + bom, f->len = n - bom);
    free(b);
    if (!why) return;
    rv_fail(f->path, why);
    _longjmp(*at, 1);
}

static int tp_by_name(const void* a, const void* b) { return strcmp(((const TpFile*)a)->name, ((const TpFile*)b)->name); }

static TpFile* tp_page(TpSet* t, const char* name) {
    TpFile key = {.name = name};
    return t->n ? bsearch(&key, t->files, t->n, sizeof(TpFile), tp_by_name) : NULL;
}
static TpFile* tp_ref(TpSet* t, jmp_buf* at, TpFile* from, int line, RvStr* name) {
    TpFile* f = tp_page(t, name->data);
    if (f) return f;
    char names[120] = "";
    for (size_t i = 0; i < t->n; i++) tp_list_add(names, sizeof names, t->files[i].name);
    tp_err(at, from, line, "`%.60s` fayli yo'q, bor: %s", name->data, names);
}

static void tp_build(TpSet* t, jmp_buf* at) {
    tp_scan(t, at, t->dir, "", 0);
    if (!t->n) return;
    qsort(t->files, t->n, sizeof(TpFile), tp_by_name);
    TpFile* end = t->files + t->n;
    for (TpFile* f = t->files; f < end; f++) {
        tp_read(t, at, f);
        TpIn in = {.at = at, .set = t, .file = f, .p = f->text, .end = f->text + f->len, .line = 1, .bol = true};
        f->body = tp_body(&in, NULL, 0, NULL);
    }
    for (TpFile* f = t->files; f < end; f++) {
        if (f->parent_name) f->parent = tp_ref(t, at, f, f->parent_line, f->parent_name);
        for (TpNode* d = f->includes; d; d = d->more) d->ref = tp_ref(t, at, f, d->line, d->k);
    }
    for (TpFile* f = t->files; f < end; f++) {
        TpBuild b = {.at = at, .set = t, .file = f};
        TpAt s = {0};
        tp_file(&b, f, NULL, &f->page, 0, NULL);
        tp_walk(&b, f->page, &s);
        if (s.st != TP_S_TEXT) {
            char x[80];
            tp_where(&s, x, sizeof x);
            tp_err(at, s.file, s.line, "sahifa tugadi, lekin %s: uni yoping", x);
        }
        f->hint = tp_glue(t, f->page);
    }
}

static TpSet* tp_load(const char* dir) {
    TpSet* t = rv_alloc(sizeof *t);
    memset(t, 0, sizeof *t);
    size_t n = strlen(dir);
    while (n > 1 && dir[n - 1] == '/') n--;
    t->dir = tp_copy(t, dir, n);
    jmp_buf at;
    if (_setjmp(at) == 0) {
        tp_build(t, &at);
        return t;
    }
    tp_free(t);
    return NULL;
}

static bool web_tpl_load(RvStr* dir) {
    if (!dir->len || strlen(dir->data) != (size_t)dir->len) {
        rv_fail("andozalar papkasi", dir->len ? "ichida nol bayt bor" : "nomi bo'sh");
        return false;
    }
    // Xotira yetmasa ham qulf va yarim to'plam ustidan sakrab o'tilmaydi.
    rv_guard.hold++;
    pthread_rwlock_wrlock(&tp_lock);
    const char* w = getenv("RAVEN_WATCH");
    bool watch = w && *w;
    TpSet* t = tp_load(dir->data);
    if (t) {
        // Ishlab turgan server eski to'plamni qulfsiz o'qiyotgan bo'lishi mumkin: u saqlanadi.
        t->old = tp_set;
        __atomic_store_n(&tp_watch, watch, __ATOMIC_RELAXED);
        __atomic_store_n(&tp_set, t, __ATOMIC_RELEASE);
    }
    pthread_rwlock_unlock(&tp_lock);
    rv_guard.hold--;
    return t != NULL;
}

// ---- Hisoblash ----
// Hamma qiymat `data` dan qarzga olinadi, hisoblagichlar o'zgarmaydi.

typedef struct {
    jmp_buf at;
    TpFile* file;
    @J data;
    RvStr *out, *tmp;
    @J slot[2 * TP_DEPTH + 4];
    RvStr* name[2 * TP_DEPTH + 4];
} TpRun;

static const char* const tp_types[] = {"null", "bool", "int", "float", "satr", "ro'yxat", "obyekt"};

static bool tp_truth(@J v) {
    switch (v.tag) {
    case 1: return v.u.v1.f0;
    case 2: return v.u.v2.f0 != 0;
    case 3: return v.u.v3.f0 != 0;
    case 4: return v.u.v4.f0->len != 0;
    case 5: return v.u.v5.f0->len != 0;
    case 6: return v.u.v6.f0->len != 0;
    }
    return false;
}

static void tp_path(TpExpr* e, char* o, size_t cap) {
    if (e->op == TP_FIELD) tp_path(e->a, o, cap);
    size_t n = strlen(o);
    snprintf(o + n, cap - n, "%s%s", e->op == TP_FIELD ? "." : "", e->key->data);
}
static void tp_keys(@J v, char* o, size_t cap) {
    if (v.tag != 6) return;
    @JM* m = v.u.v6.f0;
    for (int64_t i = 0; i < m->used; i++)
        if (m->ents[i].h) tp_list_add(o, cap, m->ents[i].k->data);
}
static RV_COLD _Noreturn void tp_missing(TpRun* r, TpExpr* e, @J in) {
    char names[110] = "", path[50] = "";
    if (e->op == TP_NAME)
        for (int i = -1 - e->slot; i-- > 0;) tp_list_add(names, sizeof names, r->name[i]->data);
    else tp_path(e->a, path, sizeof path);
    tp_keys(in, names, sizeof names);
    const char* have = names[0] ? names : "hech narsa";
    if (e->op == TP_NAME) tp_err(&r->at, r->file, e->line, "`%.40s` nomi yo'q, bor: %s", e->key->data, have);
    tp_err(&r->at, r->file, e->line, "`%s` da `%.40s` yo'q, bor: %s", path, e->key->data, have);
}

// `long double` da `int` ham, `float` ham aniq turadi.
static long double tp_num(@J v) { return v.tag == 2 ? (long double)v.u.v2.f0 : (long double)v.u.v3.f0; }
static bool tp_is_num(@J v) { return v.tag == 2 || v.tag == 3; }

static bool tp_equal(@J a, @J b) {
    if (tp_is_num(a) && tp_is_num(b)) return tp_num(a) == tp_num(b);
    if (a.tag != b.tag) return false;
    if (a.tag == 1) return a.u.v1.f0 == b.u.v1.f0;
    if (a.tag == 4) return eq_str(a.u.v4.f0, b.u.v4.f0);
    if (a.tag == 5) {
        @JL *x = a.u.v5.f0, *y = b.u.v5.f0;
        if (x->len != y->len) return false;
        for (int64_t i = 0; i < x->len; i++)
            if (!tp_equal(x->data[i], y->data[i])) return false;
    } else if (a.tag == 6) {
        @JM *x = a.u.v6.f0, *y = b.u.v6.f0;
        if (x->len != y->len) return false;
        for (int64_t i = 0; i < x->used; i++) {
            if (!x->ents[i].h) continue;
            @J* v = json_field(y, x->ents[i].k);
            if (!v || !tp_equal(x->ents[i].v, *v)) return false;
        }
    }
    return true;
}

// `strict` emas: yo'q nom `null` bo'ladi (shart ichida).
static @J tp_eval(TpRun* r, TpExpr* e, bool strict) {
    switch (e->op) {
    case TP_LIT: return e->lit;
    case TP_NAME:
    case TP_FIELD: {
        if (e->op == TP_NAME && e->slot >= 0) return r->slot[e->slot];
        @J in = e->op == TP_NAME ? r->data : tp_eval(r, e->a, true);
        if (e->op == TP_FIELD && in.tag != 6) {
            char path[80] = "";
            tp_path(e->a, path, sizeof path);
            tp_err(&r->at, r->file, e->line, "`%s` da `%.40s` maydoni yo'q: u obyekt emas, %s", path, e->key->data, tp_types[in.tag]);
        }
        @J* v = in.tag == 6 ? json_field(in.u.v6.f0, e->key) : NULL;
        if (v) return *v;
        if (strict) tp_missing(r, e, in);
        return mk_@J_0();
    }
    case TP_ASSET: {
        @J p = tp_eval(r, e->a, true);
        if (p.tag != 4) tp_err(&r->at, r->file, e->line, "`asset` ga fayl manzili (satr) beriladi, %s emas", tp_types[p.tag]);
        const char* why = "statik papka yo'q: avval `app.static` ni chaqiring";
        RvStr* (*find)(RvStr*, const char**) = __atomic_load_n(&tp_asset, __ATOMIC_RELAXED);
        RvStr* url = find ? find(p.u.v4.f0, &why) : NULL;
        if (!url) tp_err(&r->at, r->file, e->line, "`asset(\"%.60s\")`: %s", p.u.v4.f0->data, why);
        return mk_@J_4(url);
    }
    case TP_NOT: return mk_@J_1(!tp_truth(tp_eval(r, e->a, false)));
    case TP_AND:
    case TP_OR: {
        @J a = tp_eval(r, e->a, false);
        return tp_truth(a) == (e->op == TP_OR) ? a : tp_eval(r, e->b, strict);
    }
    case TP_EQ:
    case TP_NE: {
        @J a = tp_eval(r, e->a, false);
        return mk_@J_1(tp_equal(a, tp_eval(r, e->b, false)) == (e->op == TP_EQ));
    }
    }
    @J a = tp_eval(r, e->a, true), b = tp_eval(r, e->b, true);
    bool lt, gt;
    if (tp_is_num(a) && tp_is_num(b)) {
        lt = tp_num(a) < tp_num(b);
        gt = tp_num(a) > tp_num(b);
        // NaN hech narsadan kichik ham, katta ham, unga teng ham emas.
        if (!lt && !gt && tp_num(a) != tp_num(b)) return mk_@J_1(false);
    } else if (a.tag == 4 && b.tag == 4) {
        lt = lt_str(a.u.v4.f0, b.u.v4.f0);
        gt = lt_str(b.u.v4.f0, a.u.v4.f0);
    } else tp_err(&r->at, r->file, e->line, "kichik-kattalikka faqat ikki son yoki ikki satr solishtiriladi, bu yerda %s va %s", tp_types[a.tag], tp_types[b.tag]);
    return mk_@J_1(e->op == TP_LT ? lt : e->op == TP_GT ? gt : e->op == TP_LE ? !gt : !lt);
}

// ---- Chiqarish ----

static void tp_put_text(RvStr** o, const char* s, int64_t n) {
    int64_t from = 0;
    for (int64_t i = 0; i < n; i++) {
        const char* t;
        switch (s[i]) {
        case '&': t = "&amp;"; break;
        case '<': t = "&lt;"; break;
        case '>': t = "&gt;"; break;
        case '"': t = "&quot;"; break;
        case '\'': t = "&#39;"; break;
        default: continue;
        }
        rv_put(o, s + from, i - from);
        rv_puts(o, t);
        from = i + 1;
    }
    rv_put(o, s + from, n - from);
}

// `keep`: harf, raqam va `-._~` dan tashqari o'z holicha qoladiganlar.
static void tp_put_url(RvStr** o, const char* s, int64_t n, const char* keep) {
    for (int64_t i = 0; i < n; i++) {
        char c = s[i];
        if (c == '&' && *keep == '&') rv_puts(o, "&amp;");
        else if (tp_letter(c) || tp_digit(c) || c == '-' || c == '.' || c == '~' || (c && strchr(keep, c))) rv_putc(o, c);
        else {
            static const char hex[] = "0123456789ABCDEF";
            char t[3] = {'%', hex[(uint8_t)c >> 4], hex[c & 15]};
            rv_put(o, t, 3);
        }
    }
}
// Sxema yo'q yoki xavfsiz. Brauzer sxema ichidagi tab va qator oxirini tashlab yuboradi.
static bool tp_url_ok(const char* s, int64_t n) {
    char b[8] = "";
    for (int64_t i = 0; i < n; i++) {
        char c = s[i];
        if (c == '/' || c == '?' || c == '#') return true;
        if (c == ':') {
            static const char* const ok[] = {"http", "https", "mailto", "tel", NULL};
            return tp_in(b, ok);
        }
        if (c != '\t' && c != '\n' && c != '\r') tp_grow(b, sizeof b, c >= 'A' && c <= 'Z' ? c | 32 : c ? c : '?');
    }
    return true;
}

// Atributda hozircha faqat `/` yozilgan: yana bitta `/` havolani boshqa saytga buradi.
static bool tp_at_root(const RvStr* o) {
    int64_t i = o->len - 1;
    if (i < 1 || o->data[i] != '/') return false;
    while (--i > 0 && (uint8_t)o->data[i] <= ' ') {}
    return o->data[i] == '"' || o->data[i] == '\'';
}

static void tp_put_value(RvStr** o, int esc, const char* s, int64_t n) {
    switch (esc) {
    case TP_E_TEXT:
        tp_put_text(o, s, n);
        break;
    case TP_E_RAW:
        rv_put(o, s, n);
        break;
    case TP_E_COMMENT: {
        // Oxirgi `-` yoki `!` keyingi `>` bilan izohni yopib qo'yishi mumkin.
        bool tail = n && (s[n - 1] == '-' || s[n - 1] == '!');
        tp_put_text(o, s, n - tail);
        if (tail) rv_puts(o, s[n - 1] == '-' ? "&#45;" : "&#33;");
        break;
    }
    case TP_E_URL:
    case TP_E_SRCSET:
        while (n && (uint8_t)*s <= ' ') s++, n--;
        while (n && (uint8_t)s[n - 1] <= ' ') n--;
        if (tp_url_ok(s, n)) tp_put_url(o, s, n, esc == TP_E_URL ? "&/?=#%:@!$()*+;[]," : "&/?=#%:@!$()*+;[]"); // `srcset` da vergul ajratuvchi
        else rv_putc(o, '#');
        break;
    case TP_E_PATH:
        // `/` dan keyingi `/evil.uz` begona sayt havolasi bo'lib qolmasin.
        if (n && *s == '/' && tp_at_root(*o)) {
            rv_puts(o, "%2F");
            s++, n--;
        }
        tp_put_url(o, s, n, "/");
        break;
    case TP_E_QUERY:
        tp_put_url(o, s, n, "");
        break;
    case TP_E_STYLE:
        for (int64_t i = 0; i < n; i++)
            if (!tp_letter(s[i]) && !tp_digit(s[i]) && !(s[i] && strchr(" #%.,-", s[i]))) return;
        rv_put(o, s, n);
        break;
    case TP_E_JSON: {
        int64_t from = 0;
        for (int64_t i = 0; i < n; i++) {
            char t[8];
            int k = 1;
            if (s[i] == '<' || s[i] == '>' || s[i] == '&') snprintf(t, sizeof t, "\\u%04x", s[i]);
            else if (n - i >= 3 && memcmp(s + i, "\xE2\x80", 2) == 0 && (s[i + 2] & 0xFE) == 0xA8) {
                snprintf(t, sizeof t, "\\u202%d", s[i + 2] & 1 ? 9 : 8);
                k = 3;
            } else continue;
            rv_put(o, s + from, i - from);
            rv_put(o, t, 6);
            i += k - 1;
            from = i + 1;
        }
        rv_put(o, s + from, n - from);
    }
    }
}

static void tp_print(TpRun* r, @J v, int esc) {
    if (v.tag == 0 && esc != TP_E_JSON) return;
    if (v.tag == 4 && esc != TP_E_JSON) {
        tp_put_value(&r->out, esc, v.u.v4.f0->data, v.u.v4.f0->len);
        return;
    }
    // Vaqtinchalik satr `r` da turadi: xatoda ham ozod bo'ladi.
    if (!r->tmp) r->tmp = rv_str_new(64);
    r->tmp->len = 0;
    if (v.tag == 3 && esc != TP_E_JSON) show_float(&r->tmp, v.u.v3.f0, false);
    else json_write(&r->tmp, v);
    tp_put_value(&r->out, esc, r->tmp->data, r->tmp->len);
}

static void tp_render(TpRun* r, TpNode* d) {
    for (; d; d = d->next) {
        r->file = d->file;
        if (d->type == TP_TEXT) {
            // `/{{ bo'sh }}/x` dan `//x` emas, `/./x` chiqadi: brauzer uni `/x` deb o'qiydi.
            if (d->esc && tp_at_root(r->out)) rv_putc(&r->out, '.');
            rv_put(&r->out, d->s, (int64_t)d->n);
        }
        else if (d->type == TP_OUT) tp_print(r, tp_eval(r, d->e, true), d->esc);
        else if (d->type == TP_IF) {
            for (TpNode* b = d->body; b; b = b->next)
                if (!b->e || tp_truth(tp_eval(r, b->e, false))) {
                    tp_render(r, b->body);
                    break;
                }
        } else {
            @J v = tp_eval(r, d->e, true);
            if (v.tag != 5 && v.tag != 6) tp_err(&r->at, d->file, d->line, "`for` faqat ro'yxat yoki obyekt bo'ylab yuradi, bu yerda %s", tp_types[v.tag]);
            @J *a = &r->slot[d->slot], *b = a + 1;
            r->name[d->slot] = d->k;
            if (d->v) r->name[d->slot + 1] = d->v;
            if (v.tag == 5) {
                @JL* x = v.u.v5.f0;
                for (int64_t i = 0; i < x->len; i++) {
                    if (d->v) *a = mk_@J_2(i);
                    *(d->v ? b : a) = x->data[i];
                    tp_render(r, d->body);
                }
            } else {
                @JM* m = v.u.v6.f0;
                for (int64_t i = 0; i < m->used; i++) {
                    if (!m->ents[i].h) continue;
                    *a = mk_@J_4(m->ents[i].k);
                    if (d->v) *b = m->ents[i].v;
                    tp_render(r, d->body);
                }
            }
        }
    }
}

static __attribute__((noinline)) bool tp_run(TpRun* r, TpNode* page) {
    if (_setjmp(r->at)) return false;
    tp_render(r, page);
    return true;
}

static RvStr* tp_render_in(TpSet* t, RvStr* name, @J data) {
    TpFile* f = t && strlen(name->data) == (size_t)name->len ? tp_page(t, name->data) : NULL;
    if (!f) {
        char names[120] = "", why[200];
        for (size_t i = 0; t && i < t->n; i++) tp_list_add(names, sizeof names, t->files[i].name);
        snprintf(why, sizeof why, "bunday sahifa yo'q, bor: %s", names[0] ? names : "hech qaysi");
        rv_fail(name->data, t ? why : "andozalar yuklanmagan: avval `web.templates(\"views\")` ni chaqiring");
        return RV_EMPTY;
    }
    if (data.tag != 6 && data.tag != 0) {
        rv_fail(f->path, "sahifa ma'lumoti obyekt bo'lishi kerak: `{\"nom\": qiymat}`");
        return RV_EMPTY;
    }
    TpRun r;
    r.data = data;
    r.tmp = NULL;
    r.out = rv_str_new((int64_t)f->hint + 1024);
    bool ok = tp_run(&r, f->page);
    if (r.tmp) release_str(r.tmp);
    if (ok) return r.out;
    release_str(r.out);
    return RV_EMPTY;
}

static RvStr* web_tpl_render(RvStr* name, @J data) {
    if (!__atomic_load_n(&tp_watch, __ATOMIC_RELAXED)) return tp_render_in(__atomic_load_n(&tp_set, __ATOMIC_ACQUIRE), name, data);
    rv_guard.hold++;
    pthread_rwlock_wrlock(&tp_lock);
    TpSet *old = tp_set, *t = tp_load(old->dir);
    if (t) {
        t->old = old->old;
        __atomic_store_n(&tp_set, t, __ATOMIC_RELEASE);
        tp_free(old);
    }
    pthread_rwlock_unlock(&tp_lock);
    RvStr* s = RV_EMPTY;
    if (t) {
        pthread_rwlock_rdlock(&tp_lock);
        s = tp_render_in(tp_set, name, data);
        pthread_rwlock_unlock(&tp_lock);
    }
    rv_guard.hold--;
    return s;
}
