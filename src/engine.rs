// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::cdp::{http_json, Cdp};
use crate::cli;
use crate::tr;
use serde_json::json;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const PORT: u16 = 19229;
const XPUI: &str = "https://xpui.app.spotify.com/index.html";
const LOGIN: &str = "https://login.app.spotify.com/";
const BRIDGE_JS: &str = include_str!("bridge.js");
const OFFICIAL_JS: &str = include_str!("official.js");

pub static OFFICIAL: AtomicBool = AtomicBool::new(false);

pub static ASK_LOGIN: AtomicBool = AtomicBool::new(false);
pub static RELOGIN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub max: bool,
}

pub enum ModeEv {
    Official,
    Hyperion(Option<Place>),
}

pub type ModeFn = Box<dyn Fn(ModeEv) + Send>;

pub static QUIT: AtomicBool = AtomicBool::new(false);

pub enum EngReq {
    Eval(String, mpsc::Sender<Result<serde_json::Value, String>>, Instant),
    ShowOfficial(Option<Place>),
    ToHyperion,
    Quit(mpsc::Sender<()>),
}

pub type StatusFn = Box<dyn Fn(String, bool) + Send>;

pub fn spawn(status: StatusFn, mode: ModeFn) -> mpsc::Sender<EngReq> {
    let (tx, rx) = mpsc::channel::<EngReq>();
    std::thread::spawn(move || {
        let mut e = Engine { cdp: None, official: false, misses: 0, status, mode, quick: 0, ours: false, light: false, ready: false, restarts: Vec::new(), fails: 0, next_try: Instant::now(), gave_up: None, reloads: Vec::new(), last_login_check: Instant::now(), signin: SignIn::No, tray: None, tray_search: Instant::now() - Duration::from_secs(60) };
        e.start();
        loop {
            let step = if e.official {
                Duration::from_millis(250)
            } else if e.signin == SignIn::No {
                Duration::from_secs(3)
            } else {
                Duration::from_millis(500)
            };
            match rx.recv_timeout(step) {
                Ok(EngReq::Eval(js, reply, deadline)) => {
                    if Instant::now() > deadline {
                        let _ = reply.send(Err("просрочено".into()));
                    } else {
                        let _ = reply.send(e.eval(&js));
                    }
                }
                Ok(EngReq::ShowOfficial(place)) => e.show_official(place),
                Ok(EngReq::ToHyperion) => e.to_hyperion(),
                Ok(EngReq::Quit(done)) => {
                    if let Some(c) = e.cdp() {
                        video_restore(c);
                    }
                    kill_spotify();
                    let _ = done.send(());
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) if e.official => {
                    e.quick += 1;
                    e.official_tick();
                    if e.official && e.quick % 12 == 0 {
                        e.tick();
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) if e.signin != SignIn::No => e.sign_tick(),
                Err(mpsc::RecvTimeoutError::Timeout) => e.tick(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if QUIT.load(Ordering::Relaxed) {
                break;
            }
        }
    });
    tx
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum SignIn {
    No,
    Wait,
    Shown(Instant),
    Closed,
}

struct Engine {
    cdp: Option<Cdp>,
    official: bool,
    misses: u32,
    status: StatusFn,
    mode: ModeFn,
    quick: u32,
    ours: bool,
    light: bool,
    ready: bool,
    restarts: Vec<Instant>,
    fails: u32,
    next_try: Instant,
    gave_up: Option<Instant>,
    reloads: Vec<Instant>,
    last_login_check: Instant,
    signin: SignIn,
    tray: Option<(isize, u32)>,
    tray_search: Instant,
}

fn port_closed() -> bool {
    (0..3).all(|i| {
        if i > 0 {
            wait(Duration::from_secs(1));
        }
        matches!(std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], PORT).into(), Duration::from_secs(3)), Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused)
    })
}

fn wait(d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if QUIT.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

impl Engine {
    fn say(&mut self, text: &str, ready: bool) {
        self.ready = ready;
        ASK_LOGIN.store(matches!(self.signin, SignIn::Closed | SignIn::Wait), Ordering::Relaxed);
        crate::log(text);
        (self.status)(text.to_string(), ready);
    }

    fn start(&mut self) {
        let ours = spotify_main().map(|(_, parent)| parent == std::process::id());
        let port = http_json(PORT, "/json/version").is_some();
        let adopt = port && (std::env::var_os("HYPERION_DEV_ADOPT").is_some() || std::env::args().any(|a| a == "--adopt"));
        match ours {
            _ if adopt => {}
            Some(true) if port => {}
            Some(_) => {
                self.say(&tr!("Перезапускаю Spotify в лёгком режиме…"), false);
                kill_spotify();
                if !self.launch() {
                    return;
                }
            }
            None => {
                self.say(&tr!("Запускаю Spotify в лёгком режиме…"), false);
                if !self.launch() {
                    return;
                }
            }
        }
        self.settle();
    }

    fn launch(&mut self) -> bool {
        self.restarts.retain(|t| t.elapsed() < Duration::from_secs(600));
        if self.restarts.len() >= 3 {
            self.gave_up = Some(Instant::now());
            self.say(&tr!("Spotify три раза закрылся за 10 минут. Выйдите из Hyperion через значок в трее и запустите его снова."), false);
            return false;
        }
        if QUIT.load(Ordering::Relaxed) {
            return false;
        }
        self.restarts.push(Instant::now());
        self.cdp = None;
        self.light = false;
        self.fails = 0;
        self.misses = 0;
        self.next_try = Instant::now();
        self.reloads.clear();
        let exe = cli::spotify_dir().join("Spotify.exe");
        let mut args = vec![
            format!("--remote-debugging-port={PORT}"),
            "--disable-gpu".into(),
            "--disable-gpu-compositing".into(),
            "--enable-features=NetworkServiceInProcess2,NetworkServiceInProcess".into(),
            "--minimized".into(),
        ];
        if let Ok(extra) = std::env::var("HYPERION_SPOTIFY_ARGS") {
            args.extend(extra.split_whitespace().map(String::from));
        }
        let r = if tm_any() { launch_raw(&exe, &args) } else { Command::new(&exe).args(&args).spawn().map(|_| ()).map_err(|e| e.to_string()) };
        crate::volume::launched();
        if let Err(err) = r {
            self.say(&tr!("Не удалось запустить Spotify ({}): {}", exe.display(), err), false);
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut seen = Instant::now();
        while Instant::now() < deadline {
            if spotify_main().is_some() {
                seen = Instant::now();
            } else if seen.elapsed() > Duration::from_secs(20) {
                crate::log("Spotify закрылся сразу после запуска");
                return false;
            }
            hide_windows();
            if let Some(list) = http_json(PORT, "/json/list") {
                if list.as_array().is_some_and(|a| a.iter().any(|t| t["type"] == "page")) {
                    break;
                }
            }
            if !wait(Duration::from_millis(150)) {
                return false;
            }
        }
        self.set_official(false);
        self.tray = None;
        self.tray_search = Instant::now() - Duration::from_secs(60);
        true
    }

    fn volume(&mut self) {
        let Some(js) = crate::volume::restore() else { return };
        let Some(c) = self.cdp() else { return };
        match c.eval(&js, Duration::from_secs(5)) {
            Ok(_) => {
                crate::volume::restored();
                crate::log(&format!("громкость возвращена: {:?}", crate::sys::volume()));
            }
            Err(e) => crate::log(&format!("громкость не вернулась: {e}")),
        }
    }

    fn settle(&mut self) {
        if let Some((pid, _)) = spotify_main() {
            crate::vis::PID.store(pid, Ordering::Relaxed);
            crate::sys::SPOTIFY_PID.store(pid, Ordering::Relaxed);
        }
        self.lighten();
        if self.signin != SignIn::No {
            return;
        }
        hide_windows();
        tm_report();
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut gone = 0;
        let mut logged = cli::logged_in();
        while Instant::now() < deadline && !(logged && self.light) {
            gone = if spotify_main().is_none() { gone + 1 } else { 0 };
            if gone >= 4 {
                return;
            }
            hide_windows();
            if !wait(Duration::from_millis(700)) {
                return;
            }
            if !logged {
                logged = cli::logged_in();
            }
            if logged && !self.light {
                self.lighten();
                if self.signin != SignIn::No {
                    return;
                }
            }
        }
        if logged {
            self.say(&tr!("Готово"), true);
        } else {
            self.say(&tr!("Вы не вошли в Spotify."), false);
        }
    }

    fn cdp(&mut self) -> Option<&mut Cdp> {
        if self.cdp.is_none() {
            match Cdp::attach(PORT) {
                Ok(c) => self.cdp = Some(c),
                Err(e) => {
                    crate::log(&format!("cdp attach: {e}"));
                    return None;
                }
            }
        }
        self.cdp.as_mut()
    }

    fn lighten(&mut self) {
        if Instant::now() < self.next_try {
            return;
        }
        if self.at_login() {
            self.sign_in();
            return;
        }
        self.reloads.retain(|t| t.elapsed() < Duration::from_secs(120));
        if self.reloads.len() >= 4 {
            self.reloads.clear();
            self.failed("страница перезагружается сама слишком часто");
            return;
        }
        let ours = self.ours;
        let Some(c) = self.cdp() else {
            self.failed("нет связи со страницей");
            return;
        };
        let t = Duration::from_secs(10);
        let first = if ours { Duration::from_secs(3) } else { t };
        let ok = (|| -> Result<(), String> {
            c.call("Page.enable", json!({}), first)?;
            c.call("Emulation.setScriptExecutionDisabled", json!({ "value": true }), t)?;
            c.events.clear();
            c.call("Page.navigate", json!({ "url": XPUI }), t)?;
            c.wait_event("Page.loadEventFired", Duration::from_secs(8));
            c.call("Emulation.setScriptExecutionDisabled", json!({ "value": false }), t)?;
            let b = c.eval(BRIDGE_JS, t)?;
            if b != "ok" {
                return Err(format!("помощник не встал: {b}"));
            }
            c.eval("window.__hyperion = 1", t)?;
            c.call("HeapProfiler.collectGarbage", json!({}), t)?;
            c.call("Memory.simulatePressureNotification", json!({ "level": "critical" }), t)?;
            Ok(())
        })();
        match ok {
            Ok(()) => {
                self.fails = 0;
                self.light = true;
                if !std::mem::take(&mut self.ours) {
                    self.reloads.push(Instant::now());
                }
                crate::log("страница облегчена");
                self.volume();
                if let Some(c) = self.cdp() {
                    video_off(c);
                    crate::addon_host::page_ready();
                }
            }
            Err(e) => {
                self.cdp = None;
                self.light = false;
                if e.contains("нет ответа") {
                    if let Ok(mut c) = Cdp::attach(PORT) {
                        let _ = c.call("Page.navigate", json!({ "url": XPUI }), Duration::from_secs(5));
                    }
                }
                self.failed(&e);
            }
        }
    }

    fn at_login(&mut self) -> bool {
        let end = Instant::now() + Duration::from_secs(6);
        while page_url().starts_with(LOGIN) {
            if Instant::now() > end && !cli::logged_in() {
                return true;
            }
            hide_windows();
            if !wait(Duration::from_millis(500)) {
                return false;
            }
        }
        false
    }

    fn sign_in(&mut self) {
        self.cdp = None;
        self.set_official(false);
        let place = crate::frame::placement();
        if place.is_none() {
            self.signin = SignIn::Wait;
            self.say(&tr!("Вы не вошли в Spotify."), false);
            return;
        }
        self.signin = SignIn::Shown(Instant::now());
        self.say(&tr!("Войдите в Spotify в открывшемся окне."), false);
        show_windows(place);
    }

    fn sign_tick(&mut self) {
        if spotify_main().is_none() {
            self.login_closed();
            return;
        }
        if page_url().starts_with(LOGIN) {
            match self.signin {
                SignIn::Wait if crate::frame::placement().is_some() => self.sign_in(),
                SignIn::Shown(at) if at.elapsed() > Duration::from_secs(3) && !main_window_visible() => self.login_closed(),
                _ => {}
            }
            return;
        }
        hide_windows();
        if !cli::logged_in() {
            return;
        }
        crate::log("вход в Spotify выполнен");
        RELOGIN.store(true, Ordering::Relaxed);
        self.signin = SignIn::No;
        self.next_try = Instant::now();
        self.settle();
        if self.signin == SignIn::No {
            (self.mode)(ModeEv::Hyperion(None));
        }
    }

    fn login_closed(&mut self) {
        if self.signin != SignIn::Closed {
            self.signin = SignIn::Closed;
            hide_windows();
            self.say(&tr!("Вы не вошли в Spotify."), false);
        }
    }

    fn failed(&mut self, why: &str) {
        self.fails += 1;
        let pause = if self.fails < 2 { 2 } else { (10u64 << (self.fails - 2).min(5)).min(300) };
        self.next_try = Instant::now() + Duration::from_secs(pause);
        crate::log(&format!("облегчение не удалось ({why}), повтор через {pause} с"));
    }

    fn tick(&mut self) {
        let main = spotify_main();
        if let Some(at) = self.gave_up {
            if main.is_none() || at.elapsed() > Duration::from_secs(180) {
                return;
            }
            crate::log("Spotify открылся сам, продолжаю");
            self.gave_up = None;
            self.restarts.clear();
        }
        crate::vis::PID.store(main.map(|m| m.0).unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
        crate::sys::SPOTIFY_PID.store(main.map(|m| m.0).unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
        if main.is_none() {
            self.say(&tr!("Spotify закрылся, запускаю снова…"), false);
            if self.launch() {
                self.settle();
            }
            return;
        }
        hide_spotify_tray(&mut self.tray, &mut self.tray_search);
        if self.official {
            return;
        }
        if crate::volume::waiting() {
            self.volume();
        }
        let marker = self.cdp().map(|c| c.eval("typeof window.__hyperion", Duration::from_secs(5)));
        match marker {
            Some(Ok(v)) if v == "number" => self.misses = 0,
            Some(Ok(_)) => {
                self.light = false;
                if Instant::now() >= self.next_try {
                    crate::log("страница интерфейса перезагрузилась, облегчаю снова");
                }
                self.lighten();
            }
            _ => {
                self.cdp = None;
                self.misses += 1;
                if self.misses >= 2 {
                    self.misses = 0;
                    let foreign = main.is_some_and(|(_, parent)| parent != std::process::id());
                    if foreign && port_closed() {
                        self.say(&tr!("Перезапускаю Spotify в лёгком режиме…"), false);
                        kill_spotify();
                        if self.launch() {
                            self.settle();
                        }
                        return;
                    }
                    self.lighten();
                }
            }
        }
        hide_windows();
        if !self.ready && self.last_login_check.elapsed() > Duration::from_secs(30) {
            self.last_login_check = Instant::now();
            if cli::logged_in() {
                self.say(&tr!("Готово"), true);
            }
        }
    }

    fn set_official(&mut self, on: bool) {
        self.official = on;
        OFFICIAL.store(on, Ordering::Relaxed);
    }

    fn show_official(&mut self, place: Option<Place>) {
        if self.signin != SignIn::No {
            if spotify_main().is_none() {
                self.signin = SignIn::No;
                self.restarts.clear();
                self.say(&tr!("Запускаю Spotify в лёгком режиме…"), false);
                if self.launch() {
                    self.settle();
                }
            } else {
                self.sign_in();
            }
            return;
        }
        if self.official {
            show_windows(None);
            return;
        }
        let Some(c) = self.cdp() else { return };
        video_restore(c);
        let t = Duration::from_secs(10);
        let r = (|| -> Result<(), String> {
            c.call("Page.enable", json!({}), t)?;
            c.call("Emulation.setScriptExecutionDisabled", json!({ "value": false }), t)?;
            c.events.clear();
            c.call("Page.navigate", json!({ "url": XPUI }), t)?;
            c.wait_event("Page.loadEventFired", Duration::from_secs(8));
            let end = Instant::now() + Duration::from_secs(6);
            while Instant::now() < end {
                if c.eval("String(!!document.getElementById('global-nav-bar'))", t).map(|v| v == "true").unwrap_or(false) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            std::thread::sleep(Duration::from_millis(250));
            let _ = c.eval(OFFICIAL_JS, t);
            if c.eval(BRIDGE_JS, t).is_ok() {
                crate::addon_host::page_ready();
            }
            Ok(())
        })();
        if let Err(e) = r {
            crate::log(&format!("official: {e}"));
            self.cdp = None;
            return;
        }
        self.set_official(true);
        self.misses = 0;
        self.quick = 0;
        show_windows(place);
        crate::log(&format!("обычное окно Spotify: место Hyperion {place:?}, место Spotify {:?}", main_placement()));
        (self.mode)(ModeEv::Official);
    }

    fn official_tick(&mut self) {
        let t = Duration::from_secs(3);
        let r = self.cdp().map(|c| c.eval("window.__hyperionGo===1?(window.__hyperionGo=0,'go'):(window.__hyperionBtn?window.__hyperionBtn():'none')", t));
        match r {
            Some(Ok(v)) if v == "go" => {
                self.to_hyperion();
                return;
            }
            Some(Ok(v)) if v == "none" => {
                if let Some(c) = self.cdp() {
                    let _ = c.eval(OFFICIAL_JS, t);
                    if c.eval(BRIDGE_JS, Duration::from_secs(10)).is_ok() {
                        crate::addon_host::page_ready();
                    }
                }
            }
            Some(Ok(_)) => {}
            _ => self.cdp = None,
        }
        if self.quick % 4 == 0 {
            hide_spotify_tray(&mut self.tray, &mut self.tray_search);
        }
        if !main_window_visible() {
            self.misses += 1;
            if self.misses >= 2 {
                crate::log("обычное окно закрыто: лёгкий режим, Hyperion в трее");
                self.leave_official();
            }
        } else {
            self.misses = 0;
        }
    }

    fn to_hyperion(&mut self) {
        if !self.official {
            (self.mode)(ModeEv::Hyperion(None));
            return;
        }
        let place = main_placement();
        crate::log(&format!("в Hyperion: место Spotify {place:?}"));
        (self.mode)(ModeEv::Hyperion(place));
        std::thread::sleep(Duration::from_millis(120));
        self.leave_official();
    }

    fn leave_official(&mut self) {
        hide_windows();
        self.set_official(false);
        self.misses = 0;
        if page_url().starts_with(LOGIN) {
            self.signin = SignIn::Closed;
            self.cdp = None;
            self.say(&tr!("Вы не вошли в Spotify."), false);
            return;
        }
        fresh_renderer();
        self.cdp = None;
        wait(Duration::from_millis(500));
        if let Ok(mut c) = Cdp::attach(PORT) {
            let r = c.call("Page.navigate", json!({ "url": XPUI }), Duration::from_secs(5));
            crate::log(&format!("страница открыта заново после обычного окна: {}", if r.is_ok() { "да" } else { "нет ответа" }));
        }
        wait(Duration::from_millis(1500));
        self.next_try = Instant::now();
        self.ours = true;
        self.lighten();
        self.ours = false;
        hide_windows();
    }

    fn eval(&mut self, js: &str) -> Result<serde_json::Value, String> {
        if self.signin != SignIn::No {
            return Err("вход в Spotify не выполнен".into());
        }
        if self.official {
            if let Some(c) = self.cdp() {
                let _ = c.eval(BRIDGE_JS, Duration::from_secs(10));
            }
        }
        let has = self.cdp().map(|c| c.eval("typeof window.__h", Duration::from_secs(5)));
        match has {
            Some(Ok(v)) if v == "object" => {}
            _ => {
                self.cdp = None;
                if !self.official {
                    self.lighten();
                }
            }
        }
        let c = self.cdp().ok_or("нет связи со страницей Spotify")?;
        let r = c.eval(js, Duration::from_secs(20));
        if let Err(e) = &r {
            crate::log(&format!("eval: {e}"));
            self.cdp = None;
        }
        r
    }
}

pub struct Proc {
    pub pid: u32,
    parent: u32,
}

pub fn spotify_procs() -> Vec<Proc> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = Vec::new();
    let me = std::process::id();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                let pid = e.th32ProcessID;
                if name.eq_ignore_ascii_case("Spotify.exe") && pid != me {
                    out.push(Proc { pid, parent: e.th32ParentProcessID });
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn spotify_main() -> Option<(u32, u32)> {
    let all = spotify_procs();
    all.iter().find(|p| !all.iter().any(|q| q.pid == p.parent)).map(|p| (p.pid, p.parent))
}

pub fn kill_spotify() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    for p in spotify_procs() {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p.pid) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !spotify_procs().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
}

struct Win {
    hwnd: windows::Win32::Foundation::HWND,
    visible: bool,
}

fn spotify_windows() -> Vec<Win> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    struct Ctx {
        pids: Vec<u32>,
        out: Vec<Win>,
    }
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let ctx = &mut *(l.0 as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if ctx.pids.contains(&pid) && GetWindowTextLengthW(h) > 0 {
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls) as usize;
            let cls = String::from_utf16_lossy(&cls[..n]);
            if cls.starts_with("Chrome_WidgetWin") {
                ctx.out.push(Win { hwnd: h, visible: IsWindowVisible(h).as_bool() });
            }
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pids: spotify_procs().iter().map(|p| p.pid).collect(), out: Vec::new() };
    if ctx.pids.is_empty() {
        return ctx.out;
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out
}

fn hide_windows() {
    if tm('1') {
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        for w in spotify_top_windows() {
            if w.visible {
                crate::log(&format!("TM1: прячу видимое окно Spotify pid {} класс «{}» заголовок «{}»", w.pid, w.class, w.title));
                unsafe {
                    let _ = ShowWindow(w.hwnd, SW_HIDE);
                }
            }
        }
    }
    use windows::Win32::UI::WindowsAndMessaging::{SetParent, ShowWindow, HWND_MESSAGE, SW_HIDE};
    for w in spotify_windows() {
        unsafe {
            if w.visible {
                let _ = ShowWindow(w.hwnd, SW_HIDE);
            }
            let _ = SetParent(w.hwnd, HWND_MESSAGE);
        }
    }
    for h in message_windows() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

fn message_windows() -> Vec<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowTextLengthW, GetWindowThreadProcessId, HWND_MESSAGE};
    let pids: Vec<u32> = spotify_procs().iter().map(|p| p.pid).collect();
    let mut out = Vec::new();
    let mut prev = HWND::default();
    unsafe {
        while let Ok(h) = FindWindowExW(HWND_MESSAGE, prev, windows::core::PCWSTR::null(), windows::core::PCWSTR::null()) {
            if h.is_invalid() {
                break;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pids.contains(&pid) && GetWindowTextLengthW(h) > 0 {
                out.push(h);
            }
            prev = h;
            if out.len() > 64 {
                break;
            }
        }
    }
    out
}

fn show_windows(place: Option<Place>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, SetParent};
    for h in message_windows() {
        unsafe {
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls) as usize;
            if String::from_utf16_lossy(&cls[..n]).starts_with("Chrome_WidgetWin") {
                let _ = SetParent(h, HWND::default());
            }
        }
    }
    for w in spotify_windows() {
        crate::frame::show_at(w.hwnd, place);
    }
}

fn all_spotify_hwnds() -> Vec<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE};
    let mut out: Vec<HWND> = spotify_top_windows().iter().map(|w| w.hwnd).collect();
    let pids: Vec<u32> = spotify_procs().iter().map(|p| p.pid).collect();
    let mut prev = HWND::default();
    unsafe {
        for _ in 0..4096 {
            let Ok(h) = FindWindowExW(HWND_MESSAGE, prev, windows::core::PCWSTR::null(), windows::core::PCWSTR::null()) else { break };
            if h.is_invalid() {
                break;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pids.contains(&pid) {
                out.push(h);
            }
            prev = h;
        }
    }
    out
}

fn tray_exists(h: windows::Win32::Foundation::HWND, id: u32) -> bool {
    use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};
    let ni = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: h, uID: id, ..Default::default() };
    unsafe { Shell_NotifyIconGetRect(&ni).is_ok() }
}

fn find_spotify_tray() -> Option<(isize, u32)> {
    for h in all_spotify_hwnds() {
        for id in 0..=32u32 {
            if tray_exists(h, id) {
                return Some((h.0 as isize, id));
            }
        }
    }
    None
}

fn hide_spotify_tray(known: &mut Option<(isize, u32)>, last_search: &mut Instant) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    if let Some((h, _)) = *known {
        if !unsafe { IsWindow(HWND(h as *mut _)) }.as_bool() {
            *known = None;
        }
    }
    let target = match *known {
        Some((h, id)) if tray_exists(HWND(h as *mut _), id) => Some((h, id)),
        Some(_) => None,
        None if last_search.elapsed() > Duration::from_secs(30) => {
            *last_search = Instant::now();
            find_spotify_tray()
        }
        None => None,
    };
    if let Some((h, id)) = target {
        let d = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: HWND(h as *mut _), uID: id, ..Default::default() };
        let ok = unsafe { Shell_NotifyIconW(NIM_DELETE, &d).as_bool() };
        crate::log(&format!("трей Spotify: значок {id} окна {h:#x} убран: {ok}"));
        *known = Some((h, id));
    }
}

fn video_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("video-was.json"))
}

fn video_off(c: &mut Cdp) {
    let t = Duration::from_secs(5);
    let Ok(now) = c.eval("__h.videoGet()", t) else { return };
    let Some(now) = now.as_str().map(str::to_string) else { return };
    if let Some(f) = video_file() {
        let kept = std::fs::read(&f).ok().is_some_and(|b| serde_json::from_slice::<serde_json::Value>(&b).is_ok_and(|v| v.is_object()));
        if !kept {
            let was = if f.exists() { now.replace("\"1\"", "\"0\"") } else { now.clone() };
            let part = f.with_extension("part");
            if std::fs::write(&part, was).is_ok() {
                let _ = std::fs::rename(&part, &f);
            }
        }
    }
    if now.contains("\"0\"") {
        let r = c.eval("__h.videoSet('{\"music-video-disabled\":\"1\",\"other-video-disabled\":\"1\"}')", t);
        crate::log(&format!("видео в лёгком режиме выключено (было {now}): {:?}", r.map(|v| v.to_string())));
    }
}

fn video_restore(c: &mut Cdp) {
    let Some(f) = video_file() else { return };
    let Ok(was) = std::fs::read_to_string(&f) else { return };
    let js = format!("__h.videoSet({})", serde_json::to_string(&was).unwrap_or_default());
    match c.eval(&js, Duration::from_secs(5)) {
        Ok(v) => {
            crate::log(&format!("видео возвращено как было: {v}"));
            let _ = std::fs::remove_file(&f);
        }
        Err(e) => crate::log(&format!("видео не вернулось: {e}")),
    }
}

fn fresh_renderer() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    let Ok(mut c) = Cdp::attach_browser(PORT) else { return };
    let Ok(r) = c.call("SystemInfo.getProcessInfo", json!({}), Duration::from_secs(5)) else { return };
    let ours: Vec<u32> = spotify_procs().iter().map(|p| p.pid).collect();
    for p in r["processInfo"].as_array().cloned().unwrap_or_default() {
        let pid = p["id"].as_u64().unwrap_or(0) as u32;
        if p["type"] == "renderer" && ours.contains(&pid) {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    let _ = TerminateProcess(h, 0);
                    let _ = CloseHandle(h);
                }
            }
            crate::log(&format!("процесс отрисовки Spotify {pid} закрыт, страница откроется в новом"));
        }
    }
}

pub fn dev_close_official() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    for w in spotify_windows().iter().filter(|w| w.visible) {
        unsafe {
            let _ = PostMessageW(w.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn page_url() -> String {
    http_json(PORT, "/json/list").and_then(|l| l.as_array()?.iter().find(|t| t["type"] == "page")?["url"].as_str().map(String::from)).unwrap_or_default()
}

fn main_window_visible() -> bool {
    spotify_windows().iter().any(|w| w.visible)
}

fn main_placement() -> Option<Place> {
    spotify_windows().iter().find(|w| w.visible).and_then(|w| crate::frame::placement_of(w.hwnd))
}

fn tm_var() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| std::env::var("HYPERION_TM").unwrap_or_default())
}

fn tm(n: char) -> bool {
    tm_var().contains(n)
}

fn tm_any() -> bool {
    tm('1') || tm('2') || tm('3')
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn launch_raw(exe: &std::path::Path, args: &[String]) -> Result<(), String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, BOOL};
    use windows::Win32::System::Threading::*;
    if tm('2') {
        join_job();
    }
    let app = wide(&exe.to_string_lossy());
    let mut cmd = wide(&format!("\"{}\" {}", exe.display(), args.join(" ")));
    let mut si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    if tm('1') {
        si.dwFlags |= STARTF_USESHOWWINDOW;
        si.wShowWindow = windows::Win32::UI::WindowsAndMessaging::SW_HIDE.0 as u16;
    }
    let mut title: Vec<u16> = Vec::new();
    if tm('3') {
        match app_id(std::process::id()) {
            Some((id, explicit)) => {
                crate::log(&format!("TM3: Spotify запускается с AppID Hyperion «{id}» (у Hyperion он явный: {explicit})"));
                title = wide(&id);
                si.dwFlags |= STARTF_TITLEISAPPID;
                si.lpTitle = PWSTR(title.as_mut_ptr());
            }
            None => crate::log("TM3: AppID Hyperion не узнать, Spotify запускается без него"),
        }
    }
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(PCWSTR(app.as_ptr()), PWSTR(cmd.as_mut_ptr()), None, None, BOOL(0), PROCESS_CREATION_FLAGS(0), None, PCWSTR::null(), &si, &mut pi).map_err(|e| e.to_string())?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    drop(title);
    Ok(())
}

fn join_job() {
    use windows::core::PCWSTR;
    use windows::Win32::System::JobObjects::*;
    use windows::Win32::System::Threading::GetCurrentProcess;
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    unsafe {
        let job = match CreateJobObjectW(None, PCWSTR::null()) {
            Ok(j) => j,
            Err(e) => {
                crate::log(&format!("TM2: задание не создано: {e}"));
                return;
            }
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let set = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const core::ffi::c_void, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
        let r = AssignProcessToJobObject(job, GetCurrentProcess());
        crate::log(&format!("TM2: задание: ограничения {:?}, Hyperion в задании {:?}", set.is_ok(), r.map_err(|e| e.to_string())));
    }
}

fn app_id(pid: u32) -> Option<(String, bool)> {
    std::thread::spawn(move || unsafe {
        use core::ffi::c_void;
        use windows::core::{IUnknown, Interface, GUID, HRESULT, PWSTR};
        use windows::Win32::Foundation::BOOL;
        use windows::Win32::System::Com::*;
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = (|| -> Option<(String, bool)> {
            const CLSID_APP_RESOLVER: GUID = GUID::from_u128(0x660b90c8_73a9_4b58_8cae_355b7f55341b);
            const IID_APP_RESOLVER8: GUID = GUID::from_u128(0xde25675a_72de_44b4_9373_05170450c140);
            let unk: IUnknown = CoCreateInstance(&CLSID_APP_RESOLVER, None, CLSCTX_INPROC_SERVER).ok()?;
            let mut p: *mut c_void = std::ptr::null_mut();
            if unk.query(&IID_APP_RESOLVER8, &mut p).is_err() || p.is_null() {
                return None;
            }
            type GetForProcess = unsafe extern "system" fn(*mut c_void, u32, *mut PWSTR, *mut BOOL, *mut BOOL, *mut BOOL) -> HRESULT;
            type Release = unsafe extern "system" fn(*mut c_void) -> u32;
            let vt = *(p as *const *const usize);
            let get: GetForProcess = std::mem::transmute(*vt.add(6));
            let release: Release = std::mem::transmute(*vt.add(2));
            let mut s = PWSTR::null();
            let (mut pinning, mut explicit, mut embedded) = (BOOL(0), BOOL(0), BOOL(0));
            let hr = get(p, pid, &mut s, &mut pinning, &mut explicit, &mut embedded);
            release(p);
            if hr.is_err() || s.is_null() {
                return None;
            }
            let id = s.to_string().ok();
            CoTaskMemFree(Some(s.0 as *const c_void));
            Some((id?, explicit.as_bool()))
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        r
    })
    .join()
    .ok()
    .flatten()
}

struct TopWin {
    hwnd: windows::Win32::Foundation::HWND,
    pid: u32,
    class: String,
    title: String,
    visible: bool,
    rect: (i32, i32, i32, i32),
    exstyle: isize,
}

fn spotify_top_windows() -> Vec<TopWin> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    struct Ctx {
        pids: Vec<u32>,
        out: Vec<TopWin>,
    }
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let ctx = &mut *(l.0 as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if ctx.pids.contains(&pid) {
            let mut cls = [0u16; 128];
            let n = GetClassNameW(h, &mut cls) as usize;
            let mut t = [0u16; 128];
            let tn = GetWindowTextW(h, &mut t) as usize;
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            ctx.out.push(TopWin {
                hwnd: h,
                pid,
                class: String::from_utf16_lossy(&cls[..n]),
                title: String::from_utf16_lossy(&t[..tn]),
                visible: IsWindowVisible(h).as_bool(),
                rect: (r.left, r.top, r.right - r.left, r.bottom - r.top),
                exstyle: GetWindowLongPtrW(h, GWL_EXSTYLE),
            });
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pids: spotify_procs().iter().map(|p| p.pid).collect(), out: Vec::new() };
    if ctx.pids.is_empty() {
        return ctx.out;
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out
}

fn tm_report() {
    use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
    use windows::Win32::System::JobObjects::IsProcessInJob;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let in_job = |pid: u32| -> String {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return "?".into() };
            let mut b = BOOL(0);
            let r = IsProcessInJob(h, HANDLE::default(), &mut b);
            let _ = CloseHandle(h);
            if r.is_ok() { (if b.as_bool() { "да" } else { "нет" }).into() } else { "?".into() }
        }
    };
    let id = |pid: u32| app_id(pid).map(|(s, e)| format!("«{s}»{}", if e { " явный" } else { "" })).unwrap_or_else(|| "?".into());
    let me = std::process::id();
    let mut lines = vec![format!("TM: HYPERION_TM=«{}»; Hyperion pid {me}, AppID {}, в задании {}", tm_var(), id(me), in_job(me))];
    for p in spotify_procs() {
        lines.push(format!("TM: Spotify pid {} родитель {}, AppID {}, в задании {}", p.pid, p.parent, id(p.pid), in_job(p.pid)));
    }
    let wins = spotify_top_windows();
    let visible: Vec<&TopWin> = wins.iter().filter(|w| w.visible).collect();
    lines.push(format!("TM: окон верхнего уровня у Spotify {}, видимых {}", wins.len(), visible.len()));
    for w in visible {
        lines.push(format!("TM: видимое окно pid {} класс «{}» заголовок «{}» {:?} exstyle {:#x}", w.pid, w.class, w.title, w.rect, w.exstyle));
    }
    for l in lines {
        crate::log(&l);
    }
}
