//! `raven test`: har test alohida jarayonda, hammasi parallel. Panic, `os.exit` va qotib qolish faqat o'sha testni yiqitadi.

use crate::watch::{PR_SET_PDEATHSIG, catch_signals, getppid, kill, prctl, stop_signal, stopping};
use crate::{Opts, collect, fail, modules, open_exe, read_source, say, temp_dir, tir, translate};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SIGKILL: i32 = 9;
/// Cheksiz yozayotgan test diskni to'ldirmasin.
const MAX_OUTPUT: u64 = 64 << 20;
const SHOWN: usize = 8000;

struct Unit {
    file: String,
    code: String,
    links: Vec<tir::Link>,
    names: Vec<String>,
}

/// Ishlarni barcha yadrolarga bo'ladi, natijalarni tartib bilan `done` ga beradi.
fn parallel<J: Sync, T: Send>(jobs: &[J], f: impl Fn(usize, &J) -> T + Sync, mut done: impl FnMut(usize, T)) {
    let next = AtomicUsize::new(0);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get()).min(jobs.len());
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..n {
            let (tx, next, f) = (tx.clone(), &next, &f);
            s.spawn(move || {
                while !stopping() {
                    let i = next.fetch_add(1, Relaxed);
                    let Some(j) = jobs.get(i) else { break };
                    let _ = tx.send((i, f(i, j)));
                }
            });
        }
        drop(tx);
        let mut slots: Vec<Option<T>> = jobs.iter().map(|_| None).collect();
        let mut k = 0;
        for (i, r) in rx {
            slots[i] = Some(r);
            while let Some(r) = slots.get_mut(k).and_then(|r| r.take()) {
                done(k, r);
                k += 1;
            }
        }
    });
}

/// `Err`: yiqilish sababi va test chiqargan matn.
fn run_one(exe: &File, n: usize, dir: &Path, id: usize, limit: Duration) -> Result<Duration, String> {
    let (log, mark) = (dir.join(format!("{id}.log")), dir.join(format!("{id}.ok")));
    let start = Instant::now();
    let mut c = Command::new(format!("/proc/self/fd/{}", exe.as_raw_fd()));
    let out = File::create(&log).and_then(|f| Ok((f.try_clone()?, f)));
    let (a, b) = out.map_err(|e| format!("{}: {e}", log.display()))?;
    c.arg0("test").arg(n.to_string()).arg(&mark).stdin(Stdio::null()).stdout(a).stderr(b).process_group(0);
    let parent = std::process::id() as i32;
    // SAFETY: fork va exec orasida faqat oddiy tizim chaqiruvlari, xotira ajratilmaydi.
    unsafe {
        c.pre_exec(move || {
            if prctl(PR_SET_PDEATHSIG, SIGKILL as std::ffi::c_ulong) != 0 || getppid() != parent {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(|e| format!("ishga tushmadi: {e}"))?;
    let group = -(child.id() as i32);
    let mut why = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Err(e) => break Err(e),
            Ok(None) => {}
        }
        if start.elapsed() > limit {
            why = Some(format!("{} soniyada tugamadi", limit.as_secs()));
        } else if log.metadata().is_ok_and(|m| m.len() > MAX_OUTPUT) {
            why = Some("juda ko'p matn chiqardi".to_string());
        }
        if why.is_some() || stopping() {
            // SAFETY: guruhni shu test ochgan: unda faqat testning o'zi va u ishga tushirgan dasturlar bor.
            unsafe { kill(group, SIGKILL) };
            break child.wait();
        }
        std::thread::sleep(Duration::from_millis(if start.elapsed().as_millis() < 20 { 1 } else { 5 }));
    };
    let took = start.elapsed();
    // Test ochgan dasturlar undan keyin qolmaydi.
    // SAFETY: yuqoridagidek, bo'sh guruhga signal hech kimga bormaydi.
    unsafe { kill(group, SIGKILL) };
    let text = tail(&log);
    let finished = mark.exists();
    let _ = (std::fs::remove_file(&log), std::fs::remove_file(&mark));
    let why = why.or_else(|| match status {
        Err(e) => Some(e.to_string()),
        Ok(s) if s.success() && finished => None,
        Ok(s) if s.success() => Some("oxirigacha bormay `os.exit(0)` bilan chiqdi".into()),
        // Panic va `?` sababni o'zi yozgan.
        Ok(s) if matches!(s.code(), Some(101 | 1)) && !text.is_empty() => Some(String::new()),
        Ok(s) => Some(s.code().map_or_else(|| format!("signal {}", s.signal().unwrap_or(0)), |c| format!("chiqish kodi {c}"))),
    });
    match why {
        None => Ok(took),
        Some(w) => Err([text.trim_end(), &w].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")),
    }
}

/// Chiqishning oxiri: panic matni shu yerda.
fn tail(log: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let mut b = Vec::new();
    let read = File::open(log).and_then(|mut f| {
        let from = f.metadata()?.len().saturating_sub(SHOWN as u64);
        f.seek(SeekFrom::Start(from))?;
        f.take(SHOWN as u64).read_to_end(&mut b)?;
        Ok(from > 0)
    });
    let cut = if read.unwrap_or(false) { "...\n" } else { "" };
    format!("{cut}{}", String::from_utf8_lossy(&b))
}

pub fn run(args: &[String]) -> i32 {
    let (mut o, mut only, mut limit) = (Opts { debug: true, ..Opts::default() }, None, 30);
    let mut i = 0;
    while let Some(a) = args.get(i).filter(|a| a.starts_with("--")) {
        i += 1;
        match (a.as_str(), args.get(i)) {
            ("--sanitize", _) => o.sanitize = true,
            ("--only", Some(t)) => (only, i) = (Some(t.as_str()), i + 1),
            ("--timeout", Some(t)) => match t.parse() {
                Ok(t @ 1..=86400) => (limit, i) = (t, i + 1),
                _ => return fail("`--timeout` butun soniya oladi: 1 dan 86400 gacha"),
            },
            ("--only" | "--timeout", None) => return fail(format!("`{a}` dan keyin qiymat kerak")),
            _ => return fail(format!("noma'lum tanlov `{a}`")),
        }
    }
    let here = [".".to_string()];
    let paths = if args[i..].is_empty() { &here } else { &args[i..] };
    let mut files: Vec<(PathBuf, bool)> = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if !path.is_dir() {
            files.push((path.into(), true));
            continue;
        }
        let mut found = Vec::new();
        if let Err(e) = collect(path, &mut found) {
            return fail(format!("{p}: {e}"));
        }
        files.extend(found.into_iter().map(|f| (f.strip_prefix(".").map(|f| f.to_path_buf()).unwrap_or(f), false)));
    }
    files.sort();
    files.dedup_by(|a, b| a.0 == b.0);

    let (mut units, mut broken) = (Vec::new(), 0);
    for (f, named) in &files {
        let file = f.display().to_string();
        let src = match read_source(&file) {
            Ok(s) => s,
            Err(e) if *named => return fail(e),
            Err(_) => continue,
        };
        // Papkada testsiz fayllar ham bor, ularning xatosi bu yerda ko'rsatilmaydi.
        if !src.lines().any(|l| l.trim_start().strip_prefix("test").is_some_and(|l| l.trim_start().starts_with('"'))) {
            continue;
        }
        let loaded = modules::load(&file, src, None);
        let Some((code, links, names)) = translate(&loaded, true, true) else {
            broken += 1;
            continue;
        };
        if !names.is_empty() {
            units.push(Unit { file, code, links, names });
        }
    }
    if units.is_empty() && broken == 0 {
        return fail("test topilmadi: `test \"nomi\" { assert(1 + 1 == 2) }` yozing");
    }

    catch_signals();
    let tmp = match temp_dir() {
        Ok(t) => t,
        Err(e) => return fail(format!("vaqtinchalik papka ochilmadi: {e}")),
    };
    let mut exes = Vec::new();
    let build = |i: usize, u: &Unit| {
        let dir = tmp.0.join(format!("u{i}"));
        std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        open_exe(&u.code, &u.links, &dir, o)
    };
    parallel(&units, build, |i, r| match r {
        Ok(exe) => exes.push((i, exe)),
        Err(e) if stopping() => drop(e),
        Err(e) => {
            broken += 1;
            fail(format!("{}: {e}", units[i].file));
        }
    });
    let mut jobs = Vec::new();
    for (i, exe) in &exes {
        let names = units[*i].names.iter().enumerate();
        jobs.extend(names.filter(|(_, n)| only.is_none_or(|t| n.contains(t))).map(|(k, n)| (*i, exe, k, n)));
    }
    if jobs.is_empty() && broken == 0 && !stopping() {
        return fail(format!("nomida `{}` bor test topilmadi", only.unwrap_or_default()));
    }
    let (mut passed, mut failed, mut last) = (0, 0, usize::MAX);
    let limit = Duration::from_secs(limit);
    parallel(
        &jobs,
        |id, (_, exe, k, _)| run_one(exe, *k, &tmp.0, id, limit),
        |j, r| {
            if stopping() {
                return;
            }
            let (unit, _, _, name) = jobs[j];
            let head = if unit != last { format!("{}\n", units[unit].file) } else { String::new() };
            last = unit;
            say(&match r {
                Ok(t) => {
                    passed += 1;
                    format!("{head}  ok    {name} ({} ms)\n", t.as_millis())
                }
                Err(e) => {
                    failed += 1;
                    format!("{head}  XATO  {name}\n{}", e.lines().map(|l| format!("        {l}\n")).collect::<String>())
                }
            });
        },
    );
    if stopping() {
        return 128 + stop_signal();
    }
    let more = if broken > 0 { format!(", {broken} ta fayl yig'ilmadi") } else { String::new() };
    say(&format!("{} ta test: {passed} ta o'tdi, {failed} ta yiqildi{more}\n", passed + failed));
    (failed + broken > 0) as i32
}
