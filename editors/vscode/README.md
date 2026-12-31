# Raven VS Code uchun

Ranglash, yozish paytida xatolar, tugallash, hover, ta'rifga o'tish, fayl tarkibi, saqlashda formatlash va ▶ tugmasi.

```
cd compiler && cargo build --release            # `raven` buyrug'i
cd ../editors/vscode && python3 build.py        # raven.vsix
code --install-extension raven.vsix
```

`raven` PATH da bo'lmasa, sozlamalarda `raven.serverPath` ga to'liq yo'lni yozing: `/home/...` yoki `~/...`.

Boshqa muharrirlar: til serveri `raven lsp` (stdio). Masalan, Neovim 0.11+:

```lua
vim.filetype.add({ extension = { rv = "raven" } })
vim.lsp.config("raven", { cmd = { "raven", "lsp" }, filetypes = { "raven" } })
vim.lsp.enable("raven")
```
