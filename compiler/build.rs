//! mimalloc (runtime/mimalloc, o'zgartirilmagan nusxa) bir marta yig'iladi va `raven` ichiga joylanadi: Raven
//! dasturlari xotirani undan oladi. Yig'ib bo'lmasa, obyekt bo'sh qoladi va dasturlar tizimning `malloc` ida ishlaydi.

use std::path::Path;
use std::process::Command;

fn main() {
    let src = Path::new("../runtime/mimalloc");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("mimalloc.o");
    println!("cargo::rerun-if-changed={}", src.display());
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=CC");
    let ccs = std::env::var("CC").map_or(vec!["clang".into(), "gcc".into(), "cc".into()], |c| vec![c]);
    let ok = ccs.iter().any(|cc| {
        Command::new(cc)
            .args(["-O2", "-DNDEBUG", "-DMI_MALLOC_OVERRIDE", "-fPIE", "-ftls-model=local-exec", "-fvisibility=hidden"])
            .args(["-ffunction-sections", "-fdata-sections", "-w", "-I"])
            .arg(src.join("include"))
            .arg("-c")
            .arg(src.join("src/static.c"))
            .arg("-o")
            .arg(&out)
            .status()
            .is_ok_and(|s| s.success())
    });
    if !ok {
        println!("cargo::warning=mimalloc yig'ilmadi: Raven dasturlari tizimning malloc'i bilan ishlaydi");
        std::fs::write(&out, b"").unwrap();
    }
}
