// Haqiqiy VS Code ichida ishlaydigan sinov, `test.sh` ishga tushiradi.
"use strict"
const vscode = require("vscode")
const assert = require("assert")
const fs = require("fs")
const path = require("path")

async function until(what, f) {
    for (let i = 0; i < 200; i++) {
        const r = await f()
        if (r) return r
        await new Promise(done => setTimeout(done, 50))
    }
    assert.fail(`kutilgan narsa bo'lmadi: ${what}`)
}

exports.run = async () => {
    const dir = process.env.RAVEN_TEST_DIR
    const file = path.join(dir, "a b.rv")
    const src = "// Salom beradi.\nfn hi(name: str) -> str { return \"😀 {name}\" }\n\nfn main() {\n    let xs = [1]\n    print(hi(\"a\"), xs)\n}\n"
    fs.writeFileSync(file, src)
    const doc = await vscode.workspace.openTextDocument(file)
    assert.strictEqual(doc.languageId, "raven")
    const editor = await vscode.window.showTextDocument(doc)
    const uri = doc.uri
    const run = (cmd, ...a) => vscode.commands.executeCommand(`vscode.execute${cmd}`, uri, ...a)
    const at = s => doc.positionAt(doc.getText().indexOf(s))
    const errors = () => vscode.languages.getDiagnostics(uri)
    const put = async (from, to) => {
        const i = doc.getText().indexOf(from)
        assert(i >= 0, from)
        assert(await editor.edit(e => e.replace(new vscode.Range(doc.positionAt(i), doc.positionAt(i + from.length)), to)))
    }

    const hover = await until("hover", async () => (await run("HoverProvider", at("hi(\"a")))[0])
    const text = hover.contents.map(c => c.value).join()
    assert(text.includes("fn hi(name: str) -> str") && text.includes("Salom beradi."), text)
    const [def] = await run("DefinitionProvider", at("hi(\"a"))
    assert.deepStrictEqual([def.uri.fsPath, def.range.start.line, def.range.start.character], [file, 1, 3])
    // Emoji: ustunlar UTF-16 da.
    assert.strictEqual((await run("HoverProvider", at("name}"))).length, 1)

    await put("print(hi", "xs.\n    print(hi")
    const list = await run("CompletionItemProvider", at("xs.").translate(0, 3), ".")
    const push = list.items.find(i => i.label === "push")
    assert.strictEqual(push?.kind, vscode.CompletionItemKind.Method)
    await until("xato", () => errors().length === 1)
    await put("xs.\n    ", "")
    await until("xato yo'qoldi", () => errors().length === 0)

    await put("[1]", "1 + \"a\"")
    const [e] = await until("tip xatosi", () => errors().length && errors())
    assert.deepStrictEqual([e.severity, e.source, e.range.start.line], [vscode.DiagnosticSeverity.Error, "raven", 4])
    await put("1 + \"a\"", "[1]")

    const symbols = await run("DocumentSymbolProvider")
    assert.deepStrictEqual(symbols.map(s => [s.name, s.kind]), [["hi", vscode.SymbolKind.Function], ["main", vscode.SymbolKind.Function]])

    // Saqlashda formatlanadi. Muharrir bu imkoniyatni ochilgandan biroz keyin yoqadi.
    await until("saqlashda formatlash", async () => {
        // Har safar yangi o'zgarish: o'zgarmagan fayl qayta saqlanmaydi.
        await put("[", "[ ")
        assert(await doc.save())
        return fs.readFileSync(file, "utf8") === src
    })

    const tokens = await vscode.commands.executeCommand("_workbench.captureSyntaxTokens", uri)
    const scope = t => tokens.find(x => x.c.trim() === t)?.t.split(" ").pop()
    assert.deepStrictEqual(["// Salom beradi.", "hi", "fn", "let", "str", "1", "print"].map(scope), [
        "comment.line.double-slash.raven", "entity.name.function.raven", "storage.type.function.raven", "storage.type.raven",
        "support.type.raven", "constant.numeric.raven", "support.function.raven"
    ])
    assert(tokens.some(x => x.c === "name" && x.t.includes("meta.embedded.expression.raven")))

    await vscode.commands.executeCommand("raven.restart")
    await until("qayta ishga tushish", async () => (await run("HoverProvider", at("hi(\"a"))).length)

    // Yo'lning har xil yozilishi.
    const config = vscode.workspace.getConfiguration("raven")
    const full = config.get("serverPath")
    const works = async () => (await run("HoverProvider", at("hi(\"a"))).length > 0
    for (const p of ["~/raven", full.slice(1), ` ${full} `, undefined]) {
        await config.update("serverPath", "yoq/raven", vscode.ConfigurationTarget.Global)
        await until("noto'g'ri yo'lda server yo'q", async () => !(await works()))
        await config.update("serverPath", p, vscode.ConfigurationTarget.Global)
        await until(`yo'l: ${p}`, works)
    }

    const code = new Promise(done => vscode.tasks.onDidEndTaskProcess(e => done(e.exitCode)))
    await vscode.commands.executeCommand("raven.run")
    assert.strictEqual(await code, 0)
}
