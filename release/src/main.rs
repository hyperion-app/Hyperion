// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use base64::Engine;
use hyperion_shared as hs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(|s| s.as_str()) {
        Some("build") => build(&args[1..]),
        Some("publish") if args.len() == 2 => publish(&args[1], hs::RELEASES_REPO),
        Some("publish") if args.len() == 4 && args[2] == "--repo" => publish(&args[1], &args[3]),
        Some("verify") if args.len() == 2 => verify_dir(Path::new(&args[1])).map(|m| println!("ок: версия {}, установщик {} байт", m.version, m.size)),
        Some("keygen") => keygen().map(|_| ()),
        Some("repo") => {
            println!("{}", hs::RELEASES_REPO);
            Ok(())
        }
        Some("addon-pack") => addon_cmd(&args[1..]).map(|_| ()),
        Some("addon-keygen") if args.len() == 2 => addon_keygen(Path::new(&args[1])).map(|_| ()),
        Some("addons-index") if args.len() == 2 => addons_index(Path::new(&args[1]), &key_path()).map(|_| ()),
        Some("addons-index") if args.len() == 4 && args[2] == "--test-key" => addons_index(Path::new(&args[1]), Path::new(&args[3])).map(|_| ()),
        Some("pack") if args.len() == 5 => pack(Path::new(&args[1]), Path::new(&args[2]), &args[3], Path::new(&args[4])),
        Some("sign") if args.len() == 6 => sign(Path::new(&args[1]), &args[2], &std::fs::read_to_string(&args[3]).unwrap_or_default(), Path::new(&args[4]), Path::new(&args[5])).map(|_| ()),
        Some("testkey") if args.len() == 3 => testkey(Path::new(&args[1]), Path::new(&args[2])),
        _ => Err("команды: build [--bump] [--notes \"…\" | --notes-file файл], publish <версия> [--repo <аккаунт/репозиторий>], verify <папка>, keygen, repo, addon-pack <папка> [куда] [--key <файл>] [--sign], addon-keygen <файл>, addons-index <папка>".into()),
    };
    if let Err(e) = r {
        eprintln!("ошибка: {e}");
        std::process::exit(1);
    }
}

fn root() -> PathBuf {
    match std::env::var_os("HYPERION_ROOT") {
        Some(r) => PathBuf::from(r),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("папка проекта").to_path_buf(),
    }
}

fn key_path() -> PathBuf {
    std::env::var_os("HYPERION_SIGN_KEY").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".hyperion").join("update-signing.key"))
}

fn pubkey_file() -> PathBuf {
    root().join("shared").join("update_pubkey.txt")
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn load_key(path: &Path) -> Result<ed25519_dalek::SigningKey, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bytes = b64().decode(raw.trim()).map_err(|e| format!("ключ: {e}"))?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| "ключ не 32 байта".to_string())?;
    Ok(ed25519_dalek::SigningKey::from_bytes(&arr))
}

fn keygen() -> Result<bool, String> {
    let kp = key_path();
    if kp.starts_with(root()) {
        return Err(format!("ключ подписи не кладётся в папку проекта: {}", kp.display()));
    }
    let sk = if kp.exists() {
        load_key(&kp)?
    } else {
        let sk = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
        if let Some(d) = kp.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&kp, b64().encode(sk.to_bytes())).map_err(|e| format!("{}: {e}", kp.display()))?;
        println!("Создан ключ подписи: {}. Сохраните копию: без него установленные копии не примут обновления.", kp.display());
        sk
    };
    let pk = b64().encode(sk.verifying_key().to_bytes());
    let cur = std::fs::read_to_string(pubkey_file()).unwrap_or_default();
    if cur.trim() == pk {
        return Ok(false);
    }
    if !cur.trim().is_empty() {
        return Err(format!(
            "в shared/update_pubkey.txt другой ключ, чем {}. Установленные копии проверяют подпись ключом из файла: \
             если ключ сменить, они перестанут принимать обновления. Нужный ключ положите в {} или укажите HYPERION_SIGN_KEY.",
            kp.display(),
            kp.display()
        ));
    }
    std::fs::write(pubkey_file(), &pk).map_err(|e| format!("update_pubkey.txt: {e}"))?;
    println!("Открытый ключ записан в shared/update_pubkey.txt, его нужно закоммитить.");
    Ok(true)
}

fn testkey(key: &Path, pubf: &Path) -> Result<(), String> {
    let sk = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
    std::fs::write(key, b64().encode(sk.to_bytes())).map_err(|e| e.to_string())?;
    std::fs::write(pubf, b64().encode(sk.verifying_key().to_bytes())).map_err(|e| e.to_string())?;
    Ok(())
}

fn cargo_version(text: &str) -> Option<(usize, usize, String)> {
    let pkg = text.find("[package]")?;
    let rel = text[pkg..].find("\nversion = \"")? + pkg + 1;
    let start = rel + "version = \"".len();
    let end = start + text[start..].find('"')?;
    Some((start, end, text[start..end].to_string()))
}

fn run(cmd: &mut Command, what: &str) -> Result<(), String> {
    println!("> {what}");
    let st = cmd.status().map_err(|e| format!("{what}: {e}"))?;
    if !st.success() {
        return Err(format!("{what}: код {}", st.code().unwrap_or(-1)));
    }
    Ok(())
}

fn build(args: &[String]) -> Result<(), String> {
    let mut notes = String::new();
    let mut bump = false;
    let mut test_key: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--bump" => bump = true,
            "--test-key" if i + 1 < args.len() => {
                i += 1;
                test_key = Some(PathBuf::from(&args[i]));
            }
            "--notes" if i + 1 < args.len() => {
                i += 1;
                notes = args[i].replace("\\n", "\n");
            }
            "--notes-file" if i + 1 < args.len() => {
                i += 1;
                notes = std::fs::read_to_string(&args[i]).map_err(|e| format!("{}: {e}", args[i]))?;
            }
            a => return Err(format!("незнакомый параметр {a}")),
        }
        i += 1;
    }
    let notes = notes.trim().replace("\r\n", "\n");
    if notes.is_empty() {
        return Err("нужен список изменений: --notes \"…\" или --notes-file файл".into());
    }
    let root = root();
    let toml_path = root.join("Cargo.toml");
    let mut toml = std::fs::read_to_string(&toml_path).map_err(|e| e.to_string())?;
    let (s, e, mut ver) = cargo_version(&toml).ok_or("не нашёл version в Cargo.toml")?;
    if bump {
        let mut p: Vec<u64> = ver.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        p.resize(3, 0);
        p[2] += 1;
        ver = format!("{}.{}.{}", p[0], p[1], p[2]);
        toml.replace_range(s..e, &ver);
        std::fs::write(&toml_path, &toml).map_err(|e| e.to_string())?;
        println!("Версия поднята до {ver} (Cargo.toml)");
    }
    if !hs::valid_version(&ver) {
        return Err(format!("номер версии «{ver}»"));
    }
    let out = root.join("target-release").join(if test_key.is_some() { "publish-test" } else { "publish" }).join(&ver);
    if out.join(hs::MANIFEST_ASSET).exists() {
        return Err(format!("выпуск {ver} уже собран: {}. Поднимите версию (--bump) или удалите папку.", out.display()));
    }
    println!("Выпуск {ver} в {}", out.display());

    let changed = if test_key.is_some() { false } else { keygen()? };
    let key = test_key.clone().unwrap_or_else(key_path);
    let sk = load_key(&key)?;

    let target = root.join("target-release");
    let flags = remap_flags(&root);
    for (pkg, what) in [(None, "Hyperion"), (Some("hyperion-setup"), "установщик")] {
        let mut c = Command::new("cargo");
        c.current_dir(&root).args(["build", "--profile", "dist", "--target-dir"]).arg(&target).env_remove("RUSTFLAGS").env("CARGO_ENCODED_RUSTFLAGS", &flags);
        if let Some(p) = pkg {
            c.args(["-p", p]);
        }
        run(&mut c, &format!("cargo build --profile dist ({what})"))?;
    }
    let bin = target.join("dist");
    check_no_paths(&bin.join(hs::EXE))?;
    check_no_paths(&bin.join("hyperion-setup.exe"))?;

    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let setup_out = out.join(hs::SETUP_ASSET);
    pack(&bin.join("hyperion-setup.exe"), &bin.join(hs::EXE), &ver, &setup_out)?;
    std::fs::write(out.join("notes.txt"), &notes).map_err(|e| e.to_string())?;
    let m = sign(&setup_out, &ver, &notes, &key, &out)?;
    if test_key.is_some() {
        std::env::set_var("HYPERION_VERIFY_PUBKEY", b64().encode(sk.verifying_key().to_bytes()));
    }
    verify_dir(&out)?;
    println!("\nГотово: {} ({} КБ). Подпись и программа внутри проверены.", out.display(), m.size / 1024);
    if changed {
        println!("Не забудьте закоммитить shared/update_pubkey.txt.");
    }
    if test_key.is_none() {
        println!("Выложить на GitHub:\n  cargo run -p hyperion-release -- publish {ver}");
    }
    Ok(())
}

fn remap_flags(root: &Path) -> String {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let cargo = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".cargo")));
    let sysroot = Command::new("rustc").args(["--print", "sysroot"]).output().ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let mut pairs: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(h) = home {
        pairs.push((h, "user"));
    }
    if let Some(c) = cargo {
        pairs.push((c, "cargo"));
    }
    if let Some(s) = sysroot {
        pairs.push((s, "rust"));
    }
    pairs.push((root.to_path_buf(), "hyperion"));
    let mut flags: Vec<String> = Vec::new();
    for (p, to) in pairs {
        let s = p.display().to_string();
        flags.push(format!("--remap-path-prefix={s}={to}"));
        flags.push(format!("--remap-path-prefix={}={to}", s.replace('\\', "/")));
    }
    flags.join("\x1f")
}

fn check_no_paths(exe: &Path) -> Result<(), String> {
    let data = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let mut needles: Vec<String> = Vec::new();
    if let Ok(u) = std::env::var("USERNAME") {
        if u.len() >= 3 {
            needles.push(u);
        }
    }
    needles.push(root().display().to_string());
    let mut found = 0;
    for n in &needles {
        let utf8 = n.as_bytes().to_vec();
        let utf16: Vec<u8> = n.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        for pat in [utf8, utf16] {
            let mut at = 0;
            while let Some(i) = data[at..].windows(pat.len()).position(|w| w.eq_ignore_ascii_case(&pat)) {
                let pos = at + i;
                let from = pos.saturating_sub(40);
                let to = (pos + pat.len() + 60).min(data.len());
                let ctx: String = data[from..to].iter().map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect();
                println!("  внимание: в {} есть «{n}»: {ctx}", exe.file_name().unwrap_or_default().to_string_lossy());
                found += 1;
                at = pos + pat.len();
                if found > 20 {
                    return Ok(());
                }
            }
        }
    }
    if found == 0 {
        println!("{}: путей сборки и имени пользователя внутри нет", exe.file_name().unwrap_or_default().to_string_lossy());
    }
    Ok(())
}

fn pack(setup: &Path, program: &Path, ver: &str, out: &Path) -> Result<(), String> {
    let s = std::fs::read(setup).map_err(|e| format!("{}: {e}", setup.display()))?;
    let p = std::fs::read(program).map_err(|e| format!("{}: {e}", program.display()))?;
    let packed = hs::pack::append(&s, &p, ver);
    let (info, raw) = hs::pack::unpack(&packed)?;
    if raw != p || info.version != ver {
        return Err("распакованная программа не совпала".into());
    }
    std::fs::write(out, &packed).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("Установщик {}: {} КБ (программа {} КБ, сжата до {} КБ)", out.display(), packed.len() / 1024, p.len() / 1024, (packed.len() - hs::pack::stub(&packed).len()) / 1024);
    Ok(())
}

fn sign(setup: &Path, ver: &str, notes: &str, key: &Path, out: &Path) -> Result<hs::Manifest, String> {
    use ed25519_dalek::Signer;
    let sk = load_key(key)?;
    let (sha, size) = hs::sha256_file(setup).map_err(|e| format!("{}: {e}", setup.display()))?;
    let m = hs::Manifest { version: ver.into(), notes: notes.trim().into(), setup: hs::SETUP_ASSET.into(), sha256: sha, size };
    let bytes = serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?;
    let sig = b64().encode(sk.sign(&bytes).to_bytes());
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    std::fs::write(out.join(hs::MANIFEST_ASSET), &bytes).map_err(|e| e.to_string())?;
    std::fs::write(out.join(hs::SIG_ASSET), &sig).map_err(|e| e.to_string())?;
    hs::verify_with(&b64().encode(sk.verifying_key().to_bytes()), &bytes, &sig)?;
    Ok(m)
}

fn verify_dir(dir: &Path) -> Result<hs::Manifest, String> {
    let bytes = std::fs::read(dir.join(hs::MANIFEST_ASSET)).map_err(|e| format!("manifest.json: {e}"))?;
    let sig = std::fs::read_to_string(dir.join(hs::SIG_ASSET)).map_err(|e| format!("manifest.sig: {e}"))?;
    let pk = std::env::var("HYPERION_VERIFY_PUBKEY").ok().or_else(|| std::fs::read_to_string(pubkey_file()).ok()).unwrap_or_default();
    if pk.trim().is_empty() {
        return Err("shared/update_pubkey.txt пустой: сначала keygen".into());
    }
    let m = hs::verify_with(&pk, &bytes, &sig)?;
    let setup = dir.join(&m.setup);
    let (sha, size) = hs::sha256_file(&setup).map_err(|e| format!("{}: {e}", setup.display()))?;
    if sha != m.sha256 || size != m.size {
        return Err("установщик не совпадает с манифестом".into());
    }
    let data = std::fs::read(&setup).map_err(|e| e.to_string())?;
    let (info, _) = hs::pack::unpack(&data)?;
    if info.version != m.version {
        return Err(format!("внутри установщика версия {}, в манифесте {}", info.version, m.version));
    }
    Ok(m)
}

fn addon_cmd(args: &[String]) -> Result<PathBuf, String> {
    let (mut dirs, mut key, mut sign) = (Vec::new(), None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--sign" => sign = true,
            "--key" => key = Some(load_key(Path::new(it.next().ok_or("--key: нужен файл ключа")?))?),
            a if a.starts_with("--") => return Err(format!("незнакомый параметр {a}")),
            a => dirs.push(Path::new(a)),
        }
    }
    let (dir, to) = match dirs[..] {
        [d] => (d, None),
        [d, t] => (d, Some(t)),
        _ => return Err("addon-pack <папка> [куда] [--key <файл>] [--sign]".into()),
    };
    if let Some(k) = &key {
        addon_key_sign(dir, k)?;
    }
    if sign {
        addon_sign(dir, &key_path())?;
    }
    let f = addon_pack(dir, to)?;
    if let Some(k) = &key {
        addon_release(&f, k)?;
    }
    Ok(f)
}

fn addon_keygen(path: &Path) -> Result<String, String> {
    let full = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if full.starts_with(root()) || full.ancestors().skip(1).any(|d| d.join(".git").exists()) {
        return Err(format!("{}: это папка проекта, ключ ушёл бы вместе с исходниками. Выберите другое место.", full.display()));
    }
    let sk = if full.exists() {
        load_key(&full)?
    } else {
        let sk = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
        if let Some(d) = full.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&full, b64().encode(sk.to_bytes())).map_err(|e| format!("{}: {e}", full.display()))?;
        println!("Создан ключ: {}. Никому его не показывайте и сохраните копию: без него ваши дополнения не обновить.", full.display());
        sk
    };
    let pk = b64().encode(sk.verifying_key().to_bytes());
    println!("Открытый ключ, поле author_key в manifest.json (addon-pack --key впишет его сам):\n{pk}");
    Ok(pk)
}

fn addon_key_sign(dir: &Path, sk: &ed25519_dalek::SigningKey) -> Result<(), String> {
    use ed25519_dalek::Signer;
    let pk = b64().encode(sk.verifying_key().to_bytes());
    let at = dir.join("manifest.json");
    let text = std::fs::read_to_string(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    let m: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("manifest.json: {e}"))?;
    match m.get("author_key").map(|k| k.as_str().unwrap_or_default()) {
        Some(k) if k == pk => {}
        Some(_) => return Err("в manifest.json другой author_key. Установленные дополнения примут обновление только с прежним ключом.".into()),
        None => {
            let end = text.rfind('}').ok_or("manifest.json: не объект")?;
            let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
            std::fs::write(&at, format!("{},{nl}  \"author_key\": \"{pk}\"{nl}{}", text[..end].trim_end(), &text[end..])).map_err(|e| format!("{}: {e}", at.display()))?;
            println!("В manifest.json вписан author_key.");
        }
    }
    let files = addon_files(dir)?;
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let sig = b64().encode(sk.sign(&hs::addon::to_sign_key(&refs)).to_bytes());
    std::fs::write(dir.join(hs::addon::KEY_SIG_FILE), sig).map_err(|e| format!("{}: {e}", hs::addon::KEY_SIG_FILE))
}

fn addon_release(file: &Path, sk: &ed25519_dalek::SigningKey) -> Result<(), String> {
    use ed25519_dalek::Signer;
    use hs::addon::{self, Release};
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let p = addon::parse(&bytes, None).map_err(|e| e.to_string())?;
    let mut r = Release::of(&p, bytes.len() as u64);
    r.sig = b64().encode(sk.sign(&r.to_sign()).to_bytes());
    let out = serde_json::to_vec_pretty(&r).map_err(|e| e.to_string())?;
    let key = &p.manifest.author_key;
    Release::verify(&out, &p.manifest.id, key)?.open(&bytes, key, None).map_err(|e| e.to_string())?;
    let at = file.with_extension("json");
    std::fs::write(&at, out).map_err(|e| format!("{}: {e}", at.display()))?;
    if p.manifest.updates.is_empty() {
        println!("{}: запись о выпуске. В manifest.json нет updates: обновляться по ней дополнение не будет.", at.display());
    } else {
        println!("{}: запись о выпуске. Приложите {1}.{2} и {1}.json к новому выпуску на {3}/releases.", at.display(), p.manifest.id, addon::EXT, p.manifest.updates);
    }
    Ok(())
}

fn addon_pack(dir: &Path, to: Option<&Path>) -> Result<PathBuf, String> {
    use hs::addon;
    let files = addon_files(dir)?;
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let bytes = addon::pack(&refs).map_err(|e| e.to_string())?;
    let p = addon::parse(&bytes, None).map_err(|e| e.to_string())?;
    let out = to.unwrap_or(dir);
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let file = out.join(format!("{}.{}", p.manifest.id, addon::EXT));
    std::fs::write(&file, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let signed = match (p.signed, p.manifest.author_key.is_empty()) {
        (true, true) => "подписано Hyperion",
        (true, false) => "подписано Hyperion и автором",
        (false, false) => "подписано автором",
        (false, true) => "без подписи",
    };
    println!("{}: «{}» {}, {} КБ, {signed}, SHA-256 {}", file.display(), p.manifest.name, p.manifest.version, bytes.len().div_ceil(1024), p.sha256);
    if !p.signed && refs.iter().any(|(n, _)| *n == addon::SIG_FILE) {
        println!("Подпись Hyperion ({}) к этим файлам не подходит: метки «Проверено» не будет.", addon::SIG_FILE);
    }
    Ok(file)
}

fn addon_sign(dir: &Path, key: &Path) -> Result<(), String> {
    use ed25519_dalek::Signer;
    let files = addon_files(dir)?;
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let data = hs::addon::to_sign(&refs);
    let sig = b64().encode(load_key(key)?.sign(&data).to_bytes());
    std::fs::write(dir.join(hs::addon::SIG_FILE), sig).map_err(|e| format!("{}: {e}", hs::addon::SIG_FILE))
}

fn addon_files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for (sub, prefix) in [(dir.to_path_buf(), ""), (dir.join("locales"), "locales/")] {
        let Ok(rd) = std::fs::read_dir(&sub) else {
            if prefix.is_empty() {
                return Err(format!("{}: нет такой папки", sub.display()));
            }
            continue;
        };
        for e in rd.flatten().filter(|e| e.path().is_file()) {
            let name = format!("{prefix}{}", e.file_name().to_string_lossy());
            if name.ends_with(".hyperion") {
                continue;
            }
            files.push((name, std::fs::read(e.path()).map_err(|x| format!("{}: {x}", e.path().display()))?));
        }
    }
    Ok(files)
}

fn addons_index(dir: &Path, key: &Path) -> Result<hs::addon::Index, String> {
    use ed25519_dalek::Signer;
    use hs::addon::{self, Entry, Index};
    let sk = load_key(key)?;
    let pk = b64().encode(sk.verifying_key().to_bytes());
    let at = |n: &str| dir.join(n);
    let old = std::fs::read(at(addon::INDEX_ASSET)).ok();
    let seq = match &old {
        Some(b) => serde_json::from_slice::<Index>(b).map_err(|e| format!("прежний {}: {e}", addon::INDEX_ASSET))?.seq + 1,
        None => 1,
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == addon::EXT)).collect();
    files.sort();
    let mut addons: Vec<Entry> = Vec::new();
    for f in &files {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes = std::fs::read(f).map_err(|e| format!("{name}: {e}"))?;
        let p = addon::parse(&bytes, None).map_err(|e| format!("{name}: {e}"))?;
        let full = format!("{}-{}.{}", p.manifest.id, p.manifest.version, addon::EXT);
        if name != full {
            std::fs::rename(f, at(&full)).map_err(|e| format!("{name}: {e}"))?;
        }
        let name = full;
        println!("  {} {} ({name})", p.manifest.id, p.manifest.version);
        addons.push(Entry::of(&p, &name, bytes.len() as u64)?);
    }
    let revoked = std::fs::read_to_string(at("revoked.txt")).unwrap_or_default().lines().filter_map(|l| l.split_whitespace().next()).map(String::from).collect();
    let ix = Index { format: addon::FORMAT, seq, addons, revoked };
    let bytes = serde_json::to_vec_pretty(&ix).map_err(|e| e.to_string())?;
    let sig = b64().encode(sk.sign(&addon::index_signed(&bytes)).to_bytes());
    addon::verify_index_with(&pk, &bytes, &sig, seq)?;
    std::fs::write(at(addon::INDEX_ASSET), &bytes).map_err(|e| e.to_string())?;
    std::fs::write(at(addon::INDEX_SIG_ASSET), &sig).map_err(|e| e.to_string())?;
    println!("Каталог: список {seq}, дополнений {}, {}", ix.addons.len(), dir.display());
    if pk != hs::pubkey_b64() {
        println!("Подписан не тем ключом, что зашит в программу: Hyperion его не примет (годится только для проверки).");
    }
    Ok(ix)
}

fn publish(ver: &str, repo: &str) -> Result<(), String> {
    let dir = root().join("target-release").join("publish").join(ver);
    let m = verify_dir(&dir)?;
    let tag = format!("v{}", m.version);
    let files = [dir.join(&m.setup), dir.join(hs::MANIFEST_ASSET), dir.join(hs::SIG_ASSET)];
    let mut cmd = Command::new("gh");
    cmd.args(["release", "create", &tag]).args(&files).args(["--repo", repo, "--title", &format!("Hyperion {}", m.version), "--notes-file"]).arg(dir.join("notes.txt")).arg("--latest");
    run(&mut cmd, &format!("gh release create {tag} --repo {repo}"))?;
    println!("Выложено. Ссылка для друзей (всегда последняя версия):\n  {}", hs::latest_setup_url());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addon_pack_and_index() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let d = root.join("tmp").join("release-test");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (key, pk) = (d.join("key"), d.join("pub"));
        testkey(&key, &pk).unwrap();
        let cat = d.join("catalog");
        let f = addon_pack(&root.join("addons").join("no-repeats"), Some(&cat)).unwrap();
        assert!(f.ends_with("no-repeats.hyperion"));
        assert_eq!(addons_index(&cat, &key).unwrap().seq, 1);
        let ix = addons_index(&cat, &key).unwrap();
        assert_eq!((ix.seq, ix.addons.len(), ix.addons[0].file.as_str()), (2, 1, "no-repeats-1.0.hyperion"));
        let read = |n: &str| std::fs::read(cat.join(n)).unwrap();
        let sig = String::from_utf8(read("index.sig")).unwrap();
        let back = hs::addon::verify_index_with(&std::fs::read_to_string(&pk).unwrap(), &read("index.json"), &sig, 2).unwrap();
        assert!(back.addons[0].open(&read("no-repeats-1.0.hyperion"), None).is_ok());
        assert!(hs::addon::verify_index(&read("index.json"), &sig, 0).is_err());
        assert!(addon_pack(&d, None).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn addon_author_key() {
        use hs::addon::{self, Bad, Release};
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let d = root.join("tmp").join("release-key-test");
        let _ = std::fs::remove_dir_all(&d);
        let (src, out) = (d.join("src"), d.join("out"));
        std::fs::create_dir_all(&src).unwrap();
        let man = |x: &str| format!("{{\r\n  \"format\": 1, \"id\": \"t\", \"name\": \"т\", \"description\": \"о\", \"version\": \"1.0\", \"author\": \"а\"{x}\r\n}}\r\n");
        let write = |x: &str| std::fs::write(src.join("manifest.json"), man(x)).unwrap();
        write("");
        std::fs::write(src.join("main.js"), "1\r\n").unwrap();
        let (k1, k2, pubf) = (d.join("k1"), d.join("k2"), d.join("pub"));
        testkey(&k2, &pubf).unwrap();
        testkey(&k1, &pubf).unwrap();
        let pk = std::fs::read_to_string(&pubf).unwrap();
        let go = |a: &[&Path]| addon_cmd(&a.iter().map(|p| p.to_str().unwrap().to_string()).collect::<Vec<_>>());
        let key = Path::new("--key");
        let f = go(&[&src, &out, key, &k1]).unwrap();
        assert_eq!(f, out.join("t.hyperion"));
        let b = std::fs::read(&f).unwrap();
        let p = addon::parse(&b, None).unwrap();
        assert_eq!((&p.manifest.author_key, p.signed), (&pk, false));
        assert_eq!(std::fs::read_to_string(src.join("manifest.json")).unwrap(), man(&format!(",\r\n  \"author_key\": \"{pk}\"")));
        let rec = std::fs::read(out.join("t.json")).unwrap();
        assert!(Release::verify(&rec, "t", &pk).unwrap().open(&b, &pk, None).is_ok());
        go(&[&src, &out, key, &k1]).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b);
        assert!(go(&[&src, &out, key, &k2]).unwrap_err().contains("другой author_key"));
        assert!(go(&[&src, &out, key]).is_err() && go(&[&src, &out, key, &d.join("нет")]).is_err() && go(&[&src, Path::new("--x")]).is_err());
        std::fs::write(src.join("main.js"), "2").unwrap();
        assert_eq!(go(&[&src, &out]).unwrap_err(), Bad::Signature.to_string());
        go(&[&src, &out, key, &k1]).unwrap();
        std::fs::remove_file(src.join(addon::KEY_SIG_FILE)).unwrap();
        write(", \"updates\": \"https://github.com/a/b\"");
        assert!(go(&[&src, &out]).unwrap_err().contains("updates"));
        go(&[&src, &out, key, &k1]).unwrap();
        assert!(addon_keygen(&d.join("new")).is_err() && !d.join("new").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
