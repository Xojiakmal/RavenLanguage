// ---- fs ----
#include <dirent.h>
#include <fcntl.h>
#include <sys/stat.h>

#define fs_error rv_error

static bool fs_path_ok(RvStr* path) {
    if (strlen(path->data) == (size_t)path->len) return true;
    rv_fail("fayl yo'li", "ichida nol bayt bor");
    return false;
}

// Butun fayl. Xatoda NULL, sababi `rv_fail` da.
static char* fs_bytes(RvStr* path, size_t* len) {
    if (!fs_path_ok(path)) return NULL;
    int fd = open(path->data, O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        rv_fail(path->data, strerror(errno));
        return NULL;
    }
    struct stat st;
    // Hajm faqat taxmin: `/proc` da u nol bo'ladi.
    size_t cap = fstat(fd, &st) == 0 && st.st_size > 0 ? (size_t)st.st_size + 1 : 4096, n = 0;
    char* b = rv_alloc(cap);
    for (;;) {
        ssize_t k = read(fd, b + n, cap - n);
        if (k < 0 && errno == EINTR) continue;
        if (k < 0) {
            rv_fail(path->data, strerror(errno));
            free(b);
            b = NULL;
        }
        if (k <= 0) break;
        n += (size_t)k;
        if (n == cap) {
            cap *= 2;
            b = rv_realloc(b, cap);
        }
    }
    close(fd);
    *len = n;
    return b;
}
static RvStr* fs_read(RvStr* path) {
    size_t n;
    char* b = fs_bytes(path, &n);
    if (!b) return RV_EMPTY;
    RvStr* s = rv_from_bytes(b, (int64_t)n);
    free(b);
    // Har noto'g'ri bayt uch baytga almashadi.
    if (s->len == (int64_t)n) return s;
    release_str(s);
    rv_fail(path->data, "fayl UTF-8 emas");
    return RV_EMPTY;
}
static RvStr* fs_base64(RvStr* path) {
    size_t n;
    char* b = fs_bytes(path, &n);
    if (!b) return RV_EMPTY;
    RvStr* s = rv_base64(b, n);
    free(b);
    return s;
}

static void fs_write(RvStr* path, RvStr* text, bool append) {
    if (!fs_path_ok(path)) return;
    int fd = open(path->data, O_WRONLY | O_CREAT | O_CLOEXEC | (append ? O_APPEND : O_TRUNC), 0666);
    if (fd < 0) {
        rv_fail(path->data, strerror(errno));
        return;
    }
    const char* p = text->data;
    size_t n = (size_t)text->len;
    while (n) {
        ssize_t k = write(fd, p, n);
        if (k < 0 && errno == EINTR) continue;
        if (k < 0) {
            rv_fail(path->data, strerror(errno));
            break;
        }
        p += k;
        n -= (size_t)k;
    }
    if (close(fd) != 0 && n == 0) rv_fail(path->data, strerror(errno));
}

static bool fs_exists(RvStr* path) { return strlen(path->data) == (size_t)path->len && access(path->data, F_OK) == 0; }

static bool fs_is_dir(RvStr* path) {
    struct stat st;
    return strlen(path->data) == (size_t)path->len && stat(path->data, &st) == 0 && S_ISDIR(st.st_mode);
}

static void fs_remove(RvStr* path) {
    if (fs_path_ok(path) && remove(path->data) != 0) rv_fail(path->data, strerror(errno));
}

static void fs_rename(RvStr* from, RvStr* to) {
    if (fs_path_ok(from) && fs_path_ok(to) && rename(from->data, to->data) != 0) rv_fail(from->data, strerror(errno));
}

static void fs_mkdir(RvStr* path) {
    if (!fs_path_ok(path)) return;
    char* p = strdup(path->data);
    if (!p) rv_oom();
    for (char* q = p + (*p == '/'); *q; q++) {
        if (*q != '/') continue;
        *q = 0;
        mkdir(p, 0777);
        *q = '/';
    }
    // Oraliq papkalardagi xato oxirgisida baribir ko'rinadi.
    int e = mkdir(p, 0777) == 0 ? 0 : errno;
    if (e && !(e == EEXIST && fs_is_dir(path))) rv_fail(path->data, strerror(e));
    free(p);
}

// Nomlar `/` bilan ajratiladi: u fayl nomida bo'lmaydi.
static RvStr* fs_list(RvStr* path) {
    RvStr* r = RV_EMPTY;
    if (!fs_path_ok(path)) return r;
    DIR* d = opendir(path->data);
    if (!d) {
        rv_fail(path->data, strerror(errno));
        return r;
    }
    struct dirent* e;
    while ((e = readdir(d))) {
        if (strcmp(e->d_name, ".") == 0 || strcmp(e->d_name, "..") == 0) continue;
        if (r->len) rv_putc(&r, '/');
        RvStr* n = rv_from_bytes(e->d_name, (int64_t)strlen(e->d_name));
        rv_put(&r, n->data, n->len);
        release_str(n);
    }
    closedir(d);
    return r;
}
