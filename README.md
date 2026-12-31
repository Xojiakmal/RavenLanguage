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

Kerak: Rust (cargo) va clang yoki gcc. Hozircha faqat Linux'da sinalgan.

```
cd compiler && cargo build --release
./target/release/raven run ../tests/run/hello.rv     # ishga tushirish
./target/release/raven build ../tests/run/hello.rv -o hello && ./hello
./target/release/raven check ../tests/run/hello.rv   # faqat tekshirish
```

`--debug` debugger uchun, `--sanitize` xotira xatolarini qidirish uchun, `raven emit` C kodni ko'rsatadi.

## Holat

| # | Bosqich | Tugash mezoni | Holat |
|---|---|---|---|
| 0 | Spetsifikatsiya va namunalar | 30 namuna, kutilgan natijasi bilan | tayyor |
| 1 | Lexer, parser, tip tekshirish | 30 namuna o'tadi, 50 xato dastur to'g'ri xato va qatorni beradi | tayyor |
| 2 | C chiqarish va runtime | Namunalar kutilgan natijani beradi, ASan/UBSan toza | tayyor |
| 3 | Tezlik darvozasi | 6 testda mediana C `-O2` dan ko'pi bilan 1.5 marta sekin | navbatda |
| 4 | HTTP, JSON, SQLite, C kutubxonalari | Telegram echo-bot va JSON API ishlaydi | |
| 5 | Formatter, VS Code, LSP | Bitta haqiqiy bot Raven'da ishlaydi | |

## Hujjatlar

- [docs/SPEC.md](docs/SPEC.md): til qoidalari
- [docs/RESEARCH.md](docs/RESEARCH.md): qarorlar asosidagi tadqiqot
- [tests/README.md](tests/README.md): testlar qanday ishlaydi
- [tests/run](tests/run): namuna dasturlar (`.rv`) va kutilgan natijalar (`.out`)

Litsenziya: MIT
