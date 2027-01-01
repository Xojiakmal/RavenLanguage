// ---- random ----
// xoshiro256++ (Blackman va Vigna). Holat har oqimda alohida.
static _Thread_local uint64_t random_s[4];
static _Thread_local bool random_on;

static void random_seed(int64_t seed) {
    uint64_t x = (uint64_t)seed;
    for (int i = 0; i < 4; i++) {
        uint64_t z = x += 0x9E3779B97F4A7C15u;
        z = (z ^ z >> 30) * 0xBF58476D1CE4E5B9u;
        z = (z ^ z >> 27) * 0x94D049BB133111EBu;
        random_s[i] = z ^ z >> 31;
    }
    random_on = true;
}
static inline uint64_t random_rotl(uint64_t x, int k) { return x << k | x >> (64 - k); }
static uint64_t random_next(void) {
    if (!random_on) {
        uint64_t s;
        if (getrandom(&s, sizeof s, 0) != sizeof s) {
            struct timespec t;
            clock_gettime(CLOCK_MONOTONIC, &t);
            s = (uint64_t)t.tv_nsec ^ (uint64_t)t.tv_sec << 30 ^ (uint64_t)(uintptr_t)&s;
        }
        random_seed((int64_t)s);
    }
    uint64_t* s = random_s;
    uint64_t r = random_rotl(s[0] + s[3], 23) + s[0], t = s[1] << 17;
    s[2] ^= s[0];
    s[3] ^= s[1];
    s[1] ^= s[2];
    s[0] ^= s[3];
    s[2] ^= t;
    s[3] = random_rotl(s[3], 45);
    return r;
}
// [from, to) ichida teng ehtimol bilan (Lemire usuli). `from < to` ni Raven tomoni tekshiradi.
static int64_t random_range(int64_t from, int64_t to) {
    uint64_t n = (uint64_t)to - (uint64_t)from;
    unsigned __int128 m = (unsigned __int128)random_next() * n;
    if ((uint64_t)m < n)
        for (uint64_t low = -n % n; (uint64_t)m < low;) m = (unsigned __int128)random_next() * n;
    return (int64_t)((uint64_t)from + (uint64_t)(m >> 64));
}
static double random_float(void) { return (double)(random_next() >> 11) * 0x1p-53; }
