// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::AppWindow;
use slint::ComponentHandle;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;

struct Counting;
pub static HEAP: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = std::alloc::System.alloc(l);
        if !p.is_null() {
            HEAP.fetch_add(l.size() as isize, Ordering::Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = std::alloc::System.alloc_zeroed(l);
        if !p.is_null() {
            HEAP.fetch_add(l.size() as isize, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        std::alloc::System.dealloc(p, l);
        HEAP.fetch_sub(l.size() as isize, Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, n: usize) -> *mut u8 {
        let q = std::alloc::System.realloc(p, l, n);
        if !q.is_null() {
            HEAP.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        }
        q
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

pub const PHASES: [&str; 6] = ["", "спрятано", "главная", "шторка", "во всё окно", "главная, полоски «играет» стоят"];
pub static FREEZE_EQ: AtomicBool = AtomicBool::new(false);
const SECS: u32 = 20;
pub static PHASE: AtomicUsize = AtomicUsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

type Key = (usize, String, Vec<u64>);
static DATA: Mutex<Option<HashMap<Key, (u64, u64)>>> = Mutex::new(None);

pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("HYPERION_DEV_PROF").is_some())
}

#[repr(C, align(16))]
struct Ctx(CONTEXT);

struct Th {
    tid: u32,
    h: HANDLE,
    name: String,
    cyc: u64,
}

fn thread_name(h: HANDLE, tid: u32) -> String {
    unsafe {
        if let Ok(p) = GetThreadDescription(h) {
            let s = p.to_string().unwrap_or_default();
            let _ = windows::Win32::Foundation::LocalFree(windows::Win32::Foundation::HLOCAL(p.0 as *mut _));
            if !s.is_empty() {
                return s;
            }
        }
    }
    format!("поток {tid}")
}

fn refresh(ths: &mut Vec<Th>, me: u32) {
    let pid = std::process::id();
    let mut live = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return };
        let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e).is_ok();
        while ok {
            if e.th32OwnerProcessID == pid && e.th32ThreadID != me {
                live.push(e.th32ThreadID);
            }
            ok = Thread32Next(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    ths.retain(|t| {
        let keep = live.contains(&t.tid);
        if !keep {
            unsafe {
                let _ = CloseHandle(t.h);
            }
        }
        keep
    });
    for tid in live {
        if ths.iter().any(|t| t.tid == tid) {
            continue;
        }
        let acc = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
        if let Ok(h) = unsafe { OpenThread(acc, false, tid) } {
            let mut cyc = 0u64;
            unsafe {
                let _ = QueryThreadCycleTime(h, &mut cyc);
            }
            ths.push(Th { tid, h, name: thread_name(h, tid), cyc });
        }
    }
}

unsafe fn walk(h: HANDLE, out: &mut [u64; 64]) -> usize {
    let mut c = Ctx(std::mem::zeroed());
    c.0.ContextFlags = CONTEXT_CONTROL_AMD64 | CONTEXT_INTEGER_AMD64;
    if GetThreadContext(h, &mut c.0).is_err() {
        return 0;
    }
    let rsp0 = c.0.Rsp;
    let mut n = 0;
    while n < out.len() {
        let pc = c.0.Rip;
        if pc < 0x10000 || pc >= 0x8000_0000_0000 || c.0.Rsp < rsp0 || c.0.Rsp > rsp0 + (64 << 20) {
            break;
        }
        out[n] = pc;
        n += 1;
        let mut base = 0u64;
        let f = RtlLookupFunctionEntry(pc, &mut base, None);
        if f.is_null() {
            if n > 1 {
                break;
            }
            c.0.Rip = *(c.0.Rsp as *const u64);
            c.0.Rsp += 8;
        } else {
            let mut hd = std::ptr::null_mut();
            let mut est = 0u64;
            RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, pc, f, &mut c.0, &mut hd, &mut est, None);
        }
    }
    n
}

pub fn spawn() {
    if !on() {
        return;
    }
    *DATA.lock().unwrap() = Some(HashMap::new());
    std::thread::Builder::new()
        .name("prof".into())
        .spawn(|| {
            let me = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
            let mut ths: Vec<Th> = Vec::new();
            let mut tick = 0u32;
            let mut buf = [0u64; 64];
            while !STOP.load(Ordering::Relaxed) {
                if tick % 500 == 0 {
                    refresh(&mut ths, me);
                }
                tick = tick.wrapping_add(1);
                let phase = PHASE.load(Ordering::Relaxed);
                for t in ths.iter_mut() {
                    let mut cyc = 0u64;
                    if unsafe { QueryThreadCycleTime(t.h, &mut cyc) }.is_err() {
                        continue;
                    }
                    let d = cyc.saturating_sub(t.cyc);
                    t.cyc = cyc;
                    if d == 0 || phase == 0 {
                        continue;
                    }
                    let n = unsafe {
                        if SuspendThread(t.h) == u32::MAX {
                            continue;
                        }
                        let n = walk(t.h, &mut buf);
                        ResumeThread(t.h);
                        n
                    };
                    let key = (phase, t.name.clone(), buf[..n].to_vec());
                    if let Some(m) = DATA.lock().unwrap().as_mut() {
                        let e = m.entry(key).or_insert((0, 0));
                        e.0 += 1;
                        e.1 += d;
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
        .ok();
}

fn dir() -> std::path::PathBuf {
    let d = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Hyperion").join("prof");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn dump() {
    use std::fmt::Write as _;
    STOP.store(true, Ordering::Relaxed);
    let mut s = String::new();
    if let Some(m) = DATA.lock().unwrap().as_ref() {
        for ((ph, th, st), (n, cyc)) in m {
            let addrs: Vec<String> = st.iter().map(|a| format!("{a:x}")).collect();
            let _ = writeln!(s, "{}\t{}\t{}\t{}\t{}", PHASES[*ph], th, n, cyc, addrs.join(";"));
        }
    }
    let _ = std::fs::write(dir().join("stacks.tsv"), s);
    let mut mods = String::new();
    unsafe {
        let p = GetCurrentProcess();
        let mut hm = vec![HMODULE::default(); 1024];
        let mut need = 0u32;
        if EnumProcessModules(p, hm.as_mut_ptr(), (hm.len() * 8) as u32, &mut need).is_ok() {
            for &m in &hm[..(need as usize / 8).min(hm.len())] {
                let mut info = MODULEINFO::default();
                let mut name = [0u16; 520];
                let k = GetModuleFileNameExW(p, m, &mut name);
                if GetModuleInformation(p, m, &mut info, std::mem::size_of::<MODULEINFO>() as u32).is_ok() {
                    let _ = writeln!(mods, "{:x}\t{:x}\t{}", info.lpBaseOfDll as u64, info.SizeOfImage, String::from_utf16_lossy(&name[..k as usize]));
                }
            }
        }
    }
    let _ = std::fs::write(dir().join("modules.tsv"), mods);
}

fn thread_cpu() -> HashMap<String, f64> {
    let mut out = HashMap::new();
    let mut ths = Vec::new();
    refresh(&mut ths, 0);
    for t in &ths {
        use windows::Win32::Foundation::FILETIME;
        let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe {
            if GetThreadTimes(t.h, &mut a, &mut b, &mut k, &mut u).is_ok() {
                let f = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
                *out.entry(t.name.clone()).or_insert(0.0) += f(k) + f(u);
            }
            let _ = CloseHandle(t.h);
        }
    }
    out
}

thread_local! {
    static T: slint::Timer = slint::Timer::default();
}

struct Mark {
    cpu: f64,
    th: HashMap<String, f64>,
    frames: u64,
    at: std::time::Instant,
}

fn mark() -> Mark {
    Mark { cpu: crate::sys::own_cpu_secs(), th: thread_cpu(), frames: crate::sys::FRAMES.load(Ordering::Relaxed), at: std::time::Instant::now() }
}

fn snapshot(u: &AppWindow, name: &str) {
    let Ok(buf) = u.window().take_snapshot() else { return };
    let (w, h) = (buf.width(), buf.height());
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for p in buf.as_slice() {
        px.extend_from_slice(&[p.r, p.g, p.b, 255]);
    }
    if let Ok(f) = std::fs::File::create(dir().join(format!("{name}.png"))) {
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), w, h);
        e.set_color(png::ColorType::Rgba);
        if let Ok(mut wr) = e.write_header() {
            let _ = wr.write_image_data(&px);
        }
    }
}

fn report(ph: usize, m0: &Mark, u: &AppWindow) {
    let m1 = mark();
    let secs = m1.at.duration_since(m0.at).as_secs_f64();
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    let cpu = (m1.cpu - m0.cpu) / secs / cores * 100.0;
    let core = (m1.cpu - m0.cpu) / secs * 100.0;
    let fps = (m1.frames - m0.frames) as f64 / secs;
    let (ws, commit) = crate::pip::dev::memory();
    let mut th: Vec<(String, f64)> = m1.th.iter().map(|(k, v)| (k.clone(), (v - m0.th.get(k).copied().unwrap_or(0.0)) / secs * 100.0)).filter(|(_, v)| *v >= 0.05).collect();
    th.sort_by(|a, b| b.1.total_cmp(&a.1));
    let th: Vec<String> = th.iter().map(|(k, v)| format!("{k} {v:.1}%")).collect();
    let playing = u.global::<crate::Store>().get_p_playing();
    let heap = HEAP.load(Ordering::Relaxed) as f64 / 1048576.0;
    let (imgs, img_mb) = crate::with(|st| (st.imgs.len(), st.imgs_bytes as f64 / 1048576.0));
    crate::log(&format!(
        "профиль: {}: ЦП {cpu:.2}% от {cores} ядер ({core:.1}% одного ядра), {fps:.0} кадров/с, рабочий набор {ws:.1} МБ, выделено {commit:.1} МБ, куча {heap:.1} МБ, кэш картинок {imgs} ({img_mb:.1} МБ), музыка {}; потоки (% ядра): {}",
        PHASES[ph],
        if playing { "играет" } else { "стоит" },
        th.join(", ")
    ));
}

fn sound(main: &AppWindow) {
    use crate::vis::{DISCONT, GAPS, SAMPLES};
    let w = main.as_weak();
    let mut t = 0u32;
    let mut mark = (0u32, 0u32, 0u64);
    let take = |m: &mut (u32, u32, u64)| {
        let now = (GAPS.load(Ordering::Relaxed), DISCONT.load(Ordering::Relaxed), SAMPLES.load(Ordering::Relaxed));
        let d = (now.0 - m.0, now.1 - m.1, now.2 - m.2);
        *m = now;
        d
    };
    T.with(|tm| {
        tm.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
            let Some(u) = w.upgrade() else { return };
            t += 1;
            let playing = u.global::<crate::Store>().get_p_playing();
            match t {
                50 => {
                    crate::vis::set_lite(true);
                    crate::log(&format!("проверка звука: захват включён, музыка {}", if playing { "играет" } else { "стоит" }));
                }
                80 => {
                    take(&mut mark);
                }
                380 => {
                    let (g, d, n) = take(&mut mark);
                    crate::log(&format!("проверка звука: 30 с без сжатия: провалов {g}, разрывов {d}, отсчётов {n}, музыка {}", if playing { "играет" } else { "стоит" }));
                }
                x if x > 380 && x <= 680 && (x - 380) % 50 == 0 => {
                    crate::sys::trim_spotify(crate::log, true);
                }
                700 => {
                    let (g, d, n) = take(&mut mark);
                    crate::log(&format!("проверка звука: 32 с со сжатием каждые 5 с: провалов {g}, разрывов {d}, отсчётов {n}, музыка {}", if playing { "играет" } else { "стоит" }));
                    crate::vis::set_lite(false);
                    crate::log("профиль: записан (проверка звука)");
                    T.with(|tm| tm.stop());
                }
                _ => {}
            }
        });
    });
}

pub fn sound_mode() -> bool {
    std::env::var("HYPERION_DEV_PROF").as_deref() == Ok("sound")
}

pub fn start(main: &AppWindow) {
    if !on() {
        return;
    }
    if sound_mode() {
        sound(main);
        return;
    }
    let w = main.as_weak();
    let mut t = 0u32;
    let mut m0: Option<Mark> = None;
    let step = SECS * 10;
    T.with(|tm| {
        tm.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
            let Some(u) = w.upgrade() else { return };
            t += 1;
            let begin = |ph: usize, m0: &mut Option<Mark>| {
                PHASE.store(ph, Ordering::Relaxed);
                *m0 = Some(mark());
            };
            let end = |m0: &mut Option<Mark>| {
                let ph = PHASE.swap(0, Ordering::Relaxed);
                if let Some(m) = m0.take() {
                    report(ph, &m, &u);
                }
                if ph >= 2 {
                    snapshot(&u, &format!("{ph}"));
                }
            };
            match t {
                50 => {
                    if u.window().is_visible() {
                        crate::showdev::hide(&u);
                    }
                    crate::log("профиль: сценарий начат (окно за левым краем экрана)");
                }
                100 => begin(1, &mut m0),
                x if x == 100 + step => {
                    end(&mut m0);
                    crate::showdev::show(&u);
                    crate::with(|st| {
                        crate::set_vis_mode(&u.global::<crate::VisStore>(), "");
                        crate::vis_enable(st, false);
                    });
                }
                x if x == 140 + step => begin(2, &mut m0),
                x if x == 140 + 2 * step => {
                    end(&mut m0);
                    crate::with(|st| {
                        crate::set_vis_mode(&u.global::<crate::VisStore>(), "mini");
                        crate::vis_enable(st, true);
                    });
                }
                x if x == 170 + 2 * step => begin(3, &mut m0),
                x if x == 170 + 3 * step => {
                    end(&mut m0);
                    crate::with(|st| {
                        crate::set_vis_mode(&u.global::<crate::VisStore>(), "window");
                        crate::vis_enable(st, true);
                    });
                }
                x if x == 200 + 3 * step => begin(4, &mut m0),
                x if x == 200 + 4 * step => {
                    end(&mut m0);
                    crate::with(|st| {
                        crate::set_vis_mode(&u.global::<crate::VisStore>(), "");
                        crate::vis_enable(st, false);
                    });
                    FREEZE_EQ.store(true, Ordering::Relaxed);
                }
                x if x == 230 + 4 * step => begin(5, &mut m0),
                x if x == 230 + 5 * step => {
                    end(&mut m0);
                    FREEZE_EQ.store(false, Ordering::Relaxed);
                    crate::showdev::hide(&u);
                    dump();
                    crate::log("профиль: записан в %LOCALAPPDATA%\\Hyperion\\prof");
                    T.with(|tm| tm.stop());
                }
                _ => {}
            }
        });
    });
}
