// ---- os ----
#include <time.h>

// Ichida nol bayt bor nom hech qachon topilmaydi: `getenv` uni kesib, boshqa nomni ko'rar edi.
static const char* os_get(RvStr* name) { return strlen(name->data) == (size_t)name->len ? getenv(name->data) : NULL; }
static bool os_has_env(RvStr* name) { return os_get(name) != NULL; }
static RvStr* os_env(RvStr* name) {
    const char* v = os_get(name);
    return v ? rv_from_bytes(v, (int64_t)strlen(v)) : retain_str(RV_EMPTY);
}
static double os_now(clockid_t c) {
    struct timespec t;
    clock_gettime(c, &t);
    return (double)t.tv_sec + (double)t.tv_nsec * 1e-9;
}
static double os_time(void) { return os_now(CLOCK_REALTIME); }
static double os_clock(void) { return os_now(CLOCK_MONOTONIC); }
static void os_sleep(double s) {
    rv_flush();
    if (!(s > 0)) return;
    if (s > 1e9) s = 1e9;
    struct timespec t = {(time_t)s, (long)((s - (double)(time_t)s) * 1e9)};
    while (nanosleep(&t, &t) != 0 && errno == EINTR) {}
}
static void os_exit(int64_t code) { rv_exit((int)(code & 255)); }
