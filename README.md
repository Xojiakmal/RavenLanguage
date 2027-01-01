<img src="assets/logo.png" alt="Raven logotipi" width="160">

# Raven

Python kabi qulay, C kabi tez bo'lishga intiladigan, statik tipli dasturlash tili. Kompilyator Raven kodini C ga aylantiradi, clang yoki gcc uni native dasturga yig'adi.

```
struct User { id: int, name: str }

fn greet(u: User) -> str {
    return "Salom, {u.name}!"
}

fn main() {
    let users = [User(id: 1, name: "Ali"), User(id: 2, name: "Vali")]
    for u in users { print(greet(u)) }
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
TELEGRAM_TOKEN=... raven examples/reminder_bot.rv  # eslatma boti: "10m choy", /list, /del 1
```

`--debug` debugger uchun, `--sanitize` xotira xatolarini qidirish uchun, `raven emit` C kodni ko'rsatadi.

VS Code kengaytmasi va boshqa muharrirlar: [editors/vscode](editors/vscode). Til serveri: `raven lsp`.

## Holat

| # | Bosqich | Tugash mezoni | Holat |
|---|---|---|---|
| 0 | Spetsifikatsiya va namunalar | 30 namuna, kutilgan natijasi bilan | tayyor |
| 1 | Lexer, parser, tip tekshirish | 30 namuna o'tadi, 50 xato dastur to'g'ri xato va qatorni beradi | tayyor |
| 2 | C chiqarish va runtime | Namunalar kutilgan natijani beradi, ASan/UBSan toza | tayyor |
| 3 | Tezlik darvozasi | 6 testda mediana C `-O2` dan ko'pi bilan 1.5 marta sekin | tayyor (1.08) |
| 4 | HTTP, JSON, SQLite, C kutubxonalari | Telegram echo-bot va JSON API ishlaydi | tayyor (bot soxta Telegram serverida sinalgan) |
| 5 | Formatter, VS Code, LSP | Bitta haqiqiy bot Raven'da ishlaydi | tayyor (eslatma boti; haqiqiy Telegram tokeni bilan hali sinalmagan) |

## Tezlik

`bench/run.sh` natijasi (2026-12-31, Ryzen 7 PRO 5850U, clang 23 `-O2`, 7 martadan eng yaxshisi, protsessor vaqti):

| Test | C, ms | Raven, ms | Raven/C | Python'dan necha marta tez |
|---|---|---|---|---|
| fib | 207 | 418 | 2.02 | 23 |
| nbody | 275 | 270 | 0.98 | 64 |
| matrix | 94 | 117 | 1.24 | 111 |
| sort | 751 | 839 | 1.12 | 21 |
| map | 505 | 466 | 0.92 | 11 |
| strings | 331 | 343 | 1.04 | 9 |
| **mediana** | | | **1.08** | |

- C variantlarida chegara va to'lib ketish tekshiruvi yo'q, Raven'da bor. `fib` dagi farq asosan shu tekshiruvdan.
- gcc bilan mediana 1.06, lekin `fib` 3.03 (`CC=gcc bench/run.sh`, 3 martadan).
- Raven kodi `-fno-math-errno` bilan yig'iladi, C variantlari usiz.
- Python kichikroq hajmda o'lchangan, Raven bilan bir xil hajmda solishtirilgan.

## Hujjatlar

- [docs/DARS.md](docs/DARS.md): **noldan dars**, 23 bob, mashqlar va javoblari bilan
- [docs/SPEC.md](docs/SPEC.md): til qoidalari
- [docs/RESEARCH.md](docs/RESEARCH.md): qarorlar asosidagi tadqiqot
- [tests/README.md](tests/README.md): testlar qanday ishlaydi
- [bench](bench): Raven, C va Python'dagi bir xil 6 dastur, yana 5 tasi Raven va Python'da (matn, CSV, guruhlash, JSON, kanal)
- [tests/run](tests/run): namuna dasturlar (`.rv`) va kutilgan natijalar (`.out`)

Litsenziya: MIT
