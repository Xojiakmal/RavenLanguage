# Raven spetsifikatsiyasi, v1 qoralama

Til qoidalarining yagona manbai. Kompilyator va hujjat farq qilsa, avval shu fayl bo'yicha kelishiladi.

## 1. Leksika

- Fayl: UTF-8, kengaytma `.rv`. Izoh: `//` dan qator oxirigacha.
- Nom: `[A-Za-z_][A-Za-z0-9_]*`. Tiplar katta harf bilan boshlanadi (o'rnatilgan `int float bool str void` dan tashqari).
- Kalit so'zlar: `fn struct enum let var if else while for in match return break continue and or not true false inout self import extern`.
- `int` literali: `42`, `1_000_000`, `0xff`, `0b101`. `float` literali: `1.0`, `2.5e-3` (nuqta yoki `e` shart).
- Satr: `"..."`, qochirishlar: `\n \t \r \\ \" \{ \} \u{1F600}`. `{ifoda}` qiymatni satrga qo'yadi; ifoda bir qatorda bo'ladi va ichida yana satr bo'lishi mumkin.
- Gap qator oxirida tugaydi. Qator quyidagi hollarda davom etadi: `( )` yoki `[ ]` ichida; qator binar operator, `,` yoki `->` bilan tugasa; keyingi qator `.` bilan boshlansa. `;` yo'q.

## 2. Tiplar

| Tip | Ma'nosi |
|---|---|
| `int` | 64-bitli ishorali butun son |
| `float` | IEEE 754 double |
| `bool` | `true`, `false` |
| `str` | O'zgarmas UTF-8 satr |
| `List[T]` | O'suvchi, xotirada ketma-ket massiv |
| `Map[K, V]` | Hash jadval, qo'shilish tartibini saqlaydi |
| `Option[T]` | `some(x)` yoki `none` |
| `Result[T]` | `ok(x)` yoki `err("xabar")`; xato tipi `Error`, maydoni `message: str` |
| `fn(A, B) -> R` | Nomli funksiyaga havola |
| `void` | Qiymat yo'q |

- Tiplar orasida yashirin aylantirish yo'q: `1 + 1.0` xato. Aylantirish: `float(i)`, `int(f)` (nolga qarab kesadi, sig'masa panic), `str(x)`.
- Generik tip argumentlari `[ ]` da yoziladi.

## 3. E'lonlar

```
let limit = 100                      // yuqori darajada: faqat literal konstanta
struct Point { x: int, y: int }
enum Shape { circle(float), rect(float, float), empty }
fn add(a: int, b: int) -> int { return a + b }
fn first[T](xs: List[T]) -> Option[T] { return xs.get(0) }
fn Point.sum(self) -> int { return self.x + self.y }
fn Point.move(inout self, dx: int) { self.x += dx }
fn Stack[T].push(inout self, v: T) { self.items.push(v) }
```

- Yuqori darajadagi e'lonlar tartibi ahamiyatsiz. Global `var` yo'q.
- Funksiya parametrlari va qaytish tipi doim yoziladi; `-> void` tushirib qoldiriladi.
- Struct barcha maydonlari nomi bilan quriladi: `Point(x: 1, y: 2)`.
- Enum varianti: `Shape.circle(2.0)`, `Shape.empty`. `some none ok err` prefikssiz yoziladi.
- Enum o'zini o'z ichiga olishi mumkin, kompilyator uni heap'ga joylaydi. Struct o'zini faqat `List`, `Map` yoki enum (`Option` ham) orqali o'z ichiga oladi.
- Funksiya chaqiruvida argumentlar pozitsiya bo'yicha beriladi.

### Generik cheklovlar

`[T: Ord]` ko'rinishida, faqat o'rnatilgan cheklovlar:

| Cheklov | Imkon | Qaysi tiplar |
|---|---|---|
| `Eq` | `== !=` | funksiya tipidan boshqa hammasi, tarkibi `Eq` bo'lsa |
| `Ord` | `< <= > >=`, saralash | `int float str` |
| `Hash` | `Map` kaliti | `int bool str` va tarkibi `Hash` bo'lgan struct/enum |

Struct va enum parametrlari ham cheklov oladi: `struct Set[T: Hash] { m: Map[T, bool] }`. Cheklovsiz `T` ni faqat uzatish, saqlash va satrga aylantirish mumkin.

## 4. O'zgaruvchilar va xotira

- `let` o'zgarmas, `var` o'zgaruvchan. Boshlang'ich qiymat shart. Tip chiqariladi yoki yoziladi: `var xs: List[int] = []`.
- `let` orqali ichki maydon yoki elementni ham o'zgartirib bo'lmaydi.
- Bir blokda nomni qayta e'lon qilib bo'lmaydi, ichki blokda mumkin.
- **Hammasi qiymat.** `var b = a` dan keyin `b` ning o'zgarishi `a` ga ta'sir qilmaydi. `str`, `List`, `Map` ichida reference counting va copy-on-write bor, shuning uchun nusxalash arzon.
- Umumiy o'zgaruvchan havola yo'q, demak sikl hosil bo'lmaydi va xotira blok oxirida aniq bo'shatiladi.
- Parametr nusxasiz, faqat o'qish uchun beriladi. `inout` parametr chaqiruvchi o'zgaruvchisini o'zgartiradi: `fn bump(inout n: int)`, chaqiruv `bump(&count)`. Metodda `inout self` uchun `&` yozilmaydi.
- `&` ostida faqat `var` ga tegishli joy turadi. Bitta chaqiruvda bir o'zgaruvchi ikki marta `&` bilan berilmaydi (metodda `inout self` ham hisobga kiradi). Uni oddiy argument sifatida ham berish mumkin: funksiya chaqiruvdan oldingi qiymatni ko'radi.

## 5. Ifodalar

Ustuvorlik, balanddan pastga:

1. `a.b  a[i]  f(x)  a?`
2. unar `-  not  ~`
3. `*  /  %`
4. `+  -`
5. `<<  >>`
6. `&`
7. `^`
8. `|`
9. `==  !=  <  <=  >  >=` (zanjirlanmaydi)
10. `and`
11. `or`
12. `..  ..=` (faqat `for` da)

- Bir xil darajadagi binar operatorlar chapdan o'ngga. `not a == b` xato, qavs talab qilinadi.
- Hisoblash tartibi doim chapdan o'ngga. `and`, `or` qisqa hisoblanadi. `joy = ifoda` da avval joydagi indekslar, keyin o'ng tomon hisoblanadi, oxirida yoziladi.
- `int` da `/` nolga qarab kesadi, `%` ishorasi bo'linuvchiniki. To'lib ketish, nolga bo'lish va siljish 0..63 dan tashqarida bo'lishi panic beradi. `<<` yuqoridan chiqqan bitlarni tashlab yuboradi. Ataylab o'rash: `wrap_add(a, b)`, `wrap_mul(a, b)`.
- `+` `str` va `List` ni ham ulaydi. `==` tarkib bo'yicha solishtiradi.
- `{` ifoda o'rnida `Map` literali: `{"a": 1}`. Bo'sh `[]` va `{}` uchun tip kontekstdan ma'lum bo'lishi shart.
- `if` va `match` ifoda bo'la oladi, bunda har shox bitta ifoda: `let m = if a > b { a } else { b }`.
- `x?`: `Result` da xatoni, `Option` da `none` ni joriy funksiyadan qaytaradi. Funksiya mos ravishda `Result` yoki `Option` qaytarishi kerak.

## 6. Gaplar

```
if a { } else if b { } else { }
while cond { }
for i in 0..n { }          // n kirmaydi; 0..=n kiradi
for x in xs { }            for i, x in xs { }
for k in m { }             for k, v in m { }
match shape {
    circle(r) => print(r)
    rect(w, h) => { print(w * h) }
    empty => print("bo'sh")
}
```

- Shart faqat `bool`. `= += -= *= /= %=` gap, ifoda emas.
- `for` boshlanishdagi qiymatni aylanadi: ichida ro'yxat o'zgarsa ham aylanish o'zgarmaydi.
- `match` shoxi: `namuna => ` dan keyin ifoda, bitta gap (`x += 1`, `return`, `break`, `continue`) yoki blok. Shoxlar yangi qator bilan ajraladi. Ifoda sifatidagi `match` da faqat ifoda.
- `match` to'liq bo'lishi shart. Namuna: literal, `_`, nom (qiymatni bog'laydi), variant va ichma-ich namuna. Enum bo'yicha `match` ning yuqori darajasida yakka nom faqat variantni bildiradi, noma'lum nom xato. Ichma-ich namunada variant bo'lmagan nom qiymatni bog'laydi.
- `Result` qaytargan chaqiruv natijasini tashlab ketish xato. Ataylab tashlash: `let _ = f()`.
- `void` bo'lmagan funksiyaning har yo'li `return`, `panic` yoki cheksiz `while true` (`break` siz) bilan tugaydi.

## 7. O'rnatilgan imkoniyatlar

**Funksiyalar:** `print(x, ...)` (probel bilan ajratadi, yangi qator qo'shadi), `input() -> Option[str]`, `args() -> List[str]`, `panic(msg)`, `assert(shart, msg)`, `abs min max` (`int` yoki `float`), `sqrt pow floor ceil sin cos` (`float`).

**str:** `len` (bayt soni, maydon), `upper() lower()` (ASCII), `trim() split(sep) contains(s) starts_with(s) ends_with(s) replace(a, b) repeat(n)`, `find(s) -> Option[int]`, `slice(a, b)` (bayt chegaralari, belgi o'rtasidan kesilsa panic), `chars() -> List[str]`, `byte(i) -> int`, `to_int() -> Option[int]`, `to_float() -> Option[float]`. `s[i]` yo'q. `split` va `replace` da qidirilayotgan bo'sh satr panic beradi. `input` va `args` dagi noto'g'ri UTF-8 baytlar U+FFFD bo'ladi.

**List:** `len` (maydon), `xs[i]` (chegaradan chiqsa panic), `get(i) -> Option[T]`, `push(x)`, `pop() -> Option[T]`, `insert(i, x)`, `remove(i) -> T`, `swap(i, j)`, `clear()`, `reverse()`, `slice(a, b)`, `contains(x)`, `index_of(x) -> Option[int]` (`Eq`), `sort()`, `sorted()` (`Ord`, barqaror), `sort_by(f)` (`f: fn(T, T) -> bool`, "oldin turadi"; barqaror). `List[str]` da `join(sep)`. `List.filled(n, x)` n ta nusxa yaratadi.

**Map:** `len` (maydon), `m[k]` (kalit bo'lmasa panic), `m[k] = v`, `get(k) -> Option[V]`, `get_or(k, v)`, `has(k)`, `remove(k) -> Option[V]`, `keys()`, `values()`, `clear()`.

**Option, Result:** `is_some() is_none() is_ok() is_err()`, `or_else(qiymat)`, `unwrap()` (bo'lmasa panic).

### Satrga aylantirish

`print`, `str(x)` va `{x}` bir xil natija beradi: `float` eng qisqa aniq shaklda va doim nuqta yoki `e` bilan (`2.0`, `0.1`, `1e+16`, `inf`, `nan`; Python `repr` kabi); `[1, 2]`; `{"a": 1}`; `Point(x: 1, y: 2)`; `circle(2.0)`; `some(3)`. Tuzilma ichidagi `str` qo'shtirnoqda va `" \ \n \t \r` qochirilgan holda, yakka holda qo'shtirnoqsiz.

## 8. Dastur va xatolar

- Kirish nuqtasi: `fn main()` yoki `fn main() -> Result[void]`. `main` xato qaytarsa, stderr'ga `xato: <message>` chiqadi, kod 1.
- **Panic** tuzatib bo'lmaydigan xato: stderr'ga `panic: <xabar>` va `fayl:qator`, kod 101. Ushlab bo'lmaydi.
- Kompilyator xatosi: `E` kodi, o'zbekcha matn, `fayl:qator:ustun` va kod parchasi. Kodlar barqaror, matn o'zgarishi mumkin.
- Generik funksiya o'zini tobora kattaroq tip bilan chaqirsa (`f([x])`), kompilyator E0601 beradi.

## 9. Keyingi bosqich (4)

`import` va modullar, `extern "C"`, `fs`, `json`, `http`, `sqlite`, `spawn` va kanallar. Qoidalari 3-bosqich natijasidan keyin yoziladi.

## 10. v1 da yo'q

Meros, foydalanuvchi trait'lari, makros, closure (tashqi o'zgaruvchini ushlaydigan funksiya), async/await, borrow checker, JIT, tuple, istisnolar (exceptions), paket reyestri, Python interop.
