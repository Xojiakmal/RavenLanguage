// ---- os ----
#include <time.h>

static bool os_has_env(RvStr* name) { return getenv(name->data) != NULL; }
static RvStr* os_env(RvStr* name) {
    const char* v = getenv(name->data);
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
static void os_exit(int64_t code) {
    rv_flush();
    _exit((int)(code & 255));
}
