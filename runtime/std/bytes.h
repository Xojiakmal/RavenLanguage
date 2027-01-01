// ---- bytes ----
#define bytes_error rv_error

// Baytlar `RvStr` ichida turadi, lekin UTF-8 emas: faqat `Bytes` ning yopiq maydonida yashaydi.
static RvStr* bytes_read(RvStr* path) {
    size_t n;
    char* b = fs_bytes(path, &n);
    if (!b) return RV_EMPTY;
    RvStr* s = rv_str_of(b, (int64_t)n);
    free(b);
    return s;
}
static RvStr* bytes_slice(RvStr* s, int64_t a, int64_t b) { return rv_str_of(s->data + a, b - a); }
static bool bytes_is_text(RvStr* s) {
    for (int64_t i = 0, k; i < s->len; i += k)
        if ((k = rv_utf8_len(s->data + i, s->len - i)) == 0) return false;
    return true;
}
static int64_t bytes_find(RvStr* s, RvStr* part, int64_t from) {
    if (part->len > s->len - from) return -1;
    if (part->len == 0) return from;
    const char* p = memmem(s->data + from, (size_t)(s->len - from), part->data, (size_t)part->len);
    return p ? p - s->data : -1;
}
static RvStr* bytes_hex(RvStr* s) {
    RvStr* r = rv_str_new(s->len * 2);
    for (int64_t i = 0; i < s->len; i++) {
        uint8_t c = (uint8_t)s->data[i];
        rv_putc(&r, "0123456789abcdef"[c >> 4]);
        rv_putc(&r, "0123456789abcdef"[c & 15]);
    }
    return r;
}
static RvStr* bytes_base64(RvStr* s) { return rv_base64(s->data, (size_t)s->len); }
static int bytes_digit(char c) {
    return c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1;
}
static RvStr* bytes_from_hex(RvStr* s) {
    RvStr* r = rv_str_new(s->len / 2);
    bool ok = s->len % 2 == 0;
    for (int64_t i = 0; ok && i < s->len; i += 2) {
        int a = bytes_digit(s->data[i]), b = bytes_digit(s->data[i + 1]);
        ok = a >= 0 && b >= 0;
        if (ok) rv_putc(&r, (char)(a << 4 | b));
    }
    if (!ok) rv_fail("", "hex matni buzuq");
    return r;
}
// Oddiy va URL alifbosi; oxiridagi `=` bo'lmasligi mumkin, yangi qatorlar tashlab ketiladi.
static RvStr* bytes_from_base64(RvStr* s) {
    RvStr* r = rv_str_new(s->len / 4 * 3 + 3);
    uint32_t acc = 0;
    int bits = 0, pad = 0;
    int64_t n = 0;
    bool ok = true;
    for (int64_t i = 0; ok && i < s->len; i++) {
        char c = s->data[i];
        if (c == '\n' || c == '\r') continue;
        if (c == '=') {
            pad++;
            continue;
        }
        const char* at = c ? strchr(rv_abc64, c == '-' ? '+' : c == '_' ? '/' : c) : NULL;
        ok = at && pad == 0;
        if (!ok) break;
        n++;
        acc = acc << 6 | (uint32_t)(at - rv_abc64);
        if ((bits += 6) >= 8) {
            bits -= 8;
            rv_putc(&r, (char)(acc >> bits));
            acc &= (1u << bits) - 1;
        }
    }
    if (!ok || n % 4 == 1 || acc != 0 || (pad && (n + pad) % 4 != 0) || pad > 2) rv_fail("", "base64 matni buzuq");
    return r;
}
// `n` ning past `size` bayti.
static RvStr* bytes_pack(int64_t n, int64_t size, bool big) {
    char b[8];
    for (int64_t i = 0; i < size; i++) b[big ? size - 1 - i : i] = (char)((uint64_t)n >> (8 * i));
    return rv_str_of(b, size);
}
static int64_t bytes_unpack(RvStr* s, int64_t at, int64_t size, bool big) {
    uint64_t v = 0;
    for (int64_t i = 0; i < size; i++) v |= (uint64_t)(uint8_t)s->data[at + (big ? size - 1 - i : i)] << (8 * i);
    return (int64_t)v;
}
