// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let cfg = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/setup.slint", cfg).expect("setup.slint");
    println!("cargo:rerun-if-changed=../assets/logo/hyperion.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let slash = |p: PathBuf| p.display().to_string().replace('\\', "/");
    let ico = slash(dir.join("..").join("assets").join("logo").join("hyperion.ico"));
    let rc = out.join("setup.rc");
    let text = format!(
        "#pragma code_page(65001)\n1 ICON \"{ico}\"\n\
1 VERSIONINFO\nFILEVERSION 1,0,0,0\nPRODUCTVERSION 1,0,0,0\nBEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n  BLOCK \"041904B0\"\n  BEGIN\n\
   VALUE \"FileDescription\", \"Установка Hyperion\"\n   VALUE \"ProductName\", \"Hyperion\"\n   VALUE \"FileVersion\", \"1.0\"\n\
   VALUE \"ProductVersion\", \"1.0\"\n   VALUE \"OriginalFilename\", \"Hyperion-Setup.exe\"\n  END\n END\n\
 BLOCK \"VarFileInfo\"\n BEGIN\n  VALUE \"Translation\", 0x419, 1200\n END\nEND\n"
    );
    std::fs::write(&rc, text).expect("rc");
    let obj = out.join("setup-res.o");
    let ok = Command::new("windres")
        .args(["--input-format=rc", "-c", "65001", "--output-format=coff", "-i"])
        .arg(&rc)
        .arg("-o")
        .arg(&obj)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        panic!("windres не найден или упал: нужен WinLibs в PATH");
    }
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
