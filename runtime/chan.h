//# type
struct @C {
    int64_t rc, cap, head, len;
    bool closed;
    pthread_mutex_t mu;
    pthread_cond_t can_recv, can_send;
    @T buf[];
};
//# core @E.core
static @C* new_@C(int64_t cap, int line) {
    if (cap < 1) rv_panic_c("kanal hajmi kamida 1 bo'lishi kerak", line);
    @C* c = rv_alloc(rv_size(sizeof(@C), cap, sizeof(@T)));
    c->rc = 1;
    c->cap = cap;
    c->head = c->len = 0;
    c->closed = false;
    pthread_mutex_init(&c->mu, NULL);
    pthread_cond_init(&c->can_recv, NULL);
    pthread_cond_init(&c->can_send, NULL);
    return c;
}
static inline @C* retain_@C(@C* c) {
    __atomic_add_fetch(&c->rc, 1, __ATOMIC_RELAXED);
    return c;
}
static void release_@C(@C* c) {
    if (__atomic_sub_fetch(&c->rc, 1, __ATOMIC_ACQ_REL)) return;
    for (; c->len; c->len--) {
        release_@E(c->buf[c->head]);
        c->head = (c->head + 1) % c->cap;
    }
    pthread_cond_destroy(&c->can_recv);
    pthread_cond_destroy(&c->can_send);
    pthread_mutex_destroy(&c->mu);
    free(c);
}
//# dup
static inline @C* dup_@C(@C* c) { return retain_@C(c); }
//# give
static inline @C* give_@C(@C* c) { return c; }
//# eq
static inline bool eq_@C(@C* a, @C* b) { return a == b; }
//# show
static void show_@C(RvStr** b, @C* c, bool quoted) { rv_puts(b, "Channel"); }
//# send
// `v` egaligi navbatga o'tadi.
static void send_@C(@C* c, @T v, int line) {
    bool spun = false;
    pthread_mutex_lock(&c->mu);
    while (c->len == c->cap && !c->closed) {
        if (__atomic_load_n(&rv_live, __ATOMIC_RELAXED) == 1) rv_panic_in(&c->mu, "kanal to'la, oluvchi oqim yo'q: `send` abadiy kutadi", line);
        if (rv_spin(&c->len, c->cap, &spun, &c->mu)) continue;
        rv_flush();
        rv_wait(&c->can_send, &c->mu);
    }
    if (c->closed) rv_panic_in(&c->mu, "yopilgan kanalga `send`", line);
    c->buf[(c->head + c->len) % c->cap] = v;
    __atomic_store_n(&c->len, c->len + 1, __ATOMIC_RELAXED);
    pthread_mutex_unlock(&c->mu);
    pthread_cond_signal(&c->can_recv);
}
//# recv @O.core
static @O take_@C(@C* c, bool wait, int line) {
    bool spun = false;
    pthread_mutex_lock(&c->mu);
    while (wait && c->len == 0 && !c->closed) {
        if (__atomic_load_n(&rv_live, __ATOMIC_RELAXED) == 1) rv_panic_in(&c->mu, "kanal bo'sh, yuboruvchi oqim yo'q: `recv` abadiy kutadi", line);
        if (rv_spin(&c->len, 0, &spun, &c->mu)) continue;
        rv_flush();
        rv_wait(&c->can_recv, &c->mu);
    }
    @O r = mk_@O_1();
    if (c->len) {
        r = mk_@O_0(c->buf[c->head]);
        c->head = (c->head + 1) % c->cap;
        __atomic_store_n(&c->len, c->len - 1, __ATOMIC_RELAXED);
    }
    pthread_mutex_unlock(&c->mu);
    if (r.tag == 0) pthread_cond_signal(&c->can_send);
    return r;
}
static @O recv_@C(@C* c, int line) { return take_@C(c, true, line); }
//# try_recv @C.recv
static @O try_recv_@C(@C* c, int line) { return take_@C(c, false, line); }
//# close
static void close_@C(@C* c, int line) {
    pthread_mutex_lock(&c->mu);
    c->closed = true;
    pthread_cond_broadcast(&c->can_recv);
    pthread_cond_broadcast(&c->can_send);
    pthread_mutex_unlock(&c->mu);
}
