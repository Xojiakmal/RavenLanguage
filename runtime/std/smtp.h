// ---- smtp ---- (libcurl `http.h` da yuklanadi)
#define smtp_error rv_error

typedef struct {
    const char* p;
    size_t n;
} SmText;
static size_t sm_read(char* to, size_t a, size_t n, void* from) {
    SmText* t = from;
    n *= a;
    if (n > t->n) n = t->n;
    memcpy(to, t->p, n);
    t->p += n;
    t->n -= n;
    return n;
}
// Ortiqcha buyruq qo'shib yuborilmasin: boshqaruv belgisi, bo'sh joy va `<>` yo'q.
static bool sm_address(const char* p, size_t n) {
    for (size_t i = 0; i < n; i++)
        if ((uint8_t)p[i] <= 32 || p[i] == 127 || p[i] == '<' || p[i] == '>') return false;
    return n > 0 && n < 255;
}

static int64_t smtp_send(RvStr* url, RvStr* user, RvStr* password, RvStr* from, RvStr* to, RvStr* data, bool tls, double timeout) {
    pthread_once(&cu_once, cu_load);
    const char* bad = cu_why[0] ? cu_why
        : strncasecmp(url->data, "smtp://", 7) != 0 && strncasecmp(url->data, "smtps://", 8) != 0
        ? "manzil `smtp://` yoki `smtps://` bilan boshlanadi"
        : strlen(url->data) != (size_t)url->len || strlen(user->data) != (size_t)user->len || strlen(password->data) != (size_t)password->len
        ? "sozlamada nol bayt bor"
        : !sm_address(from->data, (size_t)from->len) ? "yuboruvchi manzili noto'g'ri"
        : !(timeout > 0)                             ? "`timeout` musbat bo'lishi kerak"
                                                     : NULL;
    void *h = NULL, *list = NULL;
    for (char *p = to->data, *end = p + to->len; !bad && p <= end;) {
        char* q = memchr(p, '\n', (size_t)(end - p));
        if (!q) q = end;
        if (!sm_address(p, (size_t)(q - p))) {
            bad = "oluvchi manzili noto'g'ri";
            break;
        }
        char one[300];
        snprintf(one, sizeof one, "<%.*s>", (int)(q - p), p);
        list = cu.slist_append(list, one);
        p = q + 1;
    }
    // Alohida tutqich: HTTP ulanishlari va sozlamalari bilan aralashmaydi.
    if (!bad && !(h = cu.easy_init())) bad = "libcurl ishga tushmadi";
    if (bad) {
        cu_why[0] ? (void)0 : cu.slist_free_all(list);
        rv_fail("smtp", bad);
        return 0;
    }
    rv_flush();
    // SMTP'da qator CRLF bilan tugaydi.
    HtBuf text = {0};
    for (char *p = data->data, *end = p + data->len; p < end;) {
        char* q = memchr(p, '\n', (size_t)(end - p));
        size_t n = (size_t)((q ? q : end) - p);
        ht_add(&text, p, n && p[n - 1] == '\r' ? n - 1 : n);
        ht_add(&text, "\r\n", 2);
        p += n + 1;
    }
    SmText left = {text.p ? text.p : "", text.len};
    char why[256] = "", sender[300];
    snprintf(sender, sizeof sender, "<%s>", from->data);
    long ms = timeout > 1e6 ? 1000000000L : (long)(timeout * 1000) + 1;
    cu.easy_setopt(h, 99, 1L);                         // NOSIGNAL
    cu.easy_setopt(h, 10010, why);                     // ERRORBUFFER
    cu.easy_setopt(h, 10002, url->data);               // URL
    cu.easy_setopt(h, 155, ms);                        // TIMEOUT_MS
    cu.easy_setopt(h, 156, ms < 15000 ? ms : 15000L);  // CONNECTTIMEOUT_MS
    // Faqat smtp va smtps: 7.85 dan eski libcurl'da bitli ko'rinishi bor.
    int e = cu.easy_setopt(h, 10318, "smtp,smtps") ? cu.easy_setopt(h, 181, 3L << 16) : 0;
    if (!e) e = cu.easy_setopt(h, 119, tls ? 3L : 0L);  // USE_SSL: hammasi yoki hech qaysi
    if (!e && user->len) e = cu.easy_setopt(h, 10173, user->data);          // USERNAME
    if (!e && user->len) e = cu.easy_setopt(h, 10174, password->data);      // PASSWORD
    if (!e) e = cu.easy_setopt(h, 10186, sender);                           // MAIL_FROM
    if (!e) e = cu.easy_setopt(h, 10187, list);                             // MAIL_RCPT
    if (!e) e = cu.easy_setopt(h, 46, 1L);                                  // UPLOAD
    if (!e) e = cu.easy_setopt(h, 20012, sm_read);                          // READFUNCTION
    if (!e) e = cu.easy_setopt(h, 10009, &left);                            // READDATA
    if (!e) e = cu.easy_setopt(h, 30115, (int64_t)text.len);                // INFILESIZE_LARGE
    if (!e) e = cu_perform(h);
    long status = 0;
    cu.easy_getinfo(h, 0x200002, &status);  // RESPONSE_CODE
    if (e) rv_fail("smtp", why[0] ? why : cu.easy_strerror(e));
    cu.easy_cleanup(h);
    cu.slist_free_all(list);
    free(text.p);
    return e ? status : 0;
}
