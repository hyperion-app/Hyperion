// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::win;
use hyperion_shared::{self as hs, reg};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

static NO_LOG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn log(msg: &str) {
    if NO_LOG.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let dir = hs::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("hyperion.log");
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{t:.1} установщик: {msg}");
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spotify {
    Ok,
    Store,
    Missing,
}

pub fn spotify() -> Spotify {
    if hs::test_root().is_some() {
        match std::env::var("HYPERION_SETUP_TEST_SPOTIFY").as_deref() {
            Ok("store") => return Spotify::Store,
            Ok("missing") => return Spotify::Missing,
            Ok("ok") => return Spotify::Ok,
            _ => {}
        }
    }
    let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    if appdata.join("Spotify").join("Spotify.exe").exists() {
        return Spotify::Ok;
    }
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
    let store = std::fs::read_dir(local.join("Packages")).map(|r| r.flatten().any(|e| e.file_name().to_string_lossy().starts_with("SpotifyAB.SpotifyMusic_"))).unwrap_or(false);
    if store {
        Spotify::Store
    } else {
        Spotify::Missing
    }
}

pub const SPOTIFY_DOWNLOAD: &str = "https://www.spotify.com/download/windows/";

pub fn installed_version() -> Option<String> {
    let dir = hs::install_dir();
    if dir.join(hs::EXE).exists() {
        return hs::read_marker(&dir).map(|m| m.version).or_else(|| win::reg_get(&reg::uninstall_key(), "DisplayVersion")).or_else(|| win::reg_get(&reg::plain_uninstall_key(), "DisplayVersion").filter(|_| plain_ours()));
    }
    let old = hs::legacy::install_dir();
    if old.join(hs::legacy::EXE).exists() {
        return hs::read_marker(&old).map(|m| m.version).or_else(|| win::reg_get(&reg::legacy_uninstall_key(), "DisplayVersion"));
    }
    None
}

pub fn installed_exes() -> [PathBuf; 2] {
    [hs::install_dir().join(hs::EXE), hs::legacy::install_dir().join(hs::legacy::EXE)]
}

#[derive(Default, Debug)]
pub struct Closed {
    pub was: bool,
    pub visible: bool,
    pub kept: bool,
}

fn port() -> Option<u16> {
    match hs::test_root() {
        Some(_) => std::env::var("HYPERION_TEST_PORT").ok().and_then(|p| p.parse().ok()),
        None => Some(hs::SHOW_PORT),
    }
}

fn port_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

pub fn close_hyperion(keep_spotify: bool) -> Closed {
    let mut c = Closed::default();
    if let Some(port) = port() {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(700)) {
            c.was = true;
            let _ = s.set_read_timeout(Some(Duration::from_secs(4)));
            let _ = s.write_all(if keep_spotify { b"quit-keep\n" } else { b"quit\n" });
            let mut buf = [0u8; 64];
            let n = s.read(&mut buf).unwrap_or(0);
            let reply = String::from_utf8_lossy(&buf[..n]).trim().to_string();
            log(&format!("Hyperion на порту {port} ответил «{reply}»"));
            if reply.starts_with("ok") {
                c.visible = reply.contains("visible");
                c.kept = keep_spotify;
            } else {
                c.visible = true;
            }
            let end = Instant::now() + Duration::from_secs(12);
            while !port_free(port) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    for p in installed_exes().iter().flat_map(|e| win::procs_at(e)) {
        c.was = true;
        if !win::wait_exit(p.pid, Duration::from_secs(if c.kept || !c.visible { 12 } else { 2 })) {
            log(&format!("Hyperion {} (pid {}) не вышел сам, закрываю", p.path, p.pid));
            win::terminate(p.pid);
            win::wait_exit(p.pid, Duration::from_secs(5));
        }
    }
    c
}

pub fn relaunch(exe: &Path, c: &Closed, extra: &[String]) -> Result<std::process::Child, String> {
    let mut args: Vec<String> = extra.to_vec();
    if c.kept {
        args.push("--adopt".into());
    }
    if !c.visible {
        args.push("--hidden".into());
    }
    win::allow_foreground();
    win::spawn(exe, &args).map_err(|e| format!("запуск {}: {e}", exe.display()))
}

fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let z = secs / 86400 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}")
}

fn dir_kb(dir: &Path) -> u32 {
    std::fs::read_dir(dir).map(|r| r.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum::<u64>()).unwrap_or(0).div_ceil(1024) as u32
}

fn entry_free(dir: &Path) -> bool {
    let key = reg::uninstall_key();
    match win::reg_get(&key, "InstallLocation") {
        Some(l) => same_dir(Path::new(&l), dir) || same_dir(Path::new(&l), &hs::install_dir()) || same_dir(Path::new(&l), &hs::legacy::install_dir()),
        None => win::reg_get(&key, "DisplayName").is_none(),
    }
}

fn plain_ours() -> bool {
    win::reg_get(&reg::plain_uninstall_key(), "InstallLocation").is_some_and(|l| same_dir(Path::new(&l), &hs::install_dir()) || same_dir(Path::new(&l), &hs::legacy::install_dir()))
}

fn has_entry() -> bool {
    win::reg_get(&reg::uninstall_key(), "DisplayName").is_some() || plain_ours()
}

fn write_uninstall_entry(dir: &Path, version: &str) -> bool {
    let key = reg::uninstall_key();
    if !entry_free(dir) {
        log(&format!("запись {key} чужая, не трогаю"));
        return false;
    }
    let exe = dir.join(hs::EXE).display().to_string();
    let un = dir.join(hs::UNINSTALL_EXE).display().to_string();
    for (k, v) in [
        ("DisplayName", hs::BRAND.to_string()),
        ("DisplayVersion", version.to_string()),
        ("Publisher", "TerraMiner".to_string()),
        ("DisplayIcon", format!("\"{exe}\",0")),
        ("InstallLocation", dir.display().to_string()),
        ("UninstallString", format!("\"{un}\" --uninstall")),
        ("QuietUninstallString", format!("\"{un}\" --uninstall --silent")),
    ] {
        win::reg_set(&key, k, &v);
    }
    if win::reg_get(&key, "InstallDate").is_none() {
        let date = win::reg_get(&reg::plain_uninstall_key(), "InstallDate").filter(|_| plain_ours()).or_else(|| win::reg_get(&reg::legacy_uninstall_key(), "InstallDate")).unwrap_or_else(today);
        win::reg_set(&key, "InstallDate", &date);
    }
    win::reg_set_dword(&key, "NoModify", 1);
    win::reg_set_dword(&key, "NoRepair", 1);
    win::reg_set_dword(&key, "EstimatedSize", dir_kb(dir));
    let ok = win::reg_get(&key, "DisplayName").as_deref() == Some(hs::BRAND);
    if ok && plain_ours() {
        win::reg_delete_tree(&reg::plain_uninstall_key());
        log("запись в «Приложениях» перенесена под имя TerraMiner.Hyperion");
    }
    ok
}

fn put_files(dir: &Path, program: &[u8], version: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let (exe, un) = (dir.join(hs::EXE), dir.join(hs::UNINSTALL_EXE));
    let prepare = || {
        win::stage(&exe, program)?;
        win::keep_prev(&exe)?;
        if me != un {
            let data = std::fs::read(&me).map_err(|e| format!("{}: {e}", me.display()))?;
            win::stage(&un, hs::pack::stub(&data))?;
        }
        Ok(())
    };
    if let Err(e) = prepare().and_then(|_| win::put_staged(&exe)) {
        win::unstage(&exe);
        win::unstage(&un);
        return Err(e);
    }
    if me != un {
        if let Err(e) = win::put_staged(&un) {
            log(&format!("копия для удаления не заменена: {e}"));
        }
    }
    if let Err(e) = write_marker(dir, &hs::Marker { version: version.into() }) {
        log(&format!("{}: {e}", hs::MARKER));
    }
    win::cleanup_old(dir);
    Ok(())
}

fn write_marker(dir: &Path, m: &hs::Marker) -> std::io::Result<()> {
    hs::save_file(&dir.join(hs::MARKER), &serde_json::to_vec(m).unwrap_or_default(), true)
}

fn ext_key() -> String {
    format!("{}\\.hyperion", reg::classes_key())
}

fn progid_key() -> String {
    format!("{}\\{}", reg::classes_key(), reg::ADDON_PROGID)
}

fn associate(exe: &Path) {
    let exe = exe.display();
    let id = progid_key();
    win::reg_set(&id, "", "Дополнение Hyperion");
    win::reg_set(&format!("{id}\\DefaultIcon"), "", &format!("\"{exe}\",-2"));
    win::reg_set(&format!("{id}\\shell\\open\\command"), "", &format!("\"{exe}\" \"%1\""));
    win::reg_set(&format!("{}\\OpenWithProgids", ext_key()), reg::ADDON_PROGID, "");
    match win::reg_get(&ext_key(), "") {
        Some(v) if !v.is_empty() && v != reg::ADDON_PROGID => log(&format!("файлы .hyperion заняты «{v}», не трогаю")),
        _ => drop(win::reg_set(&ext_key(), "", reg::ADDON_PROGID)),
    }
    win::assoc_changed();
}

fn dissociate() {
    win::reg_delete_tree(&progid_key());
    win::reg_delete_value(&format!("{}\\OpenWithProgids", ext_key()), reg::ADDON_PROGID);
    if matches!(win::reg_get(&ext_key(), ""), Some(v) if v == reg::ADDON_PROGID) {
        win::reg_delete_tree(&ext_key());
    }
    win::assoc_changed();
}

pub struct Installed {
    pub exe: PathBuf,
    pub relaunched: bool,
    pub links: bool,
}

pub fn install(program: &[u8], version: &str, step: &dyn Fn(&str)) -> Result<Installed, String> {
    log(&format!("установка {version} в {}", hs::install_dir().display()));
    step("Закрываю Hyperion…");
    let closed = close_hyperion(true);
    if closed.was {
        log(&format!("Hyperion закрыт: {closed:?}"));
    }
    step("Копирую файлы…");
    let dir = hs::install_dir();
    let exe = dir.join(hs::EXE);
    if let Err(e) = put_files(&dir, program, version) {
        if let Some(old) = installed_exes().into_iter().find(|x| closed.was && x.exists()) {
            if let Err(e) = relaunch(&old, &closed, &[]) {
                log(&e);
            }
        }
        return Err(e);
    }
    step("Создаю ярлыки…");
    let mut links = true;
    for link in win::links(hs::BRAND) {
        if link_ours_or_absent(&link) {
            if let Err(e) = win::make_link(&link, &exe, hs::BRAND) {
                log(&e);
                links = false;
            }
        } else {
            log(&format!("{} ведёт не в папку Hyperion, не трогаю", link.display()));
        }
    }
    write_uninstall_entry(&dir, version);
    associate(&exe);
    copy_settings();
    finish_move(&hs::legacy::install_dir(), &exe, version, false);
    let run = reg::run_key();
    if let Some(v) = win::reg_get(&run, reg::RUN_VALUE) {
        let want = format!("\"{}\" --hidden", exe.display());
        if v != want {
            win::reg_set(&run, reg::RUN_VALUE, &want);
            log(&format!("автозапуск переведён с «{v}» на «{want}»"));
        }
    }
    let mut relaunched = false;
    if closed.was {
        step("Запускаю Hyperion…");
        match relaunch(&exe, &closed, &[]) {
            Ok(_) => relaunched = true,
            Err(e) => log(&e),
        }
    }
    log("установка закончена");
    Ok(Installed { exe, relaunched, links })
}

pub fn uninstall(step: &dyn Fn(&str)) -> Result<(), String> {
    let dir = hs::install_dir();
    log(&format!("удаление из {}", dir.display()));
    step("Закрываю Hyperion…");
    close_hyperion(false);

    step("Удаляю программу…");
    let run = reg::run_key();
    win::reg_delete_value(&run, reg::RUN_VALUE);
    win::reg_delete_value(&run, reg::LEGACY_RUN_VALUE);
    win::reg_delete_value(&reg::startup_approved_key(), reg::RUN_VALUE);
    win::reg_delete_value(&reg::startup_approved_key(), reg::LEGACY_RUN_VALUE);
    let backup = win::reg_get(&reg::settings_key(), reg::BACKUP_VALUE).or_else(|| win::reg_get(&reg::legacy_settings_key(), reg::BACKUP_VALUE));
    if let Some(sp) = backup {
        if win::reg_get(&run, reg::SPOTIFY_RUN_VALUE).is_none() {
            win::reg_set(&run, reg::SPOTIFY_RUN_VALUE, &sp);
            log("автозапуск Spotify возвращён");
        }
    }
    dissociate();
    reg::remove_values(&reg::settings_key(), reg::SETTINGS_VALUES);
    win::reg_delete_tree(&reg::legacy_settings_key());
    for link in win::links(hs::BRAND) {
        if link.exists() && link_ours_or_absent(&link) {
            let _ = std::fs::remove_file(&link);
        }
    }
    for link in win::links(hs::legacy::BRAND) {
        let _ = std::fs::remove_file(&link);
    }
    let mut left = remove_program(&dir);
    left.extend(remove_program(&hs::legacy::install_dir()));
    log("удаляю данные Hyperion, дальше журнал не пишется");
    NO_LOG.store(true, std::sync::atomic::Ordering::Relaxed);
    let data = hs::data_dir();
    for _ in 0..10 {
        if !data.exists() || std::fs::remove_dir_all(&data).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    if entry_free(&dir) {
        win::reg_delete_tree(&reg::uninstall_key());
    }
    if plain_ours() {
        win::reg_delete_tree(&reg::plain_uninstall_key());
    }
    win::reg_delete_tree(&reg::legacy_uninstall_key());
    if !left.is_empty() {
        return Err(format!("не удалось удалить: {}", left.join(", ")));
    }
    Ok(())
}

pub struct Apply {
    pub pid: u32,
    pub exe: PathBuf,
    pub hidden: bool,
    pub adopt: bool,
    pub place: Option<String>,
}

fn launch_args(a: &Apply, updated: bool, adopt: bool) -> Vec<String> {
    let mut v = Vec::new();
    if updated {
        v.push("--updated".into());
    }
    if a.hidden {
        v.push("--hidden".into());
    }
    if adopt {
        v.push("--adopt".into());
    }
    if let Some(p) = &a.place {
        v.push("--place".into());
        v.push(p.clone());
    }
    v
}

fn back_to_old(a: &Apply, from: &str, version: &str, error: &str, started: bool) {
    let l = hs::LastApply { from: from.into(), to: version.into(), ok: false, error: error.into(), started };
    let _ = hs::save_file(&hs::update_dir().join("last.json"), &serde_json::to_vec(&l).unwrap_or_default(), false);
    let _ = win::spawn(&a.exe, &launch_args(a, false, true));
}

pub fn give_up(a: &Apply, version: &str, error: &str) {
    if installed_exes().iter().chain([&a.exe]).any(|e| win::procs_at(e).iter().any(|p| p.pid != a.pid)) {
        return;
    }
    let from = a.exe.parent().and_then(hs::read_marker).map(|m| m.version).unwrap_or_default();
    back_to_old(a, &from, version, error, false);
}

fn exit_ok(code: u32) -> bool {
    code == 0 || code as i32 == hs::EXIT_ALREADY_RUNNING
}

pub fn apply(a: &Apply, program: &[u8], version: &str) -> Result<(), String> {
    let old_dir = a.exe.parent().ok_or("папка программы")?.to_path_buf();
    let Some(old) = hs::read_marker(&old_dir) else {
        return Err(format!("{} не установленная копия (нет {})", old_dir.display(), hs::MARKER));
    };
    let moving = is_legacy(&a.exe);
    let (dir, exe) = if moving { (hs::install_dir(), hs::install_dir().join(hs::EXE)) } else { (old_dir.clone(), a.exe.clone()) };
    log(&format!("обновление {} → {version}, {}{}", old.version, a.exe.display(), if moving { format!(", переезд в {}", exe.display()) } else { String::new() }));
    if !win::wait_exit(a.pid, Duration::from_secs(30)) {
        log(&format!("Hyperion (pid {}) не вышел за 30 с, закрываю", a.pid));
        win::terminate(a.pid);
        win::wait_exit(a.pid, Duration::from_secs(5));
    }
    for p in win::procs_at(&a.exe).into_iter().chain(if moving { win::procs_at(&exe) } else { Vec::new() }) {
        if !win::wait_exit(p.pid, Duration::from_secs(10)) {
            win::terminate(p.pid);
            win::wait_exit(p.pid, Duration::from_secs(5));
        }
    }
    let fresh_settings = moving && copy_settings();
    if let Err(e) = put_files(&dir, program, version) {
        log(&format!("обновление не записалось: {e}"));
        if moving {
            undo_move(&dir, fresh_settings);
        }
        back_to_old(a, &old.version, version, &e, false);
        return Err(e);
    }
    if !moving && has_entry() {
        write_uninstall_entry(&dir, version);
    }
    let ok_file = hs::update_dir().join(format!("ok-{version}"));
    let _ = std::fs::remove_file(&ok_file);
    let child = win::spawn(&exe, &launch_args(a, true, a.adopt)).map_err(|e| e.to_string());
    let verdict: Result<(), String> = match child.as_ref().map(win::Child::from) {
        Err(e) => Err(format!("не запустилась: {e}")),
        Ok(None) => Err("не запустилась".into()),
        Ok(Some(ch)) => {
            let end = Instant::now() + Duration::from_secs(90);
            loop {
                if ok_file.exists() {
                    break Ok(());
                }
                if let Some(code) = ch.exit_code() {
                    if exit_ok(code) {
                        log(&format!("новая версия вышла сама (код {code}): не сбой"));
                        break Ok(());
                    }
                    break Err(format!("закрылась при запуске (код {code:#x})"));
                }
                if Instant::now() > end {
                    win::terminate(ch.pid);
                    win::wait_exit(ch.pid, Duration::from_secs(5));
                    break Err("не ответила за 90 с".into());
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    };
    let _ = std::fs::remove_file(&ok_file);
    match verdict {
        Ok(()) => {
            log(&format!("версия {version} запустилась"));
            associate(&exe);
            finish_move(&if moving { old_dir.clone() } else { hs::legacy::install_dir() }, &exe, version, true);
            Ok(())
        }
        Err(e) => {
            log(&format!("версия {version} {e}, откат на {}", old.version));
            let rb = if moving {
                undo_move(&dir, fresh_settings);
                Ok(())
            } else {
                let rb = win::restore_prev(&a.exe);
                let _ = write_marker(&dir, &old);
                if has_entry() {
                    write_uninstall_entry(&dir, &old.version);
                }
                rb
            };
            let bad = hs::update_dir().join("bad.txt");
            let _ = std::fs::create_dir_all(hs::update_dir());
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&bad) {
                let _ = writeln!(f, "{version}");
            }
            if let Err(r) = &rb {
                log(&format!("откат не удался: {r}"));
            }
            back_to_old(a, &old.version, version, &e, true);
            Err(e)
        }
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let f = |p: &Path| p.display().to_string().trim_end_matches(['\\', '/']).to_lowercase();
    f(a) == f(b)
}

fn is_legacy(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else { return false };
    if same_dir(dir, &hs::install_dir()) {
        return false;
    }
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    same_dir(dir, &hs::legacy::install_dir()) || name == hs::legacy::EXE.to_lowercase()
}

fn remove_program(dir: &Path) -> Vec<String> {
    let me = std::env::current_exe().unwrap_or_default();
    let exe = hs::EXE.to_lowercase();
    let old = hs::legacy::EXE.to_lowercase();
    let mut left = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return left };
    for e in rd.flatten() {
        let p = e.path();
        let n = e.file_name().to_string_lossy().to_lowercase();
        let ours = n == exe || n == old || n == hs::UNINSTALL_EXE || n == hs::MARKER || n.starts_with(&format!("{exe}.")) || n.starts_with(&format!("{old}.")) || n.starts_with("uninstall.exe.");
        if !ours || p == me {
            continue;
        }
        let mut ok = false;
        for _ in 0..20 {
            if std::fs::remove_file(&p).is_ok() {
                ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !ok {
            left.push(p.display().to_string());
        }
    }
    let _ = std::fs::remove_dir(dir);
    left
}

fn copy_settings() -> bool {
    let fresh = !reg::exists(&reg::settings_key());
    match reg::copy_values(&reg::legacy_settings_key(), &reg::settings_key(), true) {
        Some((n, bad)) => {
            log(&format!("настройки скопированы в новый ключ: {n}, не записались: {bad}"));
            fresh
        }
        None => false,
    }
}

fn in_our_dirs(p: &Path) -> bool {
    [hs::install_dir(), hs::legacy::install_dir()].iter().any(|d| p.parent().is_some_and(|x| same_dir(x, d)))
}

fn link_ours_or_absent(link: &Path) -> bool {
    !link.exists() || win::link_target(link).is_some_and(|t| in_our_dirs(&t))
}

fn finish_move(old_dir: &Path, exe: &Path, version: &str, links: bool) -> bool {
    let mut undone: Vec<String> = Vec::new();
    let run = reg::run_key();
    if let Some(v) = win::reg_get(&run, reg::LEGACY_RUN_VALUE) {
        let want = format!("\"{}\" --hidden", exe.display());
        if win::reg_set(&run, reg::RUN_VALUE, &want) && win::reg_get(&run, reg::RUN_VALUE).as_deref() == Some(want.as_str()) {
            if reg::rename_value(&reg::startup_approved_key(), reg::LEGACY_RUN_VALUE, reg::RUN_VALUE) {
                log("отметка автозапуска из диспетчера задач перенесена");
            }
            win::reg_delete_value(&run, reg::LEGACY_RUN_VALUE);
            log(&format!("автозапуск «{}» = «{v}» заменён на «{}» = «{want}»", reg::LEGACY_RUN_VALUE, reg::RUN_VALUE));
        } else {
            undone.push("автозапуск".into());
        }
    }
    for (old, new) in win::links(hs::legacy::BRAND).into_iter().zip(win::links(hs::BRAND)) {
        if !old.exists() {
            continue;
        }
        if links {
            if !link_ours_or_absent(&new) {
                log(&format!("{} чужой, прежний ярлык оставлен", new.display()));
                undone.push(format!("ярлык {}", old.display()));
                continue;
            }
            if let Err(e) = win::make_link(&new, exe, hs::BRAND) {
                log(&e);
                undone.push(format!("ярлык {}", old.display()));
                continue;
            }
        }
        let _ = std::fs::remove_file(&old);
        log(&format!("ярлык {} заменён на {}", old.display(), new.display()));
    }
    let old_exe = old_dir.join(hs::legacy::EXE);
    for p in win::pinned_links() {
        let Some(t) = win::link_target(&p) else { continue };
        if !t.display().to_string().eq_ignore_ascii_case(&old_exe.display().to_string()) {
            continue;
        }
        match win::retarget_link(&p, exe) {
            Ok(()) => log(&format!("закреплённый ярлык {} перенаправлен на {}", p.display(), exe.display())),
            Err(e) => {
                log(&e);
                undone.push(format!("закреплённый ярлык {}", p.display()));
            }
        }
    }
    let old_key = reg::legacy_uninstall_key();
    if win::reg_get(&old_key, "DisplayName").is_some() {
        let dir = exe.parent().unwrap_or(exe);
        let ok = if win::reg_get(&reg::uninstall_key(), "DisplayName").is_some() { entry_free(dir) } else { write_uninstall_entry(dir, version) };
        if ok {
            win::reg_delete_tree(&old_key);
        } else {
            undone.push("запись в «Приложениях»".into());
        }
    } else {
        win::reg_delete_tree(&old_key);
    }
    match reg::copy_values(&reg::legacy_settings_key(), &reg::settings_key(), false) {
        Some((_, 0)) | None => win::reg_delete_tree(&reg::legacy_settings_key()),
        Some((_, bad)) => undone.push(format!("настройки ({bad} значений)")),
    }
    if !undone.is_empty() {
        log(&format!("перенос не закончен, прежняя папка {} оставлена до следующего запуска установщика: {}", old_dir.display(), undone.join(", ")));
        return false;
    }
    if old_dir.exists() {
        let left = remove_program(old_dir);
        if !left.is_empty() {
            log(&format!("из прежней папки не удалились: {}", left.join(", ")));
        } else if old_dir.exists() {
            log(&format!("файлы программы из прежней папки {} удалены, папка оставлена: в ней чужие файлы", old_dir.display()));
        } else {
            log(&format!("прежняя папка {} удалена", old_dir.display()));
        }
    }
    true
}

fn undo_move(dir: &Path, fresh_settings: bool) {
    let left = remove_program(dir);
    if !left.is_empty() {
        log(&format!("из новой папки не удалились: {}", left.join(", ")));
    }
    if fresh_settings {
        win::reg_delete_tree(&reg::settings_key());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_put_and_back() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("tmp").join("setup-test").join("папка с пробелом");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("HYPERION_SETUP_TEST", &root);
        let dir = hs::install_dir();
        assert!(dir.starts_with(&root));
        let exe = dir.join(hs::EXE);
        let new = dir.join("Hyperion.exe.new");
        let read = |p: &Path| std::fs::read(p).unwrap();
        put_files(&dir, b"one", "1.0").unwrap();
        assert_eq!((read(&exe), dir.join("Hyperion.exe.prev").exists()), (b"one".to_vec(), false));
        assert!(dir.join(hs::UNINSTALL_EXE).exists());
        put_files(&dir, b"two", "2.0").unwrap();
        assert_eq!((read(&exe), read(&dir.join("Hyperion.exe.prev"))), (b"two".to_vec(), b"one".to_vec()));
        assert_eq!(hs::read_marker(&dir).unwrap().version, "2.0");
        assert!(!new.exists() && !dir.join("uninstall.exe.new").exists());
        std::fs::create_dir_all(dir.join("uninstall.exe.new")).unwrap();
        assert!(put_files(&dir, b"three", "3.0").is_err());
        assert_eq!((read(&exe), new.exists(), hs::read_marker(&dir).unwrap().version), (b"two".to_vec(), false, "2.0".into()));
        std::fs::remove_dir_all(dir.join("uninstall.exe.new")).unwrap();
        put_files(&dir, b"three", "3.0").unwrap();
        win::restore_prev(&exe).unwrap();
        assert_eq!(read(&exe), b"two");
        put_files(&dir, b"four", "4.0").unwrap();
        std::fs::create_dir_all(&new).unwrap();
        win::restore_prev(&exe).unwrap();
        assert_eq!(read(&exe), b"two");
        std::env::remove_var("HYPERION_SETUP_TEST");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn who_left() {
        assert!(exit_ok(0) && exit_ok(hs::EXIT_ALREADY_RUNNING as u32));
        assert!(!exit_ok(0xC000_0409) && !exit_ok(1));
    }
}
