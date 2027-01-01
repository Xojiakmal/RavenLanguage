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

static bool fs_is_link(RvStr* path) {
    struct stat st;
    return strlen(path->data) == (size_t)path->len && lstat(path->data, &st) == 0 && S_ISLNK(st.st_mode);
}

static void fs_copy(RvStr* from, RvStr* to) {
    if (!fs_path_ok(from) || !fs_path_ok(to)) return;
    const char* bad = from->data;
    struct stat a, b;
    int in = open(from->data, O_RDONLY | O_CLOEXEC), out = -1, e = 0;
    if (in < 0 || fstat(in, &a) != 0) e = errno;
    else if (S_ISDIR(a.st_mode)) e = EISDIR;
    else {
        bad = to->data;
        out = open(to->data, O_WRONLY | O_CREAT | O_CLOEXEC, a.st_mode & 0777);
        // Nusxa o'zining ustiga yozilsa, fayl bo'shab qolardi.
        if (out < 0 || fstat(out, &b) != 0) e = errno;
        else if (a.st_dev == b.st_dev && a.st_ino == b.st_ino) e = EEXIST;
        else if (S_ISREG(b.st_mode) && ftruncate(out, 0) != 0) e = errno;
    }
    if (e == 0) {
        size_t cap = 1 << 17;
        char* buf = rv_alloc(cap);
        for (;;) {
            ssize_t n = read(in, buf, cap);
            if (n < 0 && errno == EINTR) continue;
            if (n < 0) bad = from->data, e = errno;
            if (n <= 0) break;
            for (ssize_t done = 0; done < n && e == 0;) {
                ssize_t k = write(out, buf + done, (size_t)(n - done));
                if (k >= 0) done += k;
                else if (errno != EINTR) e = errno;
            }
            if (e) break;
        }
        free(buf);
    }
    if (in >= 0) close(in);
    if (out >= 0 && close(out) != 0 && e == 0) e = errno;
    if (e) rv_fail(bad, strerror(e));
}

// `dir` dagi `name` ni ichi bilan o'chiradi. Havola ortidan kirmaydi: papka havolaga almashtirib qo'yilsa ham
// tashqaridagi fayllarga tegmaydi, chunki hammasi ochiq papkaga nisbatan qilinadi.
static int fs_wipe(int dir, const char* name, int depth) {
    if (unlinkat(dir, name, 0) == 0) return 0;
    if (errno != EISDIR && errno != EPERM && errno != EBUSY) return errno;
    int was = errno;
    if (depth > 900) return ELOOP;
    int fd = openat(dir, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return errno == ENOTDIR || errno == ELOOP ? was : errno;
    DIR* d = fdopendir(fd);
    if (!d) {
        int e = errno;
        close(fd);
        return e;
    }
    int e = 0;
    struct dirent* x;
    while (!e && (x = readdir(d)))
        if (strcmp(x->d_name, ".") != 0 && strcmp(x->d_name, "..") != 0) {
            e = fs_wipe(fd, x->d_name, depth + 1);
            if (e == ENOENT) e = 0;
        }
    closedir(d);
    if (!e && unlinkat(dir, name, AT_REMOVEDIR) != 0) e = errno;
    return e;
}
static void fs_remove_all(RvStr* path) {
    if (!fs_path_ok(path)) return;
    size_t n = (size_t)path->len;
    while (n > 1 && path->data[n - 1] == '/') n--;
    char* p = strndup(path->data, n);
    if (!p) rv_oom();
    const char* last = strrchr(p, '/');
    last = last ? last + 1 : p;
    // `/`, `.` va `..`: ichi o'chib, o'zi qolardi, bunday buyruq odatda xato.
    if (*last == 0 || strcmp(last, ".") == 0 || strcmp(last, "..") == 0) rv_fail(path->data, "bu papkani o'chirib bo'lmaydi");
    else {
        int e = fs_wipe(AT_FDCWD, p, 0);
        if (e && e != ENOENT) rv_fail(path->data, strerror(e));
    }
    free(p);
}

static uint32_t fs_next(const char** p) {
    int64_t k = rv_utf8_len(*p, 4);
    if (k <= 1) return (uint8_t)*(*p)++;
    uint32_t c = (uint8_t)**p & (0xFF >> (k + 1));
    for (int64_t i = 1; i < k; i++) c = c << 6 | ((uint8_t)(*p)[i] & 0x3F);
    *p += k;
    return c;
}
// `[...]` ichida `c` bormi. Yopilmagan `[` oddiy belgi.
static bool fs_class(const char** pat, uint32_t c, bool* ok) {
    const char* p = *pat;
    bool no = *p == '!' || *p == '^', hit = false;
    p += no;
    for (bool first = true; first || *p != ']'; first = false) {
        if (!*p) return false;
        uint32_t a = fs_next(&p), b = a;
        if (p[0] == '-' && p[1] && p[1] != ']') p++, b = fs_next(&p);
        hit |= a <= c && c <= b;
    }
    *pat = p + 1;
    *ok = hit != no;
    return true;
}
// Nom naqshga mosmi: `*`, `?`, `[a-z]`, `[!a]`. Orqaga faqat oxirgi `*` gacha qaytiladi.
static bool fs_match(RvStr* name, RvStr* pattern) {
    const char *s = name->data, *p = pattern->data, *star = NULL, *from = NULL;
    while (*s) {
        if (*p == '*') {
            star = ++p;
            from = s;
            continue;
        }
        bool ok = false;
        if (*p) {
            uint32_t c = fs_next(&s), w = fs_next(&p);
            if (w == '?') ok = true;
            else if (w != '[' || !fs_class(&p, c, &ok)) ok = w == c;
        }
        if (ok) continue;
        if (!star) return false;
        p = star;
        fs_next(&from);
        s = from;
    }
    while (*p == '*') p++;
    return !*p;
}
