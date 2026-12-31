# Raven VS Code uchun

Ranglash, yozish paytida xatolar, tugallash, hover, ta'rifga o'tish, fayl tarkibi, saqlashda formatlash va ▶ tugmasi.

Loyiha ildizidagi `./install.sh` `raven` buyrug'ini ham, kengaytmani ham o'rnatadi. Faqat kengaytma: `python3 build.py && code --install-extension raven.vsix`.

Kengaytma `raven` ni PATH dan, keyin `~/.local/bin` dan qidiradi. Boshqa joyda bo'lsa, sozlamalarda `raven.serverPath` ga to'liq yo'lni yozing: `/home/...` yoki `~/...`.

Boshqa muharrirlar: til serveri `raven lsp` (stdio). Masalan, Neovim 0.11+:

```lua
vim.filetype.add({ extension = { rv = "raven" } })
vim.lsp.config("raven", { cmd = { "raven", "lsp" }, filetypes = { "raven" } })
vim.lsp.enable("raven")
```
