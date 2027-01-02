use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let z80_dir = manifest_dir.join("csrc").join("z80");
    let source = manifest_dir.join("csrc").join("z80_glue.c");
    let object = out_dir.join("z80_glue.o");
    let archive = out_dir.join("libz80apple.a");

    let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let status = Command::new(&cc)
        .arg("-O2")
        .arg("-std=c99")
        .arg("-I")
        .arg(&z80_dir)
        .arg("-c")
        .arg(&source)
        .arg("-o")
        .arg(&object)
        .status()
        .expect("failed to invoke C compiler for z80emu");
    assert!(status.success(), "C compiler failed building z80emu glue");

    let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
    let status = Command::new(&ar)
        .arg("rcs")
        .arg(&archive)
        .arg(&object)
        .status()
        .expect("failed to invoke ar for z80emu");
    assert!(status.success(), "ar failed creating libz80apple.a");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=z80apple");
    println!("cargo:rerun-if-changed=csrc/z80_glue.c");
    for file in [
        "z80emu.c",
        "z80emu.h",
        "z80config.h",
        "instructions.h",
        "macros.h",
        "tables.h",
    ] {
        println!("cargo:rerun-if-changed={}", z80_dir.join(file).display());
    }
}
