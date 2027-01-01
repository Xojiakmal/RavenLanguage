// ---- crypto ----
#include <sys/mman.h>
#include <sys/random.h>

static inline uint32_t cr_rol(uint32_t x, int n) { return x << n | x >> (32 - n); }
static inline uint32_t cr_be32(const uint8_t* p) {
    return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
}
static inline void cr_put_be32(uint8_t* p, uint32_t x) {
    p[0] = (uint8_t)(x >> 24), p[1] = (uint8_t)(x >> 16), p[2] = (uint8_t)(x >> 8), p[3] = (uint8_t)x;
}
static inline uint32_t cr_le32(uint32_t x) {
#if __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
    x = __builtin_bswap32(x);
#endif
    return x;
}

// ---- SHA-1 (RFC 3174): WebSocket va bir martalik kodlar (TOTP) uchun, imzoga yaramaydi ----

static void cr_sha1_block(uint32_t h[5], const uint8_t* p) {
    uint32_t w[80], a = h[0], b = h[1], c = h[2], d = h[3], e = h[4];
    for (int i = 0; i < 16; i++) w[i] = cr_be32(p + 4 * i);
    for (int i = 16; i < 80; i++) w[i] = cr_rol(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
    for (int i = 0; i < 80; i++) {
        uint32_t f = i < 20   ? ((b & c) | (~b & d)) + 0x5A827999
                     : i < 40 ? (b ^ c ^ d) + 0x6ED9EBA1
                     : i < 60 ? ((b & c) | (b & d) | (c & d)) + 0x8F1BBCDC
                              : (b ^ c ^ d) + 0xCA62C1D6;
        uint32_t t = cr_rol(a, 5) + f + e + w[i];
        e = d, d = c, c = cr_rol(b, 30), b = a, a = t;
    }
    h[0] += a, h[1] += b, h[2] += c, h[3] += d, h[4] += e;
}

// Oxirgi to'liqsiz qism: 0x80, nollar va bitlardagi uzunlik. Necha blok bo'lganini qaytaradi.
static int cr_pad(uint8_t b[128], const uint8_t* rest, size_t k, uint64_t total) {
    int blocks = k < 56 ? 1 : 2;
    memset(b, 0, 128);
    if (k) memcpy(b, rest, k);
    b[k] = 0x80;
    cr_put_be32(b + 64 * blocks - 8, (uint32_t)(total >> 29));
    cr_put_be32(b + 64 * blocks - 4, (uint32_t)(total << 3));
    return blocks;
}

static void cr_sha1(const void* data, size_t n, uint8_t out[20]) {
    uint32_t h[5] = {0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0};
    const uint8_t* p = data;
    uint8_t b[128];
    size_t left = n;
    for (; left >= 64; left -= 64, p += 64) cr_sha1_block(h, p);
    int blocks = cr_pad(b, p, left, n);
    for (int i = 0; i < blocks; i++) cr_sha1_block(h, b + 64 * i);
    for (int i = 0; i < 5; i++) cr_put_be32(out + 4 * i, h[i]);
}

// ---- SHA-256 (RFC 6234) ----

typedef struct {
    uint32_t h[8];
    uint64_t n;
    uint8_t buf[64];
} CrSha;

static const uint32_t cr_k[64] = {
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
};

static void cr_sha_block(uint32_t h[8], const uint8_t* p) {
    uint32_t w[16], s[8];
    memcpy(s, h, sizeof s);
    for (int i = 0; i < 64; i++) {
        uint32_t x;
        if (i < 16) {
            x = w[i] = cr_be32(p + 4 * i);
        } else {
            uint32_t u = w[(i + 1) & 15], v = w[(i + 14) & 15];
            x = w[i & 15] += (cr_rol(u, 25) ^ cr_rol(u, 14) ^ u >> 3) + w[(i + 9) & 15] +
                             (cr_rol(v, 15) ^ cr_rol(v, 13) ^ v >> 10);
        }
        uint32_t a = s[0], b = s[1], c = s[2], e = s[4];
        x += s[7] + (cr_rol(e, 26) ^ cr_rol(e, 21) ^ cr_rol(e, 7)) + (s[6] ^ (e & (s[5] ^ s[6]))) + cr_k[i];
        s[7] = s[6], s[6] = s[5], s[5] = e, s[4] = s[3] + x, s[3] = c, s[2] = b, s[1] = a;
        s[0] = x + (cr_rol(a, 30) ^ cr_rol(a, 19) ^ cr_rol(a, 10)) + ((a & b) | (c & (a | b)));
    }
    for (int i = 0; i < 8; i++) h[i] += s[i];
    explicit_bzero(w, sizeof w);
}

static void cr_sha_init(CrSha* c) {
    *c = (CrSha){{0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19}};
}

static void cr_sha_add(CrSha* c, const void* data, size_t n) {
    const uint8_t* p = data;
    size_t k = c->n % 64;
    c->n += n;
    if (k) {
        size_t m = n < 64 - k ? n : 64 - k;
        memcpy(c->buf + k, p, m);
        if (k + m < 64) return;
        cr_sha_block(c->h, c->buf);
        p += m, n -= m;
    }
    for (; n >= 64; n -= 64, p += 64) cr_sha_block(c->h, p);
    if (n) memcpy(c->buf, p, n);
}

static void cr_sha_end(CrSha* c, uint8_t out[32]) {
    uint8_t b[128];
    int blocks = cr_pad(b, c->buf, c->n % 64, c->n);
    for (int i = 0; i < blocks; i++) cr_sha_block(c->h, b + 64 * i);
    for (int i = 0; i < 8; i++) cr_put_be32(out + 4 * i, c->h[i]);
    explicit_bzero(b, sizeof b);
    explicit_bzero(c, sizeof *c);
}

static void cr_sha256(const void* p, size_t n, uint8_t out[32]) {
    CrSha c;
    cr_sha_init(&c);
    cr_sha_add(&c, p, n);
    cr_sha_end(&c, out);
}

// ---- HMAC (RFC 2104) va PBKDF2 (RFC 8018) ----

typedef struct {
    CrSha in, out;
} CrMac;

static void cr_mac_init(CrMac* m, const void* key, size_t n) {
    uint8_t k[64] = {0};
    if (n > 64) cr_sha256(key, n, k);
    else memcpy(k, key, n);
    for (int i = 0; i < 64; i++) k[i] ^= 0x36;
    cr_sha_init(&m->in);
    cr_sha_add(&m->in, k, 64);
    for (int i = 0; i < 64; i++) k[i] ^= 0x36 ^ 0x5c;
    cr_sha_init(&m->out);
    cr_sha_add(&m->out, k, 64);
    explicit_bzero(k, sizeof k);
}

static void cr_mac_end(CrMac* m, uint8_t out[32]) {
    cr_sha_end(&m->in, out);
    cr_sha_add(&m->out, out, 32);
    cr_sha_end(&m->out, out);
}

static void cr_pbkdf2(const void* pw, size_t pn, const uint8_t* salt, size_t sn, int rounds, uint8_t* out, size_t n) {
    CrMac key, m;
    uint8_t u[32], t[32], be[4];
    cr_mac_init(&key, pw, pn);
    for (uint32_t i = 1; n; i++) {
        m = key;
        cr_sha_add(&m.in, salt, sn);
        cr_put_be32(be, i);
        cr_sha_add(&m.in, be, 4);
        cr_mac_end(&m, u);
        memcpy(t, u, 32);
        for (int r = 1; r < rounds; r++) {
            m = key;
            cr_sha_add(&m.in, u, 32);
            cr_mac_end(&m, u);
            for (int j = 0; j < 32; j++) t[j] ^= u[j];
        }
        size_t k = n < 32 ? n : 32;
        memcpy(out, t, k);
        out += k, n -= k;
    }
    explicit_bzero(&key, sizeof key);
    explicit_bzero(u, sizeof u);
    explicit_bzero(t, sizeof t);
}

// ---- scrypt (RFC 7914) ----

static inline void cr_salsa(uint32_t x[16]) {
    uint32_t s[16];
    memcpy(s, x, sizeof s);
#define CR_Q(a, b, c, d)                                            \
    s[b] ^= cr_rol(s[a] + s[d], 7), s[c] ^= cr_rol(s[b] + s[a], 9), \
        s[d] ^= cr_rol(s[c] + s[b], 13), s[a] ^= cr_rol(s[d] + s[c], 18)
    for (int i = 0; i < 4; i++) {
        CR_Q(0, 4, 8, 12), CR_Q(5, 9, 13, 1), CR_Q(10, 14, 2, 6), CR_Q(15, 3, 7, 11);
        CR_Q(0, 1, 2, 3), CR_Q(5, 6, 7, 4), CR_Q(10, 11, 8, 9), CR_Q(15, 12, 13, 14);
    }
#undef CR_Q
    for (int i = 0; i < 16; i++) x[i] += s[i];
}

static void cr_mix(const uint32_t* in, uint32_t* out, size_t r) {
    uint32_t x[16];
    memcpy(x, in + (2 * r - 1) * 16, 64);
    for (size_t i = 0; i < 2 * r; i++) {
        for (int j = 0; j < 16; j++) x[j] ^= in[i * 16 + j];
        cr_salsa(x);
        memcpy(out + (i / 2 + (i & 1) * r) * 16, x, 64);
    }
}

// `v`: N + 2 blok, har biri 32 * r so'z.
static void cr_romix(uint8_t* b, size_t r, size_t N, uint32_t* v) {
    size_t w = 32 * r;
    uint32_t *x = v + N * w, *y = x + w;
    memcpy(v, b, 4 * w);
    for (size_t i = 0; i < w; i++) v[i] = cr_le32(v[i]);
    for (size_t i = 0; i < N; i++) cr_mix(v + i * w, v + (i + 1) * w, r);
    for (size_t i = 0; i < N; i++) {
        const uint32_t* q = v + (x[w - 16] & (N - 1)) * w;
        for (size_t j = 0; j < w; j++) x[j] ^= q[j];
        cr_mix(x, y, r);
        uint32_t* t = x;
        x = y, y = t;
    }
    for (size_t i = 0; i < w; i++) x[i] = cr_le32(x[i]);
    memcpy(b, x, 4 * w);
}

static pthread_mutex_t cr_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cr_cv = PTHREAD_COND_INITIALIZER;
static int cr_busy;

typedef struct {
    int ln, r, p;
    size_t salt_n, hash_n;
    uint8_t salt[64], hash[64];
} CrPhc;

// `h` dagi parametr va tuz bilan. Har xesh o'nlab MB oladi, shuning uchun yadrolar sonidan ortig'i navbat kutadi.
static void cr_scrypt(const void* pw, size_t pn, const CrPhc* h, uint8_t* out) {
    size_t r = (size_t)h->r, N = (size_t)1 << h->ln, bn = 128 * r * (size_t)h->p, size = 128 * r * (N + 2) + bn;
    long cpus = sysconf(_SC_NPROCESSORS_ONLN);
    pthread_mutex_lock(&cr_mu);
    while (cr_busy >= (cpus > 0 ? cpus : 1)) pthread_cond_wait(&cr_cv, &cr_mu);
    cr_busy++;
    pthread_mutex_unlock(&cr_mu);
    // `malloc` emas: u bunday bo'lakni har oqimning o'z arenasida ushlab qolishi mumkin.
    uint8_t* m = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (m != MAP_FAILED) {
        uint8_t* b = m + size - bn;
        cr_pbkdf2(pw, pn, h->salt, h->salt_n, 1, b, bn);
        for (int i = 0; i < h->p; i++) cr_romix(b + 128 * r * (size_t)i, r, N, (uint32_t*)m);
        cr_pbkdf2(pw, pn, b, bn, 1, out, h->hash_n);
        explicit_bzero(m, size);
        munmap(m, size);
    }
    pthread_mutex_lock(&cr_mu);
    cr_busy--;
    pthread_cond_signal(&cr_cv);
    pthread_mutex_unlock(&cr_mu);
    if (m == MAP_FAILED) rv_oom();
}

// ---- HMAC-SHA-1 (RFC 2202): bir martalik kodlar shuni talab qiladi ----

static void cr_mac_sha1(const void* key, size_t kn, const void* data, size_t n, uint8_t out[20]) {
    uint8_t k[64 + 20] = {0};
    uint8_t* b = rv_alloc(64 + n);
    if (kn > 64) cr_sha1(key, kn, k);
    else if (kn) memcpy(k, key, kn);
    for (int i = 0; i < 64; i++) b[i] = k[i] ^ 0x36;
    if (n) memcpy(b + 64, data, n);
    cr_sha1(b, 64 + n, out);
    explicit_bzero(b, 64 + n);
    free(b);
    for (int i = 0; i < 64; i++) k[i] ^= 0x5c;
    memcpy(k + 64, out, 20);
    cr_sha1(k, sizeof k, out);
    explicit_bzero(k, sizeof k);
}

// ---- ChaCha20-Poly1305 (RFC 8439) ----

static inline uint32_t cr_get_le32(const uint8_t* p) {
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}
static inline void cr_put_le32(uint8_t* p, uint32_t x) {
    p[0] = (uint8_t)x, p[1] = (uint8_t)(x >> 8), p[2] = (uint8_t)(x >> 16), p[3] = (uint8_t)(x >> 24);
}

static void cr_chacha_block(const uint32_t in[16], uint8_t out[64]) {
    uint32_t s[16];
    memcpy(s, in, sizeof s);
#define CR_Q(a, b, c, d)                                                        \
    s[a] += s[b], s[d] = cr_rol(s[d] ^ s[a], 16), s[c] += s[d], s[b] = cr_rol(s[b] ^ s[c], 12), \
        s[a] += s[b], s[d] = cr_rol(s[d] ^ s[a], 8), s[c] += s[d], s[b] = cr_rol(s[b] ^ s[c], 7)
    for (int i = 0; i < 10; i++) {
        CR_Q(0, 4, 8, 12), CR_Q(1, 5, 9, 13), CR_Q(2, 6, 10, 14), CR_Q(3, 7, 11, 15);
        CR_Q(0, 5, 10, 15), CR_Q(1, 6, 11, 12), CR_Q(2, 7, 8, 13), CR_Q(3, 4, 9, 14);
    }
#undef CR_Q
    for (int i = 0; i < 16; i++) cr_put_le32(out + 4 * i, s[i] + in[i]);
    explicit_bzero(s, sizeof s);
}
static void cr_chacha_init(uint32_t s[16], const uint8_t key[32], const uint8_t nonce[12]) {
    s[0] = 0x61707865, s[1] = 0x3320646e, s[2] = 0x79622d32, s[3] = 0x6b206574;
    for (int i = 0; i < 8; i++) s[4 + i] = cr_get_le32(key + 4 * i);
    s[12] = 0;
    for (int i = 0; i < 3; i++) s[13 + i] = cr_get_le32(nonce + 4 * i);
}

typedef struct {
    uint32_t r[5], h[5], pad[4];
} CrPoly;

static void cr_poly_init(CrPoly* p, const uint8_t key[32]) {
    *p = (CrPoly){{cr_get_le32(key) & 0x3ffffff, (cr_get_le32(key + 3) >> 2) & 0x3ffff03, (cr_get_le32(key + 6) >> 4) & 0x3ffc0ff,
                   (cr_get_le32(key + 9) >> 6) & 0x3f03fff, (cr_get_le32(key + 12) >> 8) & 0x00fffff}};
    for (int i = 0; i < 4; i++) p->pad[i] = cr_get_le32(key + 16 + 4 * i);
}
// 16 baytlik to'liq blok: AEAD'da hamma qism nol bilan to'ldiriladi.
static void cr_poly_block(CrPoly* p, const uint8_t m[16]) {
    const uint32_t *r = p->r, M = 0x3ffffff;
    uint32_t* h = p->h;
    uint64_t d[5];
    h[0] += cr_get_le32(m) & M;
    h[1] += (cr_get_le32(m + 3) >> 2) & M;
    h[2] += (cr_get_le32(m + 6) >> 4) & M;
    h[3] += (cr_get_le32(m + 9) >> 6) & M;
    h[4] += cr_get_le32(m + 12) >> 8 | 1 << 24;
    for (int i = 0; i < 5; i++) {
        d[i] = 0;
        for (int j = 0; j < 5; j++) d[i] += (uint64_t)h[j] * (j <= i ? r[i - j] : 5 * r[5 + i - j]);
    }
    uint64_t c = 0;
    for (int i = 0; i < 5; i++) {
        d[i] += c;
        h[i] = (uint32_t)d[i] & M;
        c = d[i] >> 26;
    }
    c = h[0] + c * 5;
    h[0] = (uint32_t)c & M;
    h[1] += (uint32_t)(c >> 26);
}
static void cr_poly_add(CrPoly* p, const uint8_t* m, size_t n) {
    for (; n >= 16; n -= 16, m += 16) cr_poly_block(p, m);
    if (!n) return;
    uint8_t b[16] = {0};
    memcpy(b, m, n);
    cr_poly_block(p, b);
}
static void cr_poly_end(CrPoly* p, uint8_t tag[16]) {
    const uint32_t M = 0x3ffffff;
    uint32_t *h = p->h, c = 0, g[5];
    for (int k = 0; k < 2; k++) {
        for (int i = 0; i < 5; i++) h[i] += c, c = h[i] >> 26, h[i] &= M;
        c *= 5;
    }
    h[0] += c;
    // h >= 2^130 - 5 bo'lsa, ayiriladi. Shart emas, niqob bilan: vaqti qiymatga bog'liq emas.
    c = 5;
    for (int i = 0; i < 5; i++) g[i] = h[i] + c, c = g[i] >> 26, g[i] &= M;
    uint32_t keep = c - 1;
    for (int i = 0; i < 5; i++) h[i] = (h[i] & keep) | (g[i] & ~keep);
    uint32_t w[4] = {h[0] | h[1] << 26, h[1] >> 6 | h[2] << 20, h[2] >> 12 | h[3] << 14, h[3] >> 18 | h[4] << 8};
    uint64_t f = 0;
    for (int i = 0; i < 4; i++) {
        f += (uint64_t)w[i] + p->pad[i];
        cr_put_le32(tag + 4 * i, (uint32_t)f);
        f >>= 32;
    }
    explicit_bzero(p, sizeof *p);
}

static void cr_aead_tag(const uint32_t s[16], const uint8_t* about, size_t an, const uint8_t* p, size_t n, uint8_t tag[16]) {
    uint8_t b[64];
    CrPoly m;
    cr_chacha_block(s, b);
    cr_poly_init(&m, b);
    cr_poly_add(&m, about, an);
    cr_poly_add(&m, p, n);
    for (int i = 0; i < 8; i++) b[i] = (uint8_t)((uint64_t)an >> 8 * i), b[8 + i] = (uint8_t)((uint64_t)n >> 8 * i);
    cr_poly_add(&m, b, 16);
    cr_poly_end(&m, tag);
    explicit_bzero(b, sizeof b);
}
static void cr_chacha(uint32_t s[16], const uint8_t* in, uint8_t* out, size_t n) {
    uint8_t b[64];
    while (n) {
        size_t k = n < 64 ? n : 64;
        s[12]++;
        cr_chacha_block(s, b);
        for (size_t i = 0; i < k; i++) out[i] = in[i] ^ b[i];
        in += k, out += k, n -= k;
    }
    explicit_bzero(b, sizeof b);
}

// ---- Yordamchilar ----

static bool cr_random(void* p, size_t n) {
    uint8_t* q = p;
    while (n) {
        ssize_t k = getrandom(q, n, 0);
        if (k < 0 && errno == EINTR) continue;
        if (k <= 0) return false;
        q += k, n -= (size_t)k;
    }
    return true;
}

// Uzunlik sir emas, birinchi farq o'rni sir.
static bool cr_same(const void* a, const void* b, size_t n) {
    const volatile uint8_t *p = a, *q = b;
    uint8_t d = 0;
    for (size_t i = 0; i < n; i++) d |= p[i] ^ q[i];
    return d == 0;
}

static RvStr* cr_hex(const uint8_t h[32]) {
    char s[64];
    for (int i = 0; i < 32; i++) s[2 * i] = "0123456789abcdef"[h[i] >> 4], s[2 * i + 1] = "0123456789abcdef"[h[i] & 15];
    return rv_from_bytes(s, 64);
}

// `=` siz base64. Bo'sh, uzun yoki ortiqcha biti nol bo'lmagan yozuvga 0 qaytaradi.
static size_t cr_unb64(const char** s, uint8_t* out, size_t cap) {
    size_t n = 0;
    uint32_t x = 0;
    int bits = 0;
    const char* at;
    for (; **s && (at = strchr(rv_abc64, **s)); ++*s) {
        x = x << 6 | (uint32_t)(at - rv_abc64);
        bits += 6;
        if (bits < 8) continue;
        bits -= 8;
        if (n == cap) return 0;
        out[n++] = (uint8_t)(x >> bits);
    }
    return bits == 6 || x & ((1u << bits) - 1) ? 0 : n;
}

static bool cr_skip(const char** s, const char* t) {
    size_t n = strlen(t);
    if (strncmp(*s, t, n) != 0) return false;
    *s += n;
    return true;
}

// 1..max, boshida nolsiz. Aks holda 0.
static int cr_num(const char** s, int max) {
    int v = 0;
    if (**s == '0') return 0;
    for (; **s >= '0' && **s <= '9'; ++*s) {
        v = v * 10 + (**s - '0');
        if (v > max) return 0;
    }
    return v;
}

static bool cr_parse(RvStr* text, CrPhc* h) {
    const char* s = text->data;
    return cr_skip(&s, "$scrypt$ln=") && (h->ln = cr_num(&s, 20)) && cr_skip(&s, ",r=") && (h->r = cr_num(&s, 32)) &&
           cr_skip(&s, ",p=") && (h->p = cr_num(&s, 16)) && cr_skip(&s, "$") &&
           (h->salt_n = cr_unb64(&s, h->salt, sizeof h->salt)) && cr_skip(&s, "$") &&
           (h->hash_n = cr_unb64(&s, h->hash, sizeof h->hash)) >= 16 && s == text->data + text->len &&
           // 64 MB, va RFC sharti: N < 2^(16r).
           ((int64_t)128 * h->r << h->ln) <= (int64_t)64 << 20 && h->ln < 16 * h->r;
}

// ---- Raven chaqiradigan funksiyalar ----

#define CR_NORMAL ((CrPhc){.ln = 14, .r = 8, .p = 5, .salt_n = 16, .hash_n = 32})

// Tasodifiy son olinmasa bo'sh satr: panic Raven tomonida.
static RvStr* crypto_hash_password(RvStr* pw) {
    CrPhc h = CR_NORMAL;
    if (!cr_random(h.salt, h.salt_n)) return retain_str(RV_EMPTY);
    cr_scrypt(pw->data, (size_t)pw->len, &h, h.hash);
    char salt[24], hash[44], s[128];
    rv_b64(h.salt, 16, salt, false);
    rv_b64(h.hash, 32, hash, false);
    int n = snprintf(s, sizeof s, "$scrypt$ln=%d,r=%d,p=%d$%.22s$%.43s", h.ln, h.r, h.p, salt, hash);
    return rv_from_bytes(s, n);
}

static bool crypto_check_password(RvStr* pw, RvStr* hash) {
    CrPhc h;
    uint8_t got[64];
    bool ok = cr_parse(hash, &h);
    if (!ok) h = CR_NORMAL;
    cr_scrypt(pw->data, (size_t)pw->len, &h, got);
    bool same = cr_same(got, h.hash, h.hash_n);
    explicit_bzero(got, sizeof got);
    return ok && same;
}

static RvStr* crypto_token(void) {
    uint8_t b[32];
    char s[44];
    if (!cr_random(b, sizeof b)) return retain_str(RV_EMPTY);
    return rv_from_bytes(s, (int64_t)rv_b64(b, sizeof b, s, true));
}

static RvStr* crypto_sha256(RvStr* text) {
    uint8_t h[32];
    cr_sha256(text->data, (size_t)text->len, h);
    return cr_hex(h);
}

static RvStr* crypto_hmac(RvStr* key, RvStr* text) {
    CrMac m;
    uint8_t h[32];
    cr_mac_init(&m, key->data, (size_t)key->len);
    cr_sha_add(&m.in, text->data, (size_t)text->len);
    cr_mac_end(&m, h);
    return cr_hex(h);
}

static bool crypto_equal(RvStr* a, RvStr* b) { return a->len == b->len && cr_same(a->data, b->data, (size_t)a->len); }
static RvStr* crypto_base64(RvStr* text) { return rv_base64(text->data, (size_t)text->len); }

// ---- Baytlar bilan ishlaydiganlari: natija matn emas ----

static RvStr* crypto_random_bytes(int64_t n) {
    uint8_t* b = rv_alloc((size_t)n + 1);
    RvStr* s = cr_random(b, (size_t)n) ? rv_str_of((char*)b, n) : retain_str(RV_EMPTY);
    explicit_bzero(b, (size_t)n);
    free(b);
    return s;
}

static RvStr* crypto_sha256_raw(RvStr* data) {
    uint8_t h[32];
    cr_sha256(data->data, (size_t)data->len, h);
    return rv_str_of((char*)h, 32);
}

static RvStr* crypto_hmac_raw(RvStr* key, RvStr* data) {
    CrMac m;
    uint8_t h[32];
    cr_mac_init(&m, key->data, (size_t)key->len);
    cr_sha_add(&m.in, data->data, (size_t)data->len);
    cr_mac_end(&m, h);
    return rv_str_of((char*)h, 32);
}

static RvStr* crypto_hmac_sha1_raw(RvStr* key, RvStr* data) {
    uint8_t h[20];
    cr_mac_sha1(key->data, (size_t)key->len, data->data, (size_t)data->len, h);
    return rv_str_of((char*)h, 20);
}

// Natija: nonce (12), shifr matni, belgi (16).
static RvStr* crypto_seal_raw(RvStr* key, RvStr* data, RvStr* about) {
    size_t n = (size_t)data->len;
    uint8_t* b = rv_alloc(n + 28);
    RvStr* r = NULL;
    if (cr_random(b, 12)) {
        uint32_t s[16], first[16];
        cr_chacha_init(s, (uint8_t*)key->data, b);
        memcpy(first, s, sizeof s);
        cr_chacha(s, (uint8_t*)data->data, b + 12, n);
        cr_aead_tag(first, (uint8_t*)about->data, (size_t)about->len, b + 12, n, b + 12 + n);
        explicit_bzero(s, sizeof s);
        explicit_bzero(first, sizeof first);
        r = rv_str_of((char*)b, (int64_t)n + 28);
    }
    free(b);
    return r ? r : retain_str(RV_EMPTY);
}

static bool crypto_open_ok(RvStr* key, RvStr* box, RvStr* about) {
    if (box->len < 28) return false;
    size_t n = (size_t)box->len - 28;
    const uint8_t* b = (uint8_t*)box->data;
    uint32_t s[16];
    uint8_t tag[16];
    cr_chacha_init(s, (uint8_t*)key->data, b);
    cr_aead_tag(s, (uint8_t*)about->data, (size_t)about->len, b + 12, n, tag);
    explicit_bzero(s, sizeof s);
    return cr_same(tag, b + 12 + n, 16);
}
// Faqat `crypto_open_ok` dan keyin.
static RvStr* crypto_open_raw(RvStr* key, RvStr* box) {
    size_t n = (size_t)box->len - 28;
    uint8_t* out = rv_alloc(n + 1);
    uint32_t s[16];
    cr_chacha_init(s, (uint8_t*)key->data, (uint8_t*)box->data);
    cr_chacha(s, (uint8_t*)box->data + 12, out, n);
    explicit_bzero(s, sizeof s);
    RvStr* r = rv_str_of((char*)out, (int64_t)n);
    explicit_bzero(out, n);
    free(out);
    return r;
}
