// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let cfg = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations("translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", cfg).expect("app.slint");
    embed_icon();
}

fn embed_icon() {
    println!("cargo:rerun-if-changed=assets/logo/hyperion.ico");
    println!("cargo:rerun-if-changed=assets/logo/hyperion-addon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let logo = |f: &str| root.join("assets").join("logo").join(f).display().to_string().replace('\\', "/");
    let (ico, addon) = (logo("hyperion.ico"), logo("hyperion-addon.ico"));
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let n: Vec<u32> = ver.split('.').map(|x| x.parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(3).collect();
    let rc = out.join("hyperion.rc");
    let text = format!(
        "#pragma code_page(65001)\n1 ICON \"{ico}\"\n2 ICON \"{addon}\"\n\
1 VERSIONINFO\nFILEVERSION {a},{b},{c},0\nPRODUCTVERSION {a},{b},{c},0\nBEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n  BLOCK \"041904B0\"\n  BEGIN\n\
   VALUE \"FileDescription\", \"Hyperion\"\n   VALUE \"ProductName\", \"Hyperion\"\n   VALUE \"FileVersion\", \"{ver}\"\n\
   VALUE \"ProductVersion\", \"{ver}\"\n   VALUE \"OriginalFilename\", \"Hyperion.exe\"\n  END\n END\n\
 BLOCK \"VarFileInfo\"\n BEGIN\n  VALUE \"Translation\", 0x419, 1200\n END\nEND\n",
        a = n[0],
        b = n[1],
        c = n[2]
    );
    std::fs::write(&rc, text).expect("rc");
    let obj = out.join("hyperion-res.o");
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
