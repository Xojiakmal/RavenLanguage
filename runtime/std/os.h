// ---- os ----
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define os_error rv_error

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
// Har signal bir martalik: ikkinchisi dasturni o'ldiradi.
static volatile sig_atomic_t os_stop;
static pthread_once_t os_stop_once = PTHREAD_ONCE_INIT;
static void os_on_stop(int sig) {
    (void)sig;
    os_stop = 1;
    signal(SIGTERM, SIG_DFL);
    signal(SIGINT, SIG_DFL);
}
static void os_stop_init(void) {
    struct sigaction sa = {.sa_handler = os_on_stop, .sa_flags = SA_RESTART};
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGINT, &sa, NULL);
}
static bool os_stopping(void) {
    pthread_once(&os_stop_once, os_stop_init);
    return os_stop != 0;
}
static void os_exit(int64_t code) { rv_exit((int)(code & 255)); }

// So'zlar "uzunlik:matn" ko'rinishida ketma-ket. `argv` va `text` ni chaqirgan bo'shatadi.
static char** os_words(RvStr* words, char** text) {
    if (strlen(words->data) != (size_t)words->len) {
        rv_fail("argument", "ichida nol bayt bor");
        return NULL;
    }
    // Har so'z kamida ikki belgi ("0:").
    char** argv = rv_alloc(((size_t)words->len / 2 + 1) * sizeof(char*));
    char* to = *text = rv_alloc((size_t)words->len + 1);
    size_t argc = 0;
    for (const char* p = words->data; *p;) {
        char* end;
        size_t n = strtoull(p, &end, 10);
        argv[argc++] = memcpy(to, end + 1, n);
        to[n] = 0;
        to += n + 1;
        p = end + 1 + n;
    }
    argv[argc] = NULL;
    return argv;
}
// Shu jarayon o'rniga dastur ishga tushadi: qaytgan bo'lsa, xato.
static void os_exec(RvStr* words) {
    char* text;
    char** argv = os_words(words, &text);
    if (!argv) return;
    rv_flush();
    sigset_t none, was;
    sigemptyset(&none);
    const int usual[] = {SIGPIPE, SIGINT, SIGTERM};
    struct sigaction old[3], dfl = {.sa_handler = SIG_DFL};
    for (int i = 0; i < 3; i++) sigaction(usual[i], &dfl, &old[i]);
    pthread_sigmask(SIG_SETMASK, &none, &was);
    execvp(argv[0], argv);
    int e = errno;
    pthread_sigmask(SIG_SETMASK, &was, NULL);
    for (int i = 0; i < 3; i++) sigaction(usual[i], &old[i], NULL);
    free(argv);
    free(text);
    rv_fail("", strerror(e));
}

// Signaldan o'lgan dastur kodi qobiqdagidek 128 + signal.
static int64_t os_run(RvStr* words) {
    char* text;
    char** argv = os_words(words, &text);
    if (!argv) return -1;
    rv_flush();
    // Bu dastur e'tiborsiz qoldirgan yoki to'sgan signallar bolaga o'tmasin.
    posix_spawnattr_t at;
    sigset_t none, usual;
    sigemptyset(&none);
    sigemptyset(&usual);
    sigaddset(&usual, SIGPIPE);
    sigaddset(&usual, SIGINT);
    sigaddset(&usual, SIGTERM);
    posix_spawnattr_init(&at);
    posix_spawnattr_setsigmask(&at, &none);
    posix_spawnattr_setsigdefault(&at, &usual);
    posix_spawnattr_setflags(&at, POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF);
    extern char** environ;
    pid_t pid;
    int st = 0, e = posix_spawnp(&pid, argv[0], NULL, &at, argv, environ);
    posix_spawnattr_destroy(&at);
    free(argv);
    free(text);
    if (e == 0)
        while (waitpid(pid, &st, 0) < 0)
            if (errno != EINTR) {
                e = errno;
                break;
            }
    if (e != 0) {
        rv_fail("", strerror(e));
        return -1;
    }
    return WIFSIGNALED(st) ? 128 + WTERMSIG(st) : WEXITSTATUS(st);
}
