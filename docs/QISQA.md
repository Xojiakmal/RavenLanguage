# Raven qisqacha

Statik tipli, C orqali native faylga yig'iladigan til. Fayl `.rv`. Bu matn butun tilni qamraydi: bu yerda yo'q sintaksis tilda ham yo'q.

`raven f.rv` ishga tushiradi, `raven check --json f.rv` xatolarni (`fix` taklifi bilan) beradi, `raven test` testlarni, `raven fmt f.rv` formatlaydi, `raven build f.rv -o nom` bitta fayl yasaydi.

## Hamma sintaksis bitta dasturda

```raven
import json
import os

let limit = 3 // yuqori darajada faqat konstanta

struct User { id: int, name: str, tags: List[str] = [], boss: Option[int] = none }
enum Shape { circle(float), rect(float, float), empty }

fn area(s: Shape) -> float {
    return match s {
        circle(r) => 3.14 * r * r // variant prefikssiz
        rect(w, h) => w * h
        empty => 0.0
    }
}
fn User.title(self) -> str { return "#{self.id} {self.name.upper()}" }
fn User.rename(inout self, name: str) { self.name = name }
fn bump(inout n: int) { n += 1 }
fn first[T](xs: List[T]) -> Option[T] { return xs.get(0) }
fn biggest[T: Ord](a: T, b: T) -> T { return if a > b { a } else { b } }

fn port(text: str) -> Result[int] {
    let n = text.to_int().or_err("son emas: {text}")? // Option -> Result
    if n < 1 or n > 65535 { return err("port noto'g'ri: {n}") }
    return ok(n)
}
fn square(jobs: Channel[int], out: Channel[int]) {
    while some(n) = jobs.recv() { out.send(n * n) }
}

fn main() -> Result[void] {
    var u = User(id: 1, name: "Ali") // maydonlar doim nomi bilan
    u.rename("Vali")
    u.tags.push("admin")
    print(u.title(), u) // satr ichida {ifoda}, \{ qavsning o'zi

    var count = 0
    bump(&count)                     // inout argumentga &, metodda kerak emas
    for i in 0..limit { count += i } // 0..=n da n ham kiradi
    while count > 3 { count -= 1 }
    let size = if count == 3 { "uch" } else { "boshqa" }

    let xs = [5, 2, 8] // List[int]
    let big = xs.filter(fn(x) => x > 2).map(fn(x) => x * 10)
    for i, x in big { print(i, x) }
    print(size, xs[0], xs.len, xs.sorted(), first(xs), biggest("a", "b"))

    var ages: Map[str, int] = {"ali": 30} // tartib saqlanadi
    ages["vali"] = 25
    ages.add("ali", 1)
    for name, age in ages { print("{name}: {age}") }

    if some(x) = xs.find(fn(x) => x > 5) { print("topildi", x) } else { print("yo'q") }
    match port("99999") {
        ok(p) => print(p)
        err(e) => print("xato:", e.message)
    }
    let p = port("8080")? // xato bo'lsa funksiyadan qaytadi

    let jobs: Channel[int] = channel(10)
    let out: Channel[int] = channel(10)
    spawn square(jobs, out) // alohida oqim, argumentlar nusxalanadi
    jobs.send(7)
    jobs.close()
    print(p, out.recv().or_else(0), area(Shape.rect(2.0, 3.0)))

    let back: User = json.decode("""{"id": 2, "name": "Zed"}""")? // tip chapdan olinadi
    print(json.encode(back), os.env("YOQ_NOM").is_none())
    return ok()
}

test "port" {
    assert(port("80").unwrap() == 80)
    assert(port("x").is_err(), "harf o'tmasin")
}
```

```text
#1 VALI User(id: 1, name: "Vali", tags: ["admin"], boss: none)
0 50
1 80
uch 5 3 [2, 5, 8] some(5) b
ali: 31
vali: 25
topildi 8
xato: port noto'g'ri: 99999
8080 49 6.0
{"id":2,"name":"Zed","tags":[],"boss":null} true
```

## Qoidalar

- Bitta qator bitta gap, `;` yo'q. Qator `( )`, `[ ]` ichida, binar operator yoki `,` dan keyin, yoki keyingisi `.` bilan boshlansa davom etadi. Izoh faqat `//`.
- Tiplar: `int` (64 bit, to'lsa panic), `float`, `bool`, `str` (UTF-8, o'zgarmas), `List[T]`, `Map[K, V]`, `Option[T]` (`some(x)`, `none`), `Result[T]` (`ok(x)`, `err("matn")`), `fn(A) -> R`, `Channel[T]`, `void`. Yashirin aylantirish yo'q: `float(i)`, `int(f)`, `str(x)`. `"a" + 1` xato, `"a{1}"` yozing.
- `let` o'zgarmas (ichidagi maydon va element ham), `var` o'zgaruvchan. Global `var` yo'q. Bo'sh `[]`, `{}`, `none` ga tip kerak: `var xs: List[int] = []`.
- **Hammasi qiymat:** `var b = a` dan keyin ular mustaqil, nusxa arzon. Parametr o'zgarmas, o'zgartirish uchun `inout`.
- Funksiya parametri va natija tipi doim yoziladi, `-> void` yozilmaydi. Argumentlar nomsiz, tartib bilan. Boshlang'ich qiymat faqat struct maydonida. Har yo'l `return` bilan tugaydi.
- Closure: `fn(x) => ifoda` yoki `fn(x: int) -> int { return x }`. Tashqi o'zgaruvchining nusxasini oladi, uni o'zgartira olmaydi: yig'ish uchun `for` ishlating. Parametr tipi kutilgan joydan olinadi (metod argumenti, tipi yozilgan `let`, maydon), aks holda yoziladi: `fn(a: Task)`.
- Mantiq `and or not` (`&& || !` emas), `not (a == b)` da qavs shart. Shart faqat `bool`. `a ? b : c` o'rniga `if a { b } else { c }`.
- `match` to'liq bo'lsin yoki `_ =>` bilan tugasin. Shoxlar yangi qatorda, vergulsiz. Shox: ifoda, bitta gap yoki `{ }` blok; qiymat beradigan `let x = match ...` va `if` da esa faqat bitta ifoda (`return` ni undan oldin yozing). Son va satr bo'yicha ham, ichma-ich ham ishlaydi: `some(0) =>`. `Result[void]` da `ok() =>`. Oddiy enum `==` bilan solishtiriladi.
- `null`, exception, class, meros, trait, async, tuple yo'q. Bir nechta qiymat uchun struct qaytaring.
- `f()?` `Result` yoki `Option` ni uzatadi, funksiya ham shuni qaytarsin. `Result` natijasini tashlab bo'lmaydi: `let _ = f()`. Kodli xato: `err(Error(message: "yo'q", code: 404))`. `panic` ni `os.guard(f)` ushlaydi.
- Xom satr `"""..."""`: qochirish va `{}` yo'q, ko'p qatorli, umumiy chekinish olinadi.
- Modul: `import lib/shape` shu fayl yonidagi `lib/shape.rv`, ishlatilishi `shape.area(r)`, `shape.Rect(w: 1)`. `_` bilan boshlangan nom yopiq. Generik cheklovlar: `Eq Ord Hash Json`.
- C: `extern "C" "x.h" link "x" {` ichida qatorma-qator `struct P { x: int }`, `let K: int`, `fn f(p: P, inout n: int "int")`.

## O'rnatilganlar

- **Funksiyalar:** `print(x, ...)`, `eprint(x, ...)` (stderr), `input() -> Option[str]` (bitta qator), `args() -> List[str]` (dastur nomisiz), `panic(s)`, `assert(shart[, s])`, `abs min max`, `sqrt pow floor ceil sin cos` (`float`).
- **str:** maydon `len` (bayt). `upper lower trim split(s) contains(s) starts_with(s) ends_with(s) replace(a, b) repeat(n) slice(a, b) chars() byte(i) pad_left(n, " ") pad_right(n, " ")`; Option qaytaradi: `find(s) to_int() to_float() strip_prefix(s) strip_suffix(s) split_once(s)`. `s[i]` yo'q.
- **List:** maydon `len`; `xs[i]`, `xs[i] = x` (chegaradan chiqsa va manfiy indeksda panic). `push insert(i, x) remove(i) swap(i, j) clear reverse extend(ys) sort sort_by(fn(a, b) => a.n < b.n)` joyida o'zgartiradi; `sorted slice(a, b) contains(x) map par_map(f) filter any all count(f) join(", ")`; Option: `get(i) pop() last() find(f) index_of(x)`. `par_map` hamma yadroda, og'ir `f` uchun. `List.filled(n, 0)`. `a + b` ulaydi.
- **Map:** maydon `len`; `m[k]` (yo'q bo'lsa panic), `m[k] = v`, `get(k) -> Option`, `get_or(k, v) add(k, n) has(k) remove(k) keys() values() clear()`.
- **Option, Result:** `is_some is_none is_ok is_err or_else(v) unwrap()`, Option'da `or_err("matn")`.

## Modullar (`import NOM` shart)

- `fs`: `read(p) -> Result[str]`, `write(p, s) append(p, s) rename(a, b) mkdir(p) remove(p) -> Result[void]`, `list(p) -> Result[List[str]]`, `exists(p) is_dir(p)`, `copy(a, b) remove_all(p)`, `walk(p) -> Result[List[str]]`, `glob("src/**/*.rv") -> List[str]`.
- `os`: `env(s) -> Option[str]`, `time() clock() -> float`, `sleep(s: float)`, `run(dastur, [arg]) -> Result[int]`, `capture(dastur, [arg]) -> Result[Output]` (`.code .out .err`), `write(s)` (yangi qatorsiz), `exit(kod)`.
- `json`: `decode(s) -> Result[T]`, `parse(s) -> Result[Json]`, `encode(x) -> str`, `compact(x)` `null` siz; `j.get("a").at(0).as_str()` (`as_int as_float as_bool as_list as_map`, Option).
- `http` mijoz: `get(url)`, `post(url, json)`, `request(usul, url, sarlavhalar, tana, 30.0)` `-> Result[Response]`: `.status .body .headers .data() .bytes()`. `stream(...)` bo'laklab o'qiydi: `while some(e) = s.event()? { e.data }`, `line()`.
- `time` (lahza `int`): `now()`, `utc(t) local(t) -> Date`, `at(t, "Asia/Tashkent")? parse(s)? -> Date`; `d.year .weekday`, `d.format("%d.%m.%Y %H:%M") iso() unix() add_days(n) add_months(n)`, `days_between(a, b) duration(s)`.
- `csv`: `parse(s)? -> List[List[str]]`, `records(s)? -> List[Map[str, str]]`, `format(rows)`. `bytes`: `read(p)? write(p, b)? from(s) from_hex(s)?`, `b.len at(i) slice(a, b) text()? hex() base64()`.
- `math`: `pi e exp log tan atan2(y, x) round fixed(x, 2) clamp`. `random`: `range(a, b) random() choice(xs) shuffle(&xs) sample(xs, n) seed(n)`.
- `regex`: `compile("""\d+""")? -> Regex` (xom satr); `re.test(s) find(s) -> Option[Match] find_all(s) replace(s, "$1") split(s)`; `m.text .start .end .groups[0]` (`Option[str]`).
- `sqlite`: quyidagi namuna; `sql` ham shunday, manzili `postgres://`, `mysql://`. `db.tx(f, arg)` tranzaksiya.
- `crypto`: `hash_password(s) check_password(s, xesh) token() sha256(s) hmac(k, s) base64(s) seal(kalit, b, nima) open(kalit, b, nima)`. `memo`: umumiy kesh, `smtp`: xat.

```raven check
import sqlite
import web

struct State { db: sqlite.Db }
struct Note { id: int, text: str }
struct NewNote { text: str }

fn all(r: web.Req, s: State) -> Result[web.Reply] {
    let notes: List[Note] = s.db.select("select id, text from notes", [])?
    return web.json(200, notes)
}
fn add(r: web.Req, s: State) -> Result[web.Reply] {
    let n: NewNote = r.data()? // JSON yoki forma, xato bo'lsa 400
    if n.text.trim() == "" { return web.fail(400, "matn bo'sh") }
    s.db.exec("insert into notes(text) values(?)", [n.text])?
    return web.json(201, {"id": s.db.last_id()})
}
fn show(r: web.Req, s: State) -> Result[web.Reply] {
    let rows: List[Note] = s.db.select("select id, text from notes where id = ?", [r.int("id")?])?
    return web.json(200, web.found(rows.get(0))?) // none bo'lsa 404
}
fn main() -> Result[void] {
    let db = sqlite.open("notes.db")?
    db.exec("create table if not exists notes(id integer primary key, text text not null)", [])?
    var app = web.app(State(db: db))
    app.get("/notes", all)
    app.post("/notes", add)
    app.get("/notes/:id", show)
    return app.run(8080)
}
```
