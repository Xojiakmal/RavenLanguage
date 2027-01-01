#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#define KEY_LEFT 263
#define TITLE "o'yin"
#define SCALE 1.5f
typedef struct Color { unsigned char r, g, b, a; } Color;
typedef struct { float x, y; } Vector2;
typedef struct { Vector2 pos; Color color; int id; bool on; void* data; } Ball;
struct pair { short a; double b; };
enum mode { MODE_A = -1, MODE_B = 4 };
#define RED (Color){ 230, 41, 55, 255 }
static Color Mix(Color a, Color b) { return (Color){ (a.r + b.r) / 2, (a.g + b.g) / 2, (a.b + b.b) / 2, 255 }; }
static void MoveBall(Ball* b, Vector2 d) { b->pos.x += d.x; b->pos.y += d.y; b->id++; b->on = !b->on; }
static float SumF(const float* v, int n) { float s = 0; for (int i = 0; i < n; i++) s += v[i]; return s; }
static float SumX(const Vector2* v, int n) { float s = 0; for (int i = 0; i < n; i++) s += v[i].x; return s; }
static void Double(unsigned char* v, int n) { for (int i = 0; i < n; i++) v[i] *= 2; }
static void Flip(Vector2* v, int n) { for (int i = 0; i < n; i++) { float t = v[i].x; v[i].x = v[i].y; v[i].y = t; } }
static bool Split(int n, int* a, float* half) { *a = n / 2; *half = n / 2.0f; return n % 2 == 0; }
static struct pair MakePair(int a) { struct pair p = { a, a * 0.5 }; return p; }
static unsigned long long Huge(void) { return ~0ull; }
