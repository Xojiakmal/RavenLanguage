// Raven kengaytmasi: `raven lsp` bilan to'g'ridan-to'g'ri gaplashadi, qo'shimcha paket kerak emas.
"use strict"
const vscode = require("vscode")
const { spawn } = require("child_process")
const fs = require("fs")
const os = require("os")
const path = require("path")

const FILES = { language: "raven", scheme: "file" }
// LSP turlari 1 dan, VS Code turlari 0 dan boshlanadi.
const SHIFT = 1

// `~/...` ochiladi, boshidagi `/` tushib qolgan yo'l ham tushuniladi. Ish papkasidan qidirilmaydi:
// begona loyiha o'z faylini server o'rniga ishga tushirib qo'ymasin.
function serverPath() {
    const p = (vscode.workspace.getConfiguration("raven").get("serverPath") || "").trim() || "raven"
    if (p === "raven") {
        // Muharrir menyudan ochilsa, PATH da `~/.local/bin` bo'lmasligi mumkin; `install.sh` shu yerga qo'yadi.
        const dirs = [...(process.env.PATH || "").split(path.delimiter), path.join(os.homedir(), ".local/bin")]
        return dirs.filter(path.isAbsolute).map(d => path.join(d, p)).find(f => fs.existsSync(f)) ?? p
    }
    if (p.startsWith("~/")) return path.join(os.homedir(), p.slice(2))
    return p.includes("/") && !path.isAbsolute(p) && fs.existsSync(`/${p}`) ? `/${p}` : p
}

async function showStartError(command, e) {
    const why = !command.includes("/") ? "buyruq topilmadi. Raven papkasida ./install.sh ni ishga tushiring"
        : !path.isAbsolute(command) ? "bu to'liq yo'l emas, u / yoki ~/ bilan boshlanishi kerak"
        : e.code === "ENOENT" ? "bunday fayl yo'q"
        : e.message
    const open = "Sozlamani ochish"
    if (await vscode.window.showErrorMessage(`Raven: "${command}" ishga tushmadi: ${why}.`, open) === open)
        vscode.commands.executeCommand("workbench.action.openSettings", "raven.serverPath")
}

class Client {
    constructor(log, diagnostics) {
        this.log = log
        this.diagnostics = diagnostics
        this.failures = 0
    }

    start() {
        const command = serverPath()
        const p = spawn(command, ["lsp"], { cwd: os.homedir() })
        this.process = p
        this.waiting = new Map()
        this.id = 0
        this.input = Buffer.alloc(0)
        p.stdout.on("data", d => this.process === p && this.read(d))
        p.stderr.on("data", d => this.log.append(d.toString()))
        // Yopilgan quvurga yozish xatosi: sababi `error` yoki `exit` da keladi.
        p.stdin.on("error", () => {})
        p.on("error", e => {
            if (this.fail(p)) showStartError(command, e)
        })
        p.on("exit", (code, signal) => {
            if (!this.fail(p)) return
            this.log.appendLine(`raven lsp to'xtadi: ${code ?? signal}`)
            if (++this.failures <= 3) this.start()
            else vscode.window.showErrorMessage("Raven: til serveri qayta-qayta to'xtayapti, \"Raven\" chiqish oynasiga qarang.")
        })
        this.request("initialize", { processId: process.pid, rootUri: null, capabilities: { general: { positionEncodings: ["utf-16"] } } })
        this.notify("initialized", {})
        for (const d of vscode.workspace.textDocuments) this.open(d)
    }

    // Shu jarayon hali joriy bo'lsa, uni unutadi va kutayotganlarga bo'sh javob beradi.
    fail(p) {
        if (this.process !== p) return false
        this.process = null
        for (const done of this.waiting.values()) done(null)
        this.waiting.clear()
        this.diagnostics.clear()
        return true
    }

    stop() {
        const p = this.process
        if (!p) return
        this.request("shutdown", null)
        this.notify("exit", null)
        this.fail(p)
        setTimeout(() => p.kill(), 1000).unref()
    }

    write(msg) {
        const b = Buffer.from(JSON.stringify({ jsonrpc: "2.0", ...msg }))
        this.process?.stdin.write(Buffer.concat([Buffer.from(`Content-Length: ${b.length}\r\n\r\n`), b]))
    }

    notify(method, params) {
        this.write({ method, params })
    }

    request(method, params) {
        if (!this.process) return Promise.resolve(null)
        const id = ++this.id
        return new Promise(done => {
            this.waiting.set(id, done)
            this.write({ id, method, params })
        })
    }

    read(data) {
        this.input = Buffer.concat([this.input, data])
        while (true) {
            const head = this.input.indexOf("\r\n\r\n")
            if (head < 0) return
            const len = Number(/Content-Length: (\d+)/i.exec(this.input.toString("latin1", 0, head))[1])
            if (this.input.length < head + 4 + len) return
            const msg = JSON.parse(this.input.toString("utf8", head + 4, head + 4 + len))
            this.input = this.input.subarray(head + 4 + len)
            this.receive(msg)
        }
    }

    receive(msg) {
        if (msg.method === "textDocument/publishDiagnostics") {
            this.failures = 0
            const uri = vscode.Uri.parse(msg.params.uri)
            this.diagnostics.set(uri, msg.params.diagnostics.map(d => {
                const x = new vscode.Diagnostic(range(d.range), d.message, d.severity - SHIFT)
                x.source = d.source
                x.code = d.code
                return x
            }))
        } else if (this.waiting.has(msg.id)) {
            if (msg.error) this.log.appendLine(`${msg.error.code}: ${msg.error.message}`)
            this.waiting.get(msg.id)(msg.result ?? null)
            this.waiting.delete(msg.id)
        }
    }

    open(d) {
        if (!vscode.languages.match(FILES, d)) return
        this.notify("textDocument/didOpen", {
            textDocument: { uri: d.uri.toString(), languageId: "raven", version: d.version, text: d.getText() }
        })
    }

    change(d) {
        if (!vscode.languages.match(FILES, d)) return
        this.notify("textDocument/didChange", {
            textDocument: { uri: d.uri.toString(), version: d.version }, contentChanges: [{ text: d.getText() }]
        })
    }

    close(d) {
        if (vscode.languages.match(FILES, d)) this.notify("textDocument/didClose", id(d))
    }

    ask(method, d, position) {
        return this.request(`textDocument/${method}`, position ? { ...id(d), position } : id(d))
    }
}

const id = d => ({ textDocument: { uri: d.uri.toString() } })
const range = r => new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character)

let client

function activate(context) {
    const log = vscode.window.createOutputChannel("Raven")
    const diagnostics = vscode.languages.createDiagnosticCollection("raven")
    client = new Client(log, diagnostics)
    const at = p => ({ line: p.line, character: p.character })
    const { workspace, languages, commands } = vscode

    context.subscriptions.push(
        log,
        diagnostics,
        workspace.onDidOpenTextDocument(d => client.open(d)),
        workspace.onDidChangeTextDocument(e => e.contentChanges.length && client.change(e.document)),
        workspace.onDidCloseTextDocument(d => client.close(d)),
        workspace.onDidChangeConfiguration(e => e.affectsConfiguration("raven.serverPath") && restart()),
        languages.registerHoverProvider(FILES, {
            async provideHover(d, p) {
                const r = await client.ask("hover", d, at(p))
                return r && new vscode.Hover(new vscode.MarkdownString(r.contents.value), range(r.range))
            }
        }),
        languages.registerDefinitionProvider(FILES, {
            async provideDefinition(d, p) {
                const r = await client.ask("definition", d, at(p))
                return r && new vscode.Location(vscode.Uri.parse(r.uri), range(r.range))
            }
        }),
        languages.registerCompletionItemProvider(FILES, {
            async provideCompletionItems(d, p) {
                const r = await client.ask("completion", d, at(p))
                return r?.map(x => {
                    const item = new vscode.CompletionItem(x.label, x.kind - SHIFT)
                    item.detail = x.detail
                    return item
                })
            }
        }, "."),
        languages.registerDocumentSymbolProvider(FILES, {
            async provideDocumentSymbols(d) {
                const r = await client.ask("documentSymbol", d)
                return r?.map(x => new vscode.DocumentSymbol(x.name, "", x.kind - SHIFT, range(x.range), range(x.selectionRange)))
            }
        }),
        languages.registerDocumentFormattingEditProvider(FILES, {
            async provideDocumentFormattingEdits(d) {
                const version = d.version
                const r = await client.ask("formatting", d)
                // Javob kelguncha matn o'zgargan bo'lsa, eski natija yangi yozuvni o'chirib yuboradi.
                return d.version === version ? r?.map(x => new vscode.TextEdit(range(x.range), x.newText)) : undefined
            }
        }),
        commands.registerCommand("raven.restart", restart),
        commands.registerCommand("raven.run", run)
    )
    client.start()
}

function restart() {
    client.stop()
    client.failures = 0
    client.start()
}

async function run() {
    const d = vscode.window.activeTextEditor?.document
    if (!d || !vscode.languages.match(FILES, d) || !(await d.save())) return
    const folder = vscode.workspace.getWorkspaceFolder(d.uri)
    // `ProcessExecution` qobiqsiz ishlaydi: yo'ldagi bo'shliq va belgilar xavfsiz.
    const task = new vscode.Task({ type: "raven" }, folder ?? vscode.TaskScope.Global, "run", "raven",
        new vscode.ProcessExecution(serverPath(), ["run", d.uri.fsPath], { cwd: folder?.uri.fsPath ?? os.homedir() }))
    task.presentationOptions = { clear: true }
    await vscode.tasks.executeTask(task)
}

function deactivate() {
    client?.stop()
}

module.exports = { activate, deactivate }
