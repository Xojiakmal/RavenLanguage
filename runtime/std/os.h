// ---- os ----
#include <fcntl.h>
#include <poll.h>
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

// Dasturni ishga tushiradi. `fds`: uning 0, 1, 2 oqimlari, -1 bo'lsa umumiy. Xatoda -1.
static pid_t os_spawn(RvStr* words, const int fds[3]) {
    char* text;
    char** argv = os_words(words, &text);
    if (!argv) return -1;
    rv_flush();
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    for (int i = 0; i < 3; i++)
        if (fds[i] >= 0) posix_spawn_file_actions_adddup2(&fa, fds[i], i);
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
    int e = posix_spawnp(&pid, argv[0], &fa, &at, argv, environ);
    posix_spawn_file_actions_destroy(&fa);
    posix_spawnattr_destroy(&at);
    free(argv);
    free(text);
    if (e == 0) return pid;
    rv_fail("", strerror(e));
    return -1;
}

// Signaldan o'lgan dastur kodi qobiqdagidek 128 + signal.
static int64_t os_wait(pid_t pid) {
    int st = 0;
    while (waitpid(pid, &st, 0) < 0)
        if (errno != EINTR) {
            rv_fail("", strerror(errno));
            return -1;
        }
    return WIFSIGNALED(st) ? 128 + WTERMSIG(st) : WEXITSTATUS(st);
}

static int64_t os_run(RvStr* words) {
    pid_t pid = os_spawn(words, (const int[3]){-1, -1, -1});
    return pid < 0 ? -1 : os_wait(pid);
}

// Oxirgi `_capture` ning chiqishi: 0 stdout, 1 stderr. `_output` bir marta beradi.
static _Thread_local struct {
    char* p;
    size_t n, cap;
} os_got[2];
static RvStr* os_output(int64_t i) {
    RvStr* s = rv_from_bytes(os_got[i].p, (int64_t)os_got[i].n);
    free(os_got[i].p);
    memset(&os_got[i], 0, sizeof os_got[i]);
    return s;
}

// Quvur uchlari 0..2 ga tushmaydi: aks holda bolada `dup2` biri ikkinchisini yopib qo'yardi.
static bool os_pipe(int p[2]) {
    int raw[2];
    if (pipe2(raw, O_CLOEXEC) != 0) return false;
    for (int i = 0; i < 2; i++) p[i] = fcntl(raw[i], F_DUPFD_CLOEXEC, 3);
    int e = errno;
    close(raw[0]);
    close(raw[1]);
    errno = e;
    return p[0] >= 0 && p[1] >= 0;
}
static void os_shut(int* fd) {
    if (*fd >= 0) close(*fd);
    *fd = -1;
}

// `feed` bo'lsa `input` dasturning kirishiga beriladi, aks holda kirish umumiy.
// Uch oqim birga kuzatiladi: birini kutib, ikkinchisi to'lib qolmaydi.
static int64_t os_capture(RvStr* words, RvStr* input, bool feed) {
    int p[3][2] = {{-1, -1}, {-1, -1}, {-1, -1}};
    bool ok = true;
    for (int i = feed ? 0 : 1; ok && i < 3; i++) ok = os_pipe(p[i]);
    if (!ok) rv_fail("", strerror(errno));
    pid_t pid = ok ? os_spawn(words, (const int[3]){p[0][0], p[1][1], p[2][1]}) : -1;
    os_shut(&p[0][0]);
    os_shut(&p[1][1]);
    os_shut(&p[2][1]);
    // Dastur kirishni o'qimay yopsa, SIGPIPE bizni o'ldirmasin.
    sigset_t pipe_set, was, pending;
    sigemptyset(&pipe_set);
    sigaddset(&pipe_set, SIGPIPE);
    sigpending(&pending);
    pthread_sigmask(SIG_BLOCK, &pipe_set, &was);
    size_t sent = 0;
    bool broke = false;
    if (p[0][1] >= 0) fcntl(p[0][1], F_SETFL, O_NONBLOCK);
    if (pid < 0 || input->len == 0) os_shut(&p[0][1]);
    while (pid > 0 && (p[1][0] >= 0 || p[2][0] >= 0 || p[0][1] >= 0)) {
        struct pollfd f[3] = {{p[0][1], POLLOUT, 0}, {p[1][0], POLLIN, 0}, {p[2][0], POLLIN, 0}};
        if (poll(f, 3, -1) < 0) continue;
        if (f[0].revents) {
            ssize_t k = write(p[0][1], input->data + sent, (size_t)input->len - sent);
            if (k > 0) sent += (size_t)k;
            else if (errno != EAGAIN && errno != EINTR) {
                broke = errno == EPIPE;
                sent = (size_t)input->len;
            }
            if (sent == (size_t)input->len) os_shut(&p[0][1]);
        }
        for (int i = 0; i < 2; i++) {
            if (!f[i + 1].revents) continue;
            if (os_got[i].cap - os_got[i].n < 4096) {
                os_got[i].cap = os_got[i].cap ? os_got[i].cap * 2 : 16384;
                os_got[i].p = rv_realloc(os_got[i].p, os_got[i].cap);
            }
            ssize_t k = read(p[i + 1][0], os_got[i].p + os_got[i].n, os_got[i].cap - os_got[i].n);
            if (k > 0) os_got[i].n += (size_t)k;
            else if (k == 0 || errno != EINTR) os_shut(&p[i + 1][0]);
        }
    }
    if (broke && !sigismember(&pending, SIGPIPE)) sigtimedwait(&pipe_set, NULL, &(struct timespec){0, 0});
    pthread_sigmask(SIG_SETMASK, &was, NULL);
    os_shut(&p[0][1]);
    os_shut(&p[1][0]);
    os_shut(&p[2][0]);
    return pid < 0 ? -1 : os_wait(pid);
}

static RvStr* os_cwd(void) {
    char* p = getcwd(NULL, 0);
    if (!p) {
        rv_fail("", strerror(errno));
        return RV_EMPTY;
    }
    RvStr* s = rv_from_bytes(p, (int64_t)strlen(p));
    free(p);
    return s;
}

static void os_write(RvStr* s) {
    rv_out_lock();
    rv_flush_out();
    rv_write_all(1, s->data, (size_t)s->len);
    rv_out_unlock();
}

// ---- `guard` ----

// Ichma-ich chegaralar: tashqarisi shu yerda saqlanib turadi.
// `plain`: ochiq tranzaksiya ichida chegara qo'yilmagan, panic tashqarisiga o'tadi.
typedef struct OsGuard {
    struct OsGuard* prev;
    bool plain;
    char saved[sizeof rv_guard];
} OsGuard;
static _Thread_local OsGuard* os_guards;

static bool os_guard_push(void) {
    OsGuard* g = rv_alloc(sizeof *g);
    g->prev = os_guards;
    g->plain = rv_ntx > 0;
    memcpy(g->saved, &rv_guard, sizeof rv_guard);
    os_guards = g;
    return g->plain;
}
static void os_unguard(void) {
    OsGuard* g = os_guards;
    os_guards = g->prev;
    memcpy(&rv_guard, g->saved, sizeof rv_guard);
    free(g);
}
// Panic ushlandi. Xabari `rv_err` da qoladi.
static bool os_guard_hit(void) {
    while (os_guards->plain) os_unguard();
    os_unguard();
    void (*cancel)(void) = __atomic_load_n(&rv_tx_cancel, __ATOMIC_ACQUIRE);
    if (rv_ntx && cancel) {
        char why[sizeof rv_err];
        memcpy(why, rv_err, sizeof why);
        cancel();
        memcpy(rv_err, why, sizeof why);
    }
    return false;
}
#define os_guard() (os_guard_push() || rv_enter() || os_guard_hit())
