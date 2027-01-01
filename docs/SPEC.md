# Raven spetsifikatsiyasi, v1 qoralama

Til qoidalarining yagona manbai. Kompilyator va hujjat farq qilsa, avval shu fayl bo'yicha kelishiladi.

## 1. Leksika

- Fayl: UTF-8, kengaytma `.rv`. Izoh: `//` dan qator oxirigacha.
- Nom: `[A-Za-z_][A-Za-z0-9_]*`. Tiplar katta harf bilan boshlanadi (o'rnatilgan `int float bool str void` dan tashqari).
- Kalit so'zlar: `fn struct enum let var if else while for in match return break continue and or not true false inout self import extern spawn`.
- `int` literali: `42`, `1_000_000`, `0xff`, `0b101`. `float` literali: `1.0`, `2.5e-3` (nuqta yoki `e` shart).
- Satr: `"..."`, qochirishlar: `\n \t \r \\ \" \{ \} \u{1F600}`. `{ifoda}` qiymatni satrga qo'yadi; ifoda bir qatorda bo'ladi va ichida yana satr bo'lishi mumkin.
- Xom satr: `"""..."""`. Qochirish ham, `{ }` ham yo'q, ko'p qatorli bo'la oladi. Matn yangi qatordan boshlansa, o'sha birinchi qator uzilishi, yopuvchi `"""` ning bo'sh qatori va hamma qatordagi umumiy chekinish olib tashlanadi. `{ifoda}` ichida u bir qatorda bo'ladi.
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
| `Result[T]` | `ok(x)` yoki `err("xabar")`; xato tipi `Error`, maydonlari `message: str` va `code: int` |
| `fn(A, B) -> R` | Funksiya qiymati: nomli funksiya yoki closure (5-bo'lim) |
| `Channel[T]` | Oqimlar orasidagi navbat (9.3) |
| `Ptr` | C kutubxonasidan kelgan ko'rsatkich (9.2) |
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
- Maydonning boshlang'ich qiymati: `struct Letter { to: str, subject: str = "", cc: List[str] = [] }`. Qurishda bunday maydonni tashlab ketish mumkin. Qiymat konstanta bo'ladi: literal, yuqori darajadagi `let`, `none`, qiymatsiz variant, `[]` yoki `{}` (E0207).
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
| `Json` | `json.decode`, `json.Json` ga o'tish (`import json` kerak) | `int float bool str json.Json`, shulardan tuzilgan `List`, `Option`, `Map[str, ...]`, struct va qiymatsiz variantli enum |

Struct va enum parametrlari ham cheklov oladi: `struct Set[T: Hash] { m: Map[T, bool] }`. Cheklovsiz `T` ni faqat uzatish, saqlash va satrga aylantirish mumkin.

## 4. O'zgaruvchilar va xotira

- `let` o'zgarmas, `var` o'zgaruvchan. Boshlang'ich qiymat shart. Tip chiqariladi yoki yoziladi: `var xs: List[int] = []`.
- `let` orqali ichki maydon yoki elementni ham o'zgartirib bo'lmaydi.
- Bir blokda nomni qayta e'lon qilib bo'lmaydi, ichki blokda mumkin.
- **Hammasi qiymat.** `var b = a` dan keyin `b` ning o'zgarishi `a` ga ta'sir qilmaydi. `str`, `List`, `Map` ichida reference counting va copy-on-write bor, shuning uchun nusxalash arzon.
- Umumiy o'zgaruvchan havola yo'q, demak sikl hosil bo'lmaydi va xotira blok oxirida aniq bo'shatiladi.
- Yagona istisno kanal: kanal o'zi turgan qiymatni o'ziga yuborsangiz va u o'qilmay qolsa, shu xotira dastur oxirigacha bo'shamaydi.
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
- Closure (nomsiz funksiya): `fn(a: int) -> int { return a + n }` yoki bitta ifoda uchun `fn(a) => a + n`. `=>` dan keyin blok kelmaydi. Parametr tipi yozilmasa, kutilayotgan tipdan olinadi (`xs.map(fn(x) => x + 1)`, `let h: Heap[Task] = Heap(before: fn(a, b) => a.level > b.level)`; ro'yxat, lug'at, `if` va `match` ichida ham), u yerda ham bo'lmasa xato. Yozilmagan natija tipi kutilayotgan tipdan, u yo'q bo'lsa ifodadan yoki birinchi `return` dan olinadi. `=>` li closure'da `?` uchun natija tipi ma'lum bo'lishi kerak: `fn(s) -> Option[int] => some(s.to_int()? + 1)`. `inout` parametr bo'lmaydi. Tashqi o'zgaruvchilarning **yaratilgan paytdagi nusxasini** ushlaydi: keyingi o'zgarishlar ko'rinmaydi, ichida ularni o'zgartirib bo'lmaydi. `return` va `?` closure'ning o'zidan qaytadi. Maydondagi funksiya to'g'ridan-to'g'ri chaqiriladi: `s.run(x)`; shu nomli metod bo'lsa, metod ustun. `spawn` va kanalda ushlangan qiymatlar ham umumiy bo'lib qolmaydi (9.3).

## 6. Gaplar

```
if a { } else if b { } else { }
if some(u) = find(7) { } else { }
while cond { }
while some(job) = queue.pop() { }
for i in 0..n { }          // n kirmaydi; 0..=n kiradi
for x in xs { }            for i, x in xs { }
for k in m { }             for k, v in m { }
match shape {
    circle(r) => print(r)
    rect(w, h) => { print(w * h) }
    empty => print("bo'sh")
}
```

- `if namuna = ifoda` namuna mos kelsa bajariladi va nomlarni faqat o'z blokida bog'laydi. Namuna variant bo'ladi: `some(x)`, `ok(x)`, `circle(some(r))`. `else if` va ifoda sifatidagi `if` da ham bo'ladi. `while namuna = ifoda` ifodani har aylanishda qayta hisoblaydi va mos kelmaganda tugaydi.
- Shart faqat `bool`. `= += -= *= /= %=` gap, ifoda emas. `x += f(&x)` `x = x + f(&x)` bilan bir xil: `x` ning `f` dan oldingi qiymati olinadi. `xs[i] += e` da joy yo'qligi (indeks, kalit) `e` hisoblangandan keyin, `e` ichida `&xs` bo'lsa undan oldin bilinadi.
- `for` boshlanishdagi qiymatni aylanadi: ichida ro'yxat o'zgarsa ham aylanish o'zgarmaydi.
- `match` shoxi: `namuna => ` dan keyin ifoda, bitta gap (`x += 1`, `return`, `break`, `continue`) yoki blok. Shoxlar yangi qator bilan ajraladi. Ifoda sifatidagi `match` da faqat ifoda.
- `match` to'liq bo'lishi shart. Namuna: literal, `_`, nom (qiymatni bog'laydi), variant va ichma-ich namuna. Enum bo'yicha `match` ning yuqori darajasida yakka nom faqat variantni bildiradi, noma'lum nom xato. Ichma-ich namunada variant bo'lmagan nom qiymatni bog'laydi.
- `Result` qaytargan chaqiruv natijasini tashlab ketish xato. Ataylab tashlash: `let _ = f()`.
- `void` bo'lmagan funksiyaning har yo'li `return`, `panic` yoki cheksiz `while true` (`break` siz) bilan tugaydi.

## 7. O'rnatilgan imkoniyatlar

**Funksiyalar:** `print(x, ...)` (probel bilan ajratadi, yangi qator qo'shadi), `eprint(x, ...)` (stderr'ga, darhol), `input() -> Option[str]`, `args() -> List[str]`, `panic(msg)`, `assert(shart)` yoki `assert(shart, msg)`, `abs min max` (`int` yoki `float`), `sqrt pow floor ceil sin cos` (`float`).

**str:** `len` (bayt soni, maydon), `upper() lower()` (ASCII), `trim() split(sep) contains(s) starts_with(s) ends_with(s) replace(a, b) repeat(n)`, `find(s) -> Option[int]`, `slice(a, b)` (bayt chegaralari, belgi o'rtasidan kesilsa panic), `chars() -> List[str]`, `byte(i) -> int`, `strip_prefix(s) strip_suffix(s) -> Option[str]`, `split_once(sep) -> Option[List[str]]` (birinchi `sep` ning ikki tomoni), `pad_left(n, s) pad_right(n, s)` (`n` belgigacha to'ldiradi, `s` bitta belgi), `to_int() -> Option[int]`, `to_float() -> Option[float]`. `s[i]` yo'q. `split` va `replace` da qidirilayotgan bo'sh satr panic beradi. `input` va `args` dagi noto'g'ri UTF-8 baytlar U+FFFD bo'ladi.

**List:** `len` (maydon), `xs[i]` (chegaradan chiqsa panic), `get(i) -> Option[T]`, `push(x)`, `pop() -> Option[T]`, `insert(i, x)`, `remove(i) -> T`, `swap(i, j)`, `clear()`, `reverse()`, `slice(a, b)`, `contains(x)`, `index_of(x) -> Option[int]` (`Eq`), `sort()`, `sorted()` (`Ord`, barqaror), `sort_by(f)` (`f: fn(T, T) -> bool`, "oldin turadi"; barqaror), `last() -> Option[T]`, `extend(ys)`, `map(f) -> List[U]`, `par_map(f) -> List[U]` (9.3), `filter(f)`, `find(f) -> Option[T]`, `any(f) all(f) -> bool`, `count(f) -> int` (`f: fn(T) -> bool`, `any all find` javob ma'lum bo'lishi bilan to'xtaydi). `List[str]` da `join(sep)`. `List.filled(n, x)` n ta nusxa yaratadi.

**Map:** `len` (maydon), `m[k]` (kalit bo'lmasa panic), `m[k] = v`, `get(k) -> Option[V]`, `get_or(k, v)`, `add(k, n)` (qiymat `int` yoki `float`: `m[k] = m.get_or(k, 0) + n`, bitta qidiruv), `has(k)`, `remove(k) -> Option[V]`, `keys()`, `values()`, `clear()`.

**Option, Result:** `is_some() is_none() is_ok() is_err()`, `or_else(qiymat)`, `unwrap()` (bo'lmasa panic). `Option` da `or_err("matn")` yoki `or_err(Error(...)) -> Result[T]`: `let u = users.get(i).or_err("topilmadi")?`.

### Satrga aylantirish

`print`, `str(x)` va `{x}` bir xil natija beradi: `float` eng qisqa aniq shaklda va doim nuqta yoki `e` bilan (`2.0`, `0.1`, `1e+16`, `inf`, `nan`; Python `repr` kabi); `[1, 2]`; `{"a": 1}`; `Point(x: 1, y: 2)`; `circle(2.0)`; `some(3)`. Tuzilma ichidagi `str` qo'shtirnoqda va `" \ \n \t \r` qochirilgan holda, yakka holda qo'shtirnoqsiz.

## 8. Dastur va xatolar

- Kirish nuqtasi: `fn main()` yoki `fn main() -> Result[void]`. `main` xato qaytarsa, stderr'ga `xato: <message>` chiqadi, kod 1.
- `Error` maydonlari: `message: str`, `code: int`. `err("matn")` da kod 0, kodlisi `err(Error(message: "matn", code: 404))`. `?` kodni saqlaydi. Kod 0 bo'lsa, chop etishda va JSON'da ko'rinmaydi. Kodni `sqlite` va `web` ishlatadi.
- **Panic** tuzatib bo'lmaydigan xato: stderr'ga `panic: <xabar>` va `fayl:qator`, kod 101. Uni faqat ikki chegara ushlaydi. `os.guard(f)` (9.5) panicni xatoga aylantiradi. `web` (9.10) da handler yoki middleware ichidagi panic faqat shu so'rovni 500 bilan tugatadi (`on_error` dagisida oddiy xato javobi ketadi). Handler `spawn` qilgan oqimdagi panic, stek to'lishi va xotira tugashi baribir butun dasturni to'xtatadi.
- Kompilyator xatosi: `E` kodi, o'zbekcha matn, `fayl:qator:ustun` va kod parchasi. Kodlar barqaror, matn o'zgarishi mumkin.
- Generik funksiya o'zini tobora kattaroq tip bilan chaqirsa (`f([x])`), kompilyator E0601 beradi.
- Tip parametri `void` bo'lishi mumkin emas (E0211), faqat `Result[T]` ichida mumkin. Unda ham `ok` ichidagi qiymat ishlatilmasligi kerak: `r?` gap sifatida bo'ladi, `let v = r?` esa E0211.

## 9. Modullar, C, oqimlar va standart kutubxona

### 9.1. Modullar

```
import json                  // standart modul
import lib/geo/shape         // shu fayl yonidagi lib/geo/shape.rv
import other/shape as s2
import astra/app             // vendor/astra/app.rv
```

- `import` lar fayl boshida turadi. Har `.rv` fayl modul, nomi yo'lning oxirgi qismi. Yo'l import qilayotgan fayl papkasidan hisoblanadi.
- Fayl u yerda topilmasa, loyiha ildizidan, keyin ildizdagi `vendor/` dan qidiriladi. Ildiz: asosiy fayl papkasidan yuqoriga qarab `vendor/` papkasi bor eng yaqin papka. Kutubxona `vendor/NOM/` ga qo'yiladi va `import NOM/modul` bilan olinadi.
- Modul a'zosi doim nomi bilan yoziladi: `shape.area(r)`, `shape.Rect(w: 1, h: 2)`, tip `shape.Rect`. `match` da variant prefikssiz.
- `_` bilan boshlangan nom, maydon va metod faqat o'z modulida ko'rinadi.
- Modullar bir-birini aylanma import qila oladi. Asosiy faylni import qilib bo'lmaydi.

### 9.2. C kutubxonalari

```
extern "C" "zlib.h" link "z" {
    fn crc32(start: int, data: str, n: int) -> int
}
extern "C" link "m" { fn cbrt(x: float) -> float }
extern "C" "raylib.h" link "raylib" {
    struct Color { r: int, g: int, b: int, a: int = 255 }
    struct Vector2 { x: float, y: float }
    let KEY_RIGHT: int
    let RAYWHITE: Color
    fn DrawCircleV(center: Vector2, radius: float, color: Color)
    fn DrawLineStrip(points: List[Vector2], n: int, color: Color)
    fn ComputeCRC32(data: List[int] "unsigned char", n: int) -> int
    fn GetCodepoint(text: str, inout size: int "int") -> int
}
```

- Sarlavha (`./` bilan boshlansa, shu fayl yonidan) va `link` ixtiyoriy. Sarlavha bo'lsa, C kompilyatori tiplarni o'zi moslaydi. Bo'lmasa, prototip Raven tiplaridan olinadi: `int` = `int64_t`, `float` = `double`, `bool`, `str` = `const char*`, `Ptr` = `void*`. C `int` qaytaradigan funksiyaga sarlavha bering.
- `int`, `float`, `bool`, `str`, `Ptr`, C struct'i va (faqat parametrda) ularning massivi uzatiladi. Oddiy parametr va natijadagi sonni C o'z qoidasi bilan aylantiradi: C `int` ga sig'magan qism jimgina kesiladi. Struct maydoni, massiv elementi, `inout`, konstanta va C tipi yozilgan parametrda esa sig'magan son panic beradi.
- **`struct`** (sarlavha shart) C'dagi shu nomli tip, boshqa nomi yonida yoziladi: `struct Tm "struct tm" { ... }`. Maydonlari `int`, `float`, `bool`, `Ptr` yoki boshqa C struct'i; hammasi sarlavhadagi nomi va tartibi bilan yoziladi, mos kelmasa dastur yig'ilmaydi. Ichida massiv, `union` yoki `char*` bor struct e'lon qilinmaydi, `char*` o'rniga `Ptr` yoziladi. Boshqa jihatdan oddiy struct.
- **`let NOM: tip`** (sarlavha shart) C konstantasi, makrosi yoki o'zgaruvchisi, har o'qilganda C'dan olinadi. Maydonning boshlang'ich qiymati bo'la oladi, global `let` niki yo'q.
- **`List`** C'ga massiv nusxasi bo'lib boradi, uzunligi alohida beriladi. Son ro'yxatida elementning C tipi yoziladi: `xs: List[float] "float"`.
- **`inout`** C'ga ko'rsatkich bo'lib boradi va chaqiruvdan keyin o'zgargan qiymat qaytadi: `inout n: int "int"`, `inout camera: Camera2D`, `inout xs: List[int] "short"`. C ko'rsatkichni saqlab qolmasligi kerak. Bitta massivga C uzunligidan ortiq yozsa, xotira buziladi.
- C'dan Raven funksiyasini chaqirish (callback) yo'q.
- Qaytgan `char*` nusxalanadi, `NULL` bo'sh satr bo'ladi.
- `Ptr` faqat saqlanadi, uzatiladi va `is_null()` bilan tekshiriladi. C tomondagi xotira xavfsizligi dasturchi zimmasida.

### 9.3. Oqimlar va kanallar

```
fn work(jobs: Channel[int], done: Channel[int]) {
    done.send(jobs.recv().or_else(0) * 2)
}
fn main() {
    let jobs: Channel[int] = channel(10)
    let done: Channel[int] = channel(10)
    spawn work(jobs, done)
    jobs.send(21)
    print(done.recv())        // some(42)
}
```

- `spawn f(x)` qiymat qaytarmaydigan funksiyani alohida tizim oqimida ishga tushiradi. Umumiy xotira yo'q, shuning uchun data race bo'lmaydi: argument to'liq nusxalanadi, uni boshqa hech narsa ishlatmasa, nusxasiz ko'chiriladi (natija bir xil).
- `channel(n)` n o'rinli navbat. `Channel` nusxalari bitta navbatni ko'rsatadi. Yuborilgan qiymat uchun ham qoida shu.
- `send(x)` joy bo'lguncha, `recv() -> Option[T]` qiymat kelguncha kutadi. `try_recv()` kutmaydi. `close()` dan keyin `recv` qolgan qiymatlarni, so'ng `none` beradi; `send` panic.
- Boshqa oqim qolmagan paytda abadiy kutish panic beradi (bir soniyagacha kechikishi mumkin). Bir necha oqim bir-birini kutib qolsa, aniqlanmaydi.
- `xs.par_map(f)` `map` ning o'zi, lekin hamma yadroda; natija tartibi saqlanadi. `f` istalgan tartibda chaqiriladi, elementlar nusxalanadi: og'ir `f` uchun foydali, yengilida `map` tezroq.
- Istalgan oqimdagi panic butun dasturni to'xtatadi (`web` handler'lari va `os.guard` dan tashqari, 8-bo'lim). `main` tugasa, qolgan oqimlar ham to'xtaydi.

### 9.4. `json`

- `json.Json`: `null bool(bool) int(int) float(float) str(str) list(List[Json]) map(Map[str, Json])`.
- `Json` kutilgan joyda literal va mos qiymat o'zi aylanadi: `req.json(200, {"id": 1, "user": u, "tags": ["a", none]})`. Tiplar orasidagi yagona yashirin aylantirish shu.
- `json.parse(matn) -> Result[Json]`, `json.encode(j) -> str`, `json.decode(matn) -> Result[T]`: tip kutilayotgan joydan olinadi, `let u: User = json.decode(s)?`. Xatoda joyi aytiladi: `tags[1]: satr kutilgan, bu yerda int`.
- `decode` da ortiqcha maydonlar tashlab yuboriladi, maydon bo'lmasa boshlang'ich qiymati, u yozilmagan bo'lsa `Option` da `none`, boshqasida xato. Kalit bor, qiymati `null` bo'lsa, boshlang'ich qiymat olinmaydi. Forma va so'rov satrida yuborilmagan `bool` doim `false`, ro'yxat doim `[]`: belgilanmagan katakcha brauzerdan kelmaydi. SQL natijasida yo'q ustun `Option` da `none`, boshqasida boshlang'ich qiymati bo'lsa ham xato.
- Metodlar: `to() -> Result[T]`, `get(kalit)` va `at(i)` (topilmasa `null`), `is_null() as_bool() as_int() as_float() as_str() as_list() as_map()` (`Option` qaytaradi).
- `int` ga sig'magan son `float` bo'ladi. Ichma-ichlik chegarasi 512.
- `let s: json.Shape[User] = json.shape()` tip tavsifini beradi: `s.name`, `s.fields` (har birida `name` va `type`) va `s.type`. `json.Type`: `json bool int float str choice(List[str]) list(Type) map(Type) option(Type) object(str, List[Field]) ref(str)`. O'zini ichida saqlagan struct ikkinchi marta `ref(nom)` bo'lib keladi. Struct bo'lmasa, `name` va `fields` bo'sh.
- `json.compact(j) -> str` `encode` kabi, lekin qiymati `null` bo'lgan kalitlarni yozmaydi (ro'yxat ichidagi `null` qoladi): ixtiyoriy maydonlari ko'p so'rovlar uchun.
- `json.names(of: Option[T]) -> str` struct maydonlarining nomlarini bitta satrda beradi: `"id","title"`. Kompilyatsiyada tayyorlanadi, ish vaqtida narxi yo'q; `of` faqat tipni bildiradi, `none` bo'lsa ham bo'ladi.
- `json.kinds(of: Option[T]) -> str` xuddi shunday, turlari bilan: `"id":int,"role":str,"tags":json,`. Turlar `int float bool str json`: `Option` ichidagi turda, enum `str`, ro'yxat, lug'at, struct va `json.Json` `json` bo'ladi.

### 9.5. `fs`, `os`

- `fs`: `read(yo'l) -> Result[str]`, `write append rename mkdir remove` (`Result[void]`), `list(yo'l) -> Result[List[str]]`, `exists`, `is_dir`. Faqat matn: `read` UTF-8 bo'lmagan faylda xato beradi, bunday faylni `bytes.read` (9.13) yoki `base64(yo'l) -> Result[str]` o'qiydi.
- Papkalar bilan: `copy(a, b)` (bitta fayl, huquqlari bilan, `b` ustidan yozadi), `walk(yo'l) -> Result[List[str]]` (ichma-ich hamma fayl), `glob(naqsh) -> List[str]` (`*.rv`, `rasm?.png`, `[a-c]*`, `src/**/*.rv`), `remove_all(yo'l)` (papkani ichi bilan o'chiradi; `/`, bo'sh yo'l, `.` va `..` rad etiladi). `walk` va `remove_all` havola ortidan kirmaydi: havolaning o'zi olinadi yoki o'chadi.
- `os`: `env(nom) -> Option[str]`, `time() -> float` (Unix vaqti, soniya), `clock()` (o'lchash uchun, orqaga yurmaydi), `sleep(soniya)`, `exit(kod)`, `run(dastur, argumentlar) -> Result[int]` (qobiqsiz ishga tushiradi, tugashini kutadi va chiqish kodini beradi; signaldan o'lsa 128 + signal), `capture(dastur, argumentlar) -> Result[Output]` (`run` kabi, lekin chiqishini yig'adi: `code out err`), `pipe(dastur, argumentlar, kirish)` (`capture`, kirishiga matn beriladi), `cwd() -> Result[str]`, `cpus() -> int` (shu dastur ishlata oladigan yadrolar), `write(matn)` (yangi qatorsiz va darhol chiqaradi), `exec(dastur, argumentlar) -> Result[void]` (shu jarayon o'rniga ishga tushiradi, faqat xato bo'lsa qaytadi), `stopping() -> bool` (to'xtatish so'raldimi: birinchi chaqiruvdan boshlab SIGTERM va Ctrl+C dasturni o'ldirmaydi, sikl shuni tekshirib chiqadi; ikkinchi signal darhol to'xtatadi).
- `os.guard(f: fn() -> Result[T]) -> Result[T]` `f` ni bajaradi, ichidagi panicni xatoga aylantiradi: matni va joyi `e.message` da, stderr'ga ham yoziladi. Yo'lda ochilgan tranzaksiyalar bekor bo'ladi, `f` band qilgan xotira qaytmaydi. Ochiq tranzaksiya ichida chaqirilsa, ushlamaydi: panic tashqariga o'tadi. Uzoq ishlaydigan dasturda bitta ish qolganlarini yiqitmasligi uchun, oddiy xatolarga `Result` ishlating.
- Tashqaridan kelgan boshqa satrlarda (`input`, `args`, `env`, fayl nomlari, HTTP, SQLite, C dan qaytgan matn) noto'g'ri UTF-8 baytlar U+FFFD bo'ladi.

### 9.6. `http`

Server (past darajadagi, yo'llarsiz):

```
let srv = http.listen(8080)?
while true {
    let req = srv.next()
    if req.path == "/" { req.text(200, "salom") } else { req.text(404, "yo'q") }
}
```

- `listen(port)` faqat shu kompyuterdan ulanishni qabul qiladi, `listen_on("0.0.0.0", port)` hammadan. `port()` haqiqiy port (`listen(0)` bo'shini tanlaydi), `close()`.
- `next()` tayyor so'rovni kutadi. Bir necha oqim bitta `Server` da `next()` chaqirsa, so'rovlar ular orasida taqsimlanadi. Yopilgan serverda panic.
- `Request` maydonlari: `method path query headers body`. `path` va `query` `%XX` dan ochilgan, sarlavha nomlari kichik harfda. Metodlar: `header(nom)`, `param(nom)` (`Option[str]`), `data() -> Result[Json]`.
- Javob: `text(kod, matn)`, `html(kod, matn)`, `json(kod, qiymat)`, `send(kod, sarlavhalar, tana)`. Har so'rovga bittasi, boshqa oqimdan ham mumkin; ikkinchisi e'tiborsiz qoladi. 10 daqiqada javob berilmasa, mijozga 504 ketadi.
- Bir necha `Set-Cookie` bitta qiymatda `\n` bilan ajratiladi, javobda ham, mijozda ham.
- Chegaralar: sarlavhalar 64 KB, tana 10 MB, 10 000 ulanish, kelayotgan so'rovlar uchun jami 256 MB xotira (oshsa 503); sarlavha 30 soniyada, tana 5 daqiqada kelishi kerak, bo'sh ulanish 75 soniyadan keyin yopiladi. Sayt va API uchun `web` (9.10) qulayroq. TLS va HTTP/2 yo'q: internetga nginx yoki Caddy orqasida chiqaring.

Mijoz (tizimdagi `libcurl` ishlatiladi, HTTPS sertifikati tekshiriladi):

- `http.parse_query(matn) -> Map[str, str]`: `a=1&b=x+y` ni ochadi.
- `http.get(url)`, `http.post(url, json)`, `http.request(usul, url, sarlavhalar, tana, timeout)`; hammasi `Result[Response]`. `Response`: `status headers body`, `data() -> Result[Json]`.
- 4xx va 5xx xato emas, `status` da ko'rinadi. Yo'naltirishlar kuzatiladi (10 tagacha; libcurl 8.13 dan eski bo'lsa, `GET`, `HEAD`, `POST` dan boshqasida faqat o'sha server ichida). `get` va `post` ning umumiy vaqti 60 soniya. Javob 100 MB gacha.
- `body` matn: undagi noto'g'ri UTF-8 U+FFFD bo'ladi. Rasm kabi baytlar uchun `bytes() -> bytes.Bytes` (`Request` da ham, `Response` da ham), yuborish uchun serverda `req.send_bytes(kod, sarlavhalar, b)`, mijozda `http.upload(usul, url, sarlavhalar, b, timeout)`.
- `http.safe(usul, url, sarlavhalar, tana, timeout, ruxsat) -> Result[Response]`: manzilni foydalanuvchi bergan bo'lsa (webhook, rasm havolasi) shu ishlatiladi. Shu kompyuter, ichki tarmoq va bulutning xizmat manzillariga ulanmaydi. Nom emas, ulanilayotgan IP tekshiriladi, shuning uchun DNS hiylasi va yo'naltirish ham o'tmaydi. `ruxsat`: istisnolar, masalan `["10.0.5.0/24"]`, odatda `[]`. Muhitdagi proksi hisobga olinmaydi.
- `http.stream(usul, url, sarlavhalar, tana, timeout) -> Result[Stream]`: sarlavhalar kelishi bilan qaytadi, tana bo'lak-bo'lak o'qiladi. `timeout` bu yerda umumiy vaqt emas, server jim turishi mumkin bo'lgan eng uzoq vaqt; hajm cheklanmagan. `Stream`: `status headers`, `read() -> Result[Option[Bytes]]` (kelgan baytlar), `line() -> Result[Option[str]]`, `event() -> Result[Option[Event]]` (Server-Sent Events: `name data`), `text()` (qolgani). Tugasa `none`, aloqa uzilsa `err`. Oxirigacha o'qilmasa, `close()` chaqiring. Namuna: `examples/ai_chat.rv`.

### 9.7. `sqlite`

```
let db = sqlite.open("app.db")?
db.exec("insert into users(name) values(?)", ["Ali"])?
let users: List[User] = db.select("select id, name from users where id > ?", [0])?
```

- Tizimdagi `libsqlite3` ishlatiladi. `:memory:` xotiradagi baza.
- `exec(sql, qiymatlar) -> Result[int]` (o'zgargan qatorlar), `query -> Result[List[Json]]`, `select -> Result[List[T]]`, `last_id()`, `close()`. Qiymatlarni doim `?` orqali bering. Parametrsiz `exec` bir nechta gapni qabul qiladi.
- `List` va `Map` qiymati JSON matni bo'lib saqlanadi. `BOOLEAN` deb e'lon qilingan ustun `bool` bo'lib o'qiladi. `BLOB` o'qilmaydi, `hex(ustun)` ishlating.
- `db.tx(f, qiymat) -> Result[R]` bitta tranzaksiya: `f(db, qiymat)` `ok` qaytarsa saqlanadi, `err` qaytarsa hammasi bekor bo'ladi. Ichma-ich `tx` ham mumkin.
- `unique` yoki `primary key` takrorlansa, xatoning kodi `sqlite.DUPLICATE`: `if e.code == sqlite.DUPLICATE { ... }`.
- `Db` ni oqimlarga uzatish mumkin, so'rovlar navbat bilan bajariladi. Ochiq tranzaksiya uni boshlagan oqimniki: boshqalar tugashini 5 soniyagacha kutadi, keyin xato oladi. Oqim tranzaksiyani yopmay tugasa, u bekor bo'ladi. `last_id()` har oqimga alohida.
- Fayl baza WAL rejimiga o'tadi va `synchronous=normal` bo'ladi: tok o'chsa, baza buzilmaydi, lekin oxirgi yozuvlar yo'qolishi mumkin. Dastur ishlayotganda bazaning yonida `-wal` va `-shm` fayllar turadi, shuning uchun zaxira nusxani fayldan ko'chirib emas, `db.exec("vacuum into 'nusxa.db'", [])` bilan oling.

### 9.8. `sql`

SQLite, PostgreSQL va MySQL (MariaDB) uchun bitta interfeys, ulanishlar puli bilan:

```
let db = sql.open("postgres://ism:parol@localhost/baza")?
let id = db.insert("insert into users(name) values(?)", ["Ali"])?
let users: List[User] = db.select("select id, name from users where id > ?", [0])?
```

- Manzil: `sqlite:app.db`, `sqlite::memory:`, `postgres://...` (libpq'ning hamma sozlamalari bilan) yoki `mysql://ism:parol@host:port/baza`. Login va paroldagi `@ / ? % :` belgilari `%XX` bilan yoziladi. MySQL sozlamalari: `?socket=/yo'l`, `?tls=on` (shifrlash majburiy), `?tls=verify` (sertifikat ham tekshiriladi); ularsiz ulanish shifrlanmagan bo'lishi mumkin.
- Kutubxona ish vaqtida yuklanadi: `libsqlite3`, `libpq` yoki `libmariadb`, faqat ishlatilgani kerak.
- `open_with(manzil, n)` puldagi ulanishlar sonini cheklaydi. `open` protsessorga qarab 4 dan 32 gacha tanlaydi. Hammasi band bo'lsa, navbat 5 soniya siljimaganda `sql.RETRY` kodli xato qaytadi. Uzilgan ulanish navbatdagi so'rovdan oldin almashtiriladi, bajarilayotgan so'rov esa takrorlanmaydi: xatosi qaytadi.
- `exec query select tx last_id close` `sqlite` dagidek, `kind()` baza turi: `"sqlite"`, `"postgres"`, `"mysql"`. `insert(sql, qiymatlar) -> Result[int]` bitta qator qo'shib, uning `id` ustunini qaytaradi.
- Parametr uchala bazada `?`. Uning o'zi kerak bo'lsa (PostgreSQL `jsonb` amali), `??` yoziladi. So'rovlar tayyorlab qo'yiladi, har ulanish oxirgi 256 tasini eslab qoladi.
- Xato kodlari ham bir xil: `sql.DUPLICATE` (takror), `sql.REFERENCE` (`foreign key`), `sql.RETRY` (boshqa tranzaksiya bilan to'qnashuv, eng tashqi `tx` ni qayta boshlash kerak). `in_tx() -> bool`: shu oqimda ochiq tranzaksiya bormi.
- `select` bazada yo'q tiplarni ochadi: `List`, `Map` va struct maydonlari JSON matndan, `bool` 0 va 1 dan, `float` va `int` aniq o'nlik sondan (`numeric`). `query` da `numeric` va sana matn bo'lib qoladi. `BLOB` o'qilmaydi.
- Ulanishlar UTF-8 va UTC vaqtda. SQLite'da `foreign_keys` yoqilgan, o'qish parallel, yozish navbat bilan; `:memory:` bitta ulanishda ishlaydi.
- Ochiq tranzaksiya uni boshlagan oqimniki, oqim uni yopmay tugasa, bekor bo'ladi. MySQL'da `create table` kabi gaplar tranzaksiyani o'zi saqlab yopadi, bunday `tx` xato qaytaradi.
- Kuzatuv: `sql.watch(ms)` shu oqimdagi so'rovlarni yoza boshlaydi (`ms` dan sekinlari va xatolari, 1000 tagacha), `sql.seen() -> List[Seen]` ularni qaytarib, yozishni to'xtatadi. `Seen`: `sql ms error`, qiymatlar yozilmaydi. `sql.stats() -> Stats`: butun dasturdagi `queries errors ms`.
- PostgreSQL xabarnomasi: `db.listen("kanal") -> Result[Listener]` puldan tashqari alohida ulanish ochadi. `l.next(soniya) -> Result[Option[str]]` `pg_notify('kanal', 'matn')` xabarini kutadi: kelmasa `none`, ulanish uzilsa xato, unda `l.close()` qilib qayta ulaning.
- `"nom"` uchala bazada ham jadval yoki ustun nomi, satr esa `'...'` bilan yoziladi (MySQL ulanishlarida `ANSI_QUOTES` yoqiladi).

### 9.9. `crypto`

- `hash_password(parol) -> str`: scrypt (`ln=14, r=8, p=5`), tuzi har safar boshqa. Natija `$scrypt$...` matni, bazaga shu yoziladi.
- `check_password(parol, xesh) -> bool`. Foydalanuvchi topilmasa ham `""` xesh bilan chaqiring: vaqti bir xil, javob tezligi ism borligini oshkor qilmaydi.
- `token() -> str`: 43 belgili tasodifiy matn (256 bit).
- `sha256(matn)`, `hmac(kalit, matn)` (HMAC-SHA-256): 16 lik kichik harflarda. Parol uchun emas.
- `base64(matn) -> str`: oddiy base64, `=` bilan.
- `equal(a, b) -> bool`: imzo va tokenlarni solishtiradi, vaqti farq joyini oshkor qilmaydi.
- Baytlar bilan: `random(n)` (kalit uchun yaroqli tasodifiy baytlar), `sha256_bytes(b)`, `hmac_bytes(kalit, b)`, `hmac_sha1(kalit, b)` (faqat TOTP kabi eski standartlar uchun). Hammasi `bytes.Bytes`.
- `seal(kalit, b, nima) -> Bytes` shifrlaydi (ChaCha20-Poly1305, RFC 8439), `open(kalit, quti, nima) -> Result[Bytes]` ochadi: bitta bayti o'zgarsa ham xato. Kalit 32 bayt, aks holda panic. `nima` shifrlanmaydi, lekin ochishda aynan o'zi berilishi kerak: masalan `user:7`, shunda quti boshqa foydalanuvchiga ko'chirilsa ochilmaydi. Nonce tasodifiy 96 bit, bitta kalit bilan 2^32 dan ko'p shifrlamang.

### 9.10. `web`

```
struct State { db: sqlite.Db, auth: web.Auth }

fn show(r: web.Req, s: State) -> Result[web.Reply] {
    let rows: List[Note] = s.db.select("select id, text from notes where id = ?", [r.int("id")?])?
    return web.json(200, web.found(rows.get(0))?)
}

var app = web.app(State(db: db, auth: web.auth(db)?))
app.get("/notes/:id", show)
return app.run(8080)
```

**Ilova.** `web.app(holat) -> App[S]`. Holat har ishchi oqimga nusxalanadi: umumiy narsa `Db` yoki `Channel` orqali.

- Maydonlar (`start` dan oldin): `host` (`"127.0.0.1"`; `"0.0.0.0"` hammaga ochadi), `workers` (bir vaqtdagi so'rovlar, `max(16, 4 * yadro)`), `max_body` (10 MB, oshsa 413), `max_upload` (faylli formaning chegarasi, 0: `max_body` bilan bir xil), `gzip` (`true`), `log` (`true`: har so'rov stderr'ga bir qator, `?` dan keyingisisiz), `log_json` (har qator bitta JSON obyekt), `metrics`, `csp`, `hsts`, `cors`, `proxies`.
- `get post put patch delete(yo'l, handler)`, handler `fn(web.Req, S) -> Result[web.Reply]`. Yo'l: `/notes/:id`, oxirida `/fayl/*rest`. Aniq so'z `:nom` dan, u `*nom` dan ustun, qo'shilgan tartib ahamiyatsiz. Takror yoki noto'g'ri yo'lni `start` xato qilib qaytaradi. `HEAD` va `OPTIONS` o'zi ishlaydi, boshqa usulga 405.
- `use(f)`, `use_at(prefiks, f)`: middleware `fn(web.Req, S, web.Next[S]) -> Result[web.Reply]`, qo'shilgan tartibda. Davomi `next.run(r, s)`.
- `static(prefiks, papka)`: `index.html`, `ETag`, `Range`. Nuqtali fayllar (`.well-known` dan tashqari) va symlink'lar berilmaydi.
- `on_error(f)`: `fn(web.Req, S, int, str) -> Result[web.Reply]`, o'z xato sahifangiz.
- `a.call(metod, manzil, sarlavhalar, tana) -> Result[http.Response]`: portsiz so'rov, testlar uchun. Yo'llar, middleware, xato sahifalari va statik fayllar tarmoqdagidek ishlaydi. Chaqirgan oqimning ochiq `sql` tranzaksiyasi saqlanadi (handler yopmay qoldirgani bekor bo'ladi), shuning uchun test tranzaksiya ichida ishlab, oxirida hammasini qaytarishi mumkin. Bir nechta `Set-Cookie` yangi qator bilan ajratiladi. `cors` va `proxies` faqat `start` dan keyin hisobga olinadi, WebSocket yo'li 426 beradi, handler ichidan chaqirilsa xato qaytadi.
- `start(port)` orqa fonda, `run(port)` `SIGTERM` yoki Ctrl+C gacha. To'xtashda boshlangan so'rovlarga 10 soniya beriladi, ikkinchi signal darhol to'xtatadi. `port()`, `close()` (handler ichidan ham mumkin). Yo'l va sozlamalar `start` dan oldin beriladi, keyin qo'shilgan yo'l panic.

**So'rov.** `Req`: `method path params query headers body ip https`. Faylli formada `body` bo'sh.

- `arg(nom) -> Result[str]`, `int(nom) -> Result[int]`: yo'ldan, bo'lmasa `?` dan. Yo'qligi 400, yo'ldagi son emas matn 404. `header(nom)`, `cookie(nom)`: `Option[str]`. `url()`: yo'l va `?` dan keyingisi, qayta ishlatsa bo'ladigan ko'rinishda.
- `data() -> Result[T]` JSON yoki formadan (tana turi `Content-Type` dan), `args() -> Result[T]` `?` dan. Xatosi 400. Forma va `?` da: `on` `true`, yo'q `bool` `false`, bitta qiymat ro'yxatga, bo'sh matn `Option` da `none`.
- `file(nom) -> Result[File]` (tanlanmasa 400), `files(nom) -> Result[List[File]]`. `File`: `name type size`, `text()`, `save(papka, [".png"]) -> Result[str]` tasodifiy nom qaytaradi, boshqa kengaytma 400. `kind()` turini mazmuniga qarab aytadi (`"image/png"`, tanilmasa bo'sh), `web.kind(baytlar)` ham shunday: mijoz yozgan `type` va nomga ishonmang. `slice(boshi, uzunligi) -> bytes.Bytes` katta faylni bo'laklab o'qiydi.
- 1 MB dan katta tana xotirada emas, nomsiz vaqtinchalik faylda yig'iladi (`TMPDIR`, `/var/tmp` yoki `/tmp`). Diskda joy yetmasa 503.

**Javob.** `web.json text html(kod, qiymat)`, `page(kod, shablon, qiymat)`, `redirect(manzil)` (303), `file(yo'l)` (papkadan chiqmaydi, lekin symlink va nuqtali fayllarni ham beradi: mijoz bergan nomga faqat yuklangan fayllar papkasida ishlating). `Reply`: `status headers body`, `cookie(nom, qiymat, kun)` (0 brauzer yopilguncha, manfiy o'chiradi; `HttpOnly`, `SameSite=Lax`, HTTPS'da `Secure`).

- Xato kodi 400..599 bo'lsa (`web.fail(kod, matn)`), matni mijozga ko'rinadi. Boshqasi 500 va umumiy matn, aslisi stderr'ga. Brauzerga sahifa, qolganlarga `{"error": matn}`. `web.found(option)` `none` da 404.
- Handler ochiq qoldirgan tranzaksiya bekor bo'ladi.
- Siqish: mijoz `gzip` ni qabul qilsa, 1 KB dan katta matnli javoblar va statik fayllar siqiladi. `libz` tizimda bo'lmasa, siqilmaydi. So'rovda cookie bo'lsa yoki javob cookie qo'ysa, sahifa siqilmaydi: aks holda uning hajmidan maxfiy qismini topib olish mumkin (BREACH).

**Oqimli javob.** Tanasi tayyor bo'lgani sari yuboriladi, masalan katta hisobot yoki jonli xabarlar:

```
fn report(r: web.Req, s: State) -> Result[web.Reply] {
    return web.stream("text/csv", fn(out: web.Stream) -> Result[void] {
        for i in 0..1000000 { out.write("{i}\n") }
        return ok()
    })
}
```

- `web.stream(tur, f)`, `web.events(f)` (Server-Sent Events, brauzerda `new EventSource(yo'l)`). `f: fn(web.Stream) -> Result[void]` o'z oqimida, handler va middleware tugagandan keyin ishlaydi. Sarlavhalar undan oldin ketadi, shuning uchun kirish va ruxsatni handlerning o'zida tekshiring.
- `write(matn)`, `write_bytes(baytlar)` aynan yuboradi, mijoz o'qib ulgurguncha kutadi. SSE uchun `send(matn)`, `json(qiymat)`, `event(nom, matn, id)`.
- `is_open()`: uzun sikl sharti, mijoz ketsa yoki server to'xtayotgan bo'lsa `false`. `join(mavzu)`, `leave(mavzu)`, `wait()`: `web.publish` xabarlarini mijoz ketguncha yuborib turadi, orada proksi uzib qo'ymasligi uchun 20 soniyada izoh qatori ketadi.
- `f` xato qaytarsa yoki panic bo'lsa, xato stderr'ga yoziladi, ulanish esa oxirgi bo'laksiz uziladi: mijoz javob chala ekanini biladi. Mijoz 10 soniya hech narsa o'qimasa ham uziladi.
- Oqimlar `max_sockets` hisobiga kiradi, oshsa 503. `a.call` da `f` shu zahoti oxirigacha ishlaydi, `is_open()` faqat birinchi marta `true`.

**Kirish.** `web.auth(db) -> Result[Auth]` (`web_sessions` jadvali, tokenning faqat xeshi saqlanadi).

- `login(r, raqam, &rep)`, `logout(r, &rep)`, `logout_all(raqam)`: `Result[void]`. `user(r) -> Result[int]`, kirmagan bo'lsa 401. Sessiya 90 kun, 14 kun ishlatilmasa tugaydi.
- `web.allow(kalit, marta, soniya) -> Result[void]`: oshsa 429. Hisob xotirada, qayta yoqilsa noldan. IPv6 da bitta odamda juda ko'p manzil bo'ladi, shuning uchun kalitga IP bilan birga login yoki emailni ham alohida cheklang.
- `web.keep(kalit, matn)`, `web.kept(kalit) -> Option[str]`, `web.drop(kalit)`: joriy so'rov tugaguncha eslab turiladi, boshqa so'rovlarga ko'rinmaydi. So'rovdan tashqarida va WebSocket ichida ta'siri yo'q.

**Himoya.** Boshqa saytdan kelgan o'zgartiruvchi so'rov 403 (`Sec-Fetch-Site`, `Origin` bo'yicha), `cors` dagilar bundan mustasno. `cors = ["*"]` hamma saytga ruxsat beradi, lekin cookie'siz. `X-Forwarded-For` va `X-Forwarded-Proto` ga faqat `proxies` dan kelsa ishoniladi (IP yoki CIDR, odatda shu kompyuter).

- `csp`: sahifalarga `Content-Security-Policy`. Undagi `'nonce'` o'rniga har javobda yangi belgi qo'yiladi, sahifada u `web.nonce()`: `app.csp = "default-src 'self'; script-src 'self' 'nonce'"`. Handler bu sarlavhani o'zi bersa, uniki qoladi.
- `hsts`: soniya, HTTPS javoblarida `Strict-Transport-Security`. 0 bo'lsa yuborilmaydi.

**Kuzatuv.** Har javobda `X-Request-Id` bor, `web.request_id()` shu raqam, JSON log'da ham yoziladi. Proksi yuborgan raqam faqat `proxies` dan kelsa olinadi.

- `app.metrics = true` bo'lsa, `web.metrics() -> str` so'rovlar soni va vaqti (yo'l, usul va javob sinfi bo'yicha), ishchilar, WebSocket'lar, protsessor va xotirani Prometheus matni qilib beradi. Manzilini o'zingiz ochasiz va himoyalaysiz.

**Shablonlar.** `app.templates(papka)` hamma `.html` ni (ichki papkalarda ham) o'qiydi va tekshiradi. `web.render(nom, qiymat) -> Result[str]`.

```
{% extends "base.html" %}
{% block main %}
{% for i, n in notes %}<li>{{ n.text }}</li>{% end %}
{% if user and not user.admin %}...{% else if x == 1 %}...{% else %}...{% end %}
{% include "parts/nav.html" %}   {# izoh #}
{% end %}
```

- Qiymat joyiga qarab ekranlanadi: matn, atribut, manzil (`javascript:` va `data:` o'rniga `#`, SVG `<animate>` va `<set>` ning `to`, `from`, `by` atributlari ham), CSS, `application/json`. `{{ x | raw }}` ekranlamaydi, faqat tayyor HTML uchun.
- Boshqa `<script>` va `<style>` ichida, `on*` atributlarda va qo'shtirnoqsiz atributda `{{ }}` xato.
- `{{ asset("/static/app.css") }}`: statik faylning mazmuniga bog'langan manzili, `/static/app.css?v=1f0c...`. Kodda `web.asset(manzil) -> Result[str]`. Shu `v` bilan so'ralsa, brauzer faylni bir yil qayta so'ramaydi; fayl o'zgarsa, manzil ham o'zgaradi.
- Ifoda: nom, `.maydon`, `asset(...)`, satr, son, `true false null`, `not and or`, solishtirish. Arifmetika yo'q. Yolg'on: `0`, `""`, bo'sh ro'yxat va lug'at, `null`, yo'q nom. `{{ }}` da yo'q nom xato.

**WebSocket.** `app.ws(yo'l, f)`, `f: fn(web.Req, S, web.Socket) -> Result[void]`. Middleware ulanishdan oldin ishlaydi va `next.run` ga bergan so'rovi bilan holati `f` ga yetadi, `Origin` shu sayt yoki `cors` dan bo'lishi kerak.

- `ws.recv() -> Option[str]` (`none`: yopildi), `ws.send(matn)`, `ws.json(qiymat)`, `ws.is_open()`, `ws.close()`. `f` tugasa, ulanish yopiladi: `ok` 1000, 400..499 kodli xato 1008 va matni bilan, boshqasi va panic 1011 (aslisi stderr'ga).
- `ws.join(mavzu)`, `ws.leave(mavzu)`; `web.publish(mavzu, matn)` istalgan oqimdan, kutmaydi.
- Har ulanish o'z oqimida ishlaydi. Mijoz 20 soniya jim tursa, unga ping yuboriladi.
- `app.max_sockets` (1000, oshsa 503), `app.max_message` (65536 bayt). Navbati 1 MB dan oshgan sekin mijoz uziladi. Server to'xtaganda 1001 bilan yopiladi.

`Server`, `Db` va `Channel` qiymat semantikasidan istisno: nusxalari bitta narsani ko'rsatadi. `close()` dan keyin ishlatish xavfsiz: xato yoki panic bo'ladi.

### 9.11. `memo`

Shu dastur ichidagi umumiy xotira: matn kaliti, matn qiymati va muddat. Hamma oqim bitta joyni ko'radi, bazaga va boshqa serverlarga aloqasi yo'q.

- `get(kalit) -> Option[str]`, `put(kalit, qiymat, soniya)` (0: muddatsiz), `remove(kalit) -> bool`, `clear()`.
- `claim(kalit, qiymat, soniya) -> bool` faqat kalit band bo'lmasa yozadi: bir vaqtda chaqirganlardan bittasi `true` oladi. `remove_if(kalit, qiymat)` faqat qiymati shu bo'lsa o'chiradi. Ikkalasi birga oddiy qulf bo'ladi.
- `add(kalit, n, soniya) -> int` sanagich, muddati birinchi qo'shishdan hisoblanadi.
- `limit(bayt)`: jami joy, boshida 64 MB. Joy tugasa, eng uzoq o'qilmaganlari o'chadi, chegaraning 1/16 qismidan katta qiymat umuman saqlanmaydi. Shuning uchun yo'qolsa qayta hisoblanadigan narsagina qo'yiladi.

### 9.12. `smtp`

```
let s = smtp.server("smtp://smtp.sayt.uz:587", "ism", "parol")
s.send("men@sayt.uz", ["ali@x.uz"], "Subject: Salom\n\nXat matni")?
```

- Tizimdagi `libcurl` ishlatiladi. `smtp://` STARTTLS bilan, `smtps://` boshidan shifrlangan. Shifrlash shart va sertifikat tekshiriladi; `s.tls = false` faqat shu kompyuterdagi server uchun. `s.timeout` bitta xatga, boshida 30 soniya.
- Tayyor xat matnini yuboradi: sarlavhalar va kodlash chaqiruvchining ishi. Qator oxirlari CRLF ga o'tkaziladi, bitta nuqtali qator buzilmaydi.
- Xato kodi serverning javobi: 5xx bo'lsa, qayta yuborish foydasiz, 0 bo'lsa, ulanib bo'lmagan.

### 9.13. `bytes`

```
let b = bytes.read("rasm.png")?
if b.starts_with(bytes.from_hex("89504e47")?) { print("PNG, eni {b.int_be(16, 4)}") }
```

- `bytes.Bytes`: har qanday baytlar, qiymat kabi nusxalanadi. Maydoni `len`.
- Yasash: `from(matn)`, `from_list(List[int])` (0..255, aks holda panic), `from_hex(s)`, `from_base64(s)` (`Result`), `from_int_le(n, hajm)`, `from_int_be(n, hajm)` (1..8 bayt), bo'shi `bytes.Bytes()`. Fayl: `read(yo'l) -> Result[Bytes]`, `write(yo'l, b) -> Result[void]`.
- Metodlar: `at(i)`, `slice(a, b)` (chegaradan chiqsa panic), `append(b)`, `find(b, qayerdan) -> Option[int]`, `starts_with(b)`, `text() -> Result[str]` (UTF-8 bo'lmasa xato), `to_list()`, `hex()`, `base64()`, `int_le(joy, hajm)`, `int_be(joy, hajm)`.
- JSON'ga aylanmaydi (E0302): `base64()` yoki `hex()` bilan bering.

### 9.14. `time`

```
let d = time.at(time.now(), "Asia/Tashkent")?
print(d.format("%d.%m.%Y %H:%M"), d.add_months(1).iso())
```

- Lahza doim Unix soniyasi (`int`). `now()`, `utc(t) -> Date`, `local(t) -> Date` (`TZ` yoki `/etc/localtime`), `at(t, zona) -> Result[Date]`. Zona: `"Asia/Tashkent"`, `"UTC"` yoki `"+05:00"`; nomlar tizimdagi `zoneinfo` dan o'qiladi.
- `Date`: `year month day hour minute second`, `weekday` (1 dushanba ... 7 yakshanba), `offset` (UTC'dan farq, soniya). O'zingiz yasaganda oxirgi beshtasini yozmasa ham bo'ladi. Yil 1..9999, undan chiqqan natija chetida to'xtaydi; oshib ketgan maydon keyingisiga o'tadi (32-yanvar 1-fevral).
- `d.unix()` (`offset` bilan), `d.unix_in(zona) -> Result[int]` (`offset` qaralmaydi; ikki marta kelgan soatning birinchisi, tushib qolgan soat oldinga suriladi).
- `d.add_days(n)`, `d.add_months(n)` (kun sig'masa oyning oxirgi kuni): soat va `offset` o'zgarmaydi, yozgi vaqtli zonada keyin `unix_in(zona)` oling. `days_between(a, b)` kalendar kunlari.
- `d.format(qolip)`: `%Y %m %d %H %M %S`, `%e` (nolsiz kun), `%B %b` (oy), `%A %a` (hafta kuni), `%j`, `%z`, `%F`, `%T`, `%%`. Nomlar o'zbekcha. `d.iso()`: `2027-01-31T15:04:05+05:00`.
- `parse(matn) -> Result[Date]`: ISO ko'rinishi, vaqtsiz ham. `parse_as(matn, qolip)`: `%Y %m %d %H %M %S %z`, `%Y` shart.
- `duration(soniya)`: `2 soat 5 daqiqa`.

### 9.15. `csv`

- `parse(matn) -> Result[List[List[str]]]` (RFC 4180; bo'sh qator `[]`), `records(matn) -> Result[List[Map[str, str]]]` (birinchi qator ustun nomlari), `format(qatorlar) -> str`. Boshqa ajratuvchi: `parse_sep records_sep format_sep` (`";"`, `"\t"`).
- Xato qator raqami bilan keladi. Fayl boshidagi BOM tashlanadi.

### 9.16. `math`, `random`

- `math`: `pi tau e`, `exp log log2 log10 tan asin acos atan atan2(y, x) sinh cosh tanh cbrt hypot round trunc is_nan is_inf`, `fixed(x, n) -> str` (nuqtadan keyin `n` raqam), `clamp(x, past, yuqori)`, `gcd(a, b)`.
- `random`: `range(a, b)` (`b` kirmaydi), `random()` (0 dan 1 gacha), `chance(p)`, `choice(xs) -> Option[T]`, `shuffle(&xs)`, `sample(xs, n)`, `seed(n)` (shu oqimda bir xil ketma-ketlik). Parol va token uchun emas: u yerda `crypto.token()`.

### 9.17. `regex`

- `compile(naqsh) -> Result[Regex]`, `escape(s)` (matnni harfma-harf qidirish uchun). Naqshni xom satrda yozing: oddiy satrda `{}` va `\` boshqa ma'noda.
- Metodlar: `test(s) -> bool`, `find(s) -> Option[Match]`, `find_all(s)`, `replace(s, with)` (`$1`, `${1}`, `$0`, `$$`), `replace_with(s, fn(Match) -> str)`, `split(s)`.
- `Match { text, start, end, groups: List[Option[str]] }`: joy bayt hisobida, `groups[0]` birinchi qavs, qatnashmagan guruh `none`.
- Yozuv Python'nikiga yaqin: `. [a-z] [^a-z] \d \w \s \b ^ $ | ( ) (?: ) * + ? {n,m}` va dangasa shakllari (`*?`), bayroqlar faqat boshida: `(?i)`, `(?s)`, `(?m)`. `\d`, `\w`, `\b` faqat ASCII harflarni biladi. `$` faqat matnning eng oxiri.
- `test` va `find` vaqti matn uzunligiga proporsional: yomon naqsh ham dasturni qotirmaydi. Shuning uchun `\1` havolasi va `(?=` kabi qarashlar yo'q. `find_all`, `replace` va `split` esa `a.*b|a` kabi naqshda uzun matnda kvadrat vaqt olishi mumkin.

## 10. Asboblar

- `raven FAYL.rv [argumentlar]` dasturni ishga tushiradi, `raven run FAYL.rv` ham shu. Tanlovlar (`--debug`, `--sanitize`, `--native`) fayl nomidan oldin, undan keyingi hamma narsa dasturga beriladi.
- Yig'ilgan dastur `$XDG_CACHE_HOME/raven` yoki `~/.cache/raven` da saqlanadi (256 MB gacha), keyingi safar C kompilyatori ishlamaydi. Kod, modul, tanlov, `raven` yoki C kompilyatori o'zgarsa, qaytadan yig'iladi. `extern "C"` li dastur, `--sanitize` va `RAVEN_CFLAGS` bilan yig'ilgani saqlanmaydi. Papkani istalgan payt o'chirsa bo'ladi.
- `--native`: shu kompyuter protsessorining hamma buyruqlari ishlatiladi (`-march=native`). Sonli sikllar tezlashishi mumkin, dastur boshqa kompyuterda ishlamasligi mumkin. `float` natijasi o'zgarmaydi: `a * b + c` doim ikki marta yaxlitlanadi.
- Dastur xotirani ichiga joylangan mimalloc'dan oladi. `--debug`, `--sanitize` va `-static` da tizimning `malloc` i qoladi.
- `raven run --watch FAYL.rv [argumentlar]`: shu fayl yoki u import qilgan `.rv` o'zgarsa, dastur qayta quriladi va qayta yonadi. Yig'ish `--debug` dagidek. Kodda xato bo'lsa, eski dastur ishlayveradi. Dasturga `SIGTERM` beriladi, 5 soniyada tugamasa, majburan to'xtatiladi. Xotiradagi holat yo'qoladi. Boshqa fayllar (baza, `.h`) kuzatilmaydi, lekin `web` bu rejimda shablonlarni har safar yangi o'qiydi va 500 sahifasida asl xatoni ko'rsatadi.
- Fayl `#!/usr/bin/env raven` qatori bilan boshlanishi mumkin. Unda fayl `chmod +x` dan keyin o'zi ishga tushadi, nomi `.rv` bilan tugashi shart emas.
- `raven fmt FAYL|PAPKA..` fayllarni joyida formatlaydi, `raven fmt -` stdin'dan stdout'ga. `--check` hech narsa yozmaydi: farqli fayllar nomini chiqaradi, kod 1.
- Formatter chekinish (4 bo'shliq), bo'shliqlar va bo'sh qatorlarni tartiblaydi. Qator bo'linishi va izohlar o'zgarmaydi. Natija qayta o'qilib, tokenlari solishtiriladi; farq chiqsa E0115 beriladi va fayl o'zgarmaydi.
- `raven test [FAYL|PAPKA..]`: fayllardagi `test "nom" { ... }` bloklarini ishga tushiradi (papkadagi hamma `.rv`, hech narsa berilmasa joriy papka). Blok yuqori darajada yoziladi va `Result[void]` qaytaradigan funksiya kabi: ichida `?` ishlaydi, xato qaytsa test yiqiladi. Har test alohida jarayonda, bir nechtasi parallel: panic, `os.exit` yoki qotish faqat o'sha testni yiqitadi. `--only MATN` nomida shu matn borlarini, `--timeout SONIYA` (odatda 30) bitta testning vaqtini belgilaydi, `--sanitize` ham bo'ladi. Kod: 0 hammasi o'tdi, 1 yiqilgani bor, 2 test topilmadi. Boshqa buyruqlarda test bloklari tekshiriladi, lekin dasturga kirmaydi.
- Xabarsiz `assert(a == b)` (`!= < <= > >=` ham) bajarilmasa, ikkala qiymat ko'rsatiladi.
- `raven check --json FAYL.rv`: xatolar stdout'ga JSON ro'yxat bo'lib chiqadi: `code message file line col len` va bor bo'lsa `fix` (`line col len text`: shu joydagi matnni `text` ga almashtirish taklifi). Xato bo'lmasa `[]`, kod 0.
- `raven docs`: butun til va kutubxona bitta qisqa matnda (`docs/QISQA.md`).
- `raven lsp`: stdio orqali til serveri (LSP). Xatolar, hover, ta'rifga o'tish, tugallash, fayl tarkibi va formatlash. Dasturni ishga tushirmaydi.

## 11. v1 da yo'q

Meros, foydalanuvchi trait'lari, makros, async/await, borrow checker, JIT, tuple, istisnolar (exceptions), paket reyestri, Python interop.
