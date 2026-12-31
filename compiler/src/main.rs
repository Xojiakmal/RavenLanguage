//! Raven kompilyatori: `raven run | build | check | emit`.

mod ast;
mod check;
mod diag;
mod emit_c;
mod exhaust;
mod hoist;
mod lexer;
mod modules;
mod parser;
mod tir;
mod types;

use std::path::{Path, PathBuf};
use std::process::{Command, exit};

const HELP: &str = "Raven dasturlash tili

  raven run FAYL.rv [argumentlar]   dasturni ishga tushirish
  raven build FAYL.rv [-o NOM]      bitta native fayl yasash
  raven check FAYL.rv               faqat xatolarni tekshirish
  raven emit FAYL.rv                C kodni ko'rsatish

Tanlovlar (fayl nomidan oldin):
  --debug      -O0 va debugger ma'lumoti
  --sanitize   ASan va UBSan bilan

Muhit: RAVEN_CC (C kompilyatori), RAVEN_CFLAGS (qo'shimcha bayroqlar)";

fn frontend(l: &modules::Loaded) -> Result<tir::Program, Vec<diag::Diag>> {
    let mut p = check::check(l.decls.as_ref().map_err(Clone::clone)?)?;
    p.files = l.sources.iter().map(|s| s.name.clone()).collect();
    Ok(p)
}

fn fail(msg: impl std::fmt::Display) -> i32 {
    eprintln!("raven: {msg}");
    2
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

fn compile_c(code: &str, links: &[tir::Link], dir: &Path, out: &Path, debug: bool, sanitize: bool) -> Result<(), String> {
    let c = dir.join("main.c");
    std::fs::write(&c, code).map_err(|e| format!("{}: {e}", c.display()))?;
    let set = std::env::var("RAVEN_CC").ok().filter(|s| !s.is_empty());
    let ccs = set.map_or(vec!["clang".to_string(), "gcc".to_string()], |c| vec![c]);
    for cc in &ccs {
        let mut cmd = Command::new(cc);
        cmd.args([if debug { "-O0" } else { "-O2" }, "-std=gnu11", "-fno-math-errno", "-w"]);
        if debug || sanitize {
            cmd.arg("-g");
        }
        if sanitize {
            cmd.args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all", "-DRV_SAN"]);
        }
        cmd.args(std::env::var("RAVEN_CFLAGS").unwrap_or_default().split_whitespace());
        cmd.arg("-o").arg(out).arg(&c);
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
                let user = links.iter().any(|l| l.abi == ast::Abi::C);
                let why = if user { "`extern \"C\"` e'lonlarini va kutubxonalarni tekshiring" } else { "bu Raven nuqsoni" };
                return Err(format!("{cc} C kodni kompilyatsiya qilmadi ({why}):\n{e}"));
            }
        }
    }
    Err(format!("C kompilyatori topilmadi: {}", ccs.join(", ")))
}

fn real_main() -> i32 {
    let mut args: Vec<String> = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(a) => args.push(a),
            Err(_) => return fail("argument UTF-8 emas"),
        }
    }
    let (mut debug, mut sanitize) = (false, false);
    let Some(cmd) = args.first().cloned() else {
        println!("{HELP}");
        return 0;
    };
    match cmd.as_str() {
        "run" | "build" | "check" | "emit" => {}
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            return 0;
        }
        "version" | "--version" => {
            println!("raven {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        _ => return fail(format!("noma'lum buyruq `{cmd}`\n\n{HELP}")),
    }
    let mut i = 1;
    while let Some(a) = args.get(i).filter(|a| a.starts_with("--")) {
        match a.as_str() {
            "--debug" => debug = true,
            "--sanitize" => sanitize = true,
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
    let src = match std::fs::read(file) {
        Ok(b) => match String::from_utf8(b) {
            Ok(s) => s,
            Err(_) => return fail(format!("{file}: fayl UTF-8 emas")),
        },
        Err(e) => return fail(format!("{file}: {e}")),
    };
    let loaded = modules::load(file, src);
    let report = |ds: Vec<diag::Diag>| {
        for d in &ds {
            eprintln!("{}", {
                let s = &loaded.sources[d.span.file as usize];
                d.render(&s.name, &s.text)
            });
        }
        eprintln!("{} ta xato topildi", ds.len());
        1
    };
    let built = frontend(&loaded).and_then(|p| match emit_c::emit(&p, debug || sanitize) {
        Ok(c) => Ok((c, p.links)),
        Err(d) => Err(vec![d]),
    });
    let (code, links) = match built {
        Ok(c) => c,
        Err(ds) => return report(ds),
    };
    match cmd.as_str() {
        "check" => return 0,
        "emit" => {
            use std::io::Write;
            let _ = std::io::stdout().write_all(code.as_bytes());
            return 0;
        }
        _ => {}
    }
    let tmp = match temp_dir() {
        Ok(t) => t,
        Err(e) => return fail(format!("vaqtinchalik papka ochilmadi: {e}")),
    };
    if cmd == "run" {
        out = tmp.0.join("main");
    }
    if out.extension().is_some_and(|e| e == "rv") || out.as_os_str().is_empty() {
        return fail("natija nomi noto'g'ri: `-o NOM` bering");
    }
    if let Err(e) = compile_c(&code, &links, &tmp.0, &out, debug, sanitize) {
        return fail(e);
    }
    if cmd == "build" {
        return 0;
    }
    let child = Command::new(&out).args(rest).spawn();
    drop(tmp); // Dastur xotirada, fayllar endi kerak emas.
    match child.and_then(|mut c| c.wait()) {
        Ok(s) => {
            use std::os::unix::process::ExitStatusExt;
            s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0))
        }
        Err(e) => fail(format!("dastur ishga tushmadi: {e}")),
    }
}

fn main() {
    // Chuqur ichma-ich ifodalar uchun katta stek.
    let t = std::thread::Builder::new().stack_size(1 << 30).spawn(real_main).expect("oqim ochilmadi");
    exit(t.join().unwrap_or(2));
}
