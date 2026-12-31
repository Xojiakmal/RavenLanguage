#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
static int64_t fib(int64_t n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
int main(int c, char** v) { printf("%ld\n", fib(atol(v[1]))); }
