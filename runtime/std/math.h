// ---- math ----
static double math_exp(double x) { return exp(x); }
static double math_log(double x) { return log(x); }
static double math_log2(double x) { return log2(x); }
static double math_log10(double x) { return log10(x); }
static double math_tan(double x) { return tan(x); }
static double math_asin(double x) { return asin(x); }
static double math_acos(double x) { return acos(x); }
static double math_atan(double x) { return atan(x); }
static double math_sinh(double x) { return sinh(x); }
static double math_cosh(double x) { return cosh(x); }
static double math_tanh(double x) { return tanh(x); }
static double math_cbrt(double x) { return cbrt(x); }
static double math_round(double x) { return round(x); }
static double math_trunc(double x) { return trunc(x); }
static double math_atan2(double x, double y) { return atan2(x, y); }
static double math_hypot(double x, double y) { return hypot(x, y); }
static RvStr* math_fixed(double x, int64_t digits) {
    char b[440];
    int n = snprintf(b, sizeof b, "%.*f", digits < 0 ? 0 : digits > 100 ? 100 : (int)digits, x);
    // `-0.00` o'rniga `0.00`.
    bool zero = b[0] == '-' && strspn(b + 1, "0.") == (size_t)n - 1;
    return rv_from_bytes(b + zero, n - zero);
}
