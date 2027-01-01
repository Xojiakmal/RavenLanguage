//! Raven kompilyatori: `raven FAYL.rv`, `raven build | check | emit | fmt | lsp`.

mod ast;
mod cache;
mod check;
mod diag;
mod emit_c;
mod exhaust;
mod fmt;
mod hints;
mod hoist;
mod json;
mod jsontext;
mod lexer;
mod lsp;
mod modules;
mod parser;
mod test;
mod tir;
mod types;
mod watch;

use std::path::{Path, PathBuf};
use std::process::{Command, exit};

const HELP: &str = "Raven dasturlash tili

  raven FAYL.rv [argumentlar]       dasturni ishga tushirish (`raven run FAYL.rv` ham shu)
  raven build FAYL.rv [-o NOM]      bitta native fayl yasash
  raven check [--json] FAYL.rv      faqat xatolarni tekshirish (`--json`: dasturlar uchun)
  raven test [FAYL|PAPKA..]         `test \"nomi\" { ... }` bloklarini ishga tushirish
  raven emit FAYL.rv                C kodni ko'rsatish
  raven fmt [--check] FAYL|PAPKA..  kodni bir xil ko'rinishga keltirish (`-`: stdin)
  raven docs                        butun til bitta qisqa matnda (AI yordamchiga berish uchun ham)
  raven lsp                         muharrirlar uchun til serveri (stdio)

Tanlovlar (fayl nomidan oldin):
  --debug      -O0 va debugger ma'lumoti
  --sanitize   ASan va UBSan bilan
  --native     shu kompyuter protsessori uchun: tezroq bo'lishi mumkin, boshqasida ishlamasligi mumkin
  --only MATN, --timeout SONIYA
               faqat nomida MATN bor testlar; bitta testga beriladigan vaqt (faqat test, odatda 30)
  --watch      fayl o'zgarsa dasturni qayta ishga tushirish (faqat run)

Muhit: RAVEN_CC (C kompilyatori), RAVEN_CFLAGS (qo'shimcha bayroqlar)";

fn frontend(l: &modules::Loaded) -> Result<tir::Program, Vec<diag::Diag>> {
    if !l.diags.is_empty() {
        return Err(l.diags.clone());
    }
    let mut p = check::check(&l.decls)?;
    p.files = l.sources.iter().map(|s| s.name.clone()).collect();
    Ok(p)
}

fn report(l: &modules::Loaded, ds: &[diag::Diag]) {
    for d in ds {
        let s = &l.sources[d.span.file as usize];
        eprintln!("{}", d.render(&s.name, &s.text));
    }
    eprintln!("{} ta xato topildi", ds.len());
}

/// Tayyor C kod, kutubxonalar va test nomlari. Xatolarni o'zi ko'rsatadi. `tests`: dastur o'rniga undagi testlar.
fn translate(l: &modules::Loaded, debug: bool, tests: bool) -> Option<(String, Vec<tir::Link>, Vec<String>)> {
    let built = frontend(l).and_then(|p| {
        if p.main.is_none() && !tests {
            return Err(vec![check::no_main()]);
        }
        let code = emit_c::emit(&p, debug, tests).map_err(|d| vec![d])?;
        Ok((code, p.links, p.tests.into_iter().map(|t| t.1).collect()))
    });
    built.map_err(|ds| report(l, &ds)).ok()
}

/// `raven check`: `main` siz, faqat testli fayl ham to'g'ri.
fn check_cmd(l: &modules::Loaded, json: bool) -> i32 {
    let ds = frontend(l).map_or_else(|ds| ds, |p| emit_c::check(&p).into_iter().collect());
    let code = !ds.is_empty() as i32;
    if json {
        let all: Vec<json::Json> = ds.iter().map(|d| d.json(&l.sources[d.span.file as usize].name)).collect();
        return code.max(say(&format!("{}\n", json::Json::List(all))));
    }
    if code != 0 {
        report(l, &ds);
    }
    code
}

/// Dasturni yig'ib ochadi, avval yig'ilgani bo'lsa keshdan. Papkadagi nusxasi keyin kerak emas.
fn open_exe(code: &str, links: &[tir::Link], dir: &Path, o: Opts) -> Result<std::fs::File, String> {
    let saved = cache::Entry::new(code, links, o);
    if let Some(exe) = saved.as_ref().and_then(|s| s.open()) {
        return Ok(exe);
    }
    let out = dir.join("main");
    compile_c(code, links, dir, &out, o).map_err(|e| unwritable(&out).map_or(e, |w| format!("`{}` yozilmadi: {w}", out.display())))?;
    if let Some(s) = saved {
        s.save(&out);
    }
    std::fs::File::open(&out).map_err(|e| format!("dastur ishga tushmadi: {e}"))
}

fn fail(msg: impl std::fmt::Display) -> i32 {
    eprintln!("raven: {msg}");
    2
}

/// `println!` yopilgan quvurda (`| head`) va to'lgan diskda panic beradi.
fn say(text: &str) -> i32 {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    match o.write_all(text.as_bytes()).and_then(|()| o.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => fail(format!("stdout: {e}")),
        _ => 0,
    }
}

/// `build` natijasi shu joyga yozilmasligining sababi.
fn bad_output(file: &str, out: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| p.metadata().ok().map(|m| (m.dev(), m.ino()));
    let name = out.display();
    if out.as_os_str().is_empty() || out.extension().is_some_and(|e| e == "rv") {
        Some("natija nomi noto'g'ri: `-o NOM` bering".to_string())
    } else if out.is_dir() {
        Some(format!("`{name}` papka, natija uchun boshqa nom bering: `-o NOM`"))
    } else if id(out).is_some_and(|i| Some(i) == id(Path::new(file))) {
        Some(format!("`{name}` manba faylning o'zi, natija uchun boshqa nom bering: `-o NOM`"))
    } else {
        let p = out.parent().filter(|p| !p.as_os_str().is_empty() && !p.is_dir())?;
        Some(format!("`{}` papkasi yo'q", p.display()))
    }
}

/// Kompilyator yiqilgach: balki aybdor kod emas, natija yoziladigan joydir.
fn unwritable(out: &Path) -> Option<std::io::Error> {
    if out.exists() {
        let e = std::fs::OpenOptions::new().append(true).open(out).err()?;
        return (e.kind() != std::io::ErrorKind::ExecutableFileBusy).then_some(e);
    }
    let e = std::fs::File::create_new(out).err();
    if e.is_none() {
        let _ = std::fs::remove_file(out);
    }
    e
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir() -> std::io::Result<Temp> {
    let base = std::env::temp_dir();
    for n in 0.. {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let p = base.join(format!("raven-{}-{t}-{n}", std::process::id()));
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => continue,
            r => return r.map(|_| Temp(p)),
        }
    }
    unreachable!()
}

/// `build.rs` yig'gan obyekt, bo'sh bo'lishi ham mumkin.
const MIMALLOC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/mimalloc.o"));

#[derive(Clone, Copy, Default)]
struct Opts {
    debug: bool,
    sanitize: bool,
    native: bool,
}

/// C kompilyatorlari, birinchi topilgani ishlatiladi.
fn ccs() -> Vec<String> {
    let set = std::env::var("RAVEN_CC").ok().filter(|s| !s.is_empty());
    set.map_or(vec!["clang".to_string(), "gcc".to_string()], |c| vec![c])
}

fn compile_c(code: &str, links: &[tir::Link], dir: &Path, out: &Path, o: Opts) -> Result<(), String> {
    let c = dir.join("main.c");
    std::fs::write(&c, code).map_err(|e| format!("{}: {e}", c.display()))?;
    let flags = std::env::var("RAVEN_CFLAGS").unwrap_or_default();
    // Sanitizer va statik libc o'z `malloc` ini talab qiladi.
    let fast = !o.debug && !o.sanitize && !MIMALLOC.is_empty() && !flags.contains("-fsanitize") && !flags.contains("-static");
    let alloc = dir.join("mimalloc.o");
    if fast {
        std::fs::write(&alloc, MIMALLOC).map_err(|e| format!("{}: {e}", alloc.display()))?;
    }
    let ccs = ccs();
    for cc in &ccs {
        let mut cmd = Command::new(cc);
        cmd.args([if o.debug { "-O0" } else { "-O2" }, "-std=gnu11", "-fno-math-errno", "-ffp-contract=off", "-w"]);
        // Aks holda qisqa funksiyaning tezligi dasturning boshqa joyidagi o'zgarishdan 10% gacha tebranadi.
        cmd.arg("-falign-functions=32");
        if o.native {
            cmd.arg("-march=native");
        }
        if o.debug || o.sanitize {
            cmd.arg("-g");
        }
        if o.sanitize {
            cmd.args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all", "-DRV_SAN"]);
        }
        cmd.args(flags.split_whitespace());
        // Ctrl+C bosilsa clang oraliq fayllarini tashlab ketadi, ular ham shu papka bilan o'chsin.
        cmd.env("TMPDIR", dir).arg("-o").arg(out).arg(&c);
        if fast {
            cmd.arg(&alloc).arg("-Wl,--gc-sections");
        }
        for l in links.iter().flat_map(|l| &l.libs) {
            // Yo'l bo'lsa fayl, aks holda `-lnom`.
            cmd.arg(if l.contains('/') { l.clone() } else { format!("-l{l}") });
        }
        cmd.args(["-lm", "-pthread"]);
        match cmd.output() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{cc}: {e}")),
            Ok(o) if o.status.success() => return Ok(()),
            Ok(o) => {
                let e = String::from_utf8_lossy(&o.stderr);
                // Kompilyatorning o'zi bor, lekin C kutubxonasining sarlavhalari yo'q.
                if e.contains("stdio.h") || e.contains("stdint.h") || e.contains("Scrt1.o") || e.contains("crt1.o") {
                    return Err(format!("{cc} bor, lekin C kutubxonasi fayllari yetishmayapti\n{CC_HELP}"));
                }
                let user = links.iter().any(|l| l.abi == ast::Abi::C);
                let why = if user { "`extern \"C\"` e'lonlarini va kutubxonalarni tekshiring" } else { "bu Raven nuqsoni" };
                let short = if user { c_errors(&e, &c) } else { String::new() };
                let e = if short.is_empty() { &*e } else { &short };
                return Err(format!("{cc} C kodni kompilyatsiya qilmadi ({why}):\n{e}"));
            }
        }
    }
    Err(format!("C kompilyatori topilmadi: {}\n{CC_HELP}", ccs.join(", ")))
}

/// Foydalanuvchining `extern "C"` xatosida yaratilgan C kod ko'rsatilmaydi, faqat xabarlar.
fn c_errors(e: &str, file: &Path) -> String {
    let file = file.to_string_lossy();
    let mut out: Vec<String> = Vec::new();
    for l in e.lines().filter(|l| ["error:", "undefined reference", "cannot find"].iter().any(|m| l.contains(m))) {
        let l = match l.split_once("error: ") {
            // clang: `...failed due to requirement '...': xabar`, gcc: `...failed: "xabar"`.
            Some((_, m)) if m.contains("static assertion failed") => {
                m.find('`').map_or(m, |i| &m[i..]).trim_end_matches('"').replace("\\'", "'")
            }
            Some((at, m)) if at.starts_with(&*file) => m.to_string(),
            _ => l.to_string(),
        };
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out.join("\n")
}

const CC_HELP: &str = "Uni o'rnating:
  Ubuntu, Debian:  sudo apt install gcc libc6-dev
  Fedora:          sudo dnf install gcc
  Arch:            sudo pacman -S gcc
  Alpine:          sudo apk add gcc musl-dev";

fn read_source(file: &str) -> Result<String, String> {
    let b = std::fs::read(file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("`{file}` fayli topilmadi"),
        std::io::ErrorKind::IsADirectory => format!("`{file}` papka, `.rv` fayl kerak"),
        std::io::ErrorKind::PermissionDenied => format!("`{file}` faylini o'qishga ruxsat yo'q"),
        _ => format!("{file}: {e}"),
    })?;
    String::from_utf8(b).map_err(|_| format!("{file}: fayl UTF-8 emas"))
}

/// Papka ichidagi `.rv` fayllar. Yashirin papkalarga va havolalarga kirmaydi.
fn collect(p: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(p)? {
        let e = e?;
        let (path, kind) = (e.path(), e.file_type()?);
        if kind.is_dir() && !e.file_name().to_string_lossy().starts_with('.') {
            collect(&path, out)?;
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "rv") {
            out.push(path);
        }
    }
    Ok(())
}

fn fmt_cmd(args: &[String]) -> i32 {
    let check = args.first().is_some_and(|a| a == "--check");
    let names = &args[check as usize..];
    if let Some(a) = names.iter().find(|a| a.starts_with("--")) {
        return fail(format!("noma'lum tanlov `{a}`"));
    }
    if names.is_empty() {
        return fail("fayl yoki papka nomi berilmadi");
    }
    let show = |name: &str, src: &str, ds: &[diag::Diag]| ds.iter().for_each(|d| eprintln!("{}", d.render(name, src)));
    if names == ["-"] {
        let src = match std::io::read_to_string(std::io::stdin()) {
            Ok(s) => s,
            Err(e) => return fail(format!("stdin: {e}")),
        };
        return match fmt::format(&src) {
            Ok(out) if check => (out != src) as i32,
            Ok(out) => say(&out),
            Err(ds) => {
                show("<stdin>", &src, &ds);
                1
            }
        };
    }
    let mut files = Vec::new();
    for n in names {
        let p = Path::new(n);
        if !p.is_dir() {
            files.push(p.to_path_buf());
        } else if let Err(e) = collect(p, &mut files) {
            return fail(format!("{n}: {e}"));
        }
    }
    files.sort();
    let mut code = 0;
    for f in &files {
        let name = f.display().to_string();
        let src = match read_source(&name) {
            Ok(s) => s,
            Err(e) => {
                code = fail(e);
                continue;
            }
        };
        match fmt::format(&src) {
            Ok(out) if out == src => {}
            Ok(_) if check => {
                code = code.max(1).max(say(&format!("{name}\n")));
            }
            Ok(out) => match std::fs::write(f, out) {
                Ok(()) => code = code.max(say(&format!("{name}\n"))),
                Err(e) => code = fail(format!("{name}: {e}")),
            },
            Err(ds) => {
                show(&name, &src, &ds);
                code = code.max(1);
            }
        }
    }
    code
}

fn real_main() -> i32 {
    let mut args: Vec<String> = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(a) => args.push(a),
            Err(_) => return fail("argument UTF-8 emas"),
        }
    }
    let (mut o, mut watch, mut json) = (Opts::default(), false, false);
    let Some(mut cmd) = args.first().cloned() else {
        return say(&format!("{HELP}\n"));
    };
    // `python fayl.py` kabi: `raven fayl.rv`. Skript nomi (`#!` bilan) `.rv` siz ham bo'lishi mumkin.
    let known = ["run", "build", "check", "emit", "lsp", "fmt", "test", "docs", "help", "version"].contains(&cmd.as_str());
    if !known && (["--debug", "--sanitize", "--native", "--watch"].contains(&cmd.as_str()) || cmd.ends_with(".rv") || Path::new(&cmd).is_file()) {
        cmd = "run".to_string();
        args.insert(0, cmd.clone());
    }
    match cmd.as_str() {
        "run" | "build" | "check" | "emit" => {}
        "lsp" => return lsp::serve(),
        "fmt" => return fmt_cmd(&args[1..]),
        "test" => return test::run(&args[1..]),
        "docs" => return say(include_str!("../../docs/QISQA.md")),
        "help" | "--help" | "-h" => return say(&format!("{HELP}\n")),
        "version" | "--version" | "-V" | "-v" => return say(&format!("raven {}\n", env!("CARGO_PKG_VERSION"))),
        _ => return fail(format!("noma'lum buyruq `{cmd}`. Dasturni ishga tushirish: `raven fayl.rv`, yordam: `raven help`")),
    }
    let mut i = 1;
    while let Some(a) = args.get(i).filter(|a| a.starts_with("--")) {
        match a.as_str() {
            "--debug" => o.debug = true,
            "--sanitize" => o.sanitize = true,
            "--native" => o.native = true,
            "--json" if cmd != "check" => return fail("`--json` faqat `raven check` bilan ishlaydi"),
            "--json" => json = true,
            "--watch" if cmd != "run" => return fail("`--watch` faqat `raven run` bilan ishlaydi"),
            "--watch" => watch = true,
            _ => return fail(format!("noma'lum tanlov `{a}`")),
        }
        i += 1;
    }
    let Some(file) = args.get(i) else { return fail("fayl nomi berilmadi") };
    let rest = &args[i + 1..];
    let mut out = PathBuf::from(Path::new(file).file_stem().unwrap_or_default());
    match (cmd.as_str(), rest) {
        ("run", _) | (_, []) => {}
        ("build", [o, name]) if o == "-o" => out = PathBuf::from(name),
        _ => return fail(format!("ortiqcha argument: {}", rest.join(" "))),
    }
    if watch {
        return watch::run(file, rest, o.sanitize);
    }
    let src = match read_source(file) {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let loaded = modules::load(file, src, None);
    if cmd == "check" {
        return check_cmd(&loaded, json);
    }
    let Some((code, links, _)) = translate(&loaded, o.debug || o.sanitize, false) else { return 1 };
    if cmd == "emit" {
        return say(&code);
    }
    let saved = if cmd == "run" { cache::Entry::new(&code, &links, o) } else { None };
    if let Some(exe) = saved.as_ref().and_then(|s| s.open()) {
        // Ishga tushmasa (masalan, papka `noexec`), odatdagidek yig'iladi.
        let _ = exec(&exe, file, rest);
    }
    let tmp = match temp_dir() {
        Ok(t) => t,
        Err(e) => return fail(format!("vaqtinchalik papka ochilmadi: {e}")),
    };
    if cmd == "run" {
        out = tmp.0.join("main");
    } else if let Some(e) = bad_output(file, &out) {
        return fail(e);
    }
    if let Err(e) = compile_c(&code, &links, &tmp.0, &out, o) {
        return fail(unwritable(&out).map_or(e, |w| format!("`{}` yozilmadi: {w}", out.display())));
    }
    if cmd == "build" {
        return 0;
    }
    if let Some(s) = saved {
        s.save(&out);
    }
    let exe = match std::fs::File::open(&out) {
        Ok(f) => f,
        Err(e) => return fail(format!("dastur ishga tushmadi: {e}")),
    };
    drop(tmp);
    fail(format!("dastur ishga tushmadi: {}", exec(&exe, file, rest)))
}

/// Dastur shu jarayonning o'rniga ishga tushadi: Ctrl+C va `kill` to'g'ri unga boradi. Fayl ochiq turgani uchun uni
/// oldindan o'chirsa bo'ladi.
fn exec(exe: &std::fs::File, file: &str, args: &[String]) -> std::io::Error {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    let name = Path::new(file).file_stem().unwrap_or_default();
    Command::new(format!("/proc/self/fd/{}", exe.as_raw_fd())).arg0(name).args(args).exec()
}

fn main() {
    // Chuqur ichma-ich ifodalar uchun katta stek.
    let t = std::thread::Builder::new().stack_size(1 << 30).spawn(real_main).expect("oqim ochilmadi");
    exit(t.join().unwrap_or(2));
}
