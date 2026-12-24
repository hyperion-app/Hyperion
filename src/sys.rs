// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::atomic::AtomicU32;

pub static SPOTIFY_PID: AtomicU32 = AtomicU32::new(0);

use hyperion_shared::reg::{LEGACY_RUN_VALUE as LEGACY_OURS, LEGACY_SETTINGS_KEY, RUN_KEY as RUN, RUN_VALUE as OURS, SETTINGS_KEY as BACKUP, STARTUP_APPROVED_KEY};

pub fn memory() -> (f64, f64) {
    let spotify = crate::engine::spotify_procs().iter().map(|p| private_ws(p.pid)).sum();
    (spotify, private_ws(std::process::id()))
}

pub fn own_cpu_secs() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u).is_err() {
            return 0.0;
        }
    }
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    t(k) + t(u)
}

pub static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn spawn_measure(log: fn(&str)) {
    let Some(secs) = std::env::var("HYPERION_MEASURE").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    std::thread::spawn(move || {
        let mut t0 = own_cpu_secs();
        let mut w0 = std::time::Instant::now();
        let mut f0 = FRAMES.load(std::sync::atomic::Ordering::Relaxed);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(secs.max(1)));
            let (t1, w1) = (own_cpu_secs(), std::time::Instant::now());
            let cpu = (t1 - t0) / w1.duration_since(w0).as_secs_f64() / cores * 100.0;
            let (sp, ours) = memory();
            let f1 = FRAMES.load(std::sync::atomic::Ordering::Relaxed);
            let fps = (f1 - f0) as f64 / w1.duration_since(w0).as_secs_f64();
            log(&format!("замер: ЦП Hyperion {cpu:.2}% от {cores} ядер, {fps:.0} кадров/с, память Hyperion {ours:.1} МБ, Spotify {sp:.1} МБ"));
            (t0, w0, f0) = (t1, w1, f1);
        }
    });
}

static SP_TRIMMED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SP_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn trim_spotify(log: fn(&str), force: bool) {
    use std::sync::atomic::Ordering;
    if SP_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
        let procs = crate::engine::spotify_procs();
        let before: f64 = procs.iter().map(|p| private_ws(p.pid)).sum();
        let last = SP_TRIMMED.load(Ordering::Relaxed) as f64 / 1024.0;
        if force || last == 0.0 || before > last + 64.0 {
            let t = std::time::Instant::now();
            for p in &procs {
                unsafe {
                    if let Ok(h) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) {
                        let _ = EmptyWorkingSet(h);
                        let _ = CloseHandle(h);
                    }
                }
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let after: f64 = procs.iter().map(|p| private_ws(p.pid)).sum();
            SP_TRIMMED.store((after * 1024.0) as u64, Ordering::Relaxed);
            log(&format!("память Spotify отдана системе: {before:.1} → {after:.1} МБ ({} процессов, {ms:.0} мс)", procs.len()));
        }
        SP_BUSY.store(false, Ordering::Release);
    });
}

fn private_ws(pid: u32) -> f64 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0.0 };
        let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let ok = GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).is_ok();
        let _ = CloseHandle(h);
        if ok {
            c.PrivateWorkingSetSize as f64 / 1024.0 / 1024.0
        } else {
            0.0
        }
    }
}

pub fn other_copy() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    #[link(name = "kernel32")]
    extern "system" {
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    }
    let Some(exe) = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().to_string())) else { return true };
    let me = std::process::id();
    let session = |pid: u32| unsafe {
        let mut s = 0u32;
        (ProcessIdToSessionId(pid, &mut s) != 0).then_some(s)
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return true };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more && !found {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let pid = e.th32ProcessID;
            found = pid != me && String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case(&exe) && session(pid) == session(me);
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

pub(crate) fn hkcu_get(path: &str, name: &str) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size));
        if r.is_err() {
            return None;
        }
        let n = (size as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

pub(crate) fn hkcu_set(path: &str, name: &str, value: Option<&str>) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None).is_err() {
            return false;
        }
        let ok = match value {
            Some(v) => {
                let w: Vec<u16> = v.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
                RegSetValueExW(key, &HSTRING::from(name), 0, REG_SZ, Some(bytes)).is_ok()
            }
            None => {
                let r = RegDeleteValueW(key, &HSTRING::from(name));
                r.is_ok() || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND
            }
        };
        let _ = RegCloseKey(key);
        ok
    }
}

pub fn canvas_on() -> bool {
    hkcu_get(BACKUP, "Canvas").as_deref() != Some("0")
}

pub fn set_canvas_on(on: bool) {
    hkcu_set(BACKUP, "Canvas", Some(if on { "1" } else { "0" }));
}

pub fn lang() -> Option<String> {
    hkcu_get(BACKUP, "Lang").filter(|s| !s.is_empty())
}

pub fn set_lang(code: Option<&str>) {
    hkcu_set(BACKUP, "Lang", code);
}

pub fn mute_ads() -> bool {
    hkcu_get(BACKUP, "MuteAds").as_deref() != Some("0")
}

pub fn set_mute_ads(on: bool) {
    hkcu_set(BACKUP, "MuteAds", Some(if on { "1" } else { "0" }));
}

pub fn addons_on() -> Vec<String> {
    hkcu_get(BACKUP, "Addons").unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

pub fn set_addon_on(id: &str, on: bool) {
    let mut v = addons_on();
    v.retain(|x| x != id);
    if on {
        v.push(id.to_string());
    }
    hkcu_set(BACKUP, "Addons", Some(&v.join(",")));
}

pub fn addons_dev() -> bool {
    hkcu_get(BACKUP, "AddonsDev").as_deref() == Some("1")
}

pub fn set_addons_dev(on: bool) {
    hkcu_set(BACKUP, "AddonsDev", if on { Some("1") } else { None });
}

pub fn volume() -> Option<f32> {
    hkcu_get(BACKUP, "Volume")?.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v))
}

pub fn set_volume(v: f32) {
    hkcu_set(BACKUP, "Volume", Some(&format!("{v:.4}")));
}

pub static AD_MUTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn ad_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("ad-muted"))
}

pub fn ad_left() -> bool {
    ad_file().is_some_and(|f| f.exists())
}

pub fn ad_first() {
    let Some(f) = ad_file() else { return };
    let known = f.with_file_name("ad-known");
    if !known.exists() {
        let _ = std::fs::write(&f, "1");
        let _ = std::fs::write(&known, "1");
    }
}

pub fn mute_spotify(on: bool) {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    static TURN: AtomicU64 = AtomicU64::new(0);
    AD_MUTED.store(on, SeqCst);
    let turn = TURN.fetch_add(1, SeqCst) + 1;
    std::thread::spawn(move || {
        for i in 0..6 {
            if TURN.load(SeqCst) != turn {
                return;
            }
            if !on && !ad_left() {
                return;
            }
            match ad_sessions(on) {
                Ok((0, _)) if i < 5 => std::thread::sleep(std::time::Duration::from_secs(1)),
                Ok((all, n)) => {
                    if !on && all > 0 {
                        if let Some(f) = ad_file() {
                            let _ = std::fs::remove_file(f);
                        }
                    }
                    crate::log(&format!("реклама: звук Spotify {} ({n} сеансов из {all})", if on { "выключен" } else { "возвращён" }));
                    return;
                }
                Err(e) => {
                    crate::log(&format!("реклама: микшер: {e}"));
                    return;
                }
            }
        }
    });
}

fn ad_sessions(on: bool) -> windows::core::Result<(u32, u32)> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    let pids: Vec<u32> = crate::engine::spotify_procs().iter().map(|p| p.pid).collect();
    let (mut all, mut n) = (0, 0);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devs = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for d in 0..devs.GetCount()? {
            let dev = devs.Item(d)?;
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let list = mgr.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let c = list.GetSession(i)?;
                let Ok(c2) = c.cast::<IAudioSessionControl2>() else { continue };
                let pid = c2.GetProcessId().unwrap_or(0);
                if pid == 0 || !pids.contains(&pid) {
                    continue;
                }
                let Ok(v) = c.cast::<ISimpleAudioVolume>() else { continue };
                all += 1;
                if v.GetMute().is_ok_and(|m| m.as_bool() == on) {
                    continue;
                }
                if on {
                    if let Some(f) = ad_file() {
                        let _ = std::fs::write(f, "1");
                    }
                }
                if v.SetMute(on, std::ptr::null()).is_ok() {
                    n += 1;
                }
            }
        }
    }
    Ok((all, n))
}

pub fn spotify_level() -> Option<f32> {
    use std::time::{Duration, Instant};
    use windows::core::Interface;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    static PIDS: std::sync::Mutex<Option<(Instant, Vec<u32>)>> = std::sync::Mutex::new(None);
    let mut known = PIDS.lock().unwrap_or_else(|e| e.into_inner());
    if known.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(60)) {
        *known = Some((Instant::now(), crate::engine::spotify_procs().iter().map(|p| p.pid).collect()));
    }
    let pids = known.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
    let mut top: Option<f32> = None;
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let devs = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
        for d in 0..devs.GetCount().ok()? {
            let Ok(mgr) = devs.Item(d).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
            let Ok(list) = mgr.GetSessionEnumerator() else { continue };
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(c) = list.GetSession(i) else { continue };
                let pid = c.cast::<IAudioSessionControl2>().and_then(|c| c.GetProcessId()).unwrap_or(0);
                if pid == 0 || !pids.contains(&pid) || c.cast::<ISimpleAudioVolume>().and_then(|v| v.GetMute()).is_ok_and(|m| m.as_bool()) {
                    continue;
                }
                if let Ok(v) = c.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()) {
                    top = Some(top.unwrap_or(0.0).max(v));
                }
            }
        }
    }
    if top.is_none() {
        *known = None;
    }
    top
}

pub fn theme_follow() -> bool {
    hkcu_get(BACKUP, "ThemeFollow").as_deref() != Some("0")
}

pub fn set_theme_follow(on: bool) {
    hkcu_set(BACKUP, "ThemeFollow", Some(if on { "1" } else { "0" }));
}

pub fn autostart() -> bool {
    hkcu_get(RUN, OURS).is_some() || hkcu_get(RUN, LEGACY_OURS).is_some()
}

pub fn fix_app_name() {
    let Ok(exe) = std::env::current_exe() else { return };
    let path = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    let name = format!("{}.FriendlyAppName", exe.display());
    if hkcu_get(path, &name).as_deref() != Some("Hyperion") {
        hkcu_set(path, &name, Some("Hyperion"));
    }
}

pub fn migrate_settings() {
    if hkcu_exists(BACKUP) {
        return;
    }
    if let Some((n, bad)) = hyperion_shared::reg::copy_values(LEGACY_SETTINGS_KEY, BACKUP, false) {
        crate::log(&format!("настройки из {LEGACY_SETTINGS_KEY} скопированы в {BACKUP}: {n}, не записались: {bad}"));
    }
}

fn hkcu_exists(path: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, KEY_READ, &mut key).is_err() {
            return false;
        }
        let _ = RegCloseKey(key);
        true
    }
}

pub fn fix_autostart() {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    if exe.is_empty() {
        return;
    }
    let gone = |v: &str| !std::path::Path::new(v.trim_start_matches('"').split('"').next().unwrap_or("")).exists();
    let want = format!("\"{exe}\" --hidden");
    if let Some(v) = hkcu_get(RUN, LEGACY_OURS) {
        if gone(&v) {
            if hkcu_get(RUN, OURS).is_none() && hkcu_set(RUN, OURS, Some(&want)) {
                hyperion_shared::reg::rename_value(STARTUP_APPROVED_KEY, LEGACY_OURS, OURS);
            }
            hkcu_set(RUN, LEGACY_OURS, None);
        }
    }
    if let Some(v) = hkcu_get(RUN, OURS) {
        if !v.contains(&exe) && gone(&v) {
            hkcu_set(RUN, OURS, Some(&want));
        }
    }
}

pub fn set_autostart(on: bool) -> bool {
    hkcu_set(RUN, LEGACY_OURS, None);
    if on {
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        if let Some(sp) = hkcu_get(RUN, "Spotify") {
            if hkcu_set(BACKUP, "SpotifyRun", Some(&sp)) && hkcu_get(BACKUP, "SpotifyRun").as_deref() == Some(sp.as_str()) {
                hkcu_set(RUN, "Spotify", None);
            }
        }
        hkcu_set(RUN, OURS, Some(&format!("\"{exe}\" --hidden")))
    } else {
        if let Some(sp) = hkcu_get(BACKUP, "SpotifyRun") {
            hkcu_set(RUN, "Spotify", Some(&sp));
            hkcu_set(BACKUP, "SpotifyRun", None);
        }
        hkcu_set(RUN, OURS, None)
    }
}

pub fn dark_menus() {
    use windows::core::{s, PCSTR};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    unsafe {
        let Ok(ux) = LoadLibraryA(s!("uxtheme.dll")) else { return };
        if let Some(f) = GetProcAddress(ux, PCSTR(135usize as *const u8)) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(2);
        }
        if let Some(f) = GetProcAddress(ux, PCSTR(136usize as *const u8)) {
            let flush: extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

pub fn copy_text(text: &str) -> bool {
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = (|| -> Option<()> {
            let h = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2).ok()?;
            let p = GlobalLock(h) as *mut u16;
            if p.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
            let _ = GlobalUnlock(h);
            SetClipboardData(CF_UNICODETEXT, HANDLE(h.0)).ok()?;
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

pub fn cache_mb() -> f64 {
    let Some(la) = std::env::var_os("LOCALAPPDATA") else { return 0.0 };
    let base = std::path::PathBuf::from(la).join("Hyperion");
    ["img", "pages", "canvas"]
        .iter()
        .map(|d| std::fs::read_dir(base.join(d)).map(|r| r.filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum::<u64>()).unwrap_or(0))
        .sum::<u64>() as f64
        / 1024.0
        / 1024.0
}

pub fn clear_cache() {
    let Some(la) = std::env::var_os("LOCALAPPDATA") else { return };
    let base = std::path::PathBuf::from(la).join("Hyperion");
    for (dir, ext) in [("img", "img"), ("pages", "json"), ("canvas", "mp4")] {
        if let Ok(r) = std::fs::read_dir(base.join(dir)) {
            for e in r.flatten() {
                if e.path().extension().is_some_and(|x| x == ext || (dir == "img" && x == "part")) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}
