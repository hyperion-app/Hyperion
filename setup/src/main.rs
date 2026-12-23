// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ops;
mod win;

slint::include_modules!();

use hyperion_shared as hs;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

#[derive(Default)]
struct Args {
    uninstall: bool,
    silent: bool,
    apply: bool,
    pid: u32,
    exe: Option<PathBuf>,
    hidden: bool,
    adopt: bool,
    place: Option<String>,
    shot: Option<PathBuf>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.to_ascii_lowercase().as_str() {
            "--uninstall" | "/uninstall" => a.uninstall = true,
            "--silent" | "/s" => a.silent = true,
            "--apply" => a.apply = true,
            "--pid" => a.pid = it.next().and_then(|v| v.parse().ok()).ok_or("--pid")?,
            "--exe" => a.exe = Some(PathBuf::from(it.next().ok_or("--exe")?)),
            "--hidden" => a.hidden = true,
            "--adopt" => a.adopt = true,
            "--place" => a.place = Some(it.next().ok_or("--place")?),
            "--shot" => a.shot = Some(PathBuf::from(it.next().ok_or("--shot")?)),
            _ => return Err(format!("незнакомый параметр «{x}»")),
        }
    }
    Ok(a)
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        ops::log(&format!("ПАДЕНИЕ: {what} ({at})"));
    }));
    let a = match parse() {
        Ok(a) => a,
        Err(e) => {
            ops::log(&e);
            std::process::exit(2);
        }
    };
    win::com_init();
    if let Some(dir) = &a.shot {
        shots(dir);
        return;
    }
    let me = std::env::current_exe().unwrap_or_default();
    let data = std::fs::read(&me).unwrap_or_default();
    let info = hs::pack::info(&data);

    if a.apply {
        let code = run_apply(&a, &data);
        std::process::exit(code);
    }
    if a.uninstall || info.is_none() {
        if me.starts_with(hs::install_dir()) || me.starts_with(hs::legacy::install_dir()) {
            let tmp = win::temp_dir().join(format!("HyperionUninstall-{}.exe", std::process::id()));
            let _ = std::fs::create_dir_all(win::temp_dir());
            if std::fs::write(&tmp, hs::pack::stub(&data)).is_ok() {
                let mut args = vec!["--uninstall".to_string()];
                if a.silent {
                    args.push("--silent".into());
                }
                win::allow_foreground();
                if win::spawn(&tmp, &args).is_ok() {
                    return;
                }
            }
        }
        let Some(_lock) = win::lock(Duration::from_secs(10)) else { return };
        if a.silent {
            let r = ops::uninstall(&|_| {});
            ops::log(&format!("удаление: {r:?}"));
            finish_uninstall(&me);
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
        gui(Mode::Uninstall, None);
        finish_uninstall(&me);
        return;
    }
    let Some(_lock) = win::lock(Duration::from_millis(0)) else { return };
    if a.silent {
        if ops::spotify() != ops::Spotify::Ok {
            ops::log("установка без окна: нет обычного Spotify");
            std::process::exit(3);
        }
        let r = hs::pack::unpack(&data).and_then(|(i, p)| ops::install(&p, &i.version, &|_| {}));
        ops::log(&format!("установка без окна: {}", if r.is_ok() { "готово".to_string() } else { r.as_ref().err().cloned().unwrap_or_default() }));
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }
    gui(Mode::Install, Some(data));
}

fn finish_uninstall(me: &std::path::Path) {
    if me.starts_with(win::temp_dir()) {
        win::delete_self_later();
    }
}

fn run_apply(a: &Args, data: &[u8]) -> i32 {
    let Some(exe) = a.exe.clone() else {
        ops::log("--apply без --exe");
        return 2;
    };
    let ap = ops::Apply { pid: a.pid, exe, hidden: a.hidden, adopt: a.adopt, place: a.place.clone() };
    let Some(_lock) = win::lock(Duration::from_secs(15)) else {
        let e = "занят другой установщик";
        ops::log(&format!("обновление: {e}"));
        ops::give_up(&ap, &hs::pack::info(data).map(|i| i.version).unwrap_or_default(), e);
        return 4;
    };
    let (info, program) = match hs::pack::unpack(data) {
        Ok(x) => x,
        Err(e) => {
            ops::log(&format!("обновление: {e}"));
            ops::give_up(&ap, &hs::pack::info(data).map(|i| i.version).unwrap_or_default(), &e);
            return 1;
        }
    };
    match ops::apply(&ap, &program, &info.version) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Install,
    Uninstall,
}

#[derive(Clone, PartialEq)]
enum Step {
    Ready,
    NeedSpotify,
    Busy,
    Done { exe: PathBuf, relaunched: bool, links: bool },
    Failed,
    AskUninstall,
    Removed,
}

struct View {
    version: String,
    message: String,
    hint: String,
    primary: &'static str,
    secondary: &'static str,
    busy: bool,
    danger: bool,
}

fn view(step: &Step, version: &str, installed: Option<&str>, spotify: ops::Spotify, running: bool, error: &str) -> View {
    let ver = if version.is_empty() { String::new() } else { format!("Версия {version}") };
    let dir = hs::install_dir().display().to_string();
    let mut v = View { version: ver, message: String::new(), hint: String::new(), primary: "", secondary: "", busy: false, danger: false };
    match step {
        Step::Ready => {
            v.primary = "Установить";
            v.secondary = "Отмена";
            v.message = match installed {
                None => "Установить Hyperion?".into(),
                Some(i) if i == version => {
                    v.primary = "Переустановить";
                    "Эта версия уже установлена.".into()
                }
                Some(i) if hs::newer(version, i) => {
                    v.primary = "Обновить";
                    format!("Обновить Hyperion с версии {i} до {version}?")
                }
                Some(i) => format!("Уже установлена более новая версия {i}. Установить {version} вместо неё?"),
            };
            v.hint = if running {
                "Hyperion перезапустится, музыка не прервётся.".into()
            } else if installed.is_none() {
                format!("Папка: {dir}")
            } else {
                String::new()
            };
        }
        Step::NeedSpotify => {
            v.primary = "Скачать Spotify";
            v.secondary = "Проверить снова";
            v.message = if spotify == ops::Spotify::Store {
                "Spotify из Microsoft Store не подходит. Установите Spotify с сайта Spotify, затем нажмите «Проверить снова».".into()
            } else {
                "Сначала установите Spotify с сайта Spotify, затем нажмите «Проверить снова».".into()
            };
            v.hint = "Hyperion работает поверх Spotify для Windows, вход в аккаунт остаётся в Spotify.".into();
        }
        Step::Busy => {
            v.busy = true;
            v.message = error.to_string();
        }
        Step::Done { relaunched, links, .. } => {
            if *relaunched {
                v.primary = "Закрыть";
                v.message = "Готово. Hyperion запущен.".into();
            } else {
                v.primary = "Открыть Hyperion";
                v.secondary = "Закрыть";
                v.message = "Готово. Hyperion есть в меню «Пуск» и на рабочем столе.".into();
            }
            if !*links {
                v.message = "Hyperion установлен, но не все ярлыки удалось создать.".into();
                v.hint = format!("Папка: {dir}");
            }
        }
        Step::Failed => {
            v.primary = "Повторить";
            v.secondary = "Закрыть";
            v.message = "Установка не удалась.".into();
            v.hint = error.to_string();
        }
        Step::AskUninstall => {
            v.version = installed.map(|i| format!("Версия {i}")).unwrap_or_default();
            v.primary = "Удалить";
            v.secondary = "Отмена";
            v.danger = true;
            v.message = "Удалить Hyperion?".into();
            v.hint = if running { "Hyperion закроется, музыка остановится. Spotify останется на компьютере.".into() } else { "Spotify останется на компьютере.".into() };
        }
        Step::Removed => {
            v.version = String::new();
            v.primary = "Закрыть";
            v.message = "Hyperion удалён.".into();
            v.hint = error.to_string();
        }
    }
    v
}

fn put(ui: &SetupWindow, v: &View) {
    ui.set_version_line(v.version.as_str().into());
    ui.set_message(v.message.as_str().into());
    ui.set_hint(v.hint.as_str().into());
    ui.set_primary(v.primary.into());
    ui.set_secondary(v.secondary.into());
    ui.set_busy(v.busy);
    ui.set_danger(v.danger);
}

fn hyperion_running() -> bool {
    let port_busy = match hs::test_root() {
        Some(_) => std::env::var("HYPERION_TEST_PORT").ok().and_then(|p| p.parse::<u16>().ok()).is_some_and(|p| std::net::TcpListener::bind(("127.0.0.1", p)).is_err()),
        None => std::net::TcpListener::bind(("127.0.0.1", hs::SHOW_PORT)).is_err(),
    };
    port_busy || ops::installed_exes().iter().any(|e| !win::procs_at(e).is_empty())
}

struct Gui {
    mode: Mode,
    step: Step,
    version: String,
    installed: Option<String>,
    spotify: ops::Spotify,
    running: bool,
    error: String,
    data: Option<Rc<Vec<u8>>>,
}

fn refresh(ui: &SetupWindow, g: &Gui) {
    put(ui, &view(&g.step, &g.version, g.installed.as_deref(), g.spotify, g.running, &g.error));
}

fn gui(mode: Mode, data: Option<Vec<u8>>) {
    let ui = SetupWindow::new().expect("окно");
    let version = data.as_deref().and_then(hs::pack::info).map(|i| i.version).unwrap_or_default();
    let mut g = Gui { mode, step: Step::Ready, version, installed: ops::installed_version(), spotify: ops::spotify(), running: hyperion_running(), error: String::new(), data: data.map(Rc::new) };
    g.step = match mode {
        Mode::Uninstall => Step::AskUninstall,
        Mode::Install if g.spotify != ops::Spotify::Ok => Step::NeedSpotify,
        Mode::Install => Step::Ready,
    };
    if mode == Mode::Install {
        ui.set_window_title("Установка Hyperion".into());
    } else {
        ui.set_window_title("Удаление Hyperion".into());
    }
    refresh(&ui, &g);
    let g = Rc::new(RefCell::new(g));
    {
        let w = ui.as_weak();
        let g = g.clone();
        ui.on_primary_clicked(move || {
            let Some(ui) = w.upgrade() else { return };
            let step = g.borrow().step.clone();
            match step {
                Step::Ready | Step::Failed if g.borrow().mode == Mode::Install => start_install(&ui, &g),
                Step::AskUninstall | Step::Failed => start_uninstall(&ui, &g),
                Step::NeedSpotify => win::open_url(ops::SPOTIFY_DOWNLOAD),
                Step::Done { exe, relaunched: false, .. } => {
                    win::allow_foreground();
                    let _ = win::spawn(&exe, &[]);
                    let _ = slint::quit_event_loop();
                }
                Step::Done { .. } | Step::Removed => {
                    let _ = slint::quit_event_loop();
                }
                _ => {}
            }
        });
    }
    {
        let w = ui.as_weak();
        let g = g.clone();
        ui.on_secondary_clicked(move || {
            let Some(ui) = w.upgrade() else { return };
            let step = g.borrow().step.clone();
            match step {
                Step::NeedSpotify => {
                    let mut gb = g.borrow_mut();
                    gb.spotify = ops::spotify();
                    if gb.spotify == ops::Spotify::Ok {
                        gb.step = Step::Ready;
                    }
                    refresh(&ui, &gb);
                }
                Step::Busy => {}
                _ => {
                    let _ = slint::quit_event_loop();
                }
            }
        });
    }
    {
        let g = g.clone();
        ui.window().on_close_requested(move || if g.borrow().step == Step::Busy { slint::CloseRequestResponse::KeepWindowShown } else { slint::CloseRequestResponse::HideWindow });
    }
    GUI.with(|c| *c.borrow_mut() = Some(g.clone()));
    let _ = ui.show();
    style_soon(ui.as_weak(), 0);
    let _ = slint::run_event_loop_until_quit();
    let _ = ui.hide();
}

fn style_soon(w: slint::Weak<SetupWindow>, tries: u32) {
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        let Some(ui) = w.upgrade() else { return };
        match hwnd(&ui) {
            Some(h) => win::style_window(h),
            None if tries < 100 => style_soon(w, tries + 1),
            None => {}
        }
    });
}

fn hwnd(ui: &SetupWindow) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    let h = handle.window_handle().ok()?;
    let RawWindowHandle::Win32(h) = h.as_raw() else { return None };
    Some(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _))
}

fn busy(ui: &SetupWindow, g: &Rc<RefCell<Gui>>, text: &str) {
    let mut gb = g.borrow_mut();
    gb.step = Step::Busy;
    gb.error = text.to_string();
    refresh(ui, &gb);
}

fn start_install(ui: &SetupWindow, g: &Rc<RefCell<Gui>>) {
    let Some(data) = g.borrow().data.clone() else { return };
    busy(ui, g, "Устанавливаю…");
    let w = ui.as_weak();
    let data = data.to_vec();
    std::thread::spawn(move || {
        win::com_init();
        let step = {
            let w = w.clone();
            move |s: &str| {
                let s = s.to_string();
                let _ = w.upgrade_in_event_loop(move |ui| ui.set_message(s.into()));
            }
        };
        let r = hs::pack::unpack(&data).and_then(|(i, p)| ops::install(&p, &i.version, &step));
        let _ = w.upgrade_in_event_loop(move |ui| on_done(&ui, r));
    });
}

fn start_uninstall(ui: &SetupWindow, g: &Rc<RefCell<Gui>>) {
    busy(ui, g, "Удаляю…");
    let w = ui.as_weak();
    std::thread::spawn(move || {
        win::com_init();
        let step = {
            let w = w.clone();
            move |s: &str| {
                let s = s.to_string();
                let _ = w.upgrade_in_event_loop(move |ui| ui.set_message(s.into()));
            }
        };
        let r = ops::uninstall(&step);
        let _ = w.upgrade_in_event_loop(move |ui| on_removed(&ui, r));
    });
}

thread_local! {
    static GUI: RefCell<Option<Rc<RefCell<Gui>>>> = const { RefCell::new(None) };
}

fn on_done(ui: &SetupWindow, r: Result<ops::Installed, String>) {
    GUI.with(|cell| {
        let Some(g) = cell.borrow().clone() else { return };
        let mut gb = g.borrow_mut();
        match r {
            Ok(x) => {
                gb.step = Step::Done { exe: x.exe, relaunched: x.relaunched, links: x.links };
                gb.error.clear();
            }
            Err(e) => {
                ops::log(&format!("установка не удалась: {e}"));
                gb.step = Step::Failed;
                gb.error = e;
            }
        }
        refresh(ui, &gb);
    });
}

fn on_removed(ui: &SetupWindow, r: Result<(), String>) {
    GUI.with(|cell| {
        let Some(g) = cell.borrow().clone() else { return };
        let mut gb = g.borrow_mut();
        match r {
            Ok(()) => {
                gb.step = Step::Removed;
                gb.error.clear();
            }
            Err(e) => {
                ops::log(&format!("удаление: {e}"));
                gb.step = Step::Removed;
                gb.error = format!("Остались файлы, их можно удалить вручную: {e}");
            }
        }
        refresh(ui, &gb);
    });
}

fn shots(dir: &std::path::Path) {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::WindowAdapter;
    struct P(Rc<MinimalSoftwareWindow>);
    impl slint::platform::Platform for P {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    let _ = std::fs::create_dir_all(dir);
    let scale: f32 = std::env::var("HYPERION_SHOT_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.5);
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).expect("платформа");
    let ui = SetupWindow::new().expect("окно");
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    let (w, h) = ((560.0 * scale) as u32, (330.0 * scale) as u32);
    window.set_size(slint::PhysicalSize::new(w, h));
    let _ = ui.show();
    let exe = PathBuf::from("x");
    let cases: Vec<(&str, Step, Option<&str>, ops::Spotify, bool, &str)> = vec![
        ("1-install", Step::Ready, None, ops::Spotify::Ok, false, ""),
        ("2-update-running", Step::Ready, Some("0.1.0"), ops::Spotify::Ok, true, ""),
        ("3-same", Step::Ready, Some("0.2.0"), ops::Spotify::Ok, false, ""),
        ("4-newer-installed", Step::Ready, Some("0.3.0"), ops::Spotify::Ok, false, ""),
        ("5-no-spotify", Step::NeedSpotify, None, ops::Spotify::Missing, false, ""),
        ("6-store", Step::NeedSpotify, None, ops::Spotify::Store, false, ""),
        ("7-busy", Step::Busy, None, ops::Spotify::Ok, false, "Копирую файлы…"),
        ("8-done", Step::Done { exe: exe.clone(), relaunched: false, links: true }, None, ops::Spotify::Ok, false, ""),
        ("9-done-relaunched", Step::Done { exe: exe.clone(), relaunched: true, links: true }, None, ops::Spotify::Ok, false, ""),
        ("13-done-no-links", Step::Done { exe, relaunched: false, links: false }, None, ops::Spotify::Ok, false, ""),
        ("10-failed", Step::Failed, None, ops::Spotify::Ok, false, "Hyperion.exe: Отказано в доступе. (os error 5)"),
        ("11-uninstall", Step::AskUninstall, Some("0.2.0"), ops::Spotify::Ok, true, ""),
        ("12-removed", Step::Removed, None, ops::Spotify::Ok, false, ""),
    ];
    for (name, step, installed, sp, running, err) in cases {
        put(&ui, &view(&step, "0.2.0", installed, sp, running, err));
        std::thread::sleep(Duration::from_millis(250));
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        window.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        let path = dir.join(format!("{name}.png"));
        let Ok(f) = std::fs::File::create(&path) else { continue };
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        if let Ok(mut wr) = enc.write_header() {
            let bytes: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            let _ = wr.write_image_data(&bytes);
        }
    }
}
