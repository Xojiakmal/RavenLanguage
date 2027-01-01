//! `tests/run`, `tests/fail` va buzilgan matn sinovlari. Tayyor `raven` buyrug'i orqali ishlaydi.

#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;

use json::{Json, map};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests").join(name)
}

fn files(name: &str) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir(name)).unwrap().map(|e| e.unwrap().path());
    let mut v: Vec<_> = all.filter(|p| p.extension().is_some_and(|e| e == "rv")).collect();
    v.sort();
    v
}

fn raven(args: &[&str], file: &Path, input: &[u8], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_raven"));
    c.args(args).arg(file).envs(env.iter().copied());
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut c = c.spawn().unwrap();
    // Dastur stdin'ni o'qimasdan tugashi mumkin.
    let _ = c.stdin.take().unwrap().write_all(input);
    c.wait_with_output().unwrap()
}

/// Ishlarni barcha yadrolarga bo'lib, xato matnlarini yig'adi.
fn parallel<T: Sync>(jobs: &[T], f: impl Fn(&T) -> Result<(), String> + Sync) {
    let next = AtomicUsize::new(0);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let bad: Vec<String> = std::thread::scope(|s| {
        let work = || {
            let mut bad = Vec::new();
            while let Some(j) = jobs.get(next.fetch_add(1, Relaxed)) {
                bad.extend(f(j).err());
            }
            bad
        };
        let hs: Vec<_> = (0..n).map(|_| s.spawn(work)).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(bad.is_empty(), "{} ta xato:\n{}", bad.len(), bad.join("\n"));
}

fn run_all(cc: &str, flags: &str, sanitize: bool) {
    if Command::new(cc).arg("--version").output().is_err() {
        eprintln!("{cc} topilmadi, sinov o'tkazib yuborildi");
        return;
    }
    let fs = files("run");
    assert!(fs.len() >= 30);
    parallel(&fs, |f| {
        let read = |ext: &str| std::fs::read(f.with_extension(ext));
        let args: &[&str] = if sanitize { &["run", "--sanitize"] } else { &["run"] };
        let env = [("RAVEN_CC", cc), ("RAVEN_CFLAGS", flags)];
        let o = raven(args, f, &read("in").unwrap_or_default(), &env);
        let code = read("code").map_or(0, |c| String::from_utf8(c).unwrap().trim().parse().unwrap());
        let err = String::from_utf8_lossy(&o.stderr);
        if o.status.code() != Some(code) {
            return Err(format!("{}: kod {:?}, kerak {code}\n{err}", f.display(), o.status.code()));
        }
        if o.stdout != read("out").unwrap() {
            return Err(format!("{}: chiqish farqli\n{}", f.display(), String::from_utf8_lossy(&o.stdout)));
        }
        match read("err") {
            // stderr'da fayl yo'li ham bor, shuning uchun faqat birinchi qator solishtiriladi.
            Ok(e) if String::from_utf8_lossy(&e).lines().next() != err.lines().next() => {
                Err(format!("{}: stderr farqli\n{err}", f.display()))
            }
            _ => Ok(()),
        }
    });
}

#[test]
fn run_clang_o0() {
    run_all("clang", "-O0", false);
}

#[test]
fn run_clang_o2() {
    run_all("clang", "-O2", false);
}

#[test]
fn run_gcc_o0() {
    run_all("gcc", "-O0", false);
}

#[test]
fn run_gcc_o2() {
    run_all("gcc", "-O2", false);
}

#[test]
fn run_sanitized() {
    run_all("clang", "-O1", true);
}

/// `// xato: E0301` shu qatorda, `// xato@3: E0102` 3-qatorda xato kutadi.
#[test]
fn fail() {
    let fs = files("fail");
    assert!(fs.len() >= 50);
    parallel(&fs, |f| {
        let src = std::fs::read_to_string(f).unwrap();
        let mut want = Vec::new();
        for (i, l) in src.lines().enumerate() {
            for m in l.split("// xato").skip(1) {
                let (at, code) = m.split_once(": ").unwrap();
                let line = at.strip_prefix('@').map_or(i + 1, |n| n.parse().unwrap());
                want.push((line, code[..5].to_string()));
            }
        }
        let o = raven(&["check"], f, b"", &[]);
        let err = String::from_utf8_lossy(&o.stderr);
        let mut got = Vec::new();
        let mut code = String::new();
        for l in err.lines() {
            if let Some(c) = l.strip_prefix("xato[") {
                code = c[..5].to_string();
            } else if let Some(at) = l.trim_start().strip_prefix("--> ") {
                got.push((at.rsplit(':').nth(1).unwrap().parse().unwrap(), code.clone()));
            }
        }
        want.sort();
        got.sort();
        if want.is_empty() || want != got || o.status.code() != Some(1) {
            return Err(format!("{}: kerak {want:?}, chiqdi {got:?}, kod {:?}", f.display(), o.status.code()));
        }
        Ok(())
    });
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Testlardagi dasturlarning tasodifiy buzilgan nusxalari.
struct Mutants {
    srcs: Vec<Vec<char>>,
    bits: Vec<Vec<char>>,
}

impl Mutants {
    fn new() -> Mutants {
        let srcs: Vec<Vec<char>> = ["run", "fail"]
            .iter()
            .flat_map(|d| files(d))
            .map(|f| std::fs::read_to_string(f).unwrap().chars().collect())
            .collect();
        let bits: Vec<Vec<char>> = [
            "{", "}", "(", ")", "[", "]", "\"", "\\", "&", "?", ".", ",", ":", "=>", "->", "..=", "0x", "1e", "\u{0}", "ў",
            "fn ", "match ", "if ", "return ", "none", "self", "inout ", "\n", "9223372036854775808", "-", "List[", "{x",
        ]
        .iter()
        .map(|s| s.chars().collect())
        .collect();
        Mutants { srcs, bits }
    }

    /// Yarmi "yumshoq": bitta so'z shu fayldagi boshqa so'zga almashadi, ko'pi parser'dan o'tadi.
    fn get(&self, j: usize) -> (Rng, String) {
        let (srcs, bits) = (&self.srcs, &self.bits);
        let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (j as u64 + 1).wrapping_mul(0x2545_F491_4F6C_DD1D));
        let mut s = srcs[r.below(srcs.len())].clone();
        let gentle = j % 2 == 0;
        if gentle {
            let word = |s: &[char], at: usize| {
                let ok = |c: &char| c.is_alphanumeric() || *c == '_';
                let a = s[..at].iter().rposition(|c| !ok(c)).map_or(0, |i| i + 1);
                let b = s[at..].iter().position(|c| !ok(c)).map_or(s.len(), |i| at + i);
                a..b.max(a)
            };
            let from = word(&s, r.below(s.len()));
            let new = s[from].to_vec();
            let to = word(&s, r.below(s.len()));
            s.splice(to, new);
        }
        for _ in 0..if gentle { 0 } else { r.below(4) + 1 } {
            let a = r.below(s.len());
            let b = (a + r.below(30)).min(s.len());
            match r.below(5) {
                0 => s.truncate(a),
                1 => drop(s.drain(a..b)),
                2 => {
                    let part = s[a..b].to_vec();
                    let at = r.below(s.len());
                    s.splice(at..at, part);
                }
                3 => {
                    let other = &srcs[r.below(srcs.len())];
                    let x = r.below(other.len());
                    s.splice(a..b, other[x..(x + 40).min(other.len())].iter().copied());
                }
                _ => drop(s.splice(a..a, bits[r.below(bits.len())].iter().copied())),
            }
        }
        (r, s.iter().collect())
    }
}

/// Buzilgan matn kompilyatorni qulatmasligi kerak: chiqish kodi faqat 0 yoki 1.
#[test]
fn malformed() {
    let mutants = Mutants::new();
    let tmp = std::env::temp_dir().join(format!("raven-malformed-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let built = AtomicUsize::new(0);
    let jobs: Vec<usize> = (0..6000).collect();
    parallel(&jobs, |&j| {
        let (_, s) = mutants.get(j);
        let f = tmp.join(format!("{j}.rv"));
        std::fs::write(&f, s).unwrap();
        let o = raven(&["check"], &f, b"", &[]);
        if !matches!(o.status.code(), Some(0 | 1)) {
            let err = String::from_utf8_lossy(&o.stderr);
            return Err(format!("{}: kod {:?}\n{err}", f.display(), o.status));
        }
        // Tekshiruvdan o'tgan dasturning C kodi ham to'g'ri bo'lishi shart.
        if o.status.success() {
            built.fetch_add(1, Relaxed);
            let f = f.to_str().unwrap();
            let o = Command::new(env!("CARGO_BIN_EXE_raven"))
                .args(["build", f, "-o", "/dev/null"])
                .env("RAVEN_CFLAGS", "-fsyntax-only")
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&o.stderr);
            // Buzilgan `extern "C"` e'loni C sarlavhasiga mos kelmasligi tabiiy.
            if !matches!(o.status.code(), Some(0 | 1)) && !err.contains("`extern \"C\"` e'lonlarini") {
                return Err(format!("{f}: {err}"));
            }
        }
        std::fs::remove_file(&f).unwrap();
        Ok(())
    });
    assert!(built.load(Relaxed) > 100, "mutantlar C bosqichiga yetmayapti: {}", built.load(Relaxed));
    std::fs::remove_dir(&tmp).unwrap();
}

/// Juda chuqur ichma-ichlik ham stekni to'ldirmasligi kerak.
/// `python fayl.py` kabi ishlatish: `raven fayl.rv`, `#!` li skript, tushunarli xatolar.
#[test]
fn command_line() {
    use std::os::unix::fs::PermissionsExt;
    let d = std::env::temp_dir().join(format!("raven-cli-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let exe = env!("CARGO_BIN_EXE_raven");
    let src = "#!/usr/bin/env raven\nfn main() {\n    print(args(), input())\n}\n";
    for n in ["a b.rv", "skript"] {
        std::fs::write(d.join(n), src).unwrap();
        std::fs::set_permissions(d.join(n), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(d.join("kirish"), "salom\n").unwrap();
    std::fs::write(d.join("run"), "bu dastur emas").unwrap();
    let path = format!("{}:{}", Path::new(exe).parent().unwrap().display(), std::env::var("PATH").unwrap());
    let go = |cmd: &str, args: &[&str], path: &str| {
        let i = std::fs::File::open(d.join("kirish")).unwrap();
        let o = Command::new(cmd).args(args).current_dir(&d).env("PATH", path).stdin(i).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    };
    let script = d.join("skript");
    let first = go(exe, &["run", "a b.rv", "x", "--debug", "-o"], &path);
    assert_eq!((first.0, first.2.as_str()), (0, ""));
    assert!(first.1.contains("--debug") && first.1.contains("salom"), "{}", first.1);
    assert_eq!(go(exe, &["a b.rv", "x", "--debug", "-o"], &path), first);
    assert_eq!(go(exe, &["--debug", "a b.rv", "x", "--debug", "-o"], &path), first);
    assert_eq!(go(script.to_str().unwrap(), &["x", "--debug", "-o"], &path), first);
    assert_eq!(go(exe, &["fmt", "--check", "a b.rv"], &path).0, 0);
    for (args, path, want) in [
        (&["yoq.rv"][..], path.as_str(), "`yoq.rv` fayli topilmadi"),
        (&["check", "."], &path, "papka"),
        (&["rnu"], &path, "noma'lum buyruq `rnu`"),
        (&["a b.rv"], "/yoq", "sudo apt install gcc"),
    ] {
        let (code, out, e) = go(exe, args, path);
        assert_eq!((code, out.as_str()), (2, ""), "{e}");
        assert!(e.contains(want), "{e}");
    }

    // Natija manba faylni yoki papkani bosib ketmaydi.
    std::fs::create_dir(d.join("a b")).unwrap();
    std::fs::hard_link(d.join("skript"), d.join("havola")).unwrap();
    for (args, want) in [
        (&["build", "skript"][..], "`skript` manba faylning o'zi"),
        (&["build", "skript", "-o", "./havola"], "`./havola` manba faylning o'zi"),
        (&["build", "a b.rv"], "`a b` papka"),
        (&["build", "a b.rv", "-o", "yoq/x"], "`yoq` papkasi yo'q"),
        (&["build", "a b.rv", "-o", "/proc/x"], "`/proc/x` yozilmadi"),
    ] {
        let (code, out, e) = go(exe, args, &path);
        assert_eq!((code, out.as_str()), (2, ""), "{e}");
        assert!(e.contains(want) && !e.contains("nuqsoni"), "{e}");
    }
    assert_eq!(std::fs::read_to_string(&script).unwrap(), src);

    // Yozib bo'lmagan stdout: panic emas, xato; yopilgan quvur esa xato ham emas.
    for args in [&["help"][..], &["version"], &["emit", "a b.rv"], &["fmt", "--check", "xom.rv"]] {
        std::fs::write(d.join("xom.rv"), "fn main() {print(1)}\n").unwrap();
        let run = |out: Stdio| Command::new(exe).args(args).current_dir(&d).stdout(out).output().unwrap();
        let o = run(std::fs::File::create("/dev/full").unwrap().into());
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.code() == Some(2) && e.starts_with("raven: stdout: "), "{args:?}: {e}");
        let (r, w) = std::io::pipe().unwrap();
        drop(r);
        let o = run(w.into());
        assert_eq!((o.status.code(), o.stderr.len()), (Some((args[0] == "fmt") as i32), 0), "{args:?}");
    }

    // Nomida ASCII bo'lmagan papkadagi C sarlavha.
    let sub = d.join("ғ o'z");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("x.h"), "static int besh(void) { return 5; }\n").unwrap();
    std::fs::write(sub.join("c.rv"), "extern \"C\" \"./x.h\" { fn besh() -> int }\nfn main() { print(besh()) }\n").unwrap();
    assert_eq!(go(exe, &["ғ o'z/c.rv"], &path), (0, "5\n".into(), String::new()));

    // Sarlavhaga mos kelmagan e'lon: yaratilgan C kod emas, sabab ko'rsatiladi.
    std::fs::write(sub.join("y.h"), "typedef struct { short a; float b; } P;\n#define K 1.5\n#define Q (P){ 1, 2 }\n").unwrap();
    for (decl, used, want) in [
        ("let K: int", "K", "`K`: C tipi kasr son, `float` deb yozing"),
        ("struct P { a: int } let Q: P", "Q", "`P`: C struct'ining hamma maydonini sarlavhadagi tartibda yozing"),
        ("struct P { a: float, b: float } let Q: P", "Q", "`P.a`: C tipi butun son, `int` deb yozing"),
        ("struct P { a: int, b: float, c: int } let Q: P", "Q", "'c'"),
    ] {
        let decl = decl.replace("} let", "}\nlet");
        std::fs::write(sub.join("y.rv"), format!("extern \"C\" \"./y.h\" {{\n{decl}\n}}\nfn main() {{ print({used}) }}\n")).unwrap();
        let (code, out, err) = go(exe, &["ғ o'z/y.rv"], &path);
        // gcc boshqa qo'shtirnoq ishlatadi.
        assert!(code == 2 && out.is_empty() && err.replace(['‘', '’'], "'").contains(want) && !err.contains("main.c"), "{decl}: {err}");
    }

    // BOM xalaqit bermaydi, formatter uni olib tashlaydi.
    std::fs::write(d.join("bom.rv"), "\u{feff}fn main() { print(1) }\n").unwrap();
    assert_eq!(go(exe, &["bom.rv"], &path), (0, "1\n".into(), String::new()));
    assert_eq!(go(exe, &["fmt", "bom.rv"], &path).0, 0);
    assert_eq!(std::fs::read_to_string(d.join("bom.rv")).unwrap(), "fn main() { print(1) }\n");
    std::fs::remove_dir_all(&d).unwrap();
}

/// Saqlangan dastur faqat kod ham, sharoit ham o'zgarmaganda ishlatiladi.
#[test]
fn program_cache() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let d = temp("raven-cache");
    let home = d.join("cache");
    let (src, part) = (d.join("a.rv"), d.join("part.rv"));
    let main = |n: i64| format!("import part\nfn main() {{ print({n}, part.f(), args()) }}\n");
    std::fs::write(&src, main(1)).unwrap();
    std::fs::write(&part, "fn f() -> int { return 1 }\n").unwrap();
    let go = |args: &[&str], env: &[(&str, &str)]| {
        let mut all = vec![("XDG_CACHE_HOME", home.to_str().unwrap())];
        all.extend(env);
        let o = raven(args, &src, b"", &all);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let saved = || -> Vec<PathBuf> {
        let all = std::fs::read_dir(home.join("raven")).map(|d| d.map(|e| e.unwrap().path()).collect());
        all.unwrap_or_default()
    };
    // C kompilyatorisiz faqat saqlangan dastur ishlay oladi.
    let bin = d.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let cc = bin.join("cc");
    let count = d.join("count");
    std::fs::write(&cc, format!("#!/bin/sh\necho x >> '{}'\nexec clang \"$@\"\n", count.display())).unwrap();
    std::fs::set_permissions(&cc, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cc = cc.to_str().unwrap();
    let built = || std::fs::read_to_string(&count).map_or(0, |s| s.lines().count());
    let env = [("RAVEN_CC", cc)];

    assert_eq!(go(&[], &env), "1 1 []\n");
    assert_eq!(go(&[], &env), "1 1 []\n");
    assert_eq!((built(), saved().len()), (1, 1));
    assert_eq!(std::fs::metadata(home.join("raven")).unwrap().mode() & 0o777, 0o700);

    // Kod, modul va bayroq.
    std::fs::write(&src, main(2)).unwrap();
    assert_eq!(go(&[], &env), "2 1 []\n");
    std::fs::write(&part, "fn f() -> int { return 5 }\n").unwrap();
    assert_eq!(go(&[], &env), "2 5 []\n");
    assert_eq!(go(&["--native"], &env), "2 5 []\n");
    assert_eq!((built(), saved().len()), (4, 4));
    // Oxirgi ikkitasi saqlanmaydi.
    for (args, extra) in [(&["--debug"][..], None), (&["--sanitize"], None), (&[], Some(("RAVEN_CFLAGS", "-O1")))] {
        let env: Vec<_> = env.into_iter().chain(extra).collect();
        assert_eq!(go(args, &env), "2 5 []\n");
    }
    assert_eq!((built(), saved().len()), (7, 5));
    // Kompilyatorning o'zi yangilansa.
    std::fs::write(cc, std::fs::read_to_string(cc).unwrap() + "# yangi\n").unwrap();
    assert_eq!(go(&[], &env), "2 5 []\n");
    assert_eq!((built(), saved().len()), (8, 6));

    // Buzilgan, qisqargan va bo'sh fayl ishga tushmaydi, qaytadan yoziladi.
    for (i, f) in [|b: &mut Vec<u8>| b[5000] ^= 1, |b: &mut Vec<u8>| b.truncate(3000), |b: &mut Vec<u8>| b.clear()].into_iter().enumerate() {
        for p in saved() {
            let mut b = std::fs::read(&p).unwrap();
            f(&mut b);
            std::fs::write(&p, b).unwrap();
        }
        assert_eq!(go(&[], &env), "2 5 []\n");
        assert_eq!(go(&[], &env), "2 5 []\n");
        assert_eq!(built(), 9 + i);
    }

    // Bir vaqtda ishga tushganlar bir-biriga xalaqit bermaydi.
    std::fs::write(&src, main(3)).unwrap();
    parallel(&[(); 16], |_| (go(&[], &env) == "3 5 []\n").then_some(()).ok_or("farq".to_string()));
    assert_eq!(saved().len(), 7);
    assert!(saved().iter().all(|p| p.extension().is_none()));

    // Yozib bo'lmaydigan yoki boshqalar yoza oladigan papka.
    let n = built();
    for mode in [0o500, 0o777] {
        std::fs::remove_dir_all(home.join("raven")).unwrap();
        std::fs::create_dir(home.join("raven")).unwrap();
        std::fs::set_permissions(home.join("raven"), std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(go(&[], &env), "3 5 []\n");
        assert_eq!(saved().len(), 0);
    }
    assert_eq!(go(&[], &[("XDG_CACHE_HOME", "/dev/null"), env[0]]), "3 5 []\n");
    assert_eq!(built(), n + 3);

    // C kutubxonasi kodga ko'rinmay o'zgarishi mumkin.
    std::fs::set_permissions(home.join("raven"), std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(&src, "extern \"C\" { fn labs(n: int) -> int }\nfn main() { print(labs(-4)) }\n").unwrap();
    assert_eq!(go(&[], &env), "4\n");
    assert_eq!(saved().len(), 0);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn deep_nesting() {
    let n = 100_000;
    let cases = [
        format!("fn main() {{ print({}1{}) }}", "(".repeat(n), ")".repeat(n)),
        format!("fn main() {{ print({}1) }}", "-".repeat(n)),
        format!("fn main() {{ print(1{}) }}", " + 1".repeat(n)),
        format!("fn main() {{ let x: {}int{} = [] }}", "List[".repeat(n), "]".repeat(n)),
        format!("fn main() {{ {} }}", "if true { ".repeat(n)),
        "[".repeat(n),
    ];
    for (i, c) in cases.iter().enumerate() {
        let f = std::env::temp_dir().join(format!("raven-deep-{}-{i}.rv", std::process::id()));
        std::fs::write(&f, c).unwrap();
        let o = raven(&["check"], &f, b"", &[]);
        std::fs::remove_file(&f).unwrap();
        assert!(matches!(o.status.code(), Some(0 | 1)), "{i}: {:?}", o.status);
    }
}

/// Namuna dasturlar kompilyatsiya bo'lishi kerak.
#[test]
fn examples() {
    let mut fs = files("../examples");
    fs.extend(files("../examples/notes"));
    assert!(fs.len() >= 3);
    parallel(&fs, |f| {
        // raylib hamma joyda ham o'rnatilmagan: u holda faqat Raven qismi tekshiriladi.
        let bare = f.ends_with("raven_game.rv") && !Path::new("/usr/include/raylib.h").exists();
        let o = Command::new(env!("CARGO_BIN_EXE_raven"))
            .arg(if bare { "check" } else { "build" })
            .arg(f)
            .args(if bare { &[][..] } else { &["-o", "/dev/null"] })
            .env("RAVEN_CFLAGS", "-fsyntax-only")
            .output()
            .unwrap();
        if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).into_owned()) }
    });
}

/// Server xom baytlar bilan: to'g'ri, buzilgan va bo'lib yuborilgan so'rovlar.
#[test]
fn http_wire() {
    let exe = std::env::temp_dir().join(format!("raven-http-{}", std::process::id()));
    let mut o = Command::new(env!("CARGO_BIN_EXE_raven"));
    let o = o.args(["build", "--sanitize"]).arg(dir("http/server.rv")).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut srv = Command::new(&exe).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    std::fs::remove_file(&exe).unwrap();
    let mut port = String::new();
    BufReader::new(srv.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let port: u16 = port.trim().parse().unwrap();

    // Server ulanishni o'zi yopishi kerak, aks holda o'qish vaqti tugaydi.
    let send = |req: &[u8], step: usize| -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_nodelay(true).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        for part in req.chunks(step) {
            c.write_all(part).unwrap();
            if step < 9 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(req)));
        String::from_utf8(out).unwrap()
    };
    let all = usize::MAX;
    // `@` qolgan majburiy sarlavhalar o'rnida.
    let fill = |s: &str| s.replace('@', "Host: x\r\nConnection: close\r\n");
    let post = fill("POST /p HTTP/1.1\r\n@Content-Length: 5\r\n\r\nhello");
    let chunked = fill("POST /p HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\nA\r\n0123456789\r\n0\r\nT: 1\r\n\r\n");
    let keep = "GET /k HTTP/1.1\r\nHost: x\r\n\r\n";
    for step in [1, 7, all] {
        assert!(send(post.as_bytes(), step).ends_with("\r\n\r\nPOST /p {} [hello]"));
        assert!(send(chunked.as_bytes(), step).ends_with("\r\n\r\nPOST /p {} [hello0123456789]"));
    }
    let r = send((keep.repeat(50) + &post).as_bytes(), all);
    assert_eq!((r.matches("HTTP/1.1 200 OK").count(), r.ends_with("[hello]")), (51, true));
    let r = send(fill("GET /a%20b%zz?x=1&y=a+b%21&z HTTP/1.1\r\n@\r\n").as_bytes(), all);
    assert!(r.ends_with("GET /a b%zz {\"x\": \"1\", \"y\": \"a b!\", \"z\": \"\"} []"), "{r}");
    let r = send(fill("HEAD / HTTP/1.1\r\n@\r\n").as_bytes(), all);
    assert!(r.contains("Content-Length: 12\r\n") && r.ends_with("\r\n\r\n"), "{r}");
    let r = send(fill("POST / HTTP/1.1\r\n@Expect: 100-continue\r\nContent-Length: 0\r\n\r\n").as_bytes(), all);
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(send(b"GET / HTTP/1.0\r\n\r\n", all).contains("Connection: close"));

    let long = "x".repeat(70_000);
    let bad = [
        ("GET / HTTP/1.1\r\n\r\n", 400),
        ("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n", 400),
        ("GET  / HTTP/1.1\r\n@\r\n", 400),
        ("GET / HTTP/2.0\r\n@\r\n", 505),
        ("GET nope HTTP/1.1\r\n@\r\n", 400),
        ("GET / HTTP/1.1\r\n@A : b\r\n\r\n", 400),
        ("GET / HTTP/1.1\r\n@A: b\r\n c\r\n\r\n", 400),
        ("GET / HTTP/1.1\r\n@A: b\nX: y\r\n\r\n", 400),
        ("GET / HTTP/1.1\r\n@A: \0\r\n\r\n", 400),
        ("POST / HTTP/1.1\r\n@Content-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", 400),
        ("POST / HTTP/1.1\r\n@Content-Length: 3\r\nContent-Length: 4\r\n\r\nabcd", 400),
        ("POST / HTTP/1.1\r\n@Content-Length: +3\r\n\r\nabc", 400),
        ("POST / HTTP/1.1\r\n@Content-Length: 99999999\r\n\r\n", 413),
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: gzip, chunked\r\n\r\n", 501),
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\nzz\r\n", 400),
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\n3;\ra\r\nabc\r\n0\r\n\r\n", 400),
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n", 400),
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\nFFFFFFFFFFFFFFFFF\r\n", 413),
        (&format!("GET / HTTP/1.1\r\n@A: {long}\r\n\r\n"), 431),
        (&long, 431),
    ];
    for (req, code) in bad {
        let r = send(fill(req).as_bytes(), all);
        assert!(r.starts_with(&format!("HTTP/1.1 {code} ")), "{code} kerak: {}\n{r}", &req[..req.len().min(200)]);
    }

    // Umumiy xotira to'lsa, o'rtacha so'rov ham 503 oladi, kichigi esa o'taveradi.
    let mid = fill(&format!("POST / HTTP/1.1\r\n@Content-Length: 100000\r\n\r\n{}", "m".repeat(100_000)));
    let until = |code: &str| {
        let t = std::time::Instant::now();
        while !send(mid.as_bytes(), all).starts_with(code) {
            assert!(t.elapsed().as_secs() < 10, "{code} kelmadi");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let hold = |count: usize, len: usize| -> Vec<TcpStream> {
        let req = [format!("POST / HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", len + 9).as_bytes(), &vec![b'b'; len]].concat();
        let one = |_| {
            let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
            c.write_all(&req).unwrap();
            c
        };
        (0..count).map(one).collect()
    };
    // Katta tanalar diskda: xotira bo'sh qoladi.
    let big = hold(16, 8_500_000);
    std::thread::sleep(Duration::from_millis(500));
    assert!(send(mid.as_bytes(), all).starts_with("HTTP/1.1 200 "));
    drop(big);
    // Har biri 1 MiB bufer egallaydi, hammasi 256 MiB.
    let held = hold(256, 1_000_000);
    until("HTTP/1.1 503 ");
    assert!(send(post.as_bytes(), all).starts_with("HTTP/1.1 200 "));
    drop(held);
    until("HTTP/1.1 200 ");

    // Buzilgan so'rovlar serverni qulatmasligi kerak.
    let mut rng = Rng(77);
    for _ in 0..2000 {
        let mut b = (keep.to_string() + if rng.below(2) == 0 { &post } else { &chunked }).into_bytes();
        for _ in 0..rng.below(4) + 1 {
            let i = rng.below(b.len());
            match rng.below(3) {
                0 => b[i] = rng.below(256) as u8,
                1 => drop(b.drain(i..(i + 5).min(b.len()))),
                _ => drop(b.splice(i..i, *b"\r\n")),
            }
        }
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = c.write_all(&b);
    }
    assert!(send(fill("GET /stop HTTP/1.1\r\n@\r\n").as_bytes(), all).contains("200"));
    let mut err = String::new();
    srv.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert_eq!((srv.wait().unwrap().code(), err.as_str()), (Some(0), ""));
}

/// Formatter: repodagi kod allaqachon tartibli, buzilgan bo'sh joylar esa tiklanadi.
/// Sinov serverlari: `tests/http/NAME.rv` sanitizer ostida, `cwd` papkasida ishga tushadi.
struct Site {
    srv: std::process::Child,
    port: u16,
    /// Jurnal doim o'qib turiladi: quvur to'lsa, server yozishda qotib qoladi.
    log: std::thread::JoinHandle<String>,
}

impl Site {
    fn start(exe: &Path, cwd: &Path, asan: &str) -> Site {
        let mut c = Command::new(exe);
        c.current_dir(cwd).env("ASAN_OPTIONS", asan).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut srv = c.spawn().unwrap();
        let mut url = String::new();
        BufReader::new(srv.stdout.take().unwrap()).read_line(&mut url).unwrap();
        let mut err = srv.stderr.take().unwrap();
        let log = std::thread::spawn(move || {
            let mut b = Vec::new();
            err.read_to_end(&mut b).unwrap();
            String::from_utf8_lossy(&b).into_owned()
        });
        Site { srv, port: url.trim().rsplit(':').next().unwrap().parse().unwrap(), log }
    }

    /// `head` ning birinchi qatori `GET /yo'l`, qolganlari sarlavhalar.
    fn ask(&self, head: &str, body: &[u8]) -> String {
        let (line, rest) = head.split_once('\n').unwrap_or((head, ""));
        let mut req = format!("{line} HTTP/1.1\r\nHost: x.uz\r\nConnection: close\r\n");
        for h in rest.lines() {
            req += &format!("{h}\r\n");
        }
        if !line.starts_with("GET") {
            req += &format!("Content-Length: {}\r\n", body.len());
        }
        let mut c = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        c.write_all(&[req.as_bytes(), b"\r\n", body].concat()).unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap_or_else(|e| panic!("{e}: {head}"));
        String::from_utf8_lossy(&out).into_owned()
    }

    fn expect(&self, head: &str, body: &str, code: u16, has: &[&str]) -> String {
        let r = self.ask(head, body.as_bytes());
        assert!(r.starts_with(&format!("HTTP/1.1 {code} ")), "{code} kerak: {head}\n{r}");
        for h in has {
            assert!(r.contains(h), "`{h}` yo'q: {head}\n{r}");
        }
        r
    }

    /// SIGTERM yuboradi, chiqish kodi 0 bo'lishi shart. Stderr matnini qaytaradi.
    fn stop(mut self) -> String {
        let pid = self.srv.id().to_string();
        assert!(Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
        let code = self.srv.wait().unwrap().code();
        let err = self.log.join().unwrap();
        assert_eq!(code, Some(0), "{err}");
        err
    }
}

fn site_exe(name: &str, out: &Path) -> PathBuf {
    let exe = out.join("app");
    let mut o = Command::new(env!("CARGO_BIN_EXE_raven"));
    let o = o.args(["build", "--sanitize"]).arg(dir("http").join(name)).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

/// Oddiy WebSocket mijozi: baytlarni o'zi yig'adi, shuning uchun qoidabuzar kadrlarni ham yubora oladi.
struct Sock(BufReader<TcpStream>);

impl Sock {
    /// RFC 6455 dagi namunaviy kalit bilan ulanadi. `extra`: qo'shimcha sarlavhalar, `after`: shu zahoti ketadigan kadrlar.
    fn open(s: &Site, path: &str, extra: &str, after: &[u8]) -> (Sock, String) {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: x.uz\r\nUpgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\n\
            Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n");
        c.write_all(&[req.as_bytes(), after].concat()).unwrap();
        let mut r = BufReader::new(c);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert!(r.read_line(&mut head).unwrap() > 0, "{head}");
        }
        (Sock(r), head)
    }

    fn live(s: &Site, path: &str) -> Sock {
        let (c, head) = Sock::open(s, path, "", b"");
        assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
        c
    }

    fn frame(first: u8, body: &[u8]) -> Vec<u8> {
        let mut f = vec![first];
        match body.len() {
            n @ 0..126 => f.push(0x80 | n as u8),
            n @ 126..65536 => { f.push(0xFE); f.extend((n as u16).to_be_bytes()) }
            n => { f.push(0xFF); f.extend((n as u64).to_be_bytes()) }
        }
        let key = [0x37, 0xFA, 0x21, 0x3D];
        f.extend(key);
        f.extend(body.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        f
    }

    fn raw(&mut self, bytes: &[u8]) { self.0.get_mut().write_all(bytes).unwrap(); }

    fn say(&mut self, text: &str) { self.raw(&Sock::frame(0x81, text.as_bytes())); }

    /// Navbatdagi kadr: birinchi bayti va tanasi. Ulanish uzilgan bo'lsa, None.
    fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut h = [0; 2];
        self.0.read_exact(&mut h).ok()?;
        let n = match h[1] {
            126 => { let mut b = [0; 2]; self.0.read_exact(&mut b).ok()?; u16::from_be_bytes(b) as usize }
            127 => { let mut b = [0; 8]; self.0.read_exact(&mut b).ok()?; u64::from_be_bytes(b) as usize }
            n => n as usize,
        };
        assert!(n < 128 || h[1] >= 126, "server kadri niqoblangan");
        let mut b = vec![0; n];
        self.0.read_exact(&mut b).ok()?;
        Some((h[0], b))
    }

    fn hear(&mut self, text: &str) {
        let (op, b) = self.next().unwrap_or_else(|| panic!("`{text}` o'rniga ulanish uzildi"));
        assert_eq!((op, String::from_utf8_lossy(&b).as_ref()), (0x81, text));
    }

    /// Close kadri keladi, keyin ulanish yopiladi. Kod 0: kodsiz.
    fn closed(&mut self, code: u16, why: &str) {
        let (op, b) = self.next().unwrap_or_else(|| panic!("Close {code} o'rniga ulanish uzildi"));
        let want = if code == 0 { vec![] } else { [&code.to_be_bytes(), why.as_bytes()].concat() };
        assert_eq!((op, &b), (0x88, &want), "{code}");
        let _ = self.0.get_mut().write_all(&Sock::frame(0x88, &want));
        assert!(self.next().is_none());
    }
}

/// WebSocket: RFC 6455 qoidalari, mavzular, chegaralar, panic, to'xtash va buzilgan kadrlar.
#[test]
fn web_socket() {
    let d = temp("socket");
    for sub in ["public", "views"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    let exe = site_exe("site.rv", &d);
    let s = Site::start(&exe, &d, "detect_leaks=0");
    let f = Sock::frame;

    // Ulanish. So'rov bilan birga kelgan kadr yo'qolmaydi.
    let (mut c, head) = Sock::open(&s, "/live/a", "Cookie: til=uz\r\nOrigin: http://x.uz\r\n", &f(0x81, b"salom"));
    for h in ["HTTP/1.1 101 ", "\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n", "\r\nX-Mid: bor"] {
        assert!(head.contains(h), "{head}");
    }
    assert!(!head.contains("Content-Length"), "{head}");
    c.hear("echo: salom");
    c.say("json");
    c.hear("{\"ip\":\"127.0.0.1\",\"til\":\"uz\"}");
    c.hear("echo: json");
    let up = "\nUpgrade: websocket\nConnection: Upgrade";
    let key = "\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==";
    s.expect("GET /live/a", "", 426, &["Upgrade: websocket", "Sec-WebSocket-Version: 13"]);
    s.expect(&format!("GET /live/a{up}{key}\nSec-WebSocket-Version: 8"), "", 426, &["Sec-WebSocket-Version: 13"]);
    s.expect(&format!("GET /live/a{up}\nSec-WebSocket-Version: 13"), "", 400, &[]);
    s.expect(&format!("GET /live/a{up}\nSec-WebSocket-Key: qisqa\nSec-WebSocket-Version: 13"), "", 400, &[]);
    s.expect("POST /live/a", "", 405, &[]);
    for (path, extra, code) in [("/live/a", "Origin: https://yomon.uz\r\n", 403), ("/live/a", "Origin: null\r\n", 403),
        ("/admin/live/a", "", 403), ("/live/a", "Origin: https://ok.uz\r\n", 101), ("/admin/live/a", "X-Key: kalit\r\n", 101)] {
        let (_, head) = Sock::open(&s, path, extra, b"");
        assert!(head.starts_with(&format!("HTTP/1.1 {code} ")), "{path} {extra} {head}");
    }

    // Middleware o'zgartirgan holat handler'ga yetadi.
    for (path, extra, want) in [("/live/a%23%25?x=%20", "", "mehmon /live/a%23%25?x=%20"), ("/admin/live/a", "X-Key: kalit\r\n", "admin /admin/live/a")] {
        let (mut k, _) = Sock::open(&s, path, extra, b"");
        k.say("kim");
        k.hear(want);
    }

    // Uzunliklar, bo'laklar, orasidagi ping, baytma-bayt kelish.
    for n in [0, 125, 126, 65535, 65536] {
        let t = "z".repeat(n);
        c.say(&t);
        c.hear(&format!("echo: {t}"));
    }
    c.say("katta 5000000");
    c.hear(&"x".repeat(5_000_000));
    c.hear("echo: katta 5000000");
    c.raw(&[f(0x01, b"o\xCA"), f(0x89, b"jon"), f(0x00, b""), f(0x8A, b"keraksiz"), f(0x80, b"\xBBz")].concat());
    assert_eq!(c.next().unwrap(), (0x8A, b"jon".to_vec()));
    c.hear("echo: o\u{2BB}z");
    for b in f(0x81, b"sekin") {
        c.raw(&[b]);
        std::thread::sleep(Duration::from_millis(2));
    }
    c.hear("echo: sekin");

    // Mavzular.
    let mut e = Sock::live(&s, "/live/a");
    let mut other = Sock::live(&s, "/live/b");
    e.say("tayyor");
    e.hear("echo: tayyor");
    c.say("hamma yangilik");
    c.hear("yangilik");
    e.hear("yangilik");
    e.say("chiq");
    e.hear("echo: chiq");
    c.say("hamma ikki");
    c.hear("ikki");
    e.say("jim");
    e.hear("echo: jim");
    other.say("jim");
    other.hear("echo: jim");

    // Yopilish.
    c.raw(&f(0x88, &[&1000u16.to_be_bytes()[..], b"xayr"].concat()));
    c.closed(1000, "");
    e.raw(&f(0x88, b""));
    e.closed(0, "");
    let code = |n: u16| n.to_be_bytes().to_vec();
    let bad: Vec<(Vec<u8>, u16)> = vec![
        (b"\x81\x02hi".to_vec(), 1002),
        (f(0xC1, b"rsv"), 1002),
        (f(0x83, b""), 1002),
        (f(0x8B, b""), 1002),
        (f(0x09, b""), 1002),
        (f(0x89, &[0; 126]), 1002),
        (f(0x80, b"boshsiz"), 1002),
        ([f(0x01, b"a"), f(0x81, b"b")].concat(), 1002),
        (b"\x81\xFE\x00\x05\0\0\0\0salom".to_vec(), 1002),
        (b"\x81\xFF\x00\0\0\0\0\0\x01\0\0\0\0\0".to_vec(), 1002),
        (b"\x81\xFF\xFF\0\0\0\0\0\x01\0\0\0\0\0".to_vec(), 1002),
        (f(0x88, b"x"), 1002),
        (f(0x88, &code(1005)), 1002),
        (f(0x88, &code(999)), 1002),
        (f(0x88, &[&code(1000)[..], b"\xFF"].concat()), 1007),
        (f(0x88, &code(4001)), 4001),
        (f(0x82, b"bin"), 1003),
        (f(0x81, b"\xED\xA0\x80"), 1007),
        (f(0x81, b"\xC0\xAF"), 1007),
        (f(0x81, b"yarim \xE2\x82"), 1007),
        (f(0x81, &[b'a'; 65537]), 1009),
        ([f(0x01, &[b'a'; 65000]), f(0x80, &[b'a'; 1000])].concat(), 1009),
    ];
    for (bytes, code) in bad {
        let mut c = Sock::live(&s, "/live/c");
        c.raw(&bytes);
        c.closed(code, "");
    }
    for (word, code, why) in [("fail", 1008, "Ruxsat yo'q"), ("ichki", 1011, ""), ("boom", 1011, ""), ("tamom", 1000, ""), ("yop", 1000, ""), ("tx", 1000, "")] {
        let mut c = Sock::live(&s, "/live/c");
        c.say(word);
        c.closed(code, why);
    }
    // Yopilmagan tranzaksiya bekor bo'lgan: bazaga yozish ishlaydi.
    s.expect("POST /notes\nContent-Type: application/json", "{\"text\":\"a\",\"done\":true,\"tags\":[]}", 201, &[]);

    // `recv` siz sikl mijoz ketganini sezadi.
    other.say("chiq");
    other.hear("echo: chiq");
    let mut t = Sock::live(&s, "/live/tiklar");
    t.say("tayyor");
    t.hear("echo: tayyor");
    let mut k = Sock::live(&s, "/ticks");
    k.hear("tik");
    k.raw(&f(0x88, &code(1000)));
    t.hear("tugadi");
    drop(Sock::live(&s, "/ticks"));
    t.hear("tugadi");

    // O'qimayotgan mijoz uziladi, boshqalariga xalaqit bermaydi.
    let lazy = Sock::live(&s, "/live/tiklar");
    let big = "y".repeat(60_000);
    for _ in 0..400 {
        t.say(&format!("hamma {big}"));
        t.hear(&big);
    }
    drop(lazy);

    // Handler band bo'lsa ham, o'qiyotgan mijozning navbati bo'shaydi va u uzilmaydi.
    let mut b = Sock::live(&s, "/live/tiklar");
    b.say("tayyor");
    b.hear("echo: tayyor");
    b.say("band");
    for _ in 0..45 {
        t.say(&format!("hamma {big}"));
        t.hear(&big);
    }
    let want = big.clone();
    let reader = std::thread::spawn(move || {
        // Publish ko'proq vaqt olsa, javob xabarlar orasiga tushadi.
        let mut got = 0;
        while got < 86 {
            let (op, m) = b.next().expect("o'qiyotgan mijoz uzildi");
            assert!(op == 0x81 && (m == want.as_bytes() || m == b"echo: band"), "{op:#x} {} bayt, {got} ta xabardan keyin", m.len());
            got += 1;
        }
    });
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..40 {
        t.say(&format!("hamma {big}"));
        t.hear(&big);
        std::thread::sleep(Duration::from_millis(10));
    }
    reader.join().unwrap();

    // Buzilgan kadrlar serverni yiqitmaydi.
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut rnd = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
    let good = [f(0x81, b"salom"), f(0x01, b"bir"), f(0x89, b"p"), f(0x80, b"ikki"), f(0x81, &[b'k'; 300]), f(0x88, &code(1000))].concat();
    for _ in 0..500 {
        let mut b = good.clone();
        for _ in 0..1 + rnd(4) {
            let i = rnd(b.len());
            match rnd(3) { 0 => b[i] = rnd(256) as u8, 1 if b.len() > 1 => { b.remove(i); } _ => b.truncate(i + 1) }
        }
        let (mut c, head) = Sock::open(&s, "/live/fuzz", "", &b);
        assert!(head.starts_with("HTTP/1.1 101 ") || head.starts_with("HTTP/1.1 503 "), "{head}");
        let _ = c.0.get_mut().shutdown(std::net::Shutdown::Write);
        while c.next().is_some() {}
    }

    // Chegara: 40 ta ulanish, ortig'iga 503. Joy bo'shagach, yana ulanadi.
    let mut all = Vec::new();
    let full = loop {
        let (c, head) = Sock::open(&s, "/live/d", "", b"");
        if !head.starts_with("HTTP/1.1 101 ") { break head; }
        all.push(c);
        assert!(all.len() <= 40);
    };
    assert!(full.starts_with("HTTP/1.1 503 "), "{full}");
    assert!(all.len() >= 30, "{}", all.len());
    s.expect("GET /", "", 200, &[]);
    all.truncate(5);
    std::thread::sleep(Duration::from_millis(200));
    all.push(Sock::live(&s, "/live/d"));

    // To'xtash: hammaga 1001.
    let stop = std::thread::spawn(move || s.stop());
    for c in all.iter_mut().chain([&mut t, &mut other]) {
        c.closed(1001, "");
    }
    let log = stop.join().unwrap();
    assert!(log.contains("xato: WS /live/c: maxfiy sabab") && log.contains("tranzaksiyani yopmadi"), "{log}");
    assert!(!log.contains("Sanitizer") && !log.contains("runtime error"), "{log}");
}

/// Oqimli javob, SSE, diskka yig'iladigan katta tana va gzip.
#[test]
fn web_flow() {
    let d = temp("flow");
    std::fs::create_dir_all(d.join("public")).unwrap();
    let js = "let salom = 'dunyo';\n".repeat(500);
    std::fs::write(d.join("public/a.js"), &js).unwrap();
    let exe = site_exe("flow.rv", &d);
    let s = Site::start(&exe, &d, "detect_leaks=0");
    let open = |path: &str| {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        c.write_all(format!("GET {path} HTTP/1.1\r\nHost: x.uz\r\n\r\n").as_bytes()).unwrap();
        BufReader::new(c)
    };
    // Bo'laklarni yig'adi. Ikkinchisi: oxirgi bo'lak kelganmi.
    let body = |r: &str| {
        let (head, mut b) = r.split_once("\r\n\r\n").unwrap();
        assert!(head.contains("Transfer-Encoding: chunked") && !head.contains("Content-Length"), "{head}");
        let mut out = String::new();
        loop {
            let Some((n, rest)) = b.split_once("\r\n") else { return (out, false) };
            let n = usize::from_str_radix(n, 16).unwrap();
            if n == 0 {
                assert_eq!(rest, "\r\n");
                return (out, true);
            }
            out += &rest[..n];
            b = rest[n..].strip_prefix("\r\n").unwrap();
        }
    };

    // Oqim: tartib, bo'sh bo'lak, xato va panic'da oxirgi bo'lak yo'q, HTTP/1.0, HEAD, middleware.
    let r = s.expect("GET /rows/3", "", 200, &["Content-Type: text/csv", "nosniff", "Connection: close", "X-Request-Id: "]);
    assert_eq!(body(&r), ("0,x\n1,x\n2,x\n".into(), true));
    let (text, done) = body(&s.expect("GET /rows/300?len=50000", "", 200, &[]));
    assert!(done && text.len() > 15_000_000 && text.lines().enumerate().all(|(i, l)| l.len() > 50_000 && l.starts_with(&format!("{i},"))));
    assert_eq!(body(&s.expect("GET /rows/2?err=1", "", 200, &[])), ("0,x\n1,x\n".into(), false));
    assert_eq!(body(&s.expect("GET /rows/2?panic=1", "", 200, &[])), ("0,x\n1,x\n".into(), false));
    let r = s.expect("HEAD /rows/3", "", 200, &["Content-Type: text/csv"]);
    assert!(r.ends_with("\r\n\r\n"), "{r}");
    s.expect("GET /secret/rows/3", "", 403, &[]);
    s.expect("GET /secret/rows/3\nX-Key: kalit", "", 200, &[]);
    let old = |path: &str| {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes()).unwrap();
        let mut out = String::new();
        let r = c.read_to_string(&mut out);
        (out, r.is_ok())
    };
    let (r, clean) = old("/rows/2");
    assert!(clean && !r.contains("chunked") && r.ends_with("\r\n\r\n0,x\n1,x\n"), "{r}");
    assert!(!old("/rows/2?err=1").1);

    // SSE: nomli xabar, mavzu, ko'p qatorli matn.
    let line = |c: &mut BufReader<TcpStream>| {
        let mut l = String::new();
        c.read_line(&mut l).unwrap();
        l
    };
    let until = |c: &mut BufReader<TcpStream>, want: &str| loop {
        let l = line(c);
        assert!(!l.is_empty(), "`{want}` kelmadi");
        if l == want { return; }
    };
    let mut a = open("/live/a");
    for want in ["Content-Type: text/event-stream; charset=utf-8\r\n", "Cache-Control: no-store\r\n", "X-Accel-Buffering: no\r\n"] {
        let mut h = open("/live/h");
        until(&mut h, want);
    }
    for want in ["id: 7\n", "event: boshlanish\n", "data: bir\n", "data: ikki\n", "\n"] { until(&mut a, want); }
    s.expect("POST /say/a", "x\r\ny\rz", 200, &[]);
    for want in ["data: x\n", "data: y\n", "data: z\n", "\n"] { until(&mut a, want); }

    // Ketgan mijoz darrov seziladi, joyi bo'shaydi.
    let mut gone = open("/live/ketdi");
    until(&mut gone, "data: ikki\n");
    drop(a);
    until(&mut gone, "data: a\n");
    let mut t = open("/ticks");
    until(&mut t, "data: tik\n");
    drop(t);
    until(&mut gone, "data: tiklar\n");
    let all: Vec<_> = (0..3).map(|_| { let mut c = open("/live/b"); until(&mut c, "data: ikki\n"); c }).collect();
    s.expect("GET /live/b", "", 503, &[]);
    drop(all);
    for _ in 0..3 { until(&mut gone, "data: b\n"); }

    // Katta fayl: max_body dan katta, lekin max_upload ichida. Oddiy tana esa max_body da to'xtaydi.
    let data: Vec<u8> = b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..20_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)).collect();
    let form = |data: &[u8]| [b"--B\r\nContent-Disposition: form-data; name=\"f\"; filename=\"a.bin\"\r\n\r\n", data, b"\r\n--B--\r\n"].concat();
    let up = "POST /upload\nContent-Type: multipart/form-data; boundary=B";
    let name = |r: &str| r.split("\"name\":\"").nth(1).unwrap_or_else(|| panic!("{r}")).split('"').next().unwrap().to_string();
    let tail: String = data[data.len() - 4..].iter().map(|b| format!("{b:02x}")).collect();
    std::thread::scope(|t| {
        for _ in 0..4 {
            t.spawn(|| {
                let r = s.ask(up, &form(&data));
                assert!(r.contains(&format!("{{\"size\":{},\"kind\":\"image/png\",\"tail\":\"{tail}\",\"past\":0,", data.len())), "{r}");
                assert!(std::fs::read(d.join("uploads").join(name(&r))).unwrap() == data);
            });
        }
    });
    // Bo'laklab kelgan tana ham diskda yig'iladi, ortidan kelgan so'rov yo'qolmaydi.
    let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    c.write_all(b"POST /upload HTTP/1.1\r\nHost: x\r\nContent-Type: multipart/form-data; boundary=B\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
    for part in form(&data).chunks(777_777) {
        c.write_all(&[format!("{:x}\r\n", part.len()).as_bytes(), part, b"\r\n"].concat()).unwrap();
    }
    c.write_all(b"0\r\n\r\nGET /rows/1 HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).unwrap();
    assert!(out.ends_with("0,x\n\r\n0\r\n\r\n"), "{out}");
    assert!(std::fs::read(d.join("uploads").join(name(&out))).unwrap() == data);
    s.expect("POST /size", &"a".repeat(2 << 20), 200, &["\r\n\r\n2097152"]);
    for (kind, n) in [("text/plain", (2 << 20) + 1), ("multipart/form-data; boundary=B", (64 << 20) + 1)] {
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        c.write_all(format!("POST /size HTTP/1.1\r\nHost: x\r\nContent-Type: {kind}\r\nContent-Length: {n}\r\n\r\n").as_bytes()).unwrap();
        let mut b = [0; 12];
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"HTTP/1.1 413");
    }

    // gzip: kelishuv, cookie'li so'rov, rasm, statik fayl va uning ETag'i.
    let gz = "\nAccept-Encoding: br, gzip;q=0.5";
    let coded = "Content-Encoding: gzip";
    for (head, want) in [(format!("GET /big{gz}"), true), (format!("GET /big{gz}\nAuthorization: Bearer x"), true), ("GET /big".into(), false),
        ("GET /big\nAccept-Encoding: gzip;q=0.0, br".into(), false), (format!("GET /big{gz}\nCookie: a=1"), false), (format!("GET /big?cookie=1{gz}"), false),
        (format!("GET /big?png=1{gz}"), false), (format!("GET /s/a.js{gz}"), true), (format!("GET /s/a.js{gz}\nCookie: a=1"), true),
        (format!("GET /file{gz}"), false), (format!("GET /s/a.js{gz}\nRange: bytes=0-3"), false)] {
        let r = s.ask(&head, b"");
        assert_eq!(r.contains(coded), want, "{head}\n{r}");
        assert_eq!(r.contains("Vary: Accept-Encoding"), !head.contains("png") && !head.contains("/file"), "{head}\n{r}");
    }
    for (path, want) in [("big", "salom dunyo ".repeat(1000)), ("s/a.js", js.clone()), ("s/a.js", js.clone())] {
        let o = Command::new("curl").args(["-s", "--compressed", &format!("http://127.0.0.1:{}/{path}", s.port)]).output().unwrap();
        assert!(o.stdout == want.as_bytes(), "{path}");
    }
    let tag = |r: &str| r.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap().to_string();
    let (plain, packed) = (tag(&s.ask("GET /s/a.js", b"")), tag(&s.ask(&format!("GET /s/a.js{gz}"), b"")));
    assert_ne!(plain, packed);
    s.expect(&format!("GET /s/a.js{gz}\nIf-None-Match: {packed}"), "", 304, &[]);
    s.expect(&format!("GET /s/a.js{gz}\nIf-None-Match: {plain}"), "", 200, &[coded]);
    std::fs::write(d.join("public/a.js"), "x".repeat(5000)).unwrap();
    let o = Command::new("curl").args(["-s", "--compressed", &format!("http://127.0.0.1:{}/s/a.js", s.port)]).output().unwrap();
    assert_eq!(o.stdout, "x".repeat(5000).as_bytes());

    // To'xtash: kutib turgan SSE yopiladi, boshlangan oqim oxirigacha yetadi.
    let mut long = open("/rows/300?len=50000");
    until(&mut long, "\r\n");
    std::thread::scope(|t| {
        let h = t.spawn(move || { let mut b = Vec::new(); long.read_to_end(&mut b).unwrap(); b });
        let err = s.stop();
        assert!(h.join().unwrap().ends_with(b"\r\n0\r\n\r\n"));
        assert!(err.contains("GET /rows/2: maxfiy sabab"), "{err}");
        assert!(!err.contains("Sanitizer") && !err.contains("runtime error"), "{err}");
    });
    let mut rest = String::new();
    gone.read_to_string(&mut rest).unwrap();
    assert!(rest.ends_with("0\r\n\r\n"), "{rest}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// `web` moduli: yo'llar, himoya, statik fayllar, formalar, yuklash, login, panic va buzilgan so'rovlar.
#[test]
fn web_wire() {
    let d = temp("web");
    std::fs::create_dir_all(d.join("public/docs")).unwrap();
    std::fs::create_dir(d.join("views")).unwrap();
    for (name, text) in [("public/a.css", "body{}\n"), ("public/index.html", "bosh"), ("public/docs/index.html", "ichki"),
        ("views/p.html", "<p title=\"{{ x }}\">{{ x }}</p>"), ("views/asset.html", "{{ asset(x) }} <link href=\"{{ asset(\"/s/a.css\") }}\">"), ("public/.secret", "sir"), ("tashqi.txt", "sir")] {
        std::fs::write(d.join(name), text).unwrap();
    }
    std::os::unix::fs::symlink("/etc/passwd", d.join("public/link")).unwrap();
    let exe = site_exe("site.rv", &d);
    let s = Site::start(&exe, &d, "");

    // Yo'llar.
    let r = s.expect("GET /", "", 200, &["\r\nX-Mid: bor  X-Bad: 1\r\n", "nosniff", "X-Frame-Options: SAMEORIGIN", "<h1>salom</h1>"]);
    assert!(!r.contains("\r\nX-Bad"), "{r}");
    s.expect("GET /notes/new", "", 200, &["aniq yo'l"]);
    s.expect("GET /notes/5", "", 404, &["{\"error\":\"Topilmadi\"}"]);
    s.expect("GET /notes/abc", "", 404, &[]);
    s.expect("GET /yoq\nAccept: text/html", "", 404, &["<h1>404</h1>"]);
    s.expect("GET /yoq\nAccept: application/json", "", 404, &["{\"error\""]);
    s.expect("DELETE /notes", "", 405, &["Allow: POST, GET, HEAD, OPTIONS"]);
    s.expect("OPTIONS /notes", "", 204, &[]);
    assert!(s.expect("HEAD /", "", 200, &["Content-Length: 14"]).ends_with("\r\n\r\n"));
    s.expect("GET /echo/a%2Fb/c/d%2F../e", "", 200, &["{\"a\":\"a/b\",\"rest\":\"c/d%2F../e\"}"]);
    s.expect("GET /page", "", 200, &["<p title=\"&lt;b&gt;\">&lt;b&gt;</p>", "text/html"]);
    s.expect("GET /admin", "", 403, &["Ruxsat yo'q"]);
    s.expect("GET /%61dmin/x", "", 403, &[]);
    s.expect("GET /admin/", "", 403, &[]);
    s.expect("GET /admin/x\nX-Key: kalit", "", 200, &[]);
    s.expect("GET /f", "", 200, &["aniq yo'l"]);
    s.expect("GET /f/a.css", "", 200, &["body{}"]);
    // `web.file` uchun bir xil bo'lgan yo'llar middleware'ni aylanib o'tmaydi.
    for same in ["f/docs", "f/./docs", "f//docs", "f/%2e/docs", "f/docs%2F.", "g/docs%2Findex.html", "g/.%2Fdocs%2Findex.html"] {
        s.expect(&format!("GET /{same}/index.html"), "", 403, &[]);
        s.expect(&format!("GET /{same}"), "", 403, &[]);
    }

    // JSON va formalar.
    let form = "\nContent-Type: application/x-www-form-urlencoded";
    s.expect(&format!("POST /notes{form}"), "text=salom+dunyo&tags=a&tags=b&done=on&n=5", 201,
        &["{\"id\":1,\"note\":{\"text\":\"salom dunyo\",\"done\":true,\"tags\":[\"a\",\"b\"],\"n\":5}}"]);
    s.expect(&format!("POST /form{form}"), "text=x&tags=yakka&n=", 200, &["{\"text\":\"x\",\"done\":false,\"tags\":[\"yakka\"],\"n\":null}"]);
    s.expect("POST /notes\nContent-Type: application/json", "{\"text\":5}", 400, &["text: satr kutilgan"]);
    s.expect("GET /notes?page=2&q=a%26b", "", 200, &["{\"page\":2,\"q\":\"a&b\"}"]);
    s.expect("GET /notes?page=x", "", 400, &["page"]);
    s.expect("GET /echo/1\nCookie: til=o%27z", "", 200, &["\"til\":\"o'z\""]);

    // Statik fayllar.
    s.expect("GET /s", "", 303, &["Location: /s/"]);
    s.expect("GET /s/", "", 200, &["bosh"]);
    s.expect("GET /s/docs/", "", 200, &["ichki"]);
    for bad in ["../tashqi.txt", "%2e%2e/tashqi.txt", "..%2ftashqi.txt", ".secret", "link", "a.css/", "%00", "docs/../.secret"] {
        s.expect(&format!("GET /s/{bad}"), "", 404, &[]);
    }
    let r = s.expect("GET /s/a.css", "", 200, &["Content-Type: text/css; charset=utf-8", "Cache-Control: no-cache"]);
    let tag = r.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap();
    s.expect(&format!("GET /s/a.css\nIf-None-Match: {tag}"), "", 304, &[]);
    assert!(s.expect("GET /s/a.css\nRange: bytes=1-3", "", 206, &["Content-Range: bytes 1-3/7"]).ends_with("\r\n\r\nody"));
    s.expect("HEAD /s/a.css\nRange: bytes=1-3", "", 200, &["Content-Length: 7"]);
    s.expect("GET /s/a.css\nRange: bytes=99-", "", 416, &["Content-Range: bytes */7"]);
    s.expect(&format!("GET /s/a.css\nRange: bytes=1-3\nIf-Range: {tag}"), "", 206, &[]);
    s.expect("GET /s/a.css\nRange: bytes=1-3\nIf-Range: \"eski\"", "", 200, &[]);

    // `asset`: manzil mazmunga bog'langan, `v` mos kelsagina uzoq saqlanadi.
    let url = |s: &Site| s.expect("GET /asset?x=/s/docs/index.html", "", 200, &["/s/docs/index.html?v="]).split('"').nth(1).unwrap().to_string();
    let old = url(&s);
    assert!(old.starts_with("/s/a.css?v=") && old.len() == 27, "{old}");
    let forever = "Cache-Control: public, max-age=31536000, immutable";
    assert!(!s.expect(&format!("GET {old}"), "", 200, &[forever, "body{}"]).contains("no-cache"));
    s.expect("GET /s/a.css?v=0123456789abcdef", "", 200, &["Cache-Control: no-cache"]);
    for bad in ["/s/yoq.css", "/s/.secret", "/s/link", "/s/docs", "/s/docs/../a.css", "/boshqa/a.css", ""] {
        s.expect(&format!("GET /asset?x={bad}"), "", 500, &[]);
    }
    std::fs::write(d.join("public/a.css"), "p{}\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let new = url(&s);
    assert_ne!(new, old);
    s.expect(&format!("GET {old}"), "", 200, &["Cache-Control: no-cache", "p{}"]);
    s.expect(&format!("GET {new}"), "", 200, &[forever]);

    // Begona saytlar, CORS va proksi.
    s.expect(&format!("POST /form\nOrigin: https://yomon.uz{form}"), "text=a", 403, &[]);
    s.expect(&format!("POST /form\nSec-Fetch-Site: cross-site{form}"), "text=a", 403, &[]);
    s.expect(&format!("POST /form\nOrigin: http://x.uz{form}"), "text=a", 200, &[]);
    s.expect(&format!("POST /form\nOrigin: https://ok.uz{form}"), "text=a", 200, &["Access-Control-Allow-Origin: https://ok.uz", "Vary: Origin"]);
    s.expect("OPTIONS /notes\nOrigin: https://ok.uz\nAccess-Control-Request-Method: POST", "", 204, &["Access-Control-Allow-Methods: POST"]);
    let r = s.expect("GET /\nOrigin: https://yomon.uz", "", 200, &[]);
    assert!(!r.contains("Access-Control"), "{r}");
    s.expect("GET /echo/1\nX-Forwarded-For: 9.9.9.9, 1.2.3.4\nX-Forwarded-Proto: https", "", 200, &["\"ip\":\"1.2.3.4\",\"https\":true"]);

    // Fayl yuklash. Ichida `\0` va chegaraga o'xshash baytlar bor.
    let data: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 256) as u8).chain(*b"\r\n--Bx\r\n--").collect();
    let part = |field: &str, name: &str| {
        let head = format!("--B\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n");
        [b"--B\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nsalom\r\n", head.as_bytes(), &data, b"\r\n--B--\r\n"].concat()
    };
    let up = "POST /upload\nContent-Type: multipart/form-data; boundary=B";
    let r = s.ask(up, &part("rasm", "../../yomon.png"));
    assert!(r.contains(&format!("\"size\":{}", data.len())), "{r}");
    let name = r.split("\"saved\":\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(name.len() == 36 && name.ends_with(".png"), "{r}");
    assert_eq!(std::fs::read(d.join("uploads").join(name)).unwrap(), data);
    s.expect(&format!("GET /saved/{name}"), "", 200, &["Content-Type: image/png"]);
    s.expect("GET /saved/..%2ftashqi.txt", "", 404, &[]);
    assert!(s.ask(up, &part("rasm", "x.html")).starts_with("HTTP/1.1 400 "));
    assert!(s.ask(up, &part("boshqa", "x.png")).starts_with("HTTP/1.1 400 "));
    assert!(s.ask(up, b"--B\r\nbuzuq").starts_with("HTTP/1.1 400 "));
    let twice = "Content-Disposition: form-data; filename=\"a\"\r\n".repeat(2);
    assert!(s.ask(up, format!("--B\r\n{twice}\r\nx\r\n--B--\r\n").as_bytes()).starts_with("HTTP/1.1 400 "));
    assert_eq!(std::fs::read_dir(d.join("uploads")).unwrap().count(), 1);

    // Login: sessiya, chiqish va urinishlar cheklovi.
    s.expect("GET /me", "", 401, &[]);
    let r = s.expect("POST /login", "", 303, &["Location: /me", "; Path=/; Max-Age=7776000; HttpOnly; SameSite=Lax\r\n"]);
    let jar = r.split("Set-Cookie: ").nth(1).unwrap().split(';').next().unwrap().to_string();
    s.expect(&format!("GET /me\nCookie: {jar}"), "", 200, &["siz 7"]);
    s.expect(&format!("GET /me\nCookie: {jar}x"), "", 401, &[]);
    let r = s.expect(&format!("POST /login\nCookie: {jar}"), "", 303, &[]);
    let new = r.split("Set-Cookie: ").nth(1).unwrap().split(';').next().unwrap().to_string();
    s.expect(&format!("GET /me\nCookie: {jar}"), "", 401, &[]);
    s.expect(&format!("POST /logout\nCookie: {new}"), "", 303, &["Max-Age=0"]);
    s.expect(&format!("GET /me\nCookie: {new}"), "", 401, &[]);
    s.expect("POST /login\nX-Forwarded-Proto: https", "", 303, &["__Host-raven=", "; Secure"]);
    s.expect("POST /login", "", 429, &[]);

    // Ochiq qolgan tranzaksiya bekor bo'ladi, matni yashiriladi.
    for _ in 0..2 {
        let r = s.expect("GET /broken", "", 500, &["Serverda xato yuz berdi"]);
        assert!(!r.contains("sqlite"), "{r}");
    }
    let err = s.stop();
    assert!(err.contains("xato: GET /broken: sqlite: no such table: yoq") && !err.contains("Sanitizer") && !err.contains("runtime error"), "{err}");

    // Panic faqat o'z so'rovini to'xtatadi. Uning xotirasi ozod bo'lmaydi, shuning uchun oqish tekshirilmaydi.
    let s = Site::start(&exe, &d, "detect_leaks=0");
    for _ in 0..100 {
        s.expect("GET /boom?i=5", "", 500, &["Serverda xato yuz berdi"]);
    }
    s.expect("GET /boom?i=0", "", 200, &[]);
    let seeds: [&[u8]; 4] = [
        b"GET /s/docs/?a=%41&b HTTP/1.1\r\nHost: x\r\nRange: bytes=0-1,3-\r\nIf-None-Match: \"a\", W/\"b\"\r\n\r\n",
        b"POST /form HTTP/1.1\r\nHost: x\r\nOrigin: http://x\r\nCookie: a=%20; til=1\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 16\r\n\r\ntext=%41&tags=b+",
        b"POST /upload HTTP/1.1\r\nHost: x\r\nX-Forwarded-For: 1.2.3.4, ::1\r\nContent-Type: multipart/form-data; boundary=\"B\"\r\nContent-Length: 90\r\n\r\n--B\r\nContent-Disposition: form-data; name=\"rasm\"; filename=\"a\\\"b.gif\"\r\n\r\nxyz\r\n--B--\r\n     ",
        b"POST /notes HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 36\r\n\r\n{\"text\":\"\\u0041\",\"done\":true,\"n\":-1}",
    ];
    let mut rng = Rng(99);
    for _ in 0..2000 {
        let mut b = seeds[rng.below(4)].to_vec();
        for _ in 0..rng.below(4) + 1 {
            let i = rng.below(b.len());
            match rng.below(3) {
                0 => b[i] = rng.below(256) as u8,
                1 => drop(b.drain(i..(i + 5).min(b.len()))),
                _ => drop(b.splice(i..i, *b"%\"")),
            }
        }
        let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        let _ = c.write_all(&b);
        // Yarmida javobini kutadi, aks holda server ko'pini o'qimay tashlaydi.
        if rng.below(2) == 0 {
            c.shutdown(std::net::Shutdown::Write).unwrap();
            let _ = c.read_to_end(&mut Vec::new());
        }
    }
    s.expect("GET /", "", 200, &[]);
    let err = s.stop();
    assert!(!err.contains("Sanitizer") && !err.contains("runtime error"), "{err}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// To'xtatish: signal hamma ilovaning so'rovini kutadi, handler o'z ilovasini yopa oladi.
#[test]
fn web_stop() {
    let d = temp("web_stop");
    std::fs::create_dir(d.join("public")).unwrap();
    std::fs::write(d.join("public/a.txt"), "salom").unwrap();
    let exe = site_exe("stop.rv", &d);
    let s = Site::start(&exe, &d, "detect_leaks=0");
    // Saqlab qo'yilgan statik javob boshqa so'rovda faylsiz qoladi.
    s.expect("GET /s/a.txt", "", 200, &["salom"]);
    s.expect("GET /again", "", 404, &[]);
    let r = s.expect("GET /port", "", 200, &[]);
    let port: u16 = r.split("port=").nth(1).unwrap().split('.').next().unwrap().parse().unwrap();
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    s.stop();
    let mut out = String::new();
    c.read_to_string(&mut out).unwrap();
    assert!(out.ends_with("tugadi"), "{out}");

    // Handler ham, WebSocket ham o'z ilovasini yopadi. `run` tugagach, signal odatdagidek dasturni to'xtatadi.
    for live in [false, true] {
        std::fs::write(d.join("kut"), "").unwrap();
        let mut s = Site::start(&exe, &d, "detect_leaks=0");
        let until = std::time::Instant::now() + Duration::from_secs(6);
        if live {
            let mut c = Sock::live(&s, "/live");
            c.say("yop");
            c.closed(1001, "");
        } else {
            s.expect("GET /close", "", 200, &["yopildi"]);
        }
        while d.join("kut").exists() {
            assert!(std::time::Instant::now() < until, "run tugamadi");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(Command::new("kill").args(["-TERM", &s.srv.id().to_string()]).status().unwrap().success());
        assert_eq!(std::os::unix::process::ExitStatusExt::signal(&s.srv.wait().unwrap()), Some(15));
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn format() {
    let std: Vec<_> = ["run", "../examples", "../examples/notes", "../runtime/std", "../bench", "http"].iter().flat_map(|d| files(d)).collect();
    assert!(std.len() > 40);
    let fmt = |src: &str| raven(&["fmt"], Path::new("-"), src.as_bytes(), &[]);
    let text = |o: &Output| String::from_utf8(o.stdout.clone()).unwrap();
    parallel(&std, |f| {
        let o = raven(&["fmt", "--check"], f, b"", &[]);
        if !o.status.success() {
            return Err(format!("{} formatlanmagan: raven fmt", f.display()));
        }
        // Qator boshidagi bo'sh joy ma'noga ta'sir qilmaydi, faqat ko'p qatorli xom satr bundan mustasno.
        let src = std::fs::read_to_string(f).unwrap();
        let mut r = Rng(src.len() as u64 + 1);
        let mut raw = false;
        let mut mess = |l: &str| {
            let inside = raw;
            raw ^= l.matches("\"\"\"").count() % 2 == 1;
            match (inside, raw) {
                (false, false) => format!("{}{}  \n", " ".repeat(r.below(9)), l.trim()),
                (false, true) => format!("{}{l}\n", " ".repeat(r.below(9))),
                _ => format!("{l}\n"),
            }
        };
        let messy: String = src.lines().map(&mut mess).collect();
        if text(&fmt(&messy)) != src { Err(format!("{}: buzilgan bo'sh joy tiklanmadi", f.display())) } else { Ok(()) }
    });
    let mutants = Mutants::new();
    let (jobs, done): (Vec<usize>, _) = ((0..3000).collect(), AtomicUsize::new(0));
    parallel(&jobs, |&j| {
        let (_, src) = mutants.get(j);
        let o = fmt(&src);
        let err = String::from_utf8_lossy(&o.stderr);
        if !matches!(o.status.code(), Some(0 | 1)) || err.contains("E0115") {
            return Err(format!("{j}: {:?}\n{err}\n{src}<<<", o.status));
        }
        if o.status.success() {
            done.fetch_add(1, Relaxed);
            if fmt(&text(&o)).stdout != o.stdout {
                return Err(format!("{j}: ikkinchi formatlash boshqa natija berdi\n{}", text(&o)));
            }
        }
        Ok(())
    });
    assert!(done.load(Relaxed) > 500, "{}", done.load(Relaxed));
}

struct Lsp {
    p: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
    id: usize,
    /// Oxirgi diagnostikalar: URI va xatolar.
    diags: std::collections::HashMap<String, Vec<Json>>,
}

impl Lsp {
    fn start(cache: &Path) -> Lsp {
        let mut c = Command::new(env!("CARGO_BIN_EXE_raven"));
        c.arg("lsp").env("XDG_CACHE_HOME", cache).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut p = c.spawn().unwrap();
        let out = BufReader::new(p.stdout.take().unwrap());
        Lsp { p, out, id: 0, diags: Default::default() }
    }

    fn send(&mut self, id: Json, method: &str, params: Json) {
        let mut m = vec![("jsonrpc".to_string(), "2.0".into()), ("method".into(), method.into()), ("params".into(), params)];
        if id != Json::Null {
            m.push(("id".into(), id));
        }
        let s = Json::Map(m).to_string();
        write!(self.p.stdin.as_mut().unwrap(), "Content-Length: {}\r\n\r\n{s}", s.len()).unwrap();
    }

    fn notify(&mut self, method: &str, params: Json) {
        self.send(Json::Null, method, params);
    }

    /// Javobning o'zi: `result` yoki `error`.
    fn ask(&mut self, method: &str, params: Json) -> Json {
        self.id += 1;
        let id: Json = if self.id.is_multiple_of(2) { self.id.into() } else { format!("s{}", self.id).into() };
        self.send(id.clone(), method, params);
        loop {
            let mut len = 0;
            loop {
                let mut l = String::new();
                assert!(self.out.read_line(&mut l).unwrap() > 0, "server o'chdi: {method}");
                match l.trim_end().split_once(": ") {
                    Some((_, n)) => len = n.parse().unwrap(),
                    None => break,
                }
            }
            let mut b = vec![0; len];
            self.out.read_exact(&mut b).unwrap();
            let m = Json::parse(std::str::from_utf8(&b).unwrap()).unwrap();
            if m.get("method").str().is_some() {
                let p = m.get("params");
                self.diags.insert(p.get("uri").str().unwrap().into(), p.get("diagnostics").list().to_vec());
            } else {
                assert_eq!(*m.get("id"), id);
                return if *m.get("error") == Json::Null { m.get("result").clone() } else { m.get("error").clone() };
            }
        }
    }

    fn open(&mut self, uri: &str, text: &str) {
        self.notify("textDocument/didOpen", map([("textDocument", map([("uri", uri.into()), ("text", text.into())]))]));
    }

    /// `text` dagi `|` kursor o'rni.
    fn at(&mut self, method: &str, uri: &str, text: &str) -> Json {
        let (a, b) = text.split_once('|').unwrap();
        self.open(uri, &format!("{a}{b}"));
        let ch = a.rsplit('\n').next().unwrap().encode_utf16().count();
        self.ask(&format!("textDocument/{method}"), at(uri, a.matches('\n').count(), ch))
    }

    fn stop(mut self) -> (Option<i32>, String) {
        self.notify("exit", Json::Null);
        let mut err = String::new();
        self.p.stderr.take().unwrap().read_to_string(&mut err).unwrap();
        (self.p.wait().unwrap().code(), err)
    }
}

fn at(uri: &str, line: usize, ch: usize) -> Json {
    let pos = map([("line", line.into()), ("character", ch.into())]);
    map([("textDocument", map([("uri", uri.into())])), ("position", pos)])
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("raven-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn lsp_session() {
    let tmp = temp("lsp");
    std::fs::write(tmp.join("util.rv"), "// Ikki barobar.\nfn twice(n: int) -> int { return n * 2 }\n").unwrap();
    let mut s = Lsp::start(&tmp);
    let uri = &format!("file://{}/a%20b.rv", tmp.display());
    assert_eq!(s.ask("textDocument/hover", at(uri, 0, 0)).get("code"), &Json::Num(-32002.0));
    let caps = s.ask("initialize", map([("capabilities", map([]))]));
    assert_eq!(caps.get("capabilities").get("hoverProvider"), &true.into());
    s.notify("initialized", map([]));
    // UTF-8 bo'lmagan xabar serverni to'xtatmaydi.
    s.p.stdin.as_mut().unwrap().write_all(b"Content-Length: 3\r\n\r\n\"\xff\"").unwrap();

    let head = "import http\nimport util\n\n// Vazifa.\nstruct Task {\n    id: int\n    title: str\n}\n\nenum Color {\n    red\n    rgb(int)\n}\n\n";
    let main = |body: &str| format!("{head}fn main() {{\n    let t = Task(id: 1, title: \"a\")\n    let c = Color.red\n    {body}\n}}\n");

    let hover = [
        ("print(\"😀ў {t.ti|tle}\")", "title: str"),
        ("print(|t)", "t: Task"),
        ("let q = Ta|sk(id: 2, title: \"\")", "struct Task {\n    id: int\n    title: str\n}\n```\n\nVazifa."),
        ("print(util.tw|ice(2))", "fn util.twice(n: int) -> int\n```\n\nIkki barobar."),
        ("let r = ht|tp.get(\"\")", "import http"),
        ("let xs = [1]\n    print(xs.con|tains(1))", "fn List[int].contains(int) -> bool"),
        ("let xs = [[1.5]]\n    for x|s2 in xs { print(xs2) }", "xs2: List[float]"),
        ("print([t].m|ap(fn(x) => x.id))", "fn List.map[T, U](self, f: fn(T) -> U) -> List[U]"),
        ("print([t].map(fn(x|) => x.id))", "x: Task"),
        ("print(K|X)\n}\n\nextern \"C\" \"stdlib.h\" {\n    let KX: int", "let KX: int"),
        ("if some(k|) = [t].last() { print(k) }", "k: Task"),
        // Boshqa joydagi xato ma'lumotni yo'q qilmaydi.
        ("let y: int = \"a\"\n    print(t|)", "t: Task"),
    ];
    for (body, want) in hover {
        let h = s.at("hover", uri, &main(body));
        let got = h.get("contents").get("value").str().unwrap_or("");
        assert!(got.starts_with(&format!("```raven\n{want}")), "{body}: {got}");
    }
    assert_eq!(s.at("hover", uri, &main("print(1) |  ")), Json::Null);

    let labels = |r: Json| r.list().iter().map(|i| i.get("label").str().unwrap().to_string()).collect::<Vec<_>>();
    let complete: [(&str, &[&str], &[&str]); 16] = [
        ("t.|", &["id", "title"], &["print", "if"]),
        ("if t.| {", &["id", "title"], &[]),
        ("print(\"{t.|}\")", &["id", "title"], &["print"]),
        ("Color.|", &["red", "rgb"], &["print"]),
        ("util.tw|", &["twice"], &["print"]),
        ("http.|", &["get", "listen", "Request"], &["_listen", "print"]),
        ("let xs: List[|", &["int", "Task", "http"], &["print", "t"]),
        ("let n = |", &["t", "print", "Task", "util", "match", "none"], &["title"]),
        ("let n = Task(id: 1, |)", &["title", "t"], &["id"]),
        ("match c {\n        red => 1\n        |\n    }", &["red", "rgb"], &["print"]),
        ("\"\".|", &["len", "upper", "split_once"], &["push", "join", "map"]),
        ("[\"\"].|", &["push", "join", "map"], &["upper", "pad_left"]),
        ("[t].last().|", &["or_else", "or_err"], &["push"]),
        ("[t].map(fn(x) => x.|)", &["id", "title"], &["print"]),
        ("if some(k) = [t].last() { k.| }", &["id", "title"], &["print"]),
        ("while t.id < 2 { |", &["t", "return"], &[]),
    ];
    for (body, has, not) in complete {
        let l = labels(s.at("completion", uri, &main(body)));
        assert!(has.iter().all(|x| l.iter().any(|y| y == x)), "{body}: {l:?}");
        assert!(!not.iter().any(|x| l.iter().any(|y| y == x)), "{body}: {l:?}");
    }
    assert!(labels(s.at("completion", uri, "import |")).contains(&"util".to_string()));
    for none in ["print(\"a|\")", "// a|", "print(1|)"] {
        assert_eq!(s.at("completion", uri, &main(none)), Json::Null, "{none}");
    }

    let d = s.at("definition", uri, &main("print(t.id|)"));
    assert_eq!((d.get("uri").str(), d.get("range").get("start").get("line")), (Some(&**uri), &5.into()));
    let d = s.at("definition", uri, &main("let r = http.ge|t(\"\")"));
    let std = d.get("uri").str().unwrap().strip_prefix("file://").unwrap().to_string();
    let line = d.get("range").get("start").get("line").num().unwrap();
    assert!(std::fs::read_to_string(std).unwrap().lines().nth(line).unwrap().starts_with("fn get("));
    let d = s.at("definition", uri, &main("print([1].fil|ter(fn(x) => x > 1))"));
    assert!(d.get("uri").str().unwrap().ends_with("/raven/std/core.rv"), "{d:?}");
    let d = s.at("definition", uri, &main("print(util.tw|ice(1))"));
    let util = d.get("uri").str().unwrap().to_string();
    assert!(util.ends_with("/util.rv"));

    // Saqlanmagan modul: xato import qatorida ko'rinadi, tuzatilsa yo'qoladi.
    let sum = |s: &mut Lsp| {
        s.ask("textDocument/hover", at(uri, 0, 0));
        s.diags[uri].iter().map(|d| (d.get("code").str().unwrap().into(), d.get("range").get("start").get("line").num().unwrap())).collect::<Vec<(String, usize)>>()
    };
    s.open(uri, &main("print(util.twice(t.id, c))"));
    assert_eq!(sum(&mut s), [("E0312".to_string(), 17)]);
    s.open(uri, &main("print(util.twice(t.id))"));
    assert_eq!(sum(&mut s), []);
    s.open(&util, "fn twice(n: int) -> int { return \"a\" }\n");
    assert_eq!(sum(&mut s), [("E0301".to_string(), 1)]);
    let change = map([("text", "fn twice(n: int) -> int { return n }\n".into())]);
    s.notify("textDocument/didChange", map([("textDocument", map([("uri", (&*util).into())])), ("contentChanges", vec![change].into())]));
    assert_eq!(sum(&mut s), []);
    // `main` siz modul xato emas.
    assert_eq!(s.diags[&util], []);

    s.open(uri, "fn main(){\nprint( 1 )\n}\n");
    let doc = map([("textDocument", map([("uri", (&**uri).into())]))]);
    let e = s.ask("textDocument/formatting", doc.clone());
    assert_eq!(e.list()[0].get("newText").str(), Some("fn main() {\n    print(1)\n}\n"));
    s.open(uri, &(main("(").replace("print", "") + "fn Task.show(self) {}\n"));
    s.open(uri, &(head.to_string() + "fn Task.show(self) {}\nfn main() { let }\nlet N = 1\n"));
    let r = s.ask("textDocument/documentSymbol", doc);
    let names: Vec<_> = r.list().iter().map(|x| x.get("name").str().unwrap()).collect();
    assert_eq!(names, ["Task", "Color", "Task.show", "main", "N"]);

    assert_eq!(s.ask("yo'q/narsa", map([])).get("code"), &Json::Num(-32601.0));
    assert_eq!(s.ask("shutdown", Json::Null), Json::Null);
    assert_eq!(s.ask("shutdown", Json::Null).get("code"), &Json::Num(-32600.0));
    assert_eq!(s.stop(), (Some(0), String::new()));
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// Yozilayotgan chala kod serverni qulatmasligi kerak.
#[test]
fn lsp_malformed() {
    let tmp = temp("lsp-fuzz");
    let mutants = Mutants::new();
    let jobs: Vec<usize> = (0..60).collect();
    parallel(&jobs, |&j| {
        let mut s = Lsp::start(&tmp);
        s.ask("initialize", map([]));
        let uri = &format!("file://{}/m.rv", dir("run").display());
        for k in 0..40 {
            let (mut r, text) = mutants.get(10_000 + j * 40 + k);
            s.open(uri, &text);
            for m in ["completion", "completion", "hover", "definition", "formatting", "documentSymbol"] {
                let l = r.below(text.matches('\n').count() + 1);
                let c = r.below(text.split('\n').nth(l).unwrap().len() + 2);
                let a = s.ask(&format!("textDocument/{m}"), at(uri, l, c));
                if a.get("code") != &Json::Null {
                    return Err(format!("{j}/{k} {m} {l}:{c}: {a}\n{text}"));
                }
            }
        }
        s.ask("shutdown", Json::Null);
        match s.stop() {
            (Some(0), e) if e.is_empty() => Ok(()),
            (c, e) => Err(format!("{j}: {c:?} {e}")),
        }
    });
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// Xat soxta SMTP serverga to'liq yetib boradi, shifrlash shart bo'lsa ochiq ulanishda ketmaydi. Keyin `os.stopping`.
#[test]
fn smtp_and_stopping() {
    let tmp = std::env::temp_dir().join(format!("raven-smtp-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = site_exe("letter.rv", &tmp);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut all = vec![];
        // Uch ulanish: oddiy xat, rad etilgan oluvchi va TLS talabi.
        for _ in 0..3 {
            let mut r = BufReader::new(l.accept().unwrap().0);
            r.get_mut().write_all(b"220 sinov\r\n").unwrap();
            let (mut got, mut line, mut body) = (String::new(), String::new(), false);
            while { line.clear(); r.read_line(&mut line).unwrap_or(0) > 0 } {
                got += &line;
                let say = match line.trim_end() {
                    "." if body => { body = false; "250 olindi" }
                    _ if body => continue,
                    "DATA" => { body = true; "354 yozing" }
                    "RCPT TO:<yoq@x.uz>" => "550 bunday quti yo'q",
                    "QUIT" => "221 xayr",
                    _ => "250 ok",
                };
                r.get_mut().write_all(format!("{say}\r\n").as_bytes()).unwrap();
            }
            all.push(got);
        }
        all
    });
    let mut app = Command::new(&exe).arg(port.to_string()).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(app.stdout.take().unwrap());
    let mut text = String::new();
    while !text.ends_with("kutaman\n") {
        assert!(out.read_line(&mut text).unwrap() > 0, "{text}");
    }
    assert!(Command::new("kill").args(["-TERM", &app.id().to_string()]).status().unwrap().success());
    out.read_to_string(&mut text).unwrap();
    assert_eq!(app.wait().unwrap().code(), Some(0), "{text}");
    let got = server.join().unwrap();
    assert!(got[0].contains("MAIL FROM:<men@x.uz>"), "{}", got[0]);
    assert!(got[0].contains("RCPT TO:<ali@x.uz>\r\nRCPT TO:<vali@x.uz>\r\nDATA\r\n"), "{}", got[0]);
    assert!(got[0].contains("DATA\r\nSubject: Salom\r\n\r\nbir\r\n..ikki\r\n\r\nuch\r\n.\r\n"), "{}", got[0]);
    assert!(!got[2].contains("MAIL FROM"), "{}", got[2]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "ok", "{text}");
    assert!(lines[1].starts_with("550 smtp: "), "{text}");
    assert!(lines[2].starts_with("xato smtp: "), "{text}");
    assert_eq!(&lines[3..], ["smtp: oluvchi manzili noto'g'ri", "smtp: yuboruvchi manzili noto'g'ri", "kutaman", "to'xtadim"], "{text}");
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// Soxta Telegram: `updates` ni botga beradi, yuborilgan xabarlarni yig'adi.
#[derive(Default)]
struct Telegram {
    /// (chat, matn); matn `None` bo'lsa, xabar matnsiz.
    updates: Mutex<Vec<(usize, Option<String>)>>,
    sent: Mutex<Vec<(usize, String)>>,
    broken: AtomicUsize,
}

impl Telegram {
    fn start() -> (&'static Telegram, String) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let tg: &Telegram = Box::leak(Box::default());
        // Oqimlar sinov jarayoni bilan birga tugaydi.
        std::thread::spawn(move || l.incoming().for_each(|c| drop(std::thread::spawn(move || tg.reply(c.unwrap())))));
        (tg, url)
    }

    fn reply(&self, c: TcpStream) {
        let mut r = BufReader::new(c);
        let (mut head, mut len) = (String::new(), 0);
        r.read_line(&mut head).unwrap();
        loop {
            let mut l = String::new();
            r.read_line(&mut l).unwrap();
            match l.trim_end().split_once(": ") {
                Some((k, n)) if k.eq_ignore_ascii_case("content-length") => len = n.parse().unwrap(),
                Some(_) => {}
                None => break,
            }
        }
        let mut b = vec![0; len];
        r.read_exact(&mut b).unwrap();
        let p = Json::parse(std::str::from_utf8(&b).unwrap()).unwrap();
        let method = head.split(' ').nth(1).unwrap().strip_prefix("/bot1:T/").unwrap_or_else(|| panic!("{head}"));
        let result: Json = match method {
            "getMe" => map([("id", 1.into()), ("username", "sinov_bot".into())]),
            "getUpdates" => {
                let offset = p.get("offset").num().unwrap();
                let end = Instant::now() + Duration::from_millis(300);
                loop {
                    let us = self.updates.lock().unwrap();
                    let new: Vec<Json> = us
                        .iter()
                        .enumerate()
                        .skip(offset)
                        .map(|(i, (chat, text))| {
                            let mut m = vec![("message_id".into(), i.into()), ("chat".into(), map([("id", (*chat).into()), ("type", "private".into())]))];
                            m.extend(text.clone().map(|t| ("text".to_string(), t.into())));
                            map([("update_id", i.into()), ("message", Json::Map(m))])
                        })
                        .collect();
                    drop(us);
                    if !new.is_empty() || Instant::now() > end {
                        break new.into();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            "sendMessage" => {
                let text = p.get("text").str().unwrap().to_string();
                assert!(text.encode_utf16().count() <= 4096 && !text.is_empty());
                self.sent.lock().unwrap().push((p.get("chat_id").num().unwrap(), text));
                map([("message_id", 1.into())])
            }
            _ => panic!("{method}"),
        };
        let broken = self.broken.load(Relaxed) > 0 && method == "getUpdates" && self.broken.fetch_sub(1, Relaxed) > 0;
        let b = if broken { "<html>502".to_string() } else { map([("ok", true.into()), ("result", result)]).to_string() };
        let _ = write!(r.get_mut(), "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{b}", b.len());
    }

    /// Xabarlarni yuborib, shuncha javob kelishini kutadi.
    fn talk(&self, says: &[(usize, &str)], replies: usize) -> Vec<(usize, String)> {
        self.updates.lock().unwrap().extend(says.iter().map(|(c, t)| (*c, (!t.is_empty()).then(|| t.to_string()))));
        let end = Instant::now() + Duration::from_secs(20);
        while self.sent.lock().unwrap().len() < replies {
            assert!(Instant::now() < end, "{replies} ta javob kerak: {:?}", self.sent.lock().unwrap());
            std::thread::sleep(Duration::from_millis(10));
        }
        std::mem::take(&mut *self.sent.lock().unwrap())
    }
}

/// Sinov yiqilsa ham bot orqada qolib ketmaydi.
struct Bot(Option<std::process::Child>);

impl Drop for Bot {
    fn drop(&mut self) {
        if let Some(p) = &mut self.0 {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
}

/// Eslatma boti soxta Telegram bilan, sanitizer ostida: buyruqlar, qayta ishga tushish, uzilish.
#[test]
fn reminder_bot() {
    let tmp = temp("bot");
    let exe = tmp.join("bot");
    let mut o = Command::new(env!("CARGO_BIN_EXE_raven"));
    let o = o.args(["build", "--sanitize"]).arg(dir("../examples/reminder_bot.rv")).arg("-o").arg(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let (tg, url) = Telegram::start();
    let start = || {
        let mut c = Command::new(&exe);
        c.env("TELEGRAM_TOKEN", "1:T").env("TELEGRAM_API", &url).env("DB", tmp.join("b.db"));
        Bot(Some(c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()))
    };
    let stop = |mut b: Bot| {
        let mut p = b.0.take().unwrap();
        assert_eq!(p.try_wait().unwrap(), None, "bot o'zi to'xtadi");
        p.kill().unwrap();
        let o = p.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stderr), "");
        String::from_utf8(o.stdout).unwrap()
    };
    let bot = start();
    let long = format!("1h {}", "😀".repeat(1500));
    let says = [
        (1, "/start"),
        (1, "2h majlis"),
        (2, "/del 1"),
        (1, "10м choy"),
        (1, "99999d x"),
        (1, "999999999999999999d x"),
        (1, ""),
        (1, "10m"),
        (1, "/list@sinov_bot"),
        (2, &long),
        (2, "/list"),
        (2, "/del 2"),
        (2, "/list"),
        (1, "4s  choy 'ў' ; drop table notes"),
    ];
    let r = tg.talk(&says, says.len());
    let has = |i: usize, t: &str| assert!(r[i].0 == says[i].0 && r[i].1.starts_with(t), "{i}: {:?}", r[i]);
    has(0, "Menga vaqt va matn yozing");
    has(1, "Xo'p, 2 soatdan keyin");
    has(2, "Bunday eslatma yo'q");
    (3..8).for_each(|i| has(i, "Tushunmadim"));
    has(8, "1. majlis (");
    has(9, "Xo'p, 1 soatdan keyin");
    has(10, "2. 😀😀");
    has(11, "O'chirildi");
    has(12, "Eslatma yo'q");
    has(13, "Xo'p, 4 soniyadan keyin");
    stop(bot);

    // O'chib yongan bot eslatmani unutmaydi, buzuq javobdan keyin davom etadi.
    tg.updates.lock().unwrap().clear();
    // Ikkita: birini o'chirilgan botning oxirgi so'rovi olib ketishi mumkin.
    tg.broken.store(2, Relaxed);
    let bot = start();
    assert_eq!(tg.talk(&[], 1), [(1, "⏰ choy 'ў' ; drop table notes".to_string())]);
    let r = tg.talk(&[(1, "/list")], 1);
    assert!(r[0].1.starts_with("1. majlis (") && !r[0].1.contains('\n'), "{r:?}");
    let out = stop(bot);
    assert!(out.contains("Bot ishga tushdi: @sinov_bot") && out.contains("uzilish: "), "{out}");
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// `raven run --watch`: chiqishlari alohida oqimlarda yig'iladi.
struct Watched {
    raven: std::process::Child,
    /// stdout va stderr: yig'ilgan matn, ko'rilgan joyi, o'quvchi oqim.
    io: [(Arc<Mutex<String>>, usize, std::thread::JoinHandle<()>); 2],
}

const OUT: usize = 0;
const ERR: usize = 1;

impl Watched {
    fn start(d: &Path, args: &[&str]) -> Watched {
        std::fs::create_dir_all(d.join("tmp")).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_raven"));
        c.args(args).current_dir(d).env("TMPDIR", d.join("tmp"));
        let mut raven = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let pipes: [Box<dyn Read + Send>; 2] = [Box::new(raven.stdout.take().unwrap()), Box::new(raven.stderr.take().unwrap())];
        let io = pipes.map(|p| {
            let text = Arc::new(Mutex::new(String::new()));
            let to = text.clone();
            let read = move || {
                for l in BufReader::new(p).lines() {
                    *to.lock().unwrap() += &(l.unwrap() + "\n");
                }
            };
            (text, 0, std::thread::spawn(read))
        });
        Watched { raven, io }
    }

    fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(self) {
            let all = || self.io.each_ref().map(|t| t.0.lock().unwrap().clone()).join("\n---\n");
            assert!(Instant::now() < end, "{what} kutilgan edi:\n{}", all());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Shu matn oxirgi ko'rilgan joydan keyin chiqishini kutadi.
    fn expect(&mut self, io: usize, want: &str) {
        let from = self.io[io].1;
        let find = |w: &Self| w.io[io].0.lock().unwrap()[from..].find(want);
        self.wait(want, |w| find(w).is_some());
        self.io[io].1 += find(self).unwrap() + want.len();
    }

    /// Shu paytgacha chiqqanlari hisobga olinmaydi.
    fn skip(&mut self, io: usize) {
        self.io[io].1 = self.io[io].0.lock().unwrap().len();
    }

    fn input(&mut self, s: &str) {
        self.raven.stdin.as_mut().unwrap().write_all(s.as_bytes()).unwrap();
    }

    fn signal(&self, sig: &str) {
        assert!(Command::new("kill").args([sig, &self.raven.id().to_string()]).status().unwrap().success());
    }

    /// `raven` ham, dastur ham tugashini kutadi: dastur tirik bo'lsa chiqish quvuri yopilmaydi.
    fn end(mut self) -> (Option<i32>, String) {
        self.wait("tugash", |w| w.io.iter().all(|t| t.2.is_finished()));
        (self.raven.wait().unwrap().code(), self.io[ERR].0.lock().unwrap().clone())
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.raven.kill();
        let _ = self.raven.wait();
    }
}

/// Fayl o'zgarsa dastur qayta ishga tushadi, xato bo'lsa eskisi ishlab turadi, ortida hech narsa qolmaydi.
#[test]
fn watch() {
    let root = temp("watch");
    let (d, stuck) = (root.join("a"), root.join("b"));
    let left = |d: &Path| std::fs::read_dir(d.join("tmp")).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    let tick = |head: &str, what: &str| {
        format!("import os\n{head}\nfn main() {{\n    while true {{\n        print({what})\n        os.sleep(0.02)\n    }}\n}}\n")
    };

    // SIGTERM ni eshitmaydigan dastur: kutish vaqti (5 soniya) qolgan sinov bilan yonma-yon o'tadi.
    std::fs::create_dir_all(&stuck).unwrap();
    let deaf = tick("extern \"C\" \"signal.h\" { fn sigignore(sig: int) -> int }", "\"kar\", sigignore(15)");
    std::fs::write(stuck.join("app.rv"), deaf).unwrap();
    let mut s = Watched::start(&stuck, &["--watch", "app.rv"]);
    s.expect(OUT, "kar 0");
    let asked = Instant::now();
    std::fs::write(stuck.join("app.rv"), tick("", "\"eshitadi\"")).unwrap();

    std::fs::create_dir_all(&d).unwrap();
    let app = |text: &str| std::fs::write(d.join("app.rv"), text).unwrap();
    app("import os\nfn main() {\n    print(args(), input(), os.env(\"RAVEN_WATCH\"))\n    os.sleep(100.0)\n}\n");
    let mut w = Watched::start(&d, &["run", "--watch", "app.rv", "x y", "--watch"]);
    w.input("bir\n");
    w.expect(ERR, "raven: kuzatilmoqda: app.rv\n");
    w.expect(OUT, "[\"x y\", \"--watch\"] some(\"bir\") some(\"1\")");

    // Dastur o'zi tugaydi, keyingi o'zgarishda yana ishga tushadi. stdin davom etadi.
    app("import os\nfn main() {\n    print(\"ikkinchi\", input())\n    os.exit(3)\n}\n");
    w.expect(ERR, "raven: qayta ishga tushdi");
    w.input("ikki\n");
    w.expect(OUT, "ikkinchi some(\"ikki\")");
    w.expect(ERR, "raven: dastur tugadi (kod 3), o'zgarish kutilmoqda");
    app(&tick("", "\"v1\""));
    w.expect(OUT, "v1");

    // Xato: eski dastur ishlayveradi. Yetishmagan modul keyin paydo bo'ladi.
    app(&tick("import util", "util.name()"));
    w.expect(ERR, "util.rv` topilmadi");
    w.expect(ERR, "raven: xato tuzatilishi kutilmoqda, eski dastur ishlayapti");
    w.skip(OUT);
    w.expect(OUT, "v1");
    let util = |v: &str| format!("fn name() -> str {{ return \"{v}\" }}\n");
    std::fs::write(d.join("util.rv"), util("v2")).unwrap();
    w.expect(OUT, "v2");
    std::fs::write(d.join("util.rv"), "fn name( {").unwrap();
    w.expect(ERR, "eski dastur ishlayapti");
    w.skip(OUT);
    w.expect(OUT, "v2");
    std::fs::write(d.join("util.rv"), util("v3")).unwrap();
    w.expect(OUT, "v3");

    // Muharrirlar faylni nom almashtirib saqlaydi.
    std::fs::write(d.join("yangi"), util("v4")).unwrap();
    std::fs::rename(d.join("yangi"), d.join("util.rv")).unwrap();
    w.expect(OUT, "v4");
    // Matn o'sha-o'sha: qayta ishga tushirilmaydi.
    w.expect(ERR, "qayta ishga tushdi");
    w.expect(ERR, "qayta ishga tushdi");
    std::fs::write(d.join("util.rv"), util("v4")).unwrap();
    w.expect(ERR, "\nraven: dastur o'zgarmadi");
    let err = w.io[ERR].0.lock().unwrap().clone();
    assert!(err.ends_with("raven: qayta ishga tushdi\nraven: dastur o'zgarmadi\n"), "{err}");
    // Eski dasturlarning fayllari o'chirilgan: `main.c` va ishlab turgani qoladi.
    assert_eq!(std::fs::read_dir(&left(&d)[0]).unwrap().count(), 2);

    w.signal("-TERM");
    let (code, err) = w.end();
    assert_eq!((code, left(&d)), (Some(143), vec![]), "{err}");

    // `raven` ning o'zi o'ldirilsa ham dastur qolmaydi.
    let mut w = Watched::start(&d, &["run", "--watch", "app.rv"]);
    w.expect(ERR, "raven: kuzatilmoqda: app.rv va yana 1 fayl\n");
    w.expect(OUT, "v4");
    w.signal("-KILL");
    assert_eq!(w.end().0, None);

    s.expect(ERR, "raven: dastur to'xtamadi, majburan tugatildi");
    assert!(asked.elapsed() >= Duration::from_secs(5));
    s.expect(OUT, "eshitadi");
    s.signal("-TERM");
    let (code, err) = s.end();
    assert_eq!((code, left(&stuck)), (Some(143), vec![]), "{err}");

    let o = raven(&["check", "--watch"], &d.join("app.rv"), b"", &[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("`--watch` faqat `raven run` bilan"));
    std::fs::remove_dir_all(&root).unwrap();
}

/// Import tartibi: fayl papkasi, loyiha ildizi, `vendor/`.
#[test]
fn vendor() {
    let d = temp("vendor").canonicalize().unwrap();
    for sub in ["app/deep", "vendor/lib"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    let put = |f: &str, s: &str| std::fs::write(d.join(f), s).unwrap();
    put("app/deep/main.rv", "import lib/a\nimport models/user\nfn main() { print(a.name(), user.name()) }\n");
    // Kutubxona o'z papkasidagi qo'shnisini ham, ildizdagi to'liq yo'lni ham ko'radi.
    put("vendor/lib/a.rv", "import b\nimport lib/b as same\nfn name() -> str { return b.name() + same.name() }\n");
    put("vendor/lib/b.rv", "fn name() -> str { return \"b\" }\n");
    std::fs::create_dir(d.join("models")).unwrap();
    put("models/user.rv", "fn name() -> str { return \"ildiz\" }\n");
    let run = |cwd: &str, file: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_raven")).args(["run", file]).current_dir(d.join(cwd)).output().unwrap();
        (o.status.code(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    };
    let want = |s: &str| (Some(0), s.to_string(), String::new());
    for (cwd, file) in [("", "app/deep/main.rv"), ("app/deep", "main.rv"), ("app", "../app/deep/main.rv")] {
        assert_eq!(run(cwd, file), want("bb ildiz\n"), "{cwd} {file}");
    }

    // Muharrir ham topadi va kutubxona fayliga o'tadi.
    let main = d.join("app/deep/main.rv");
    let uri = &format!("file://{}", main.display());
    let mut s = Lsp::start(&d.join("cache"));
    s.ask("initialize", map([("capabilities", map([]))]));
    s.open(uri, &std::fs::read_to_string(&main).unwrap());
    let to = s.ask("textDocument/definition", at(uri, 2, 20));
    assert_eq!(to.get("uri").str(), Some(&*format!("file://{}/vendor/lib/a.rv", d.display())));
    assert_eq!(s.diags[uri], []);
    drop(s);

    // Yaqinroqdagi fayl ustun: avval ildiz, keyin fayl papkasi.
    std::fs::create_dir_all(d.join("lib")).unwrap();
    put("lib/a.rv", "fn name() -> str { return \"ildiz/lib\" }\n");
    assert_eq!(run("", "app/deep/main.rv"), want("ildiz/lib ildiz\n"));
    std::fs::create_dir_all(d.join("app/deep/lib")).unwrap();
    put("app/deep/lib/a.rv", "fn name() -> str { return \"yonida\" }\n");
    assert_eq!(run("", "app/deep/main.rv"), want("yonida ildiz\n"));

    std::fs::remove_file(d.join("models/user.rv")).unwrap();
    let (code, _, err) = run("", "app/deep/main.rv");
    assert!(code == Some(1) && err.contains("`app/deep/models/user.rv` topilmadi, loyiha ildizi va `vendor/` da ham yo'q"), "{err}");

    // `--watch`: ustunroq joyda paydo bo'lgan fayl ham o'zgarish.
    put("app/w.rv", "import os\nimport lib/b\nfn main() {\n    while true {\n        print(b.name())\n        os.sleep(0.02)\n    }\n}\n");
    let mut w = Watched::start(&d, &["run", "--watch", "app/w.rv"]);
    w.expect(ERR, "raven: kuzatilmoqda: app/w.rv va yana 1 fayl\n");
    w.expect(OUT, "b\n");
    put("lib/b.rv", "fn name() -> str { return \"yangi\" }\n");
    w.expect(OUT, "yangi\n");
    w.signal("-TERM");
    w.end();
    std::fs::remove_dir_all(&d).unwrap();
}

/// `docs/DARS.md`: har kod ishlaydi va ostidagi natija haqiqiy.
#[test]
fn lesson() {
    let md = std::fs::read_to_string(dir("../docs/DARS.md")).unwrap();
    // (qator, belgi, matn): "```raven kirish=Ali" belgisi "raven kirish=Ali".
    let mut blocks: Vec<(usize, &str, String)> = Vec::new();
    let mut open = false;
    for (i, l) in md.lines().enumerate() {
        if let Some(info) = l.strip_prefix("```") {
            if !open {
                blocks.push((i + 1, info, String::new()));
            }
            open = !open;
        } else if open {
            blocks.last_mut().unwrap().2 += &format!("{l}\n");
        }
    }
    let named: Vec<_> = blocks.iter().filter_map(|b| Some((b.1.strip_prefix("raven fayl=")?, &b.2))).collect();
    let mut jobs = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if b.1.starts_with("raven") || b.1 == "sinov" {
            // Natija kod bilan keyingi kod orasida turadi.
            jobs.push((b, blocks.get(i + 1).filter(|n| n.1 == "text").map(|n| n.2.as_str())));
        }
    }
    assert!(jobs.len() >= 50);
    let root = temp("lesson");
    parallel(&jobs, |((line, info, src), want)| {
        let d = root.join(line.to_string());
        std::fs::create_dir_all(&d).unwrap();
        for (name, text) in &named {
            std::fs::write(d.join(name), text).unwrap();
        }
        let go = |args: &[&str], input: &str| {
            let mut c = Command::new(env!("CARGO_BIN_EXE_raven"));
            c.args(args).current_dir(&d).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut c = c.spawn().unwrap();
            let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
            let o = c.wait_with_output().unwrap();
            (o.status.code(), String::from_utf8([o.stdout, o.stderr].concat()).unwrap())
        };
        let bad = |why: &str| Err(format!("DARS.md:{line}: {why}"));
        if *info == "sinov" {
            let mut all = String::new();
            for l in src.lines() {
                let args: Vec<_> = l.split(' ').skip(1).collect();
                all += &format!("$ {l}\n{}", go(&args, "").1);
            }
            return if Some(all.as_str()) == *want { Ok(()) } else { bad(&all) };
        }
        let opt = info.strip_prefix("raven").unwrap().trim();
        let file = opt.strip_prefix("fayl=").unwrap_or("dars.rv");
        std::fs::write(d.join(file), src).unwrap();
        if go(&["fmt", "--check", file], "").0 != Some(0) {
            return bad("formatlanmagan");
        }
        let (code, out) = match opt.split_once('=') {
            Some(("fayl", _)) => return Ok(()),
            Some(("kirish", v)) => go(&[file], &v.replace('|', "\n")),
            Some(("arg", v)) => go(&[&[file], &v.split('|').collect::<Vec<_>>()[..]].concat(), ""),
            _ if opt == "yig" => go(&["build", file, "-o", "x"], ""),
            _ if opt == "xato" => go(&["check", file], ""),
            _ if opt == "test" => go(&["test", file], ""),
            _ => go(&[file], ""),
        };
        match want {
            Some(w) if *w != out => bad(&out),
            // Natijasi ko'rsatilmagan kod hech bo'lmasa xatosiz tugaydi.
            None if code != Some(0) => bad(&out),
            _ => Ok(()),
        }
    });
    std::fs::remove_dir_all(&root).unwrap();
}

/// Har namuna maslahat oladi, taklif qilingan tuzatish bo'lsa, u qo'llangach kod xatosiz bo'ladi.
#[test]
fn hints() {
    // (main ichi, xabardagi matn, tuzatish bormi)
    let body: &[(&str, &str, bool)] = &[
        ("var xs = [1]\nxs.append(2)", "`push` demoqchimisiz?", true),
        ("let s = \"a\"\nprint(s.toUpperCase())", "`upper` demoqchimisiz?", true),
        ("let s = \"a\"\nprint(s.uper())", "`upper` demoqchimisiz?", true),
        ("let m = {\"a\": 1}\nprint(m.contains_key(\"a\"))", "`has` demoqchimisiz?", true),
        ("print(some(1).unwrap_or(2))", "`or_else` demoqchimisiz?", true),
        ("let xs = [1]\nprint(xs.length)", "`len` demoqchimisiz?", true),
        ("let xs = [1]\nprint(len(xs))", "`xs.len`", false),
        ("let xs = [1]\nprint(xs.is_empty())", "`xs.len == 0`", false),
        ("let s = \"a\"\nprint(s.upper)", "bu metod, `upper()`", false),
        ("let x: Option[int] = null\nprint(x)", "`none` demoqchimisiz?", true),
        ("print(True)", "`true` demoqchimisiz?", true),
        ("let name = 1\nprint(nmae)", "`name` demoqchimisiz?", true),
        ("let name = 1\nlet f = fn() -> int => nam\nprint(f())", "`name` demoqchimisiz?", true),
        ("println(1)", "`print` demoqchimisiz?", true),
        ("let x: string = \"a\"\nprint(x)", "`str` demoqchimisiz?", true),
        ("let x = 1\nif x == 1 { print(1) } elif x == 2 { print(2) }", "`else if` demoqchimisiz?", true),
        ("const x = 1\nprint(x)", "`let` demoqchimisiz?", true),
        ("i := 1", "`let x = 1`", false),
        ("var i = 1\ni++", "`x += 1`", false),
        ("let x = await 1", "`spawn f()`", false),
        ("try { print(1) }", "`f()?`", false),
        ("for (i in 0..3) { print(i) }", "qavs kerak emas", false),
        ("if 1 == 1 print(1)", "`{ ... }` ichida", false),
        ("let f = (x) => x + 1", "`fn(x) => x + 1`", false),
        ("print(fs.exists(\"a\"))", "`import fs`", false),
        ("# izoh", "`//`", false),
        ("let f = fn(&x: int) => x", "`inout x: int`", false),
        ("let x = match 1 {\n1 => 2\n_ => return\n}", "shoxi bitta ifoda", false),
        ("let r: Result[void] = ok()\nmatch r {\nok(_) => print(1)\nerr(e) => print(e)\n}", "`ok()` yozing", false),
        ("match some(1) {\nsome => print(1)\nnone => print(2)\n}", "`some(_)` yozing", false),
    ];
    let top: &[(&str, &str, bool)] = &[
        ("def main() {}", "`fn` demoqchimisiz?", true),
        ("class A {}", "`struct Nom", false),
        ("print(1)", "`fn main()", false),
        ("fn main(): int {}", "`fn f() -> int`", false),
        ("import fs\nfn main() { print(fs.exist(\"a\")) }", "`exists` demoqchimisiz?", true),
        ("enum Color { red, green }\nfn main() { print(Color.gren) }", "`green` demoqchimisiz?", true),
        ("struct P { count: int = 0 }\nfn main() { print(P(cuont: 1)) }", "`count` demoqchimisiz?", true),
    ];
    let mut jobs: Vec<(String, &str, bool)> = body.iter().map(|b| (format!("fn main() {{\n{}\n}}\n", b.0), b.1, b.2)).collect();
    jobs.extend(top.iter().map(|t| (format!("{}\n", t.0), t.1, t.2)));
    let jobs: Vec<_> = jobs.into_iter().enumerate().collect();
    let d = temp("hints");
    parallel(&jobs, |(i, (src, want, fixed))| {
        let f = d.join(format!("h{i}.rv"));
        let check = |src: &str| {
            std::fs::write(&f, src).unwrap();
            let o = raven(&["check", "--json"], &f, b"", &[]);
            (o.status.code(), Json::parse(&String::from_utf8(o.stdout).unwrap()).expect("JSON emas"))
        };
        let (code, out) = check(src);
        let Some(e) = out.list().first() else { return Err(format!("xato kutilgan edi:\n{src}")) };
        let msg = e.get("message").str().unwrap();
        if code != Some(1) || !msg.contains(want) {
            return Err(format!("{msg}\nkerak: {want}\n{src}"));
        }
        let fix = e.get("fix");
        let Some(text) = fix.get("text").str() else {
            return if *fixed { Err(format!("tuzatish yo'q: {msg}\n{src}")) } else { Ok(()) };
        };
        let num = |k: &str| fix.get(k).num().unwrap();
        let start: usize = src.split_inclusive('\n').take(num("line") - 1).map(|l| l.len()).sum::<usize>() + num("col") - 1;
        let new = format!("{}{text}{}", &src[..start], &src[start + num("len")..]);
        match check(&new) {
            (Some(0), out) if out.list().is_empty() && *fixed => Ok(()),
            _ => Err(format!("tuzatilgach ham xato:\n{new}")),
        }
    });
    std::fs::remove_dir_all(&d).unwrap();
}

/// `raven docs`: qisqa qoladi, kodlari ishlaydi.
#[test]
fn docs() {
    let d = temp("docs");
    let md = String::from_utf8(raven(&["docs"], Path::new("."), b"", &[]).stdout).unwrap();
    assert!((7000..10_000).contains(&md.len()), "{} bayt", md.len());
    let blocks: Vec<(&str, &str)> = md.split("\n```").skip(1).step_by(2).map(|b| b.split_once('\n').unwrap()).collect();
    let [("raven", all), ("text", want), ("raven check", site)] = blocks[..] else { panic!("bloklar boshqacha") };
    for (name, src) in [("a.rv", all), ("b.rv", site)] {
        let f = d.join(name);
        std::fs::write(&f, format!("{src}\n")).unwrap();
        let o = raven(&["check"], &f, b"", &[]);
        assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(raven(&["fmt", "--check"], &f, b"", &[]).status.code(), Some(0), "{name} formatlanmagan");
    }
    let f = d.join("a.rv");
    assert_eq!(String::from_utf8(raven(&["run"], &f, b"", &[]).stdout).unwrap().trim_end(), want);
    assert_eq!(raven(&["test"], &f, b"", &[]).status.code(), Some(0));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn test_command() {
    let d = temp("test");
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    std::fs::create_dir(d.join("sub")).unwrap();
    write(
        "a.rv",
        r#"import os
struct P { x: int }
fn same(x: int) -> int { return x }
fn main() { print("main") }
test "yaxshi" {
    print("yashirin")
    assert(same(2) == 2)
}
test "teng emas" { assert([P(x: 1)] == [P(x: same(2))]) }
test "kichik emas" { assert(same(3) < 2) }
test "xabarli" { assert(same(3) < 2, "o'z matnim") }
test "xato" { same_err()? }
test "indeks" {
    print("oldin")
    print([1][same(5)])
}
test "chiqib ketdi" { os.exit(0) }
test "qotdi" { while true {} }
fn same_err() -> Result[int] { return err("uzatildi") }
"#,
    );
    write("sub/b.rv", "fn twice(x: int) -> int { return x * 2 }\ntest \"main'siz\" { assert(twice(2) == 4) }\n");
    write("c.rv", "fn main() { let test = 1\n print(test) }\n");
    let go = |args: &[&str], at: &str| {
        let o = raven(&[&["test", "--timeout", "2"], args].concat(), &d.join(at), b"", &[]);
        (o.status.code(), String::from_utf8([o.stdout, o.stderr].concat()).unwrap())
    };
    let (code, out) = go(&[], "");
    assert_eq!(code, Some(1), "{out}");
    for want in [
        "ok    yaxshi",
        "ok    main'siz",
        "chap: [P(x: 1)]",
        "o'ng: [P(x: 2)]",
        "chap < o'ng bajarilmadi",
        "panic: o'z matnim",
        "xato: uzatildi",
        "oldin",
        "indeks chegaradan tashqarida: 5",
        "a.rv:15",
        "`os.exit(0)` bilan chiqdi",
        "2 soniyada tugamadi",
        "9 ta test: 2 ta o'tdi, 7 ta yiqildi",
    ] {
        assert!(out.contains(want), "`{want}` yo'q:\n{out}");
    }
    assert!(!out.contains("yashirin"), "o'tgan test chiqishi ko'rindi:\n{out}");
    let (code, out) = go(&["--only", "yaxshi"], "a.rv");
    assert!(code == Some(0) && out.contains("1 ta test: 1 ta o'tdi"), "{out}");
    assert_eq!(go(&[], "c.rv").0, Some(2));
    // Testlar oddiy dasturga kirmaydi, lekin tekshiriladi.
    let o = raven(&["run"], &d.join("a.rv"), b"", &[]);
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "main\n");
    assert!(!String::from_utf8(raven(&["emit"], &d.join("a.rv"), b"", &[]).stdout).unwrap().contains("uzatildi"));
    write("c.rv", "fn main() {}\ntest \"buzuq\" { let x: int = \"a\" }\n");
    assert_eq!(raven(&["check"], &d.join("c.rv"), b"", &[]).status.code(), Some(1));
    std::fs::remove_dir_all(&d).unwrap();
}

/// Bo'lib-bo'lib keladigan javoblar: SSE, yo'naltirish, jim qolgan va uzilgan server, AI suhbat namunasi.
#[test]
fn http_stream() {
    const HEAD: &str = "HTTP/1.1 200 OK\r\nX-A: b\r\nTransfer-Encoding: chunked\r\n\r\n";
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let (mut c, log) = (c.unwrap(), log.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut head, mut n) = (String::new(), 0);
                while !head.ends_with("\r\n\r\n") {
                    if r.read_line(&mut head).unwrap_or(0) == 0 {
                        return;
                    }
                    let last = head.lines().last().unwrap().to_lowercase();
                    n = last.strip_prefix("content-length: ").map_or(n, |v| v.parse().unwrap());
                }
                let mut body = vec![0; n];
                r.read_exact(&mut body).unwrap();
                let path = head.split(' ').nth(1).unwrap().to_string();
                let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
                // Mijoz ulanishni yopgan bo'lishi mumkin.
                let mut put = |b: &[u8]| c.write_all(b).is_ok();
                let chunk = |b: &[u8]| [format!("{:x}\r\n", b.len()).as_bytes(), b, b"\r\n"].concat();
                match &*path {
                    "/sse" => {
                        put(HEAD.as_bytes());
                        put(&chunk(b": izoh\n\nevent: a\ndata: 1\n"));
                        wait(500);
                        put(&chunk(b"data:2\n\ndata: \xd1"));
                        wait(100);
                        put(&chunk(b"\x9e\r\n\r\ndata: chala"));
                        put(b"0\r\n\r\n");
                    }
                    "/slow" => {
                        put(HEAD.as_bytes());
                        put(&chunk(b"bir\nik"));
                        wait(2000);
                    }
                    "/cut" => {
                        put(HEAD.as_bytes());
                        put(&chunk(b"bor\nchala"));
                    }
                    "/redir" => {
                        put(b"HTTP/1.1 302 x\r\nLocation: /sse\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    "/404" => {
                        put(b"HTTP/1.1 404 x\r\nContent-Length: 4\r\n\r\nyo'q");
                    }
                    "/big" => {
                        put(HEAD.as_bytes());
                        let b = chunk(&[b'x'; 65536]);
                        let _ = (0..160).all(|_| put(&b)) && put(b"0\r\n\r\n");
                    }
                    _ => {
                        let body = String::from_utf8(body).unwrap();
                        let bad = body.contains("yomon");
                        log.lock().unwrap().push((head, body));
                        if bad {
                            put(b"HTTP/1.1 400 x\r\nContent-Length: 38\r\n\r\n{\"error\": {\"message\": \"buzuq so'rov\"}}");
                            return;
                        }
                        put(HEAD.as_bytes());
                        for t in ["Sa", "lom"] {
                            let d = format!("event: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"delta\":{{\"type\":\"text_delta\",\"text\":\"{t}\"}}}}\n\n");
                            put(&chunk(d.as_bytes()));
                        }
                        put(b"0\r\n\r\n");
                    }
                }
            });
        }
    });
    let run = |file: &str, args: &[&str], input: &[u8]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_raven"));
        c.args(["run", "--sanitize"]).arg(dir(file)).args(args).env("AI_API", &url).env("ANTHROPIC_API_KEY", "sinov");
        let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input).unwrap();
        let o = c.wait_with_output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        (String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    };
    let sse = "200 some(\"b\") true\nEvent(name: \"a\", data: \"1\\n2\")\nEvent(name: \"message\", data: \"ў\")\nok(none)\n";
    let want = format!(
        "{sse}{sse}ok(some(\"bir\")) ok(some(\"ik\")) err(Error(message: \"http: server 0.6 soniya jim turdi\"))\n\
         ok(some(\"bor\")) ok(some(\"chala\")) "
    );
    let (out, _) = run("http/stream.rv", &[&url], b"");
    assert!(out.starts_with(&want), "{out}");
    assert!(out.ends_with("404 ok(\"yo'q\")\n10485760\ntrue\nok(none) true\n"), "{out}");

    let (out, err) = run("../examples/ai_chat.rv", &[], "yomon\nbir\n\nikki\n".as_bytes());
    assert_eq!(out, "> > Salom\n> > Salom\n> \n");
    assert_eq!(err, "xato: 400: buzuq so'rov\n");
    let asked = asked.lock().unwrap();
    assert!(asked[0].0.to_lowercase().contains("x-api-key: sinov"), "{}", asked[0].0);
    let last = r#""messages":[{"role":"user","content":"bir"},{"role":"assistant","content":"Salom"},{"role":"user","content":"ikki"}]"#;
    assert!(asked[2].1.contains(last), "{}", asked[2].1);
}
