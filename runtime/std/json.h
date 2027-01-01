// ---- json ----
// @J: Json, @JL: List[Json], @JM: Map[str, Json].

#define JSON_DEPTH 512

static RvStr* rv_json_err(RvJsonErr* e) {
    RvStr* r = RV_EMPTY;
    if (e->path->len) {
        // Boshidagi nuqta kerak emas.
        int64_t k = e->path->data[0] == '.';
        rv_put(&r, e->path->data + k, e->path->len - k);
        rv_puts(&r, ": ");
    }
    rv_put(&r, e->msg->data, e->msg->len);
    release_str(e->path);
    release_str(e->msg);
    return r;
}
static bool rv_json_msg(RvJsonErr* e, const char* a, const char* b, const char* c) {
    RvStr* m = RV_EMPTY;
    rv_puts(&m, a);
    rv_puts(&m, b);
    rv_puts(&m, c);
    e->msg = m;
    e->path = RV_EMPTY;
    return false;
}
static bool rv_json_want(RvJsonErr* e, @J j, const char* want) {
    static const char* const names[] = {"null", "bool", "int", "float", "satr", "ro'yxat", "obyekt"};
    return rv_json_msg(e, want, " kutilgan, bu yerda ", names[j.tag]);
}
static void rv_json_missing(RvJsonErr* e) { rv_json_msg(e, "maydon yo'q", "", ""); }
static bool rv_json_variant(RvJsonErr* e, RvStr* s) { return rv_json_msg(e, "noma'lum variant `", s->data, "`"); }
// Yo'l boshiga maydon nomi yoki indeks qo'shadi.
static bool rv_json_at(RvJsonErr* e, const char* key, int64_t i) {
    RvStr* p = RV_EMPTY;
    if (key) {
        rv_putc(&p, '.');
        rv_puts(&p, key);
    } else {
        rv_putc(&p, '[');
        show_int(&p, i, false);
        rv_putc(&p, ']');
    }
    rv_put(&p, e->path->data, e->path->len);
    release_str(e->path);
    e->path = p;
    return false;
}

static inline @J* json_field(@JM* m, RvStr* key) {
    int64_t i = find_@JM(m, key, mhash_@JM(key));
    return i < 0 ? NULL : &m->ents[i].v;
}

static inline @J json_bool(bool v) { return mk_@J_1(v); }
static inline @J json_int(int64_t v) { return mk_@J_2(v); }
static inline @J json_float(double v) { return mk_@J_3(v); }
static inline @J json_str(RvStr* v) { return mk_@J_4(retain_str(v)); }

// Forma qiymatlari: hammasi matn. Yoqilganda `"25"` int, belgilanmagan katak `false` bo'ladi.
// Faqat tip mos kelmaganda tekshiriladi, oddiy JSON sekinlashmaydi.
static _Thread_local bool json_soft;
// Baza qatori: bazada yo'q tiplar boshqa ko'rinishda keladi. JSON matn, `bool` 0 yoki 1, aniq o'nlik son matn bo'ladi.
// 1: qatorning o'zi, yetishmagan ustun doim xato. 2: ustundagi JSON ichi.
static _Thread_local int json_row;

static @J json_parse(RvStr* s);
// Matndagi JSON ochilsa, `*j` o'rniga yoziladi va chaqiruvchi uni ozod qiladi.
static RV_COLD bool json_row_open(@J* j) {
    if (!json_row || j->tag != 4) return false;
    @J v = json_parse(j->u.v4.f0);
    bool ok = !rv_err[0];
    rv_err[0] = 0;
    if (ok) *j = v;
    else release_@J(v);
    return ok;
}

static RV_COLD bool json_soft_bool(@J j, bool* out) {
    if (json_row && j.tag == 2 && (j.u.v2.f0 == 0 || j.u.v2.f0 == 1)) {
        *out = j.u.v2.f0;
        return true;
    }
    if (!json_soft || j.tag != 4) return false;
    const char* s = j.u.v4.f0->data;
    *out = !strcmp(s, "on") || !strcmp(s, "true") || !strcmp(s, "1");
    return *out || !strcmp(s, "") || !strcmp(s, "off") || !strcmp(s, "false") || !strcmp(s, "0");
}
static RV_COLD bool json_soft_int(@J j, int64_t* out) {
    if ((!json_soft && !json_row) || j.tag != 4) return false;
    const char *s = j.u.v4.f0->data, *d = s + (*s == '-');
    size_t n = strspn(d, "0123456789");
    if (n == 0 || (int64_t)n + (d - s) != j.u.v4.f0->len) return false;
    errno = 0;
    *out = strtoll(s, NULL, 10);
    return errno == 0;
}
static RV_COLD bool json_soft_float(@J j, double* out) {
    if ((!json_soft && !json_row) || j.tag != 4) return false;
    const char* s = j.u.v4.f0->data;
    size_t n = strspn(s, "0123456789+-.eE");
    char* end;
    if (n == 0 || (int64_t)n != j.u.v4.f0->len) return false;
    *out = strtod(s, &end);
    return end == s + n && isfinite(*out);
}

static bool unjson_bool(@J j, bool* out, RvJsonErr* e) {
    if (j.tag != 1 && json_soft_bool(j, out)) return true;
    if (j.tag != 1) return rv_json_want(e, j, "bool");
    *out = j.u.v1.f0;
    return true;
}
static bool unjson_int(@J j, int64_t* out, RvJsonErr* e) {
    if (j.tag != 2 && json_soft_int(j, out)) return true;
    if (j.tag != 2) return rv_json_want(e, j, "int");
    *out = j.u.v2.f0;
    return true;
}
static bool unjson_float(@J j, double* out, RvJsonErr* e) {
    if (j.tag != 2 && j.tag != 3 && json_soft_float(j, out)) return true;
    if (j.tag != 2 && j.tag != 3) return rv_json_want(e, j, "float");
    *out = j.tag == 2 ? (double)j.u.v2.f0 : j.u.v3.f0;
    return true;
}
static bool unjson_str(@J j, RvStr** out, RvJsonErr* e) {
    if (j.tag != 4) return rv_json_want(e, j, "satr");
    *out = retain_str(j.u.v4.f0);
    return true;
}

// ---- Yozish ----

// Satrni qochirmasdan olish mumkin bo'lgan boshlang'ich qismi, 8 baytdan. Oxiridagi 7 baytgacha qism tekshirilmaydi.
static inline int64_t json_plain(const char* p, int64_t n) {
    const uint64_t one = 0x0101010101010101, top = 0x8080808080808080;
    int64_t i = 0;
    for (; i + 8 <= n; i += 8) {
        uint64_t w;
        memcpy(&w, p + i, 8);
        uint64_t q = w ^ one * '"', s = w ^ one * '\\';
        if (((w - one * 0x20) | (q - one) | (s - one)) & ~w & top) break;
    }
    return i;
}

static void json_write_str(RvStr** b, RvStr* s) {
    rv_putc(b, '"');
    int64_t from = 0;
    for (int64_t i = json_plain(s->data, s->len); i < s->len; i++) {
        uint8_t c = (uint8_t)s->data[i];
        if (c >= 0x20 && c != '"' && c != '\\') continue;
        rv_put(b, s->data + from, i - from);
        from = i + 1;
        char t[8] = {'\\', (char)c, 0};
        if (c == '\n') t[1] = 'n';
        else if (c == '\t') t[1] = 't';
        else if (c == '\r') t[1] = 'r';
        else if (c < 0x20) snprintf(t, sizeof t, "\\u%04x", c);
        rv_puts(b, t);
    }
    rv_put(b, s->data + from, s->len - from);
    rv_putc(b, '"');
}

static void json_write(RvStr** b, @J j) {
    switch (j.tag) {
    case 0:
        rv_puts(b, "null");
        break;
    case 1:
        rv_puts(b, j.u.v1.f0 ? "true" : "false");
        break;
    case 2:
        show_int(b, j.u.v2.f0, false);
        break;
    case 3:
        // JSON da cheksizlik va NaN yo'q.
        if (isfinite(j.u.v3.f0)) show_float(b, j.u.v3.f0, false);
        else rv_puts(b, "null");
        break;
    case 4:
        json_write_str(b, j.u.v4.f0);
        break;
    case 5:
        rv_putc(b, '[');
        for (int64_t i = 0; i < j.u.v5.f0->len; i++) {
            if (i) rv_putc(b, ',');
            json_write(b, j.u.v5.f0->data[i]);
        }
        rv_putc(b, ']');
        break;
    case 6: {
        @JM* m = j.u.v6.f0;
        bool any = false;
        rv_putc(b, '{');
        for (int64_t i = 0; i < m->used; i++) {
            if (!m->ents[i].h) continue;
            if (any) rv_putc(b, ',');
            any = true;
            json_write_str(b, m->ents[i].k);
            rv_putc(b, ':');
            json_write(b, m->ents[i].v);
        }
        rv_putc(b, '}');
    }
    }
}
static inline void jsonw_int(RvStr** b, int64_t v) { show_int(b, v, false); }
static inline void jsonw_bool(RvStr** b, bool v) { rv_puts(b, v ? "true" : "false"); }
static inline void jsonw_str(RvStr** b, RvStr* s) { json_write_str(b, s); }
static inline void jsonw_float(RvStr** b, double v) {
    if (isfinite(v)) show_float(b, v, false);
    else rv_put(b, "null", 4);
}
static RvStr* json_encode(@J j) {
    RvStr* b = rv_str_new(64);
    json_write(&b, j);
    return b;
}

// `json_encode` natijasidan `"kalit":null` larni olib tashlaydi. Matn bo'sh joysiz, shuning uchun bitta o'tish yetadi.
static RvStr* json_compact(RvStr* s) {
    const char *p = s->data, *end = p + s->len;
    // Ko'pincha `null` yo'q.
    if (!memmem(p, (size_t)s->len, ":null", 5)) return retain_str(s);
    RvStr* r = rv_str_new(s->len);
    char *o = r->data, *key = o;
    while (p < end) {
        if (*p == '"') {
            const char* from = p++;
            while (*p != '"') p += *p == '\\' ? 2 : 1;
            p++;
            key = o;
            memcpy(o, from, (size_t)(p - from));
            o += p - from;
        } else if (*p == ':' && p[1] == 'n') {
            p += 5;
            o = key;
            if (*p == ',') p++;
            else if (o[-1] == ',') o--;
        } else {
            *o++ = *p++;
        }
    }
    *o = 0;
    r->len = o - r->data;
    return r;
}

// ---- O'qish ----

static bool json_bad(JsonIn* in, const char* msg) {
    if (!in->msg) in->msg = msg;
    return false;
}
static void json_ws(JsonIn* in) {
    while (in->p < in->end && (*in->p == ' ' || *in->p == '\n' || *in->p == '\t' || *in->p == '\r')) in->p++;
}
static int json_hex4(JsonIn* in) {
    if (in->end - in->p < 4) return -1;
    int v = 0;
    for (int i = 0; i < 4; i++) {
        char c = in->p[i];
        int d = c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1;
        if (d < 0) return -1;
        v = v * 16 + d;
    }
    in->p += 4;
    return v;
}
static void json_utf8(RvStr** b, uint32_t c) {
    char t[4];
    int n = 0;
    if (c < 0x80) t[n++] = (char)c;
    else if (c < 0x800) {
        t[n++] = (char)(0xC0 | c >> 6);
        t[n++] = (char)(0x80 | (c & 63));
    } else if (c < 0x10000) {
        t[n++] = (char)(0xE0 | c >> 12);
        t[n++] = (char)(0x80 | (c >> 6 & 63));
        t[n++] = (char)(0x80 | (c & 63));
    } else {
        t[n++] = (char)(0xF0 | c >> 18);
        t[n++] = (char)(0x80 | (c >> 12 & 63));
        t[n++] = (char)(0x80 | (c >> 6 & 63));
        t[n++] = (char)(0x80 | (c & 63));
    }
    rv_put(b, t, n);
}
// Ochuvchi qo'shtirnoq o'qib bo'lingan. Xato bo'lsa NULL.
static RvStr* json_read_str(JsonIn* in) {
    RvStr* r = NULL;
    for (;;) {
        const char* from = in->p;
        in->p += json_plain(in->p, in->end - in->p);
        while (in->p < in->end && *in->p != '"' && *in->p != '\\' && (uint8_t)*in->p >= 0x20) in->p++;
        bool last = in->p < in->end && *in->p == '"';
        if (!r && last) return rv_str_of(from, in->p++ - from);
        if (!r) r = rv_str_new(in->p - from + 16);
        rv_put(&r, from, in->p - from);
        if (last) {
            in->p++;
            return r;
        }
        if (in->p == in->end) {
            json_bad(in, "satr yopilmagan");
            break;
        }
        if (*in->p != '\\') {
            json_bad(in, "satr ichida boshqaruv belgisi bor");
            break;
        }
        char c = ++in->p < in->end ? *in->p++ : 0;
        static const char names[] = "\"\\/bfnrt", codes[] = "\"\\/\b\f\n\r\t";
        const char* k = c ? strchr(names, c) : NULL;
        if (c == 'u') {
            int u = json_hex4(in);
            if (u < 0) {
                json_bad(in, "`\\u` dan keyin 4 ta 16 lik raqam kerak");
                break;
            }
            uint32_t x = (uint32_t)u;
            if (x >= 0xD800 && x < 0xE000) {
                // Juft surrogat bitta belgi, yolg'izi almashtiriladi.
                const char* back = in->p;
                int lo = -1;
                if (x < 0xDC00 && in->end - in->p >= 6 && in->p[0] == '\\' && in->p[1] == 'u') {
                    in->p += 2;
                    lo = json_hex4(in);
                }
                if (lo >= 0xDC00 && lo < 0xE000) x = 0x10000 + ((x - 0xD800) << 10) + ((uint32_t)lo - 0xDC00);
                else {
                    in->p = back;
                    x = 0xFFFD;
                }
            }
            json_utf8(&r, x);
        } else if (k) {
            rv_putc(&r, codes[k - names]);
        } else {
            json_bad(in, "noma'lum qochirish belgisi");
            break;
        }
    }
    release_str(r);
    return NULL;
}

static bool json_read_num(JsonIn* in, @J* out) {
    const char* p = in->p;
    const char* e = in->end;
    bool neg = *p == '-', whole = true, fits = true;
    if (neg) p++;
    if (p == e || *p < '0' || *p > '9') return json_bad(in, "qiymat kutilgan");
    int64_t v = 0;
    if (*p == '0') {
        p++;
        if (p < e && *p >= '0' && *p <= '9') return json_bad(in, "son nol bilan boshlanmaydi");
    }
    // Manfiy tomonda yig'iladi: eng kichik son ham sig'adi.
    for (; p < e && *p >= '0' && *p <= '9'; p++)
        if (fits && (__builtin_mul_overflow(v, 10, &v) || __builtin_sub_overflow(v, *p - '0', &v))) fits = false;
    int64_t ten = 0;
    if (p < e && *p == '.') {
        whole = false;
        const char* d = ++p;
        for (; p < e && *p >= '0' && *p <= '9'; p++)
            if (fits && (__builtin_mul_overflow(v, 10, &v) || __builtin_sub_overflow(v, *p - '0', &v))) fits = false;
        if (p == d) return json_bad(in, "nuqtadan keyin raqam kerak");
        ten = d - p;
    }
    if (p < e && (*p == 'e' || *p == 'E')) {
        whole = false;
        p++;
        bool down = p < e && *p == '-';
        if (p < e && (*p == '+' || *p == '-')) p++;
        const char* d = p;
        int64_t x = 0;
        for (; p < e && *p >= '0' && *p <= '9'; p++)
            if (x < 10000) x = x * 10 + (*p - '0');
        if (p == d) return json_bad(in, "daraja raqami kerak");
        ten += down ? -x : x;
    }
    if (whole && fits && (neg || v != INT64_MIN)) *out = mk_@J_2(neg ? v : -v);
    else if (!whole && fits && v >= -((int64_t)1 << 53) && ten >= -22 && ten <= 22) {
        // Ikkala son ham aniq, shuning uchun bitta amal `strtod` bilan bir xil yaxlitlaydi.
        double x = (double)-v;
        x = ten < 0 ? x / rv_tens[-ten] : x * rv_tens[ten];
        *out = mk_@J_3(neg ? -x : x);
    } else *out = mk_@J_3(strtod(in->p, NULL)); // Matn oxirida doim nol bayt bor.
    in->p = p;
    return true;
}

static bool json_value(JsonIn* in, @J* out);

static bool json_items(JsonIn* in, @J* out) {
    @JL* a = new_@JL(0);
    json_ws(in);
    if (in->p < in->end && *in->p == ']') in->p++;
    else
        for (;;) {
            @J v;
            if (!json_value(in, &v)) goto bad;
            push_@JL(&a, v);
            json_ws(in);
            char c = in->p < in->end ? *in->p : 0;
            if (c != ',' && c != ']') {
                json_bad(in, "`,` yoki `]` kutilgan");
                goto bad;
            }
            in->p++;
            if (c == ']') break;
        }
    *out = mk_@J_5(a);
    return true;
bad:
    release_@JL(a);
    return false;
}

static bool json_fields(JsonIn* in, @J* out) {
    @JM* m = retain_@JM(&empty_@JM);
    json_ws(in);
    if (in->p < in->end && *in->p == '}') in->p++;
    else
        for (;;) {
            json_ws(in);
            if (in->p == in->end || *in->p != '"') {
                json_bad(in, "qo'shtirnoqli kalit kutilgan");
                goto bad;
            }
            in->p++;
            RvStr* k = json_read_str(in);
            if (!k) goto bad;
            json_ws(in);
            @J v;
            bool ok = in->p < in->end && *in->p == ':';
            if (!ok) json_bad(in, "`:` kutilgan");
            else {
                in->p++;
                ok = json_value(in, &v);
            }
            if (ok) set_@JM(&m, k, v);
            release_str(k);
            if (!ok) goto bad;
            json_ws(in);
            char c = in->p < in->end ? *in->p : 0;
            if (c != ',' && c != '}') {
                json_bad(in, "`,` yoki `}` kutilgan");
                goto bad;
            }
            in->p++;
            if (c == '}') break;
        }
    *out = mk_@J_6(m);
    return true;
bad:
    release_@JM(m);
    return false;
}

static bool json_word(JsonIn* in, const char* w) {
    size_t n = strlen(w);
    if ((size_t)(in->end - in->p) < n || memcmp(in->p, w, n) != 0) return json_bad(in, "qiymat kutilgan");
    in->p += n;
    return true;
}

static bool json_value(JsonIn* in, @J* out) {
    json_ws(in);
    if (in->p == in->end) return json_bad(in, "matn kutilmaganda tugadi");
    switch (*in->p) {
    case '{':
    case '[': {
        if (in->depth == JSON_DEPTH) return json_bad(in, "juda chuqur ichma-ich");
        in->depth++;
        bool ok = *in->p++ == '{' ? json_fields(in, out) : json_items(in, out);
        in->depth--;
        return ok;
    }
    case '"': {
        in->p++;
        RvStr* s = json_read_str(in);
        if (!s) return false;
        *out = mk_@J_4(s);
        return true;
    }
    case 't':
        *out = mk_@J_1(true);
        return json_word(in, "true");
    case 'f':
        *out = mk_@J_1(false);
        return json_word(in, "false");
    case 'n':
        *out = mk_@J_0();
        return json_word(in, "null");
    default:
        return json_read_num(in, out);
    }
}

// ---- To'g'ridan-to'g'ri tipga o'qish (`read_T`) ----
// Xato matni kerak emas: `false` qaytsa, `json.decode` matnni odatiy yo'l bilan qayta o'qiydi.

typedef struct { const char* s; int64_t n; } JsonKey;

static inline JsonIn json_in(RvStr* text) { return (JsonIn){text->data, text->data, text->data + text->len, NULL, 0}; }
static bool json_end(JsonIn* in) {
    json_ws(in);
    return in->p == in->end;
}
static bool json_open(JsonIn* in, char c) {
    json_ws(in);
    if (in->p == in->end || *in->p != c || in->depth == JSON_DEPTH) return false;
    in->p++;
    in->depth++;
    return true;
}
// 0: yopildi, 1: element bor, -1: xato.
static inline int json_empty(JsonIn* in, char close) {
    json_ws(in);
    if (in->p == in->end || *in->p != close) return 1;
    in->p++;
    return 0;
}
static inline int json_next(JsonIn* in, char close) {
    json_ws(in);
    char c = in->p < in->end ? *in->p++ : 0;
    return c == ',' ? 1 : c == close ? 0 : -1;
}
static inline bool json_colon(JsonIn* in) {
    json_ws(in);
    return in->p < in->end && *in->p++ == ':';
}
static RvStr* json_map_key(JsonIn* in) {
    json_ws(in);
    if (in->p == in->end || *in->p++ != '"') return NULL;
    RvStr* k = json_read_str(in);
    if (k && !json_colon(in)) {
        release_str(k);
        return NULL;
    }
    return k;
}
// Qo'shtirnoqli nomning raqami, qidiruv `at` dan boshlanadi. -1: bunday nom yo'q, -2: nom emas yoki ichida qochirish bor.
static int json_name(JsonIn* in, const JsonKey* names, int count, int at) {
    json_ws(in);
    if (in->p == in->end || *in->p != '"') return -2;
    const char* s = ++in->p;
    while (in->p < in->end && *in->p != '"') {
        if (*in->p == '\\' || (uint8_t)*in->p < 0x20) return -2;
        in->p++;
    }
    if (in->p == in->end) return -2;
    int64_t n = in->p++ - s;
    for (int i = 0; i < count; i++, at++) {
        if (at >= count) at = 0;
        if (names[at].n == n && !memcmp(names[at].s, s, (size_t)n)) return at;
    }
    return -1;
}

static bool read_int(JsonIn* in, int64_t* out) {
    @J j;
    json_ws(in);
    if (in->p == in->end || !json_read_num(in, &j) || j.tag != 2) return false;
    *out = j.u.v2.f0;
    return true;
}
static bool read_float(JsonIn* in, double* out) {
    @J j;
    json_ws(in);
    if (in->p == in->end || !json_read_num(in, &j)) return false;
    *out = j.tag == 2 ? (double)j.u.v2.f0 : j.u.v3.f0;
    return true;
}
static bool read_bool(JsonIn* in, bool* out) {
    json_ws(in);
    *out = in->p < in->end && *in->p == 't';
    return json_word(in, *out ? "true" : "false");
}
static bool read_str(JsonIn* in, RvStr** out) {
    json_ws(in);
    if (in->p == in->end || *in->p != '"') return false;
    in->p++;
    return (*out = json_read_str(in)) != NULL;
}

static @J json_parse(RvStr* text) {
    JsonIn in = {text->data, text->data, text->data + text->len, NULL, 0};
    @J j;
    bool ok = json_value(&in, &j);
    if (ok) {
        json_ws(&in);
        if (in.p == in.end) return j;
        json_bad(&in, "qiymatdan keyin ortiqcha matn");
        release_@J(j);
    }
    int line = 1, col = 1;
    for (const char* p = in.start; p < in.p; p++) {
        if (*p == '\n') {
            line++;
            col = 1;
        } else if (((uint8_t)*p & 0xC0) != 0x80) col++;
    }
    char at[64];
    snprintf(at, sizeof at, "JSON %d:%d", line, col);
    rv_fail(at, in.msg);
    return mk_@J_0();
}
#define json_error rv_error
