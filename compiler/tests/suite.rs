//! `tests/run`, `tests/fail` va buzilgan matn sinovlari. Tayyor `raven` buyrug'i orqali ishlaydi.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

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

/// Buzilgan matn kompilyatorni qulatmasligi kerak: chiqish kodi faqat 0 yoki 1.
#[test]
fn malformed() {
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
    let tmp = std::env::temp_dir().join(format!("raven-malformed-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let built = AtomicUsize::new(0);
    let jobs: Vec<usize> = (0..6000).collect();
    parallel(&jobs, |&j| {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (j as u64 + 1).wrapping_mul(0x2545_F491_4F6C_DD1D));
        let mut s = srcs[r.below(srcs.len())].clone();
        // Yarmi: bitta so'z shu fayldagi boshqa so'zga almashadi, ko'pi parser'dan o'tadi.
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
        let f = tmp.join(format!("{j}.rv"));
        std::fs::write(&f, s.iter().collect::<String>()).unwrap();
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
    let fs = files("../examples");
    assert!(fs.len() >= 2);
    parallel(&fs, |f| {
        let o = Command::new(env!("CARGO_BIN_EXE_raven"))
            .arg("build")
            .arg(f)
            .args(["-o", "/dev/null"])
            .env("RAVEN_CFLAGS", "-fsyntax-only")
            .output()
            .unwrap();
        if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).into_owned()) }
    });
}

/// Server xom baytlar bilan: to'g'ri, buzilgan va bo'lib yuborilgan so'rovlar.
#[test]
fn http_wire() {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpStream;
    use std::time::Duration;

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
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n", 400),
        ("POST / HTTP/1.1\r\n@Transfer-Encoding: chunked\r\n\r\nFFFFFFFFFFFFFFFFF\r\n", 413),
        (&format!("GET / HTTP/1.1\r\n@A: {long}\r\n\r\n"), 431),
        (&long, 431),
    ];
    for (req, code) in bad {
        let r = send(fill(req).as_bytes(), all);
        assert!(r.starts_with(&format!("HTTP/1.1 {code} ")), "{code} kerak: {}\n{r}", &req[..req.len().min(200)]);
    }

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
