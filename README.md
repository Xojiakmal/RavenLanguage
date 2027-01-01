<img src="assets/logo.png" alt="Raven logotipi" width="160">

# Raven

Python kabi qulay, C kabi tez bo'lishga intiladigan, statik tipli dasturlash tili. Kompilyator Raven kodini C ga aylantiradi, clang yoki gcc uni native dasturga yig'adi.

```
struct User { id: int, name: str, active: bool = true }

fn greet(u: User) -> str {
    return "Salom, {u.name}!"
}

fn main() {
    let users = [User(id: 1, name: "Ali"), User(id: 2, name: "Vali", active: false)]
    for u in users.filter(fn(u) => u.active) { print(greet(u)) }
    if some(u) = users.find(fn(u) => u.id == 2) { print("Topildi: {u.name}") }
}
```

## Ishlatish

O'rnatish (Linux):

```
git clone https://github.com/Xojiakmal/RavenLanguage.git
cd RavenLanguage
./install.sh
```

Biror narsa yetishmasa (gcc, Rust), skript kerakli buyruqni aytadi: uni bajarib, `./install.sh` ni qayta ishga tushiring. `raven` buyrug'i `~/.local/bin` ga tushadi, VS Code bo'lsa, kengaytmasi ham o'rnatiladi. Yangilash: `git pull && ./install.sh`, o'chirish: `./install.sh --remove`.

Python yoki PHP kabi, yig'ish qadami yo'q:

```
echo 'fn main() { print("Salom, dunyo!") }' > salom.rv
raven salom.rv
```

Boshqa buyruqlar:

```
raven run --watch salom.rv       # fayl saqlansa, o'zi qayta ishga tushadi
raven salom.rv a b c             # argumentlar bilan: args()
raven build salom.rv -o salom    # alohida native dastur, keyin ./salom
raven check salom.rv             # faqat tekshirish
raven fmt .                      # formatlash
raven test                       # `test "nomi" { ... }` bloklarini ishga tushirish
raven docs                       # butun til 8 KB matnda: AI yordamchiga bering, Raven yozib beradi
```

Birinchi qatori `#!/usr/bin/env raven` bo'lgan fayl `chmod +x` dan keyin o'zi ham ishga tushadi: `./salom.rv`.

Sayt va API uchun `web` moduli: yo'llar, HTML shablonlar, formalar, kirish, fayl yuklash va WebSocket tayyor, alohida paket kerak emas.

```
import web

struct Sum { a: int, b: int }

fn hello(r: web.Req, s: int) -> Result[web.Reply] { return web.text(200, "Salom, {r.arg("ism")?}!") }

fn add(r: web.Req, s: int) -> Result[web.Reply] {
    let x: Sum = r.data()?
    return web.json(200, {"natija": x.a + x.b})
}

fn main() -> Result[void] {
    var app = web.app(0)
    app.get("/salom/:ism", hello)
    app.post("/qosh", add)
    return app.run(8080)
}
```

Web va bot namunalari ([examples](examples)); ular uchun tizimda `libcurl` va `libsqlite3` bo'lishi kerak:

```
raven examples/api.rv                              # JSON API, http://localhost:8080/tasks
(cd examples/notes && raven run --watch app.rv)    # to'liq sayt: kirish, eslatmalar, rasmlar, jonli yangilanish
TELEGRAM_TOKEN=... raven examples/echo_bot.rv  # token @BotFather dan olinadi
ANTHROPIC_API_KEY=... raven examples/ai_chat.rv  # AI bilan suhbat, javob yozilishi bilan chiqadi
TELEGRAM_TOKEN=... raven examples/reminder_bot.rv  # eslatma boti: "10m choy", /list, /del 1
raven examples/raven_game.rv                       # oynali o'yin, raylib kerak: sudo pacman -S raylib
```

Yig'ilgan dastur `~/.cache/raven` da saqlanadi, shuning uchun ikkinchi marta u darhol ishga tushadi. `--native` shu protsessor uchun yig'adi, `--debug` debugger uchun, `--sanitize` xotira xatolarini qidirish uchun, `raven emit` C kodni ko'rsatadi.

VS Code kengaytmasi va boshqa muharrirlar: [editors/vscode](editors/vscode). Til serveri: `raven lsp`.

## Holat

| # | Bosqich | Tugash mezoni | Holat |
|---|---|---|---|
| 0 | Spetsifikatsiya va namunalar | 30 namuna, kutilgan natijasi bilan | tayyor |
| 1 | Lexer, parser, tip tekshirish | 30 namuna o'tadi, 50 xato dastur to'g'ri xato va qatorni beradi | tayyor |
| 2 | C chiqarish va runtime | Namunalar kutilgan natijani beradi, ASan/UBSan toza | tayyor |
| 3 | Tezlik darvozasi | 6 testda mediana C `-O2` dan ko'pi bilan 1.5 marta sekin | tayyor (1.05) |
| 4 | HTTP, JSON, SQLite, C kutubxonalari | Telegram echo-bot va JSON API ishlaydi | tayyor (bot soxta Telegram serverida sinalgan) |
| 5 | Formatter, VS Code, LSP | Bitta haqiqiy bot Raven'da ishlaydi | tayyor (eslatma boti; haqiqiy Telegram tokeni bilan hali sinalmagan) |

## Tezlik

`bench/run.sh` natijasi (2027-01-01, Ryzen 7 PRO 5850U, clang 23 `-O2`, 7 martadan eng yaxshisi, protsessor vaqti):

| Test | C, ms | Raven, ms | Raven/C | Python'dan necha marta tez |
|---|---|---|---|---|
| fib | 205 | 377 | 1.84 | 23 |
| nbody | 274 | 269 | 0.98 | 57 |
| matrix | 95 | 123 | 1.30 | 102 |
| sort | 748 | 835 | 1.12 | 22 |
| map | 497 | 454 | 0.91 | 12 |
| strings | 329 | 262 | 0.80 | 11 |
| **mediana** | | | **1.05** | |

C varianti yo'q testlar: matn yig'ish 3 ms (Python'dan 183 marta tez), CSV 350 ms (6), guruhlash 145 ms (8), JSON 142 ms (2), kanal 465 ms (3). `raven fayl.rv` birinchi marta 160 ms da, keyin 2 ms da ishga tushadi.

- C variantlarida chegara va to'lib ketish tekshiruvi yo'q, Raven'da bor. `fib` dagi farq asosan shu tekshiruvdan.
- gcc bilan mediana 0.98, lekin `fib` 3.05 (`CC=gcc bench/run.sh`, 3 martadan).
- Raven kodi `-fno-math-errno -ffp-contract=off -falign-functions=32` bilan yig'iladi va mimalloc ishlatadi, C variantlari ularsiz.
- Python kichikroq hajmda o'lchangan, Raven bilan bir xil hajmda solishtirilgan.

## Hujjatlar

- [docs/DARS.md](docs/DARS.md): **noldan dars**, 24 bob, mashqlar va javoblari bilan
- [docs/SPEC.md](docs/SPEC.md): til qoidalari
- [docs/RESEARCH.md](docs/RESEARCH.md): qarorlar asosidagi tadqiqot
- [tests/README.md](tests/README.md): testlar qanday ishlaydi
- [bench](bench): Raven, C va Python'dagi bir xil 6 dastur, yana 5 tasi Raven va Python'da (matn, CSV, guruhlash, JSON, kanal)
- [tests/run](tests/run): namuna dasturlar (`.rv`) va kutilgan natijalar (`.out`)

Litsenziya: MIT. Ichida [mimalloc](https://github.com/microsoft/mimalloc) 3.7.3 bor (`runtime/mimalloc`, MIT, Microsoft).
