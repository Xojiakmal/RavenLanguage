# Testlar

`cd compiler && cargo test --release` hammasini ishga tushiradi (clang va gcc kerak, 16 yadroda bir necha soniya).

- `run/NOM.rv`: to'g'ri dastur. `NOM.out`: kutilgan stdout, bayt darajasida teng bo'lishi kerak. Ixtiyoriy: `NOM.in` (stdin), `NOM.err` (stderr'ning birinchi qatori), `NOM.code` (chiqish kodi, bo'lmasa 0). Har biri clang va gcc da `-O0`, `-O2` bilan, clang'da ASan/UBSan bilan ishlaydi.
- `fail/NOM.rv`: xato dastur. `// xato: E0301` shu qatorda, `// xato@3: E0102` 3-qatorda xato kutadi. Topilgan xatolar ro'yxati aynan teng bo'lishi kerak.
- `http/server.rv`: `http_wire` sinovi serverga xom baytlar yuboradi (bo'lingan, noto'g'ri va tasodifiy buzilgan so'rovlar), sanitizer ostida.
- `http/site.rv`: `web_wire` sinovi `web` ilovasiga xom so'rovlar yuboradi (yo'llar, formalar, fayl yuklash, kirish, begona sayt, statik fayllar, xatolar), sanitizer ostida.
- `http/stop.rv`: `web_stop` sinovi to'xtatishni tekshiradi (signal, ikkita ilova, handler va WebSocket ichidan `close()`).
- `http/flow.rv`: `web_flow` sinovi oqimli javob, SSE, diskka yig'iladigan katta tana va siqishni tekshiradi.
- `http/site.rv`: `web_socket` sinovi WebSocket qoidalarini xom kadrlar bilan tekshiradi (RFC 6455 namunalari, bo'laklar, yopilish kodlari, mavzular, chegaralar, to'xtash, buzilgan kadrlar).
- `sql.sh`: `run/std_sql.rv` ni Docker'dagi PostgreSQL, MySQL va MariaDB'da bajaradi, natija SQLite'dagi bilan teng bo'lishi kerak (`cargo test` ga kirmaydi). `sql.h` o'zgarganda ishga tushiring.
- `vendor`: import loyiha ildizidan va `vendor/` dan topilishi.
- `watch`: `raven run --watch` fayl o'zgarganda qayta ishga tushirishi, kod xatosida eski dastur qolishi va to'xtashi.
- `examples/` dagi dasturlar kompilyatsiya bo'lishi tekshiriladi.
- Buzilgan matn: shu fayllarning 6000 ta tasodifiy buzilgan nusxasi kompilyatorni qulatmasligi, tekshiruvdan o'tgani esa C da ham kompilyatsiya bo'lishi kerak.
- Formatter: repodagi hamma `.rv` formatlangan bo'lishi kerak; buzilgan nusxalarda ham natija barqaror va tokenlar o'zgarmas.
- `command_line`: `raven fayl.rv`, `#!` li skript va buyruq qatori xatolari.
- `lesson`: `docs/DARS.md` dagi har kod ishga tushiriladi, keyingi ```` ```text ```` bloki natijaga teng bo'lishi kerak. Kod bloki belgilari: `raven xato`, `raven yig` (faqat yig'ish), `raven kirish=a|b`, `raven arg=a|b`, `raven fayl=nom.rv`; `sinov` buyruqlarni ketma-ket bajaradi.
- LSP: `lsp_session` to'liq suhbat, `lsp_malformed` 2400 ta buzilgan hujjatda server yiqilmasligini tekshiradi.
- `reminder_bot`: `examples/reminder_bot.rv` soxta Telegram serveri bilan: buyruqlar, o'chirib yoqilgandan keyin eslatmalar saqlanishi, aloqa uzilishi.
- `editors/vscode/test.sh VSCODE_PAPKASI`: kengaytmani haqiqiy VS Code'da oynasiz sinaydi (`cargo test` ga kirmaydi).
- `fuzz/diff.py [nechta] [urug']`: tasodifiy dasturlarni Python nusxasi bilan solishtiradi, sanitizer ostida. Kod generatori yoki runtime o'zgarganda ishga tushiring.
- `fuzz/loops.py [nechta] [urug']`: xuddi shunday, lekin ro'yxatli sikllar uchun: umumiy nusxalar, chegaradan chiqish, `inout`. `SAN=0` sanitizersiz `-O2` da ishlatadi. `hoist.rs` yoki sikl kodi o'zgarganda ishga tushiring.
- `fuzz/typed.py [nechta] [urug']`: har dasturda tasodifiy struct, enum va generiklar; `match`, `?`, kanal, `spawn`, float, Unicode, hisoblash tartibi va panic matni ichki interpretator bilan solishtiriladi. `nechta` 0 bo'lsa, dasturni chop etadi. `emit_c.rs` yoki runtime o'zgarganda ishga tushiring.
- `fuzz/regex.py [nechta] [urug']`: tasodifiy naqsh va matnlar Python `re` bilan solishtiriladi. `regex.h` o'zgarganda ishga tushiring.
- `fuzz/jsontext.py [nechta] [urug']`: struct'ni to'g'ridan-to'g'ri JSON'ga yozish va o'qish oraliq `Json` li yo'l va Python bilan solishtiriladi. `json.h`, `jsontext.rs` yoki `show_float` o'zgarganda ishga tushiring.

`run/*.out` fayllari har dasturning Python'dagi alohida nusxasi bilan hisoblangan; `semantics.out` va `loop_*.out` qo'lda tekshirilgan.
