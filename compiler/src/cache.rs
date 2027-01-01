//! `raven fayl.rv` yig'gan dasturlar `~/.cache/raven` da saqlanadi: kod o'zgarmasa, C kompilyatori qayta ishlamaydi.
//!
//! Fayl: dastur, uning kaliti (C kod va yig'ish sharoiti), dastur uzunligi va xeshi. Kalit to'liq solishtiriladi.

use crate::{Opts, ccs, tir};
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::Hasher;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LIMIT: u64 = 256 << 20;

unsafe extern "C" {
    safe fn geteuid() -> u32;
}

pub struct Entry {
    dir: PathBuf,
    path: PathBuf,
    key: Vec<u8>,
}

fn hash(b: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    h.write(b);
    h.finish()
}

/// Ishga tushadigan C kompilyatori. Yangilansa, hajmi yoki vaqti o'zgaradi.
fn compiler() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    let p = ccs().iter().find_map(|cc| match cc.contains('/') {
        true => Some(PathBuf::from(cc)).filter(|p| p.is_file()),
        false => std::env::split_paths(&path).map(|d| d.join(cc)).find(|p| p.is_file()),
    })?;
    let p = p.canonicalize().ok()?;
    let m = p.metadata().ok()?;
    Some(format!("{} {} {} {}", p.display(), m.len(), m.mtime(), m.mtime_nsec()))
}

/// Faqat egasi yoza oladigan papka. Boshqa foydalanuvchining (masalan, `sudo` da) papkasiga tegilmaydi.
fn folder() -> Option<PathBuf> {
    let env = |n| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|h| h.join(".cache")))?;
    let dir = base.join("raven");
    let mine = |p: &Path| p.symlink_metadata().ok().filter(|m| m.is_dir() && m.uid() == geteuid());
    if dir.symlink_metadata().is_err() {
        let parent = base.ancestors().find(|p| p.exists())?;
        if parent.metadata().ok()?.uid() != geteuid() {
            return None;
        }
        fs::create_dir_all(&base).ok()?;
        let _ = fs::DirBuilder::new().mode(0o700).create(&dir);
    }
    mine(&dir).filter(|m| m.mode() & 0o022 == 0).map(|_| dir)
}

impl Entry {
    /// `None`: bu dasturni saqlab bo'lmaydi. C kutubxonasi va qo'shimcha bayroqlar kodga ko'rinmay o'zgarishi mumkin.
    pub fn new(code: &str, links: &[tir::Link], o: Opts) -> Option<Entry> {
        let set = |n: &&str| std::env::var_os(n).is_some_and(|v| !v.is_empty());
        let foreign = links.iter().any(|l| l.abi == crate::ast::Abi::C);
        if o.sanitize || foreign || ["RAVEN_CFLAGS", "CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH"].iter().any(set) {
            return None;
        }
        let libs: Vec<_> = links.iter().flat_map(|l| &l.libs).collect();
        let mut key = format!("{code}\n{} {} {libs:?}", env!("CARGO_PKG_VERSION"), compiler()?);
        if o.debug {
            key += " debug";
        }
        if o.native {
            // Umumiy papka boshqa kompyuterda ham ochilishi mumkin.
            let cpu = fs::read_to_string("/proc/cpuinfo").ok()?;
            key += " native ";
            cpu.lines().take_while(|l| !l.is_empty()).filter(|l| !l.contains("MHz")).for_each(|l| key += l);
        }
        let dir = folder()?;
        let path = dir.join(format!("{:016x}", hash(key.as_bytes())));
        Some(Entry { dir, path, key: key.into_bytes() })
    }

    /// Saqlangan dastur, agar u butun va aynan shu kalitniki bo'lsa.
    pub fn open(&self) -> Option<File> {
        let mut f = File::open(&self.path).ok()?;
        let mut b = Vec::new();
        f.read_to_end(&mut b).ok()?;
        let (rest, sum) = b.split_last_chunk::<8>()?;
        let (rest, len) = rest.split_last_chunk::<8>()?;
        let (exe, key) = rest.split_at_checked(usize::try_from(u64::from_le_bytes(*len)).ok()?)?;
        if key != self.key || hash(exe) != u64::from_le_bytes(*sum) {
            return None;
        }
        // Eng ko'p ishlatilmagani birinchi o'chadi.
        let _ = f.set_modified(SystemTime::now());
        Some(f)
    }

    /// Saqlab bo'lmasa (disk to'la, ruxsat yo'q), dastur baribir ishlayveradi.
    pub fn save(&self, exe: &Path) {
        let tmp = self.dir.join(format!("{}.tmp", std::process::id()));
        let write = || -> std::io::Result<()> {
            let b = fs::read(exe)?;
            let _ = fs::remove_file(&tmp);
            let mut f = File::options().write(true).create_new(true).mode(0o700).open(&tmp)?;
            f.write_all(&b)?;
            f.write_all(&self.key)?;
            f.write_all(&(b.len() as u64).to_le_bytes())?;
            f.write_all(&hash(&b).to_le_bytes())?;
            drop(f);
            fs::rename(&tmp, &self.path)
        };
        if write().is_err() {
            let _ = fs::remove_file(&tmp);
        }
        self.prune();
    }

    fn prune(&self) {
        let Ok(d) = fs::read_dir(&self.dir) else { return };
        let mut all: Vec<_> = d
            .flatten()
            .filter_map(|e| Some((e.metadata().ok().filter(|m| m.is_file())?, e.path())))
            .filter_map(|(m, p)| Some((m.modified().ok()?, m.len(), p)))
            .collect();
        let mut sum: u64 = all.iter().map(|x| x.1).sum();
        if sum <= LIMIT {
            return;
        }
        all.sort();
        for (_, n, p) in all {
            if sum <= LIMIT / 2 {
                break;
            }
            if p != self.path && fs::remove_file(&p).is_ok() {
                sum -= n;
            }
        }
    }
}
