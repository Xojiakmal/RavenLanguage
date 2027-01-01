//! `raven run --watch`: fayllar o'zgarsa dasturni qayta quradi va qayta ishga tushiradi.

use crate::modules::{self, Loaded};
use crate::{Opts, Temp, compile_c, fail, read_source, temp_dir, translate};
use std::fs::Metadata;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};
use std::thread::sleep;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(50);
/// Muharrir faylni bo'lib yozadi: shuncha vaqt jim turgandan keyin o'qiladi.
const QUIET: Duration = Duration::from_millis(50);
/// Dasturning o'zi to'xtashi uchun vaqt.
const GRACE: Duration = Duration::from_secs(5);

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIGNALS: [i32; 3] = [SIGHUP, SIGINT, SIGTERM];
pub const PR_SET_PDEATHSIG: i32 = 1;

unsafe extern "C" {
    /// `None`: odatdagi holat (`SIG_DFL`).
    fn signal(sig: i32, handler: Option<extern "C" fn(i32)>) -> usize;
    pub fn kill(pid: i32, sig: i32) -> i32;
    pub fn getppid() -> i32;
    pub fn prctl(option: i32, ...) -> i32;
}

/// Birinchi kelgan signal, 0: hali kelmagan.
static STOP: AtomicI32 = AtomicI32::new(0);
/// To'xtash paytida yana Ctrl+C bosildi.
static HURRY: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(sig: i32) {
    if STOP.compare_exchange(0, sig, SeqCst, SeqCst).is_err() && sig == SIGINT {
        HURRY.store(true, SeqCst);
    }
}

pub fn stopping() -> bool {
    STOP.load(SeqCst) != 0
}

pub fn stop_signal() -> i32 {
    STOP.load(SeqCst)
}

/// Bundan keyin Ctrl+C jarayonni o'ldirmaydi, `stopping` ni yoqadi.
pub fn catch_signals() {
    for s in SIGNALS {
        // SAFETY: `on_signal` faqat atomik bayroqlarni o'zgartiradi.
        unsafe { signal(s, Some(on_signal)) };
    }
}

/// `eprintln!` dan farqi: terminal yopilgan bo'lsa ham panic qilmaydi.
fn say(msg: &str) {
    let _ = writeln!(std::io::stderr(), "raven: {msg}");
}

/// Fayl holati: inode, hajm va vaqt. `None`: fayl yo'q. `ctime` har yozishda va nom almashganda yangilanadi.
type Stamp = Option<(u64, u64, i64, i64)>;

fn stamp(m: Option<Metadata>) -> Stamp {
    m.map(|m| (m.ino(), m.size(), m.ctime(), m.ctime_nsec()))
}

struct Files(Vec<(PathBuf, Stamp)>);

impl Files {
    fn now(&self) -> Vec<(PathBuf, Stamp)> {
        self.0.iter().map(|(p, _)| (p.clone(), stamp(p.metadata().ok()))).collect()
    }

    /// O'zgarish bo'lsa, fayllar tinchiguncha kutadi.
    fn changed(&mut self) -> bool {
        let mut now = self.now();
        if now == self.0 {
            return false;
        }
        while now != self.0 && !stopping() {
            self.0 = now;
            sleep(QUIET);
            now = self.now();
        }
        true
    }

    /// Yuklash xatosiz o'tmasa, importlarning bir qismi ko'rinmagan bo'lishi mumkin: eskilari ham qoladi.
    fn update(&mut self, l: &Loaded) {
        let mut new: Vec<(PathBuf, Stamp)> = Vec::new();
        for s in l.sources.iter().filter(|s| !s.name.starts_with("<std>/")) {
            let p = PathBuf::from(&s.name);
            let at = stamp(p.metadata().ok());
            // O'qilgandan keyin yana yozilgan bo'lsa, keyingi tekshiruv buni o'zgarish deb ko'radi.
            let same = std::fs::read(&p).is_ok_and(|b| b == s.text.as_bytes());
            new.push((p, at.filter(|_| same)));
        }
        new.extend(l.failed.iter().map(|(p, m)| (p.clone(), stamp(m.clone()))));
        if !l.diags.is_empty() {
            new.append(&mut self.0);
        }
        // Tartib barqaror: bir fayl ikki marta uchrasa, yangi holati qoladi.
        new.sort_by(|a, b| a.0.cmp(&b.0));
        new.dedup_by(|a, b| a.0 == b.0);
        self.0 = new;
    }
}

struct Running {
    child: Child,
    exe: PathBuf,
}

impl Running {
    fn start(exe: PathBuf, args: &[String]) -> std::io::Result<Running> {
        let mut c = Command::new(&exe);
        c.args(args).env("RAVEN_WATCH", "1");
        let parent = std::process::id() as i32;
        // SAFETY: fork va exec orasida faqat oddiy tizim chaqiruvlari, xotira ajratilmaydi.
        unsafe {
            c.pre_exec(move || {
                // `raven` SIGKILL bilan o'ldirilsa ham dastur yetim qolmaydi.
                if prctl(PR_SET_PDEATHSIG, SIGTERM as std::ffi::c_ulong) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // `prctl` dan oldin o'lgan bo'lsa, signal endi kelmaydi.
                if getppid() != parent {
                    return Err(std::io::ErrorKind::NotFound.into());
                }
                // fork bilan exec orasida kelgan signalni bizning `on_signal` yutib yuborgan bo'lishi mumkin.
                for s in SIGNALS {
                    signal(s, None);
                }
                if stopping() {
                    kill(std::process::id() as i32, STOP.load(SeqCst));
                }
                Ok(())
            });
        }
        Ok(Running { child: c.spawn()?, exe })
    }

    /// Dasturning o'zi tugashini kutadi, vaqt o'tsa yoki yana Ctrl+C bosilsa majburan to'xtatadi.
    fn stop(mut self, ask: bool) {
        let end = Instant::now() + GRACE;
        if ask && matches!(self.child.try_wait(), Ok(None)) {
            // SAFETY: jarayon hali `wait` qilinmagan, raqami boshqaga o'tmagan.
            unsafe { kill(self.child.id() as i32, SIGTERM) };
        }
        while matches!(self.child.try_wait(), Ok(None)) {
            if HURRY.load(SeqCst) || Instant::now() >= end {
                say("dastur to'xtamadi, majburan tugatildi");
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            sleep(Duration::from_millis(5));
        }
        let _ = std::fs::remove_file(&self.exe);
    }
}

fn describe(s: ExitStatus) -> String {
    match s.code() {
        Some(c) => format!("kod {c}"),
        None => format!("signal {}", s.signal().unwrap_or(0)),
    }
}

struct Watch<'a> {
    file: &'a str,
    args: &'a [String],
    sanitize: bool,
    files: Files,
    tmp: Temp,
    running: Option<Running>,
    /// Oxirgi ishga tushgan dasturning C kodi.
    code: String,
    builds: usize,
}

impl Watch<'_> {
    /// Quradi va ishga tushiradi. `Err`: davom etib bo'lmaydi.
    fn rebuild(&mut self) -> Result<(), String> {
        self.builds += 1;
        let exe = self.tmp.0.join(format!("main{}", self.builds));
        let built = self.build(&exe);
        if stopping() {
            return Ok(()); // Ctrl+C C kompilyatorini ham to'xtatadi, uning xatosi keraksiz.
        }
        let code = match built {
            Ok(Some(code)) => code,
            Ok(None) => {
                say("dastur o'zgarmadi");
                return Ok(());
            }
            Err(msg) => {
                if let Some(msg) = msg {
                    say(&msg);
                }
                let old = if self.running.is_some() { ", eski dastur ishlayapti" } else { "" };
                say(&format!("xato tuzatilishi kutilmoqda{old}"));
                return Ok(());
            }
        };
        if let Some(old) = self.running.take() {
            old.stop(true);
        }
        if stopping() {
            return Ok(());
        }
        self.running = Some(Running::start(exe, self.args).map_err(|e| format!("dastur ishga tushmadi: {e}"))?);
        if !self.code.is_empty() {
            say("qayta ishga tushdi");
        }
        self.code = code;
        Ok(())
    }

    /// Yangi dasturning C kodi, `None`: ishlab turgani bilan bir xil. Xato matni ko'rsatilgan bo'lsa `Err(None)`.
    fn build(&mut self, exe: &Path) -> Result<Option<String>, Option<String>> {
        let src = read_source(self.file).map_err(Some)?;
        let loaded = modules::load(self.file, src, None);
        self.files.update(&loaded);
        if self.builds == 1 {
            let more = loaded.sources.iter().filter(|s| !s.name.starts_with("<std>/")).count() - 1;
            let more = if more > 0 { format!(" va yana {more} fayl") } else { String::new() };
            say(&format!("kuzatilmoqda: {}{more}", self.file));
        }
        let (code, links, _) = translate(&loaded, true, false).ok_or(None)?;
        if self.running.is_some() && code == self.code {
            return Ok(None);
        }
        compile_c(&code, &links, &self.tmp.0, exe, Opts { debug: true, sanitize: self.sanitize, native: false }).map_err(Some)?;
        Ok(Some(code))
    }

    fn work(&mut self) -> Result<(), String> {
        self.rebuild()?;
        while !stopping() {
            if let Some(r) = &mut self.running
                && let Some(s) = r.child.try_wait().map_err(|e| e.to_string())?
            {
                let _ = std::fs::remove_file(&r.exe);
                self.running = None;
                say(&format!("dastur tugadi ({}), o'zgarish kutilmoqda", describe(s)));
            }
            if self.files.changed() {
                self.rebuild()?;
            } else {
                sleep(POLL);
            }
        }
        Ok(())
    }
}

pub fn run(file: &str, args: &[String], sanitize: bool) -> i32 {
    if let Err(e) = read_source(file) {
        return fail(e);
    }
    // Papkadan oldin: aks holda erta kelgan Ctrl+C uni o'chirmay ketadi.
    catch_signals();
    let tmp = match temp_dir() {
        Ok(t) => t,
        Err(e) => return fail(format!("vaqtinchalik papka ochilmadi: {e}")),
    };
    let files = Files(vec![(PathBuf::from(file), None)]);
    let mut w = Watch { file, args, sanitize, files, tmp, running: None, code: String::new(), builds: 0 };
    let r = w.work();
    let sig = STOP.load(SeqCst);
    if let Some(p) = w.running.take() {
        // Ctrl+C ni terminal dasturning o'ziga ham yuborgan.
        p.stop(sig != SIGINT);
    }
    match r {
        Err(e) => fail(e),
        Ok(()) => 128 + sig,
    }
}
