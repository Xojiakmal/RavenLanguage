# Tadqiqot xulosasi, 2026-12-31

Uchta parallel web tadqiqot natijasi. **[T]** manba sahifasi o'qilgan, **[Q]** faqat qidiruv natijasida ko'rilgan, **[X]** bizning xulosamiz.

## O'xshash tillar

- Mojo 1.0 2026-08-11 da chiqqan, borrow checker'i bor, Python 3 kodi bilan to'liq mos emas ([wiki](https://en.wikipedia.org/wiki/Mojo_(programming_language))). [T yoki Q]
- Nim 2.4.0 (2026-10-28), xotirasi ORC ([mm](https://nim-lang.org/docs/mm.html)), C kod orqali yig'iladi ([backends](https://nim-lang.org/docs/backends.html)). [T]
- Crystal global tip chiqarish sabab sekin kompilyatsiyaga uchragan, keyin tiplarni qisman yozishni talab qilgan ([2013-11-14](https://crystal-lang.org/2013/11/14/good-bye-ruby-thursday/)). [T]
- Zig C++ dagi kompilyatorini o'zinikiga almashtirguncha har imkoniyatni ikki marta yozgan ([2022-12-07](https://ziglang.org/news/goodbye-cpp/)). [T]
- Vale arxivlangan ([vale.dev](https://vale.dev/)) [T yoki Q]; sababi yangicha xotira modelining og'irligi. [X]

## Tezlik

- [arXiv 2606.18141](https://arxiv.org/html/2606.18141) (2026-06-16, preprint): C ga nisbatan sekinlik, geometrik o'rtacha: Rust 1.09, Julia 3.30, Go 5.01, Python 314.6. Faqat 5 ta kichik AI hisobi, bitta M1 Pro. Umumiy xulosa uchun yetarli emas.
- C tezligiga statik tip, monomorfizatsiya, qiymat tiplari va ketma-ket massivlar yetkazadi. [X]
- Reference counting to'g'ri optimallashtirilsa raqobatbardosh ([Perceus, 2021](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/)). [T yoki Q]
- Mutable value semantics: [arXiv 2106.12678](https://arxiv.org/abs/2106.12678). [T yoki Q]

## Backend

| Variant | Natija tezligi | Kichik jamoaga og'irligi [X] |
|---|---|---|
| **C chiqarish** | C bilan teng | eng past |
| LLVM | eng yuqori | yuqori; matnli IR versiyalar orasida mos emas ([siyosat](https://llvm.org/docs/DeveloperPolicy.html)) [T] |
| Cranelift | LLVM dan past | o'rta; API barqaror emas ([README](https://github.com/bytecodealliance/wasmtime/blob/main/cranelift/README.md)) [T] |
| QBE 1.3 | CoreMark'da tijorat kompilyatorlarining 63% idan yuqori ([1.3](https://c9x.me/compile/release/qbe-1.3.html)) [T] | past |

Debugger uchun `#line` yetarli ([GCC](https://gcc.gnu.org/onlinedocs/cpp/Line-Control.html)) [T]. Parser qo'lda yoziladi: recursive descent va [Pratt](https://matklad.github.io/2020/04/13/simple-but-powerful-pratt-parsing.html) [T].

## AI bilan kompilyator yozish

- [Anthropic C kompilyatori](https://www.anthropic.com/engineering/building-c-compiler) (2026-02-05): kuchli testlar va GCC bilan solishtirish ish bergan; regressiyalar va sekin natija muammo bo'lgan. [T]
- [Rue](https://steveklabnik.com/writing/thirteen-years-of-rust-and-the-birth-of-rue/) (2025-12-21): birinchi urinish tashlab, qayta boshlangan. [T]
- Yangi tilda solishtirish uchun tayyor etalon yo'q. O'rnini spetsifikatsiya, kutilgan natijali testlar va C kompilyatorlarini o'zaro solishtirish bosadi. [X]

## O'qish uchun

[Crafting Interpreters](https://craftinginterpreters.com/), [Writing a C Compiler](https://nostarch.com/writing-c-compiler) (1-10 boblar), [LLVM Kaleidoscope](https://llvm.org/docs/tutorial/).

## Nom

GitHub'da [Raven-Programming-Language](https://github.com/Nico-Siringoringo/Raven-Programming-Language) va [tree-sitter-raven](https://github.com/Unkindnesses/tree-sitter-raven) bor. PyPI, npm va crates.io'da `raven` band. Savdo belgisi tekshirilmagan.
