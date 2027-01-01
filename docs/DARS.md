# Raven darsi: noldan bot va saytgacha

Bu dars dasturlashni endi boshlayotganlarga ham, Python yoki PHP bilganlarga ham mos. Boblarni tartib bilan o'qing. Har bir kodni o'zingiz yozib, ishga tushiring, keyin mashqni bajaring va javobni oching.

Darsdagi kodlar testlarda avtomatik ishga tushiriladi, ostidagi natijalar haqiqiy.

| Qism | Boblar |
|---|---|
| Asoslar | [1. Boshlash](#1-boshlash) · [2. O'zgaruvchilar](#2-ozgaruvchilar-va-tiplar) · [3. Satrlar](#3-satrlar) · [4. Shartlar](#4-shartlar) · [5. Sikllar](#5-sikllar) · [6. Funksiyalar](#6-funksiyalar) |
| Ma'lumotlar | [7. Ro'yxat](#7-royxat-list) · [8. Lug'at](#8-lugat-map) · [9. Struct](#9-struct-va-metodlar) · [10. Enum](#10-enum-va-match) |
| Xatolar | [11. Option va Result](#11-option-va-result) |
| Katta dastur | [12. Generiklar](#12-generiklar) · [13. Modullar](#13-modullar) · [14. Fayllar](#14-fayllar-va-buyruq-qatori) |
| Amaliyot | [15. JSON](#15-json) · [16. SQLite](#16-sqlite) · [17. HTTP](#17-http-server-va-mijoz) |
| Sayt | [18. Birinchi sayt](#18-birinchi-sayt) · [19. Kirish va fayllar](#19-kirish-parol-va-fayl-yuklash) · [20. Jonli aloqa](#20-jonli-aloqa) · [21. Serverga chiqarish](#21-serverga-chiqarish) |
| Oqim va bot | [22. Oqimlar](#22-oqimlar) · [23. Telegram bot](#23-telegram-bot) |
| C va o'yin | [24. C kutubxonalari](#24-c-kutubxonalari-va-oyin) |
| Ilova | [Ko'p uchraydigan xatolar](#kop-uchraydigan-xatolar) · [Python bilan solishtirish](#python-bilan-solishtirish) |

---

## 1. Boshlash

O'rnatish (Linux), loyiha papkasida:

```
./install.sh
```

`dars.rv` faylini yarating:

```raven
fn main() {
    print("Salom, dunyo!")
}
```

```text
Salom, dunyo!
```

Ishga tushiring:

```
raven dars.rv
```

- Dastur `main` funksiyasidan boshlanadi.
- `{ }` ichidagi qatorlar birga bajariladi. Qator oxirida `;` yozilmaydi.
- `//` dan keyingi matn izoh, u bajarilmaydi.

`print` bir nechta qiymatni probel bilan ajratib chiqaradi:

```raven
fn main() {
    // Bu izoh
    print("Yosh:", 20)
    print(1, 2.5, true)
}
```

```text
Yosh: 20
1 2.5 true
```

Kerakli buyruqlar:

| Buyruq | Vazifasi |
|---|---|
| `raven dars.rv` | ishga tushirish |
| `raven run --watch dars.rv` | fayl saqlanganda o'zi qayta ishga tushirish |
| `raven check dars.rv` | ishga tushirmasdan xatolarni tekshirish |
| `raven fmt dars.rv` | kodni chiroyli formatlash |
| `raven test` | papkadagi testlarni ishga tushirish (22-bo'lim) |
| `raven docs` | butun til bitta qisqa matnda: AI yordamchiga bersangiz, u Raven'da yoza oladi |
| `raven build dars.rv -o dars` | alohida dastur yasash, keyin `./dars` |

**Mashq.** Ismingiz va shahringizni ikki qatorda chiqaring.

<details><summary>Javob</summary>

```raven
fn main() {
    print("Ism: Ali")
    print("Shahar: Toshkent")
}
```

</details>

---

## 2. O'zgaruvchilar va tiplar

`let` o'zgarmaydigan, `var` o'zgaradigan qiymat yaratadi.

```raven
fn main() {
    let name = "Ali"
    var age = 20
    age += 1
    print(name, age)
}
```

```text
Ali 21
```

Avval `let` yozing. Qiymat haqiqatan o'zgarishi kerak bo'lsa, `var` ga o'ting. `let` ni o'zgartirsangiz, dastur ishga tushmasdan xato chiqadi:

```raven xato
fn main() {
    let age = 20
    age = 21
}
```

```text
xato[E0401]: `age` ni o'zgartirib bo'lmaydi: u `var` bilan e'lon qilinmagan
 --> dars.rv:3:5
  |
3 |     age = 21
  |     ^^^

1 ta xato topildi
```

Asosiy tiplar:

| Tip | Misol | Ma'nosi |
|---|---|---|
| `int` | `42`, `1_000_000` | butun son |
| `float` | `3.14` | kasr son |
| `bool` | `true`, `false` | rost yoki yolg'on |
| `str` | `"matn"` | satr |

Tipni odatda kompilyator o'zi topadi. Xohlasangiz, yozish mumkin: `let price: float = 9.5`.

Arifmetika:

```raven
fn main() {
    print(7 + 2, 7 - 2, 7 * 2)
    print(7 / 2, 7 % 2)
    print(7.0 / 2.0)
    print(pow(2.0, 10.0), sqrt(81.0))
}
```

```text
9 5 14
3 1
3.5
1024.0 9.0
```

`int` larni bo'lsangiz, natija ham butun bo'ladi: `7 / 2` bu `3`. `%` qoldiqni beradi.

`int` va `float` o'zi aralashmaydi, aylantirishni siz yozasiz:

```raven
fn main() {
    let count = 3
    let price = 2.5
    print(float(count) * price)
    print(int(7.9))
    print(str(count) + " ta")
}
```

```text
7.5
7
3 ta
```

**Mashq.** Radiusi `5.0` bo'lgan doira yuzini hisoblang (`3.14159 * r * r`).

<details><summary>Javob</summary>

```raven
fn main() {
    let r = 5.0
    print(3.14159 * r * r)
}
```

```text
78.53975
```

</details>

---

## 3. Satrlar

Satr ichida `{ }` yozilsa, qiymati o'rniga qo'yiladi:

```raven
fn main() {
    let name = "Vali"
    let age = 30
    print("{name} keyingi yil {age + 1} yoshga to'ladi")
    print("Qavsning o'zi: \{ \}")
    print("Birinchi\nIkkinchi")
}
```

```text
Vali keyingi yil 31 yoshga to'ladi
Qavsning o'zi: { }
Birinchi
Ikkinchi
```

Ko'p ishlatiladigan metodlar:

```raven
fn main() {
    let s = "  Olma, Anor, Uzum  ".trim()
    print(s.upper())
    print(s.contains("Anor"), s.starts_with("Uzum"))
    print(s.replace("Anor", "Nok"))
    print(s.split(", "))
    print("-".repeat(10))
}
```

```text
OLMA, ANOR, UZUM
true false
Olma, Nok, Uzum
["Olma", "Anor", "Uzum"]
----------
```

Satrlar o'zgarmaydi: `upper` yoki `replace` yangi satr qaytaradi.

`len` belgini emas, baytni sanaydi. Belgilar kerak bo'lsa, `chars()` ishlating:

```raven
fn main() {
    let s = "ўзбек"
    print(s.len, s.chars().len)
    print(s.chars())
    print("Raven".slice(0, 3))
}
```

```text
10 5
["ў", "з", "б", "е", "к"]
Rav
```

SQL, JSON yoki HTML kabi matnni uchta qo'shtirnoq ichida yozing. Unda `\` ham, `{ }` ham oddiy belgi, umumiy chekinish esa olib tashlanadi:

```raven
fn main() {
    let q = """
        select id, name
        from users
        where name = "Ali"
        """
    print(q)
    print("""{"id": 1}""")
}
```

```text
select id, name
from users
where name = "Ali"
{"id": 1}
```

Foydalanuvchidan o'qish. `input()` bitta qatorni beradi, `or_else` esa kiritish tugagan yoki son noto'g'ri bo'lgandagi zaxira qiymat (to'liq izohi 11-bobda):

```raven kirish=Ali|20
fn main() {
    print("Ismingiz?")
    let name = input().or_else("mehmon")
    print("Yoshingiz?")
    let age = input().or_else("").trim().to_int().or_else(0)
    print("Salom, {name}! 10 yildan keyin {age + 10} yoshda bo'lasiz.")
}
```

`Ali` va `20` kiritilganda:

```text
Ismingiz?
Yoshingiz?
Salom, Ali! 10 yildan keyin 30 yoshda bo'lasiz.
```

**Mashq.** `"olma"` so'zini teskari chiqaring. Yo'l: `chars()`, `reverse()`, `join("")`.

<details><summary>Javob</summary>

```raven
fn main() {
    var letters = "olma".chars()
    letters.reverse()
    print(letters.join(""))
}
```

```text
amlo
```

</details>

---

## 4. Shartlar

```raven
fn main() {
    let score = 75
    if score >= 90 {
        print("a'lo")
    } else if score >= 60 {
        print("yaxshi")
    } else {
        print("qayta topshiring")
    }
}
```

```text
yaxshi
```

- Solishtirish: `==`, `!=`, `<`, `<=`, `>`, `>=`.
- Bog'lash: `and`, `or`, `not`.
- Shart faqat `bool` bo'ladi. `if count { }` xato, `if count > 0 { }` yozing.

`if` qiymat ham beradi:

```raven
fn main() {
    let age = 17
    let has_ticket = true
    let label = if age >= 18 { "katta" } else { "bola" }
    print(label)
    if has_ticket and not (age < 7) {
        print("kirish mumkin")
    }
}
```

```text
bola
kirish mumkin
```

**Mashq.** Yil kabisa ekanini aniqlang: 4 ga bo'linadi, lekin 100 ga bo'linmaydi, yoki 400 ga bo'linadi.

<details><summary>Javob</summary>

```raven
fn main() {
    let year = 2028
    let leap = year % 4 == 0 and year % 100 != 0 or year % 400 == 0
    print(year, if leap { "kabisa" } else { "oddiy" })
}
```

```text
2028 kabisa
```

</details>

---

## 5. Sikllar

`0..5` da 5 kirmaydi, `1..=5` da kiradi:

```raven
fn main() {
    for i in 0..5 { print(i) }
    var sum = 0
    for i in 1..=5 { sum += i }
    print("yig'indi:", sum)
}
```

```text
0
1
2
3
4
yig'indi: 15
```

Ro'yxatni aylanish, tartib raqami bilan ham mumkin:

```raven
fn main() {
    let fruits = ["olma", "anor", "uzum"]
    for f in fruits { print(f) }
    for i, f in fruits { print("{i + 1}. {f}") }
}
```

```text
olma
anor
uzum
1. olma
2. anor
3. uzum
```

`while` shart rost bo'lguncha takrorlaydi. `break` siklni to'xtatadi, `continue` keyingi aylanishga o'tadi:

```raven
fn main() {
    var n = 100
    while n > 1 { n /= 3 }
    print(n)

    for i in 1..20 {
        if i % 2 == 0 { continue }
        if i > 7 { break }
        print(i)
    }
}
```

```text
1
1
3
5
7
```

**Mashq (FizzBuzz).** 1 dan 15 gacha: 3 ga bo'linsa `Fizz`, 5 ga bo'linsa `Buzz`, ikkalasiga bo'linsa `FizzBuzz`, aks holda sonning o'zi.

<details><summary>Javob</summary>

```raven
fn main() {
    for i in 1..=15 {
        if i % 15 == 0 {
            print("FizzBuzz")
        } else if i % 3 == 0 {
            print("Fizz")
        } else if i % 5 == 0 {
            print("Buzz")
        } else {
            print(i)
        }
    }
}
```

```text
1
2
Fizz
4
Buzz
Fizz
7
8
Fizz
Buzz
11
Fizz
13
14
FizzBuzz
```

</details>

---

## 6. Funksiyalar

Parametr tiplari va qaytish tipi yoziladi. Qiymat qaytarmasa, `->` kerak emas:

```raven
fn area(w: int, h: int) -> int {
    return w * h
}

fn hello(name: str) {
    print("Salom, {name}!")
}

fn main() {
    print(area(3, 4))
    hello("Ali")
}
```

```text
12
Salom, Ali!
```

Funksiya parametrni o'zgartira olmaydi. O'zgartirish kerak bo'lsa, ikki tomonda ham ochiq yoziladi: e'londa `inout`, chaqiruvda `&`:

```raven
fn add_bonus(inout score: int, bonus: int) {
    score += bonus
}

fn main() {
    var score = 10
    add_bonus(&score, 5)
    print(score)
}
```

```text
15
```

Funksiya o'zini chaqira oladi (rekursiya), boshqa funksiyaga argument ham bo'la oladi:

```raven
fn factorial(n: int) -> int {
    if n <= 1 { return 1 }
    return n * factorial(n - 1)
}

fn double(x: int) -> int { return x * 2 }

fn apply(f: fn(int) -> int, x: int) -> int { return f(x) }

fn main() {
    print(factorial(10))
    print(apply(double, 21))
}
```

```text
3628800
42
```

Nomsiz funksiya (closure) joyida yoziladi va tashqi o'zgaruvchilarni ko'radi:

```raven
fn adder(n: int) -> fn(int) -> int {
    return fn(x: int) -> int { return x + n }
}

fn main() {
    let add10 = adder(10)
    print(add10(5))

    var words = ["olma", "uzum", "nok"]
    words.sort_by(fn(a, b) => a.len < b.len)
    print(words)
}
```

```text
15
["nok", "olma", "uzum"]
```

`=>` dan keyin bitta ifoda yoziladi va u natija bo'ladi. `sort_by` qanday funksiya kutishi ma'lum, shuning uchun `a` va `b` ning tipini yozish shart emas.

Closure tashqi o'zgaruvchining yaratilgan paytdagi nusxasini oladi. Ichida uni o'zgartirib bo'lmaydi, natijani `return` bilan qaytaring.

**Mashq.** Son tub ekanini aniqlaydigan `is_prime(n: int) -> bool` yozing va 30 gacha tub sonlarni chiqaring.

<details><summary>Javob</summary>

```raven
fn is_prime(n: int) -> bool {
    if n < 2 { return false }
    var d = 2
    while d * d <= n {
        if n % d == 0 { return false }
        d += 1
    }
    return true
}

fn main() {
    var found: List[int] = []
    for n in 1..=30 {
        if is_prime(n) { found.push(n) }
    }
    print(found)
}
```

```text
[2, 3, 5, 7, 11, 13, 17, 19, 23, 29]
```

</details>

---

## 7. Ro'yxat (List)

```raven
fn main() {
    var nums = [5, 3, 8]
    nums.push(1)
    print(nums, nums.len)
    print(nums[0], nums[nums.len - 1])
    nums[0] = 50
    nums.sort()
    print(nums)
    print(nums.contains(8), nums.slice(1, 3))
    print(nums.pop())
}
```

```text
[5, 3, 8, 1] 4
5 1
[1, 3, 8, 50]
true [3, 8]
some(50)
```

- Indeks 0 dan boshlanadi. `len` maydon, qavssiz yoziladi.
- `pop()` ro'yxat bo'sh bo'lishi mumkinligi uchun `some(50)` qaytaradi. Bu 11-bobda.
- Bo'sh ro'yxatga tip kerak: `var xs: List[int] = []`.

Yo'q indeksga murojaat dasturni to'xtatadi va qatorini aytadi:

```raven
fn main() {
    let nums = [1, 2, 3]
    print(nums[5])
}
```

```text
panic: indeks chegaradan tashqarida: 5, uzunlik 3
dars.rv:3
```

Indeks borligiga ishonchingiz komil bo'lmasa: `nums.get(5).or_else(0)`.

**Nusxa mustaqil.** Python'dan farqi shu: `b` o'zgarsa, `a` o'zgarmaydi.

```raven
fn main() {
    let a = [1, 2]
    var b = a
    b.push(3)
    print(a, b)
}
```

```text
[1, 2] [1, 2, 3]
```

O'z tartibingiz bilan saralash. Funksiya "birinchisi oldin turadimi?" degan savolga javob beradi:

```raven
fn shorter(a: str, b: str) -> bool { return a.len < b.len }

fn main() {
    var words = ["tarvuz", "nok", "olma"]
    words.sort_by(shorter)
    print(words)
}
```

```text
["nok", "olma", "tarvuz"]
```

Siklsiz ishlash. Har biriga bitta elementni oladigan funksiya beriladi:

```raven
fn main() {
    let prices = [1200, 800, 3000]
    print(prices.map(fn(p) => p / 100))
    print(prices.filter(fn(p) => p > 1000))
    print(prices.find(fn(p) => p < 1000), prices.last())
    print(prices.any(fn(p) => p > 5000), prices.all(fn(p) => p > 0), prices.count(fn(p) => p > 1000))
}
```

```text
[12, 8, 30]
[1200, 3000]
some(800) some(3000)
false true 2
```

**Mashq.** `[4, 9, 2, 7]` ning eng kattasi, yig'indisi va o'rtachasini toping.

<details><summary>Javob</summary>

```raven
fn main() {
    let xs = [4, 9, 2, 7]
    var top = xs[0]
    var sum = 0
    for x in xs {
        top = max(top, x)
        sum += x
    }
    print(top, sum, float(sum) / float(xs.len))
}
```

```text
9 22 5.5
```

</details>

---

## 8. Lug'at (Map)

Kalit bo'yicha qiymat saqlaydi (Python'dagi `dict`, PHP'dagi assotsiativ massiv):

```raven
fn main() {
    var prices = {"non": 4000, "sut": 12000}
    prices["choy"] = 25000
    prices["non"] += 500
    print(prices["non"], prices.len)
    print(prices.has("qand"), prices.get_or("qand", 0))
    prices.remove("sut")
    for name, price in prices { print("{name}: {price} so'm") }
}
```

```text
4500 3
false 0
non: 4500 so'm
choy: 25000 so'm
```

Kalitlar qo'shilgan tartibda turadi. Yo'q kalitni `prices["qand"]` deb so'rash dasturni to'xtatadi, shuning uchun `get_or` qulay.

Eng ko'p uchraydigan ish, sanash:

```raven
fn main() {
    let text = "olma anor olma uzum anor olma"
    var counts: Map[str, int] = {}
    for word in text.split(" ") {
        counts.add(word, 1)
    }
    print(counts)
}
```

```text
{"olma": 3, "anor": 2, "uzum": 1}
```

`add` kalit bo'lmasa noldan boshlaydi: `counts.add(word, 1)` bu `counts[word] = counts.get_or(word, 0) + 1` ning qisqasi va tezrog'i.

**Mashq.** `"banan"` so'zida har harf necha marta uchrashini sanang.

<details><summary>Javob</summary>

```raven
fn main() {
    var counts: Map[str, int] = {}
    for c in "banan".chars() { counts[c] = counts.get_or(c, 0) + 1 }
    print(counts)
}
```

```text
{"b": 1, "a": 2, "n": 2}
```

</details>

---

## 9. Struct va metodlar

Bir-biriga tegishli ma'lumotlarni bitta tipga yig'adi:

```raven
struct Account {
    owner: str
    balance: int
}

fn Account.info(self) -> str {
    return "{self.owner}: {self.balance} so'm"
}

fn Account.deposit(inout self, amount: int) {
    self.balance += amount
}

fn main() {
    var acc = Account(owner: "Ali", balance: 1000)
    acc.deposit(500)
    print(acc.info())
    print(acc)
}
```

```text
Ali: 1500 so'm
Account(owner: "Ali", balance: 1500)
```

- Yaratishda maydonlar nomi bilan beriladi.
- `self` faqat o'qiydi, `inout self` o'zgartira oladi. O'zgartirish uchun obyekt `var` bo'lishi kerak.
- Struct ham nusxalanadi: `var b = acc` dan keyin ikkalasi mustaqil.

Maydonga boshlang'ich qiymat yozilsa, uni har safar berish shart emas:

```raven
struct Letter {
    to: str
    subject: str = "Mavzusiz"
    cc: List[str] = []
}

fn main() {
    print(Letter(to: "ali@example.com"))
}
```

```text
Letter(to: "ali@example.com", subject: "Mavzusiz", cc: [])
```

**Mashq.** `Cart` (savat) yozing: `add(name, price)` va `total()` metodlari bo'lsin.

<details><summary>Javob</summary>

```raven
struct Item {
    name: str
    price: int
}

struct Cart { items: List[Item] }

fn Cart.add(inout self, name: str, price: int) {
    self.items.push(Item(name: name, price: price))
}

fn Cart.total(self) -> int {
    var sum = 0
    for i in self.items { sum += i.price }
    return sum
}

fn main() {
    var cart = Cart(items: [])
    cart.add("non", 4000)
    cart.add("sut", 12000)
    print(cart.total())
}
```

```text
16000
```

</details>

---

## 10. Enum va match

Enum "shulardan bittasi" degani. Har variant o'z ma'lumotini olib yura oladi:

```raven
enum Payment {
    cash
    card(str)
    debt(str, int)
}

fn describe(p: Payment) -> str {
    return match p {
        cash => "naqd"
        card(number) => "karta: {number}"
        debt(who, days) => "{who}, {days} kunga qarz"
    }
}

fn main() {
    print(describe(Payment.cash))
    print(describe(Payment.card("8600...")))
    print(describe(Payment.debt("Vali", 10)))
}
```

```text
naqd
karta: 8600...
Vali, 10 kunga qarz
```

`match` hamma variantni qamrashi shart. Bittasini unutsangiz, kompilyator aytadi:

```raven xato
enum Light {
    red
    green
}

fn main() {
    let l = Light.red
    match l {
        red => print("to'xta")
    }
}
```

```text
xato[E0504]: `match` to'liq emas: `green` holati yo'q
 --> dars.rv:8:11
  |
8 |     match l {
  |           ^

1 ta xato topildi
```

Son va satr bilan ham ishlaydi, `_` "qolgan hammasi" degani:

```raven
fn main() {
    let day = 6
    let name = match day {
        6 => "shanba"
        7 => "yakshanba"
        _ => "ish kuni"
    }
    print(name)
}
```

```text
shanba
```

**Mashq.** `Shape` enum: `circle(float)` va `rect(float, float)`. Yuzini qaytaradigan funksiya yozing.

<details><summary>Javob</summary>

```raven
enum Shape {
    circle(float)
    rect(float, float)
}

fn area(s: Shape) -> float {
    return match s {
        circle(r) => 3.14 * r * r
        rect(w, h) => w * h
    }
}

fn main() {
    print(area(Shape.circle(2.0)), area(Shape.rect(3.0, 4.0)))
}
```

```text
12.56 12.0
```

</details>

---

## 11. Option va Result

Raven'da `null` ham, `try/catch` ham yo'q. O'rniga ikkita tip bor:

- `Option[T]`: qiymat **bor** (`some(x)`) yoki **yo'q** (`none`).
- `Result[T]`: ish **bajarildi** (`ok(x)`) yoki **xato** (`err("sabab")`).

Kompilyator ularni tekshirmasdan ishlatishga yo'l qo'ymaydi.

```raven
fn main() {
    let good = "42".to_int()
    let bad = "salom".to_int()
    print(good, bad)
    print(bad.or_else(0))
    match good {
        some(n) => print("son: {n}")
        none => print("son emas")
    }
}
```

```text
some(42) none
0
son: 42
```

Faqat "bor" holati kerak bo'lsa, `if` ichida oching. `while` esa qiymat bor ekan aylanadi:

```raven
fn main() {
    if some(n) = "42".to_int() {
        print("son: {n}")
    }

    var queue = ["a", "b"]
    while some(job) = queue.pop() {
        print("ish: {job}")
    }
}
```

```text
son: 42
ish: b
ish: a
```

O'z funksiyangizda:

```raven
fn divide(a: int, b: int) -> Result[int] {
    if b == 0 { return err("nolga bo'lib bo'lmaydi") }
    return ok(a / b)
}

fn main() {
    for b in [2, 0] {
        match divide(10, b) {
            ok(x) => print("natija: {x}")
            err(e) => print("xato: {e.message}")
        }
    }
}
```

```text
natija: 5
xato: nolga bo'lib bo'lmaydi
```

**`?` belgisi** "xato bo'lsa, shu yerdan qaytar, bo'lmasa qiymatini ber" degani. Uzun tekshiruvlar o'rniga bitta belgi:

```raven
fn parse_age(text: str) -> Result[int] {
    let n = text.to_int().or_err("'{text}' son emas")?
    if n < 0 { return err("yosh manfiy") }
    return ok(n)
}

fn total_age(a: str, b: str) -> Result[int] {
    return ok(parse_age(a)? + parse_age(b)?)
}

fn main() -> Result[void] {
    print(total_age("20", "30")?)
    print(total_age("20", "abc")?)
    print("bu qatorga yetib kelmaydi")
    return ok()
}
```

```text
50
xato: 'abc' son emas
```

`or_err("sabab")` `Option` ni `Result` ga aylantiradi, shunda `?` ishlatsa bo'ladi.

`main` xato qaytarsa, xabar ekranga chiqadi va dastur 1 kodi bilan tugaydi.

| Usul | Qachon |
|---|---|
| `match` | ikkala holatda ham ish bor |
| `if some(x) = ...` | faqat qiymat bor bo'lganda ish bor |
| `or_else(x)` | zaxira qiymat yetarli |
| `?` | xatoni chaqirgan funksiya hal qilsin |
| `unwrap()` | bo'lmasligi mumkin emas, bo'lsa dastur to'xtasin |

**Mashq.** `first_even(xs: List[int]) -> Option[int]` yozing: birinchi juft son yoki `none`.

<details><summary>Javob</summary>

```raven
fn first_even(xs: List[int]) -> Option[int] {
    for x in xs {
        if x % 2 == 0 { return some(x) }
    }
    return none
}

fn main() {
    print(first_even([3, 7, 8, 10]), first_even([1, 3]))
}
```

```text
some(8) none
```

</details>

---

## 12. Generiklar

Bitta funksiya har xil tip bilan ishlashi uchun `[T]` yoziladi. `T` ustida amal kerak bo'lsa, cheklov qo'shiladi: `Eq` (`==`), `Ord` (`<`, saralash), `Hash` (Map kaliti).

```raven
fn largest[T: Ord](xs: List[T]) -> Option[T] {
    if xs.len == 0 { return none }
    var top = xs[0]
    for x in xs {
        if x > top { top = x }
    }
    return some(top)
}

struct Stack[T] { items: List[T] }

fn Stack[T].push(inout self, x: T) { self.items.push(x) }

fn Stack[T].pop(inout self) -> Option[T] { return self.items.pop() }

fn main() {
    print(largest([3, 9, 4]), largest(["b", "c", "a"]))
    var s: Stack[int] = Stack(items: [])
    s.push(1)
    s.push(2)
    print(s.pop(), s.items.len)
}
```

```text
some(9) some("c")
some(2) 1
```

**Mashq.** Ro'yxatdagi takrorlarni olib tashlaydigan `unique[T: Eq]` yozing.

<details><summary>Javob</summary>

```raven
fn unique[T: Eq](xs: List[T]) -> List[T] {
    var out: List[T] = []
    for x in xs {
        if not out.contains(x) { out.push(x) }
    }
    return out
}

fn main() {
    print(unique([1, 2, 1, 3, 2]), unique(["a", "a"]))
}
```

```text
[1, 2, 3] ["a"]
```

</details>

---

## 13. Modullar

Dastur kattalashsa, fayllarga bo'linadi. Har `.rv` fayl modul. `matn.rv`:

```raven fayl=matn.rv
fn title(s: str) -> str { return _line(s.len) + "\n" + s + "\n" + _line(s.len) }

fn _line(n: int) -> str { return "=".repeat(n) }
```

Yonidagi `dars.rv`:

```raven
import matn

fn main() {
    print(matn.title("Hisobot"))
}
```

```text
=======
Hisobot
=======
```

- Modul ichidagi narsa doim nomi bilan chaqiriladi: `matn.title`.
- `_` bilan boshlangan nom faqat o'z faylida ko'rinadi.
- Papkadagi fayl: `import lib/matn`. Boshqa nom berish: `import lib/matn as m`.
- Tayyor kutubxona loyiha ildizidagi `vendor/` papkasiga qo'yiladi: `vendor/astra/app.rv` istalgan fayldan `import astra/app` bilan olinadi.
- Tayyor modullar: `fs`, `os`, `json`, `http`, `sqlite`, `sql`, `crypto`, `web`.

---

## 14. Fayllar va buyruq qatori

Bu misol va keyingilari fayl yaratadi, bo'sh papkada ishga tushirgan ma'qul.

```raven
import fs

fn main() -> Result[void] {
    fs.write("eslatma.txt", "non\nsut\n")?
    fs.append("eslatma.txt", "choy\n")?
    for i, line in fs.read("eslatma.txt")?.trim().split("\n") {
        print("{i + 1}) {line}")
    }
    print(fs.exists("eslatma.txt"))
    fs.remove("eslatma.txt")?
    match fs.read("yoq.txt") {
        ok(text) => print(text)
        err(e) => print("o'qilmadi: {e.message}")
    }
    return ok()
}
```

```text
1) non
2) sut
3) choy
true
o'qilmadi: yoq.txt: No such file or directory
```

Buyruq qatoridagi so'zlar `args()` da, muhit o'zgaruvchilari `os.env` da keladi:

```raven arg=qo'sh|2|3
import os

fn main() {
    let a = args()
    if a.len != 3 or a[0] != "qo'sh" {
        print("Ishlatish: raven dars.rv qo'sh 2 3")
        os.exit(2)
    }
    print(a[1].to_int().or_else(0) + a[2].to_int().or_else(0))
    print(os.env("BUNDAY_YOQ").or_else("berilmagan"))
}
```

`raven dars.rv "qo'sh" 2 3`:

```text
5
berilmagan
```

### Boshqa dasturlar, sana va jadval

Kundalik ishlar uchun skript: buyruq chiqishini olish, CSV o'qish, sanani hisoblash.

```raven
import csv
import math
import os
import time

fn main() -> Result[void] {
    let r = os.capture("echo", ["salom"])?
    print(r.code, r.out.trim())

    var total: Map[str, float] = {}
    for row in csv.records("sana,nom,narx\n2027-01-30,non,4500\n2027-01-31,\"sut, 1 l\",12000.5\n")? {
        let d = time.parse(row["sana"])?
        total.add(row["nom"], row["narx"].to_float().or_err("narx noto'g'ri")?)
        print(d.format("%e-%B, %A"), row["nom"], "keyingi to'lov", d.add_months(1).format("%d.%m.%Y"))
    }
    for name, sum in total { print(name, math.fixed(sum, 2)) }
    eprint("tayyor")
    return ok()
}
```

```text
0 salom
30-yanvar, shanba non keyingi to'lov 28.02.2027
31-yanvar, yakshanba sut, 1 l keyingi to'lov 28.02.2027
non 4500.00
sut, 1 l 12000.50
tayyor
```

- `eprint` xabarni stderr'ga yozadi: `raven dars.rv > natija.txt` da u faylga tushmaydi.
- `fs.glob("rasmlar/*.png")` naqshga mos fayllarni, `fs.walk("papka")` ichma-ich hammasini beradi.
- Rasm kabi matn bo'lmagan fayl `bytes.read` bilan o'qiladi. Tasodifiy son: `random.range(1, 7)`.
- Hozirgi vaqt: `time.at(time.now(), "Asia/Tashkent")?`.

Matndan naqsh bo'yicha qidirish uchun `regex` bor. Naqsh `"""` ichida yoziladi: unda `\` va `{}` oddiy belgi.

```raven
import regex

fn main() -> Result[void] {
    let phone = regex.compile("""\+998 ?(\d{2}) ?(\d{7})""")?
    let text = "Ali: +998901234567, Vali: +998 93 7654321"
    for m in phone.find_all(text) { print(m.text, "kod:", m.groups[0].unwrap()) }
    print(phone.replace(text, "($1) $2"))
    print(regex.compile("""[,;]\s*""")?.split("olma, nok;anor"))
    return ok()
}
```

```text
+998901234567 kod: 90
+998 93 7654321 kod: 93
Ali: (90) 1234567, Vali: (93) 7654321
["olma", "nok", "anor"]
```

### Kichik loyiha: xarajatlar daftari

Shu paytgacha o'rganilganlarning hammasi bitta dasturda. `xarajat.rv`:

```raven fayl=xarajat.rv
import fs

let FILE = "xarajatlar.txt"

struct Expense {
    name: str
    sum: int
}

fn load() -> Result[List[Expense]] {
    var out: List[Expense] = []
    if not fs.exists(FILE) { return ok(out) }
    for line in fs.read(FILE)?.split("\n") {
        let parts = line.split("\t")
        if parts.len == 2 {
            out.push(Expense(name: parts[0], sum: parts[1].to_int().or_else(0)))
        }
    }
    return ok(out)
}

fn add(name: str, sum: str) -> Result[void] {
    match sum.to_int() {
        some(n) => {
            fs.append(FILE, "{name}\t{n}\n")?
            print("Yozildi: {name}, {n} so'm")
        }
        none => { return err("summa son bo'lsin: {sum}") }
    }
    return ok()
}

fn report() -> Result[void] {
    var totals: Map[str, int] = {}
    var all = 0
    for e in load()? {
        totals[e.name] = totals.get_or(e.name, 0) + e.sum
        all += e.sum
    }
    for name, sum in totals { print("{name}: {sum}") }
    print("Jami: {all} so'm")
    return ok()
}

fn main() -> Result[void] {
    let a = args()
    if a.len == 2 { return add(a[0], a[1]) }
    return report()
}
```



```text
$ raven xarajat.rv non 4000
Yozildi: non, 4000 so'm
$ raven xarajat.rv taksi 15000
Yozildi: taksi, 15000 so'm
$ raven xarajat.rv non 5000
Yozildi: non, 5000 so'm
$ raven xarajat.rv
non: 9000
taksi: 15000
Jami: 24000 so'm
$ raven xarajat.rv choy qimmat
xato: summa son bo'lsin: qimmat
```

**Mashq.** Dasturga `tozala` buyrug'ini qo'shing: u faylni o'chirsin.

<details><summary>Javob</summary>

`main` ichiga, `return report()` dan oldin:

```
if a.len == 1 and a[0] == "tozala" {
    return if fs.exists(FILE) { fs.remove(FILE) } else { ok() }
}
```

</details>

---

## 15. JSON

Struct JSON'ga va JSON struct'ga o'zi aylanadi:

```raven
import json

struct User {
    name: str
    age: int
    email: Option[str]
}

fn main() -> Result[void] {
    let u: User = json.decode("\{\"name\": \"Ali\", \"age\": 20\}")?
    print(u.name, u.age, u.email)
    print(json.encode(u))
    print(json.encode({"id": 1, "tags": ["a", "b"], "user": u}))

    let bad: Result[User] = json.decode("\{\"name\": \"Ali\", \"age\": \"yigirma\"\}")
    match bad {
        ok(_) => print("bo'ldi")
        err(e) => print(e.message)
    }
    return ok()
}
```

```text
Ali 20 none
{"name":"Ali","age":20,"email":null}
{"id":1,"tags":["a","b"],"user":{"name":"Ali","age":20,"email":null}}
age: int kutilgan, bu yerda satr
```

- Natija tipini siz aytasiz: `let u: User = json.decode(...)?`.
- `Option` maydon JSON'da bo'lmasligi mumkin. Boshqasi bo'lmasa, xato.
- Satr ichida `{` va `"` oldiga `\` qo'yiladi. Amalda JSON odatda fayldan yoki tarmoqdan keladi.

Tuzilishi noma'lum JSON uchun `json.parse`:

```raven
import json

fn main() -> Result[void] {
    let j = json.parse("\{\"data\": [\{\"id\": 7\}]\}")?
    print(j.get("data").at(0).get("id").as_int())
    print(j.get("yoq").get("bunday").as_str())
    return ok()
}
```

```text
some(7)
none
```

---

## 16. SQLite

Bitta fayldagi haqiqiy ma'lumotlar bazasi:

```raven
import sqlite

struct User {
    id: int
    name: str
    age: int
}

fn main() -> Result[void] {
    let db = sqlite.open(":memory:")?
    db.exec("create table users(id integer primary key, name text, age integer)", [])?
    db.exec("insert into users(name, age) values(?, ?)", ["Ali", 20])?
    db.exec("insert into users(name, age) values(?, ?)", ["Vali", 35])?
    print("oxirgi id:", db.last_id())

    let users: List[User] = db.select("select id, name, age from users where age > ?", [18])?
    for u in users { print(u.id, u.name, u.age) }

    print(db.exec("update users set age = age + 1", [])?, "ta qator o'zgardi")
    return ok()
}
```

```text
oxirgi id: 2
1 Ali 20
2 Vali 35
2 ta qator o'zgardi
```

- `:memory:` vaqtinchalik baza. Doimiysi uchun fayl nomi: `sqlite.open("app.db")`.
- Qiymatlarni doim `?` orqali bering, SQL ichiga `{name}` deb qo'ymang. Aks holda foydalanuvchi so'rovni buzib, bazani o'g'irlashi mumkin (SQL injection).
- PostgreSQL yoki MySQL kerak bo'lsa, `sql` moduli bor: metodlari shu, faqat `sql.open("postgres://ism:parol@localhost/baza")?`. Batafsil: [SPEC](SPEC.md), 9.8.

---

## 17. HTTP: server va mijoz

Server. Ishga tushirib, brauzerda `http://localhost:8080/?ism=Ali` ni oching (to'xtatish: Ctrl+C):

```raven yig
import http

fn main() -> Result[void] {
    let srv = http.listen(8080)?
    print("http://localhost:{srv.port()}")
    while true {
        let req = srv.next()
        if req.path == "/" {
            let name = req.param("ism").or_else("mehmon")
            req.text(200, "Salom, {name}!")
        } else if req.path == "/api/vaqt" and req.method == "GET" {
            req.json(200, {"soat": "12:00", "ok": true})
        } else {
            req.text(404, "Topilmadi")
        }
    }
    return ok()
}
```

`html(kod, matn)` sahifa qaytaradi. Foydalanuvchidan kelgan matnni HTML ichiga to'g'ridan-to'g'ri qo'ymang: avval `&`, `<`, `>` va `"` belgilarini `replace` bilan almashtiring.

Mijoz. Bu dastur o'z serverini ochib, o'ziga so'rov yuboradi:

```raven
import http
import json

struct Sum {
    a: int
    b: int
}

fn serve(srv: http.Server) {
    while true {
        let req = srv.next()
        let body: Result[Sum] = json.decode(req.body)
        match body {
            ok(s) => req.json(200, {"natija": s.a + s.b})
            err(e) => req.json(400, {"xato": e.message})
        }
    }
}

fn main() -> Result[void] {
    let srv = http.listen(0)?
    spawn serve(srv)
    let url = "http://127.0.0.1:{srv.port()}/"

    let r = http.post(url, Sum(a: 2, b: 3))?
    print(r.status, r.body)
    print(r.data()?.get("natija").as_int().or_else(0))

    let bad = http.post(url, {"a": 2})?
    print(bad.status, bad.body)
    return ok()
}
```

```text
200 {"natija":5}
5
400 {"xato":"b: maydon yo'q"}
```

- Uzoq yoziladigan javob (masalan AI xizmatlariniki) `http.stream` bilan kelishi zahoti o'qiladi: [ai_chat.rv](../examples/ai_chat.rv).
- Boshqa saytdan olish: `http.get("https://...")?`. 404 xato emas, `status` da ko'rinadi. Aloqa uzilsa, `err` keladi.
- `http.listen` faqat shu kompyuterdan ochiq. Internetga chiqarish uchun oldiga nginx yoki Caddy qo'yiladi, HTTPS ham o'shalarda.
- Har so'rovni o'zingiz tekshirib, javob berasiz. Sayt va API uchun keyingi bobdagi `web` ancha qisqa.

**Mashq.** Birinchi serverga `/api/kvadrat?n=5` qo'shing: `{"natija":25}` qaytsin, son noto'g'ri bo'lsa, 400.

<details><summary>Javob</summary>

```
} else if req.path == "/api/kvadrat" {
    match req.param("n").or_else("").to_int() {
        some(n) => req.json(200, {"natija": n * n})
        none => req.json(400, {"xato": "n butun son bo'lsin"})
    }
}
```

</details>

---

## 18. Birinchi sayt

`http` moduli so'rovni qo'lda taqsimlaydi. Sayt va API uchun `web` moduli qulayroq: yo'llar, sahifa shablonlari, formalar va himoya unda tayyor.

### Yo'llar va JSON

Har manzilga bitta funksiya (handler) yoziladi. U so'rovni oladi va `Result[web.Reply]` qaytaradi. Bu dastur serverni yoqib, o'ziga so'rov yuboradi:

```raven
import http
import web

struct Sum {
    a: int
    b: int
}

fn home(r: web.Req, s: int) -> Result[web.Reply] { return web.text(200, "Salom!") }

fn square(r: web.Req, s: int) -> Result[web.Reply] {
    let n = r.int("n")?
    return web.json(200, {"son": n, "kvadrat": n * n})
}

fn add(r: web.Req, s: int) -> Result[web.Reply] {
    let x: Sum = r.data()?
    if x.a < 0 { return web.fail(400, "a manfiy bo'lmasin") }
    return web.json(200, {"natija": x.a + x.b})
}

fn main() -> Result[void] {
    var app = web.app(0)
    app.log = false
    app.get("/", home)
    app.get("/kvadrat/:n", square)
    app.post("/qosh", add)
    app.start(0)?

    let url = "http://127.0.0.1:{app.port()}"
    print(http.get(url)?.body)
    print(http.get("{url}/kvadrat/12")?.body)
    print(http.post("{url}/qosh", Sum(a: 2, b: 3))?.body)
    for r in [http.get("{url}/kvadrat/besh")?, http.post("{url}/qosh", {"a": 2})?, http.get("{url}/qosh")?] {
        print(r.status, r.body)
    }
    app.close()
    return ok()
}
```

```text
Salom!
{"son":12,"kvadrat":144}
{"natija":5}
404 {"error":"Topilmadi"}
400 {"error":"b: maydon yo'q"}
405 {"error":"Bu manzilda GET ishlamaydi"}
```

- `web.app(holat)` ga bergan qiymatingiz har handler'ga ikkinchi argument (`s`) bo'lib keladi. Odatda bu baza va sozlamalar. Kerak bo'lmasa, `0` bering.
- `/kvadrat/:n` dagi `:n` o'rniga istalgan so'z keladi. `r.int("n")` uni songa aylantiradi, `r.arg("n")` matn holida beradi. Ikkalasi `?n=5` dagi qiymatni ham o'qiydi.
- `r.data()` yuborilgan JSON yoki formani struct'ga aylantiradi. Tipini siz aytasiz.
- `web.fail(kod, matn)` xato javob. `?` bilan qaytgan boshqa xatolar, masalan baza xatosi, mijozga "Serverda xato yuz berdi" (500) bo'lib ko'rinadi, aslini terminalda o'qiysiz.
- Handler ichida `panic` bo'lsa, faqat shu so'rov 500 oladi, server ishlayveradi.
- `start(0)` bo'sh portni tanlaydi va dasturni davom ettiradi: sinov uchun qulay. Haqiqiy serverda `return app.run(8080)` yoziladi, u Ctrl+C gacha ishlaydi.

### Shablon, forma va statik fayl

Endi haqiqiy sahifa: mehmonlar daftari. Papka tuzilishi:

```
daftar/
    app.rv
    views/base.html
    views/home.html
    public/style.css
```

`views/base.html` hamma sahifaning umumiy qismi:

```html
<!doctype html>
<html lang="uz">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>{% block title %}Daftar{% end %}</title>
    <link rel="stylesheet" href="/static/style.css">
</head>
<body>
    {% block main %}{% end %}
</body>
</html>
```

`views/home.html` uning bo'sh joylarini to'ldiradi:

```html
{% extends "base.html" %}
{% block main %}
<h1>Mehmonlar daftari</h1>
<form method="post" action="/yozuv">
    <input name="name" placeholder="Ismingiz" required>
    <input name="text" placeholder="Tilagingiz" required>
    <button>Yozish</button>
</form>
{% for p in posts %}
<p><b>{{ p.name }}</b>: {{ p.text }}</p>
{% end %}
{% if not posts %}<p>Hali hech kim yozmagan.</p>{% end %}
{% end %}
```

`public/style.css`:

```css
body { max-width: 40rem; margin: 2rem auto; padding: 0 1rem; font: 16px/1.5 system-ui, sans-serif; }
```

`app.rv`:

```raven yig
import sqlite
import web

struct Post {
    name: str
    text: str
}

fn home(r: web.Req, db: sqlite.Db) -> Result[web.Reply] {
    let posts: List[Post] = db.select("select name, text from posts order by id desc limit 50", [])?
    return web.page(200, "home.html", {"posts": posts})
}

fn create(r: web.Req, db: sqlite.Db) -> Result[web.Reply] {
    let p: Post = r.data()?
    if p.name.trim() == "" or p.text.trim() == "" { return web.fail(400, "Ism va tilakni yozing") }
    db.exec("insert into posts(name, text) values(?, ?)", [p.name, p.text])?
    return web.redirect("/")
}

fn main() -> Result[void] {
    let db = sqlite.open("daftar.db")?
    db.exec("create table if not exists posts(id integer primary key, name text, text text)", [])?
    var app = web.app(db)
    app.templates("views")?
    app.static("/static", "public")?
    app.get("/", home)
    app.post("/yozuv", create)
    return app.run(8080)
}
```

`daftar` papkasida ishga tushiring va `http://localhost:8080` ni oching:

```
raven run --watch app.rv
```

`--watch` bilan `.rv` faylni saqlashingiz bilan dastur qayta quriladi va qayta yonadi. Shablon va CSS o'zgarishi qayta yoqmasdan ham ko'rinadi: brauzerda sahifani yangilang. Kodda xato bo'lsa, tuzatguningizcha eski dastur ishlayveradi.

- `{{ p.text }}` qiymatni xavfsiz qilib qo'yadi: mehmon `<script>` yozsa ham, u oddiy matn bo'lib ko'rinadi.
- `{% if %}`, `{% for %}` va `{% block %}` doim `{% end %}` bilan yopiladi. Takrorlanadigan bo'lakni alohida faylga olib, `{% include "parts/nav.html" %}` bilan qo'shing.
- Formadan keyin `web.redirect` qaytaring. Aks holda sahifa yangilansa, yozuv ikki marta saqlanadi.
- `app.static("/static", "public")` papkadagi fayllarni beradi. U yerga maxfiy narsa qo'ymang.
- JavaScript'ni ham `public` dagi faylga yozing. Unga qiymat uzatish uchun `data-` atributi bor: `<div id="reja" data-id="{{ reja.id }}">`. `<script>` ichida `{{ }}` ishlamaydi.

**Mashq.** Daftarga `GET /api/yozuvlar` qo'shing: hamma yozuv JSON bo'lib qaytsin.

<details><summary>Javob</summary>

```
fn api(r: web.Req, db: sqlite.Db) -> Result[web.Reply] {
    let posts: List[Post] = db.select("select name, text from posts order by id", [])?
    return web.json(200, posts)
}
```

`main` ichiga: `app.get("/api/yozuvlar", api)`.

</details>

**Keyingi qadam.** [examples/api.rv](../examples/api.rv) SQLite bilan to'liq JSON API:

```
raven examples/api.rv
curl localhost:8080/tasks --json '{"title": "Non olish"}'
curl localhost:8080/tasks
```

---

## 19. Kirish, parol va fayl yuklash

### Parol

Parolni hech qachon o'z holida saqlamang. Bazaga uning xeshi yoziladi, undan parolni qaytarib bo'lmaydi:

```raven
import crypto

fn main() {
    let hash = crypto.hash_password("maxfiy-parol")
    print(crypto.check_password("maxfiy-parol", hash))
    print(crypto.check_password("boshqa-parol", hash))
    print(crypto.token().len)
}
```

```text
true
false
43
```

`hash_password` ataylab sekin: baza o'g'irlansa ham, parollarni birma-bir sinab topish qiyin bo'ladi. `token()` taxmin qilib bo'lmaydigan tasodifiy matn, masalan taklif havolasi uchun.

### Kirish

`web.auth(db)` sessiyalarni bazada saqlaydi, shuning uchun server qayta yonsa ham foydalanuvchi chiqib ketmaydi:

```raven yig
import crypto
import sqlite
import web

struct State {
    db: sqlite.Db
    auth: web.Auth
}

struct Login {
    name: str
    password: str
}

struct Account {
    id: int
    hash: str
}

fn enter(r: web.Req, s: State, user: int) -> Result[web.Reply] {
    var rep = web.redirect("/men")?
    s.auth.login(r, user, &rep)?
    return ok(rep)
}

fn register(r: web.Req, s: State) -> Result[web.Reply] {
    web.allow("register {r.ip}", 10, 3600)?
    let f: Login = r.data()?
    if f.name.trim() == "" { return web.fail(400, "Ismni yozing") }
    if f.password.len < 8 { return web.fail(400, "Parol kamida 8 belgi bo'lsin") }
    match s.db.exec("insert into users(name, hash) values(?, ?)", [f.name, crypto.hash_password(f.password)]) {
        ok(_) => { return enter(r, s, s.db.last_id()) }
        err(e) => {
            if e.code == sqlite.DUPLICATE { return web.fail(400, "Bu ism band") }
            return err(e)
        }
    }
}

fn login(r: web.Req, s: State) -> Result[web.Reply] {
    web.allow("login {r.ip}", 10, 300)?
    let f: Login = r.data()?
    let rows: List[Account] = s.db.select("select id, hash from users where name = ?", [f.name])?
    let user = rows.get(0).or_else(Account(id: 0, hash: ""))
    if not crypto.check_password(f.password, user.hash) { return web.fail(401, "Ism yoki parol noto'g'ri") }
    return enter(r, s, user.id)
}

fn logout(r: web.Req, s: State) -> Result[web.Reply] {
    var rep = web.redirect("/")?
    s.auth.logout(r, &rep)?
    return ok(rep)
}

fn me(r: web.Req, s: State) -> Result[web.Reply] {
    let user = s.auth.user(r)?
    return web.json(200, {"id": user})
}

fn main() -> Result[void] {
    let db = sqlite.open("users.db")?
    db.exec("create table if not exists users(id integer primary key, name text unique, hash text)", [])?
    var app = web.app(State(db: db, auth: web.auth(db)?))
    app.post("/register", register)
    app.post("/login", login)
    app.post("/logout", logout)
    app.get("/men", me)
    return app.run(8080)
}
```

Sinash (`-c` cookie'ni faylga yozadi, `-b` uni qaytarib yuboradi):

```
curl -c kuki localhost:8080/register -d name=ali -d password=maxfiy-parol
curl -b kuki localhost:8080/men          # {"id":1}
curl localhost:8080/men                  # {"error":"Avval kiring"}
```

- `s.auth.login` javobga cookie qo'yadi. `rep` o'zgargani uchun `var` va `&rep` yoziladi.
- `s.auth.user(r)?` kirgan foydalanuvchi raqamini beradi. Kirmagan bo'lsa, 401 qaytadi va funksiya shu yerda tugaydi.
- `web.allow(kalit, 10, 300)` 300 soniyada 10 urinishga ruxsat beradi, oshsa 429. Parolni taxmin qilishning oldini oladi.
- Ism topilmasa ham `check_password` chaqirildi: aks holda javob tezligidan qaysi ism borligini bilib olish mumkin edi.
- Parol almashganda `s.auth.logout_all(user)?` hamma qurilmadan chiqaradi.
- Boshqa sayt sizning foydalanuvchingiz nomidan forma yubora olmaydi: `web` buni 403 bilan qaytaradi.

**Eng ko'p uchraydigan xavfsizlik xatosi** birovning yozuvini ko'rsatib qo'yish. Bazadan raqam bo'yicha olganda egasini ham tekshiring:

```
s.db.select("select id, text from notes where id = ? and user = ?", [r.int("id")?, user])?
```

### Middleware

Bir guruh sahifa uchun umumiy tekshiruv bir marta yoziladi:

```raven yig
import web

fn only_admin(r: web.Req, s: int, next: web.Next[int]) -> Result[web.Reply] {
    if r.ip != "127.0.0.1" { return web.fail(403, "Ruxsat yo'q") }
    return next.run(r, s)
}

fn panel(r: web.Req, s: int) -> Result[web.Reply] { return web.text(200, "Boshqaruv") }

fn main() -> Result[void] {
    var app = web.app(0)
    app.use_at("/admin", only_admin)
    app.get("/admin", panel)
    return app.run(8080)
}
```

`app.use(f)` hamma so'rov uchun ishlaydi. `next.run(r, s)` keyingi qadamni, oxirida handler'ni chaqiradi.

### Fayl yuklash

HTML formada `enctype="multipart/form-data"` bo'lishi shart:

```html
<form method="post" action="/rasm" enctype="multipart/form-data">
    <input type="file" name="rasm" accept=".png,.jpg" required>
    <button>Yuklash</button>
</form>
```

```raven yig
import web

fn form(r: web.Req, s: int) -> Result[web.Reply] { return web.page(200, "form.html", {}) }

fn upload(r: web.Req, s: int) -> Result[web.Reply] {
    let f = r.file("rasm")?
    let name = f.save("uploads", [".png", ".jpg"])?
    return web.redirect("/rasm/{name}")
}

fn show(r: web.Req, s: int) -> Result[web.Reply] { return web.file("uploads/{r.arg("name")?}") }

fn main() -> Result[void] {
    var app = web.app(0)
    app.max_body = 5 * 1024 * 1024
    app.templates("views")?
    app.get("/", form)
    app.post("/rasm", upload)
    app.get("/rasm/:name", show)
    return app.run(8080)
}
```

- `save` faylni tasodifiy nom bilan saqlaydi va shu nomni qaytaradi. Uni bazaga yozing. `f.name` foydalanuvchi bergan nom, uni faqat ko'rsatish uchun ishlating.
- Ro'yxatda yo'q kengaytma 400 beradi. `.html` va `.svg` ga ruxsat bermang: ularning ichida skript bo'lishi mumkin. Fayl ichi tekshirilmaydi, faqat nomi.
- `max_body` dan katta so'rov 413 oladi. Odatda chegara 10 MB.
- Fayl ixtiyoriy bo'lsa, `r.files("rasm")?` ishlating: tanlanmasa, bo'sh ro'yxat keladi.

**Keyingi qadam.** [examples/notes](../examples/notes) shu bobdagi hamma narsani birlashtiradi: kirish, shaxsiy eslatmalar, rasmlar va jonli yangilanish.

```
cd examples/notes
raven run --watch app.rv
```

---

## 20. Jonli aloqa

Oddiy sahifa yangilikni faqat qayta yuklanganda ko'radi. WebSocket esa ochiq turadigan aloqa: server xabarni o'zi yuboradi. Chat va jonli ro'yxatlar shunday ishlaydi.

```raven yig
import web

fn chat(r: web.Req, s: int, ws: web.Socket) -> Result[void] {
    ws.join("chat")
    while true {
        match ws.recv() {
            some(text) => web.publish("chat", text)
            none => { return ok() }
        }
    }
}

fn main() -> Result[void] {
    var app = web.app(0)
    app.static("/", "public")?
    app.ws("/live", chat)
    return app.run(8080)
}
```

`public/index.html`:

```html
<!doctype html>
<html lang="uz">
<meta charset="utf-8">
<title>Chat</title>
<ul id="xabarlar"></ul>
<form id="yozish"><input id="matn" autocomplete="off"> <button>Yuborish</button></form>
<script src="/chat.js"></script>
</html>
```

`public/chat.js`:

```js
const ws = new WebSocket(location.origin.replace("http", "ws") + "/live");
ws.onmessage = (e) => {
    const li = document.createElement("li");
    li.textContent = e.data;
    document.getElementById("xabarlar").append(li);
};
document.getElementById("yozish").onsubmit = (e) => {
    e.preventDefault();
    const matn = document.getElementById("matn");
    ws.send(matn.value);
    matn.value = "";
};
```

Ikki oynada oching: birida yozganingiz ikkalasida ham ko'rinadi.

- `ws.recv()` keyingi xabarni kutadi, aloqa uzilsa `none` beradi.
- `ws.send(matn)` va `ws.json(qiymat)` faqat shu mijozga yuboradi.
- `ws.join("chat")` mijozni mavzuga qo'shadi. `web.publish("chat", matn)` shu mavzudagi hammaga yuboradi, uni oddiy handler'dan ham, boshqa oqimdan ham chaqirish mumkin.
- Kelgan matnni sahifaga `textContent` bilan qo'ying, `innerHTML` bilan emas: aks holda birovning skripti ishlab ketadi.
- Kirgan foydalanuvchini handler boshida tekshiring: `let user = s.auth.user(r)?`. Boshqa saytdan ulanish o'zi rad etiladi.
- Aloqa uzilishi oddiy hol (server yangilandi, telefon uxladi). Sahifa qayta ulanishi kerak: [examples/notes/public/app.js](../examples/notes/public/app.js) dagi `connect` ga qarang.

Eng sodda va ishonchli usul: WebSocket'dan faqat "o'zgardi" degan xabar yuboring, sahifa esa yangi holatni oddiy so'rov bilan olsin. `examples/notes` shunday qiladi:

```
web.publish("notes {user}", "changed")
```

---

## 21. Serverga chiqarish

### 1. Yig'ish

```
raven build app.rv -o app
```

Serverga `app` faylini, `views` va `public` papkalarini ko'chiring. U yerda Raven kerak emas, faqat `libsqlite3` (`sqlite` ishlatsangiz) va `libcurl` (`http.get` ishlatsangiz) bo'lsin. Dastur `views` ni joriy papkadan qidiradi. Server tizimi o'z kompyuteringiznikidan eski bo'lsa, dasturni serverning o'zida yig'ing.

### 2. Doim ishlab tursin: systemd

`/etc/systemd/system/eslatma.service`:

```ini
[Unit]
Description=Eslatmalar sayti
After=network.target

[Service]
User=eslatma
WorkingDirectory=/srv/eslatma
ExecStart=/srv/eslatma/app
Environment=PORT=8080
Restart=always
RestartSec=2
NoNewPrivileges=true
ProtectSystem=strict
ReadWritePaths=/srv/eslatma
PrivateTmp=true

[Install]
WantedBy=multi-user.target
```

```
sudo useradd --system eslatma
sudo chown -R eslatma: /srv/eslatma
sudo systemctl enable --now eslatma
journalctl -u eslatma -f                 # so'rovlar va xatolar
```

`Restart=always` dastur yiqilsa yoki server qayta yonsa, uni o'zi ko'taradi. `systemctl restart eslatma` da boshlangan so'rovlar tugashiga 10 soniyagacha vaqt beriladi. Token va parollarni kodga emas, muhit o'zgaruvchisiga yozing.

### 3. HTTPS: Caddy yoki nginx

Dastur faqat `127.0.0.1` dan ulanishni qabul qiladi, tashqariga uni proksi chiqaradi. Eng osoni Caddy, sertifikatni o'zi oladi. `/etc/caddy/Caddyfile`:

```
sayt.uz {
    request_body {
        max_size 5MB
    }
    reverse_proxy 127.0.0.1:8080
}
```

Kerakli sarlavhalar va WebSocket Caddy'da o'zi ishlaydi. nginx'da ularni yozish kerak:

```nginx
server {
    listen 443 ssl;
    server_name sayt.uz;
    ssl_certificate /etc/letsencrypt/live/sayt.uz/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/sayt.uz/privkey.pem;
    client_max_body_size 5m;

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

- `X-Forwarded-For` bo'lmasa, hamma foydalanuvchi bitta IP bo'lib ko'rinadi va `web.allow` hammani birga cheklaydi.
- `X-Forwarded-Proto` bo'lmasa, dastur HTTPS'ni bilmaydi va cookie himoyasi kuchsizroq bo'ladi.
- `client_max_body_size` nginx'da odatda 1 MB. Uni `app.max_body` ga tenglang.
- `Upgrade` va `Connection` qatorlari WebSocket uchun. Jim turgan aloqaga server har 20 soniyada ping yuboradi, shuning uchun proksi uni uzib qo'ymaydi.
- Proksi boshqa kompyuterda bo'lsa, dasturda `app.host = "0.0.0.0"` va `app.proxies = ["10.0.0.5"]` (proksi manzili) yozing.

### 4. Zaxira nusxa

Ishlab turgan bazani oddiy `cp` bilan ko'chirmang, nusxa chala bo'lishi mumkin. To'g'risi:

```
sqlite3 notes.db "vacuum into 'nusxa-$(date +%F).db'"
```

Bu dastur ishlab turganda ham xavfsiz. Nusxa fayli oldindan bor bo'lsa, xato beradi, shuning uchun nomida sana bor. Buyruqni har kecha `cron` bilan bajaring, `uploads` papkasini ham qo'shing va nusxalarni boshqa kompyuterda saqlang.

---

## 22. Oqimlar

`spawn` funksiyani parallel ishga tushiradi. Oqimlar kanal orqali gaplashadi:

```raven
fn worker(jobs: Channel[int], results: Channel[int]) {
    while true {
        match jobs.recv() {
            some(n) => results.send(n * n)
            none => { return }
        }
    }
}

fn main() {
    let jobs: Channel[int] = channel(10)
    let results: Channel[int] = channel(10)
    for _ in 0..4 { spawn worker(jobs, results) }
    for n in 1..=5 { jobs.send(n) }
    jobs.close()

    var sum = 0
    for _ in 0..5 { sum += results.recv().or_else(0) }
    print(sum)
}
```

```text
55
```

- `channel(10)` 10 o'rinli navbat. To'lsa `send`, bo'sh bo'lsa `recv` kutadi.
- `close()` dan keyin qolganlar olib bo'lingach, `recv` `none` beradi. Ishchi shunda tugaydi.
- Oqimlar bir-birining o'zgaruvchisini buza olmaydi: har biri o'z nusxasi bilan ishlaydi.
- `main` tugasa, hamma oqim to'xtaydi. Natijani kutib oling.

Ro'yxatning har elementi ustida og'ir hisob bo'lsa, kanal ham kerak emas: `par_map` ishni hamma yadroga bo'ladi, tartib saqlanadi.

```raven
fn primes(n: int) -> int {
    var count = 0
    for i in 2..n {
        var d = 2
        while d * d <= i and i % d != 0 { d += 1 }
        if d * d > i { count += 1 }
    }
    return count
}

fn main() {
    print([1000, 20000, 50000].par_map(primes))
}
```

```text
[168, 2262, 5133]
```

Yengil ish uchun oddiy `map` tezroq: `par_map` elementlarni oqimlarga nusxalab beradi.

### Testlar

Kod to'g'ri ishlashini har safar qo'lda tekshirmaslik uchun yoniga `test` bloki yoziladi:

```raven test
fn discount(price: int, percent: int) -> Result[int] {
    if percent < 0 or percent > 100 { return err("chegirma 0..100 bo'ladi") }
    return ok(price - price * percent / 100)
}

test "chegirma ayriladi" {
    assert(discount(200, 10)? == 180)
    assert(discount(200, 100)? == 0)
}

test "noto'g'ri foiz xato beradi" {
    assert(discount(200, 101).is_err())
}

fn main() { print(discount(50, 20)) }
```

`raven test` hammasini ishga tushiradi, `raven test dars.rv` faqat shu fayldagini. Shart bajarilmasa, ikkala qiymat ko'rinadi:

```
  XATO  chegirma ayriladi
        panic: assert: chap == o'ng bajarilmadi
          chap: 180
          o'ng: 190
```

- Har test alohida jarayonda ishlaydi: biri yiqilsa yoki qotib qolsa, qolganlari davom etadi.
- `?` xato qaytarsa, test yiqiladi.
- `raven dars.rv` va `raven build` da testlar dasturga kirmaydi.

---

## 23. Telegram bot

1. Telegram'da [@BotFather](https://t.me/BotFather) ga `/newbot` yozing va tokenni oling.
2. Token parol kabi. Uni kodga yozmang, muhit o'zgaruvchisi orqali bering:

```
TELEGRAM_TOKEN=... raven examples/echo_bot.rv
```

[examples/echo_bot.rv](../examples/echo_bot.rv) 90 qatordan kam. O'qish tartibi:

| Qism | Vazifasi | Bob |
|---|---|---|
| `Chat`, `Message`, `Update` | Telegram yuboradigan JSON shakli | 9, 15 |
| `call` | Telegram'ga so'rov yuborib, javobni tekshiradi | 11, 17 |
| `poll` | yangi xabarlarni kutadi (30 soniyagacha) | 17 |
| `answer` | **javob matni shu yerda tanlanadi** | 10 |
| `main` | `offset` bilan har xabarni bir marta oladi, uzilsa qayta urinadi | 5, 11 |

O'z botingizni yasash uchun faylni nusxalab, `answer` ni o'zgartiring. Masalan, javobni alohida funksiyaga oling, uni Telegram'siz ham sinash mumkin:

```raven
fn reply(text: str) -> str {
    let words = text.trim().split(" ")
    match words[0] {
        "/start" => { return "Salom! /kvadrat 5 deb yozing." }
        "/kvadrat" => {
            if words.len < 2 { return "Son ham yozing: /kvadrat 5" }
            match words[1].to_float() {
                some(n) => { return "{n * n}" }
                none => { return "Bu son emas: {words[1]}" }
            }
        }
        _ => { return "Tushunmadim, /start yozing." }
    }
}

fn main() {
    for t in ["/start", "/kvadrat 12", "/kvadrat besh", "/kvadrat", "salom"] {
        print(t, "->", reply(t))
    }
}
```

```text
/start -> Salom! /kvadrat 5 deb yozing.
/kvadrat 12 -> 144.0
/kvadrat besh -> Bu son emas: besh
/kvadrat -> Son ham yozing: /kvadrat 5
salom -> Tushunmadim, /start yozing.
```

`answer` ichida: `let text = reply(m.text.or_else(""))`.

Kattaroq namuna: [examples/reminder_bot.rv](../examples/reminder_bot.rv). U `10m choy` deb yozilsa, 10 daqiqadan keyin eslatadi (baza va oqim bilan).

---

## 24. C kutubxonalari va o'yin

C'da yozilgan har qanday kutubxonani chaqirish mumkin: sarlavha faylini va kerakli e'lonlarni yozing.

```raven
extern "C" "stdlib.h" {
    struct Div "div_t" { quot: int, rem: int }
    let RAND_MAX: int
    fn div(a: int, b: int) -> Div
}

extern "C" "math.h" {
    fn frexp(x: float, inout power: int "int") -> float
}

fn main() {
    let d = div(17, 5)
    print(d.quot, d.rem, RAND_MAX)
    var power = 0
    let part = frexp(40.0, &power)
    print(part, power)
}
```

```text
3 2 2147483647
0.625 6
```

- `struct` C struct'i. Maydonlari sarlavhadagi tartibda va to'liq yoziladi. C'dagi nomi boshqa bo'lsa, yonida: `"div_t"`.
- `let` C konstantasi.
- `inout` C'ga ko'rsatkich (`int*`) bo'lib boradi, yonida C tipi yoziladi. Ro'yxat ham shunday: `xs: List[float] "float"`.

Son C tipiga sig'masa (masalan, rangga 256 yozilsa), dastur xato qatorini aytib to'xtaydi. C kodining o'zini esa Raven tekshira olmaydi.

Shu yo'l bilan [raylib](https://www.raylib.com) kutubxonasida o'yin ham yoziladi. Tayyor namuna: `examples/raven_game.rv`, 160 qatorga yaqin.

```
sudo pacman -S raylib
raven examples/raven_game.rv
```

## Ko'p uchraydigan xatolar

Kompilyator xatosida `fayl:qator:ustun` va `E` kodi chiqadi. Ko'p xato bo'lsa, birinchisidan boshlang.

| Xato yozuv | To'g'risi |
|---|---|
| `xs.len()` | `xs.len` |
| `var xs = []` | `var xs: List[int] = []` |
| `1 + 1.5` | `1.0 + 1.5` yoki `float(n) + 1.5` |
| `if count { }` | `if count > 0 { }` |
| `not a == b` | `a != b` yoki `not (a == b)` |
| `s[0]` | `s.slice(0, 1)` yoki `s.chars()[0]` |
| `Point(1, 2)` | `Point(x: 1, y: 2)` |
| `bump(n)` (`inout` uchun) | `bump(&n)` |
| `fs.write(...)` natijasiz | `fs.write(...)?` yoki `let _ = fs.write(...)` |

Dastur ishlayotganda `panic: ... fayl:qator` chiqsa, shu qatorga qarang: indeks chegaradan chiqqan, `unwrap()` bo'sh qiymatga tushgan yoki nolga bo'lingan.

## Python bilan solishtirish

| Python | Raven |
|---|---|
| `x = 5` | `let x = 5` yoki `var x = 5` |
| `f"Salom {name}"` | `"Salom {name}"` |
| `def f(a: int) -> int:` | `fn f(a: int) -> int { }` |
| `for i, x in enumerate(xs):` | `for i, x in xs { }` |
| `for k, v in d.items():` | `for k, v in d { }` |
| `len(xs)`, `xs.append(1)` | `xs.len`, `xs.push(1)` |
| `[x * 2 for x in xs if x > 1]` | `xs.filter(fn(x) => x > 1).map(fn(x) => x * 2)` |
| `Pool().map(f, xs)` | `xs.par_map(f)` |
| `lambda x: x + 1` | `fn(x) => x + 1` |
| `"""matn"""` | `"""matn"""` (xom satr) |
| `d.get("a", 0)` | `d.get_or("a", 0)` |
| `None` | `none` (`Option`) |
| `try: ... except:` | `match` yoki `?` (`Result`) |
| `class A:` | `struct A { }` va `fn A.metod(self)` |
| `subprocess.run(a, capture_output=True)` | `os.capture(dastur, argumentlar)?` |
| `datetime.now().strftime("%d.%m.%Y")` | `time.local(time.now()).format("%d.%m.%Y")` |
| `import json; json.loads(s)` | `import json` va `json.parse(s)` |

Raven'da hozircha yo'q: meros, `async`, paketlar do'koni. Til qoidalarining to'liq bayoni: [SPEC.md](SPEC.md).
