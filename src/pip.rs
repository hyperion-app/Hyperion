// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::{AppWindow, MiniWindow, Pip, St, Store, Theme, VisStore};
use slint::{ComponentHandle, Image};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

pub static OPEN: AtomicBool = AtomicBool::new(false);
static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

const PIP_MIN: i32 = 220;
const PIP_MAX: i32 = 900;
const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
const WM_NCUAHDRAWFRAME: u32 = 0x00AF;

struct PipSt {
    win: MiniWindow,
    sync: slint::Timer,
    hook: slint::Timer,
    scale: f32,
    src: String,
    cover: (u32, u32),
    cover_key: String,
    np_px: u32,
    np_key: String,
    bg: (u32, u32),
    bg_key: String,
    disc_key: String,
    halo_key: (u32, u32, u32),
}

thread_local! {
    static P: RefCell<Option<PipSt>> = const { RefCell::new(None) };
    static DRAG: Cell<Option<(POINT, RECT)>> = const { Cell::new(None) };
    static SIZE_T: slint::Timer = slint::Timer::default();
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

pub fn each(f: impl FnOnce(&MiniWindow)) {
    P.with(|p| {
        if let Ok(p) = p.try_borrow() {
            if let Some(p) = p.as_ref() {
                f(&p.win);
            }
        }
    });
}

pub fn keys() -> Vec<String> {
    P.with(|p| p.borrow().as_ref().map(|p| vec![p.cover_key.clone(), p.np_key.clone(), p.bg_key.clone(), p.disc_key.clone()]).unwrap_or_default())
}

pub fn open(main: &AppWindow) {
    if is_open() {
        return;
    }
    let Ok(win) = MiniWindow::new() else {
        crate::log("мини-плеер: окно не создалось");
        return;
    };
    wire(&win, main);
    let (x, y, w, h) = place(main);
    win.window().set_position(slint::PhysicalPosition::new(x, y));
    win.window().set_size(slint::PhysicalSize::new(w as u32, h as u32));
    sync(main, &win);
    let mw = main.as_weak();
    let ww = win.as_weak();
    let sync_t = slint::Timer::default();
    sync_t.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        let (Some(u), Some(m)) = (mw.upgrade(), ww.upgrade()) else { return };
        sync(&u, &m);
        let sc = m.window().scale_factor().max(0.5);
        let moved = P.with(|p| match p.borrow_mut().as_mut() {
            Some(p) if (p.scale - sc).abs() > 0.01 => {
                p.scale = sc;
                p.halo_key = (0, 0, 0);
                Some([&mut p.cover_key, &mut p.np_key, &mut p.bg_key, &mut p.disc_key].map(std::mem::take))
            }
            _ => None,
        });
        if let Some(old) = moved {
            crate::with(|st| {
                for k in &old {
                    crate::img_drop(st, k);
                }
                refresh(st);
                crate::canvas_sync(st);
            });
        }
    });
    let hook = slint::Timer::default();
    let ww = win.as_weak();
    let mut tries = 0u32;
    hook.start(slint::TimerMode::Repeated, Duration::from_millis(15), move || {
        tries += 1;
        let ok = ww.upgrade().map(|m| install(&m, (x, y, w, h))).unwrap_or(true);
        if !ok && tries == 133 {
            crate::log("мини-плеер: окно Windows не найдено за 2 с, рамка и «поверх окон» не поставлены");
        }
        if ok || tries >= 133 {
            P.with(|p| {
                if let Ok(p) = p.try_borrow() {
                    if let Some(p) = p.as_ref() {
                        p.hook.stop();
                    }
                }
            });
        }
    });
    if dev::on() {
        dev::count_frames(&win);
    }
    win.window().on_close_requested(|| {
        later(|| crate::pip_close(false));
        slint::CloseRequestResponse::KeepWindowShown
    });
    if let Err(e) = win.show() {
        crate::log(&format!("мини-плеер: не показалось ({e})"));
        return;
    }
    let scale = win.window().scale_factor().max(0.5);
    P.with(|p| {
        *p.borrow_mut() = Some(PipSt {
            win,
            sync: sync_t,
            hook,
            scale,
            src: String::new(),
            cover: (0, 0),
            cover_key: String::new(),
            np_px: 0,
            np_key: String::new(),
            bg: (0, 0),
            bg_key: String::new(),
            disc_key: String::new(),
            halo_key: (0, 0, 0),
        })
    });
    OPEN.store(true, Ordering::Relaxed);
    crate::log("мини-плеер: открыт");
}

pub fn close() {
    if !is_open() {
        return;
    }
    OPEN.store(false, Ordering::Relaxed);
    let st = P.with(|p| p.borrow_mut().take());
    let h = hwnd();
    let old = OLD_PROC.swap(0, Ordering::Relaxed);
    if !h.0.is_null() && old != 0 {
        unsafe {
            let _ = SetWindowLongPtrW(h, GWLP_WNDPROC, old);
        }
    }
    HWND_RAW.store(0, Ordering::Relaxed);
    if let Some(p) = st {
        p.sync.stop();
        p.hook.stop();
        let _ = p.win.hide();
        drop(p);
    }
    crate::log("мини-плеер: закрыт");
}

fn sync(u: &AppWindow, m: &MiniWindow) {
    let (s, v, th) = (u.global::<Store>(), u.global::<VisStore>(), u.global::<Theme>());
    let (pv, pp, pt) = (m.global::<VisStore>(), m.global::<Pip>(), m.global::<Theme>());
    pv.set_title(v.get_title());
    pv.set_artist(v.get_artist());
    pv.set_tint(v.get_tint());
    pv.set_accent(v.get_accent());
    pv.set_accent2(v.get_accent2());
    pv.set_bars(v.get_bars());
    pt.set_follow(th.get_follow());
    pt.set_track1(th.get_track1());
    pt.set_track2(th.get_track2());
    pt.set_tone(th.get_tone());
    pp.set_playing(s.get_p_playing());
    pp.set_frac(s.get_p_frac());
    pp.set_pos(s.get_p_pos());
    pp.set_dur(s.get_p_dur());
    pp.set_shuffle(s.get_p_shuffle());
    pp.set_repeat(s.get_p_repeat());
    pp.set_volume(s.get_p_volume());
}

fn later(f: impl FnOnce() + 'static) {
    slint::Timer::single_shot(Duration::ZERO, f);
}

fn wire(m: &MiniWindow, main: &AppWindow) {
    let p = m.global::<Pip>();
    macro_rules! fwd {
        ($on:ident, $invoke:ident) => {{
            let w = main.as_weak();
            p.$on(move || {
                let w = w.clone();
                later(move || {
                    if let Some(u) = w.upgrade() {
                        u.global::<Store>().$invoke();
                    }
                });
            });
        }};
    }
    fwd!(on_toggle, invoke_toggle);
    fwd!(on_next, invoke_next);
    fwd!(on_prev, invoke_prev);
    fwd!(on_shuffle_toggle, invoke_shuffle);
    fwd!(on_repeat_toggle, invoke_repeat);
    let w = main.as_weak();
    p.on_seek(move |f| {
        let w = w.clone();
        later(move || {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().invoke_seek(f);
            }
        });
    });
    let w = main.as_weak();
    p.on_set_volume(move |v| {
        let w = w.clone();
        later(move || {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().invoke_volume(v);
                each(|m| m.global::<Pip>().set_volume(v));
            }
        });
    });
    p.on_restore(|| later(|| crate::pip_close(true)));
    p.on_close(|| later(|| crate::pip_close(false)));
    p.on_drag_start(drag_start);
    p.on_drag_move(drag_move);
    p.on_drag_end(drag_end);
    p.on_np_size(|px: f32| {
        let px = px.round().max(16.0) as u32;
        later(move || {
            let changed = P.with(|p| p.borrow_mut().as_mut().is_some_and(|p| std::mem::replace(&mut p.np_px, px) != px));
            if changed {
                crate::with(refresh);
            }
        });
    });
    let v = m.global::<VisStore>();
    v.on_cover_size(|d: f32, side: f32| {
        let c = (d.round().max(16.0) as u32, side.round().max(16.0) as u32);
        later(move || {
            let old = P.with(|p| p.borrow().as_ref().map(|p| p.cover));
            let Some(old) = old else { return };
            if old == c {
                return;
            }
            let wait = if old.0 == 0 || c.0 > old.0 + old.0 / 8 { 0 } else { 150 };
            SIZE_T.with(|t| {
                t.start(slint::TimerMode::SingleShot, Duration::from_millis(wait), move || {
                    P.with(|p| {
                        if let Some(p) = p.borrow_mut().as_mut() {
                            p.cover = c;
                        }
                    });
                    crate::with(refresh);
                })
            });
        });
    });
    v.on_bg_size(|w: f32, h: f32| {
        let size = (w.round().max(0.0) as u32, h.round().max(0.0) as u32);
        thread_local! {
            static BG_T: slint::Timer = slint::Timer::default();
        }
        BG_T.with(|t| {
            let first = P.with(|p| p.try_borrow().is_ok_and(|p| p.as_ref().is_some_and(|p| p.bg == (0, 0))));
            t.start(slint::TimerMode::SingleShot, Duration::from_millis(if first { 0 } else { 250 }), move || {
                P.with(|p| {
                    if let Some(p) = p.borrow_mut().as_mut() {
                        p.bg = size;
                    }
                });
                crate::with(|st| {
                    refresh(st);
                    crate::canvas_sync(st);
                });
            })
        });
    });
}

fn k(st: &St, scale: f32, v: f32) -> u32 {
    (v * scale / st.scale).round().max(1.0) as u32
}

pub fn refresh(st: &mut St) {
    if st.p_vis_src.is_empty() {
        return;
    }
    let src = st.p_vis_src.clone();
    let main = st.ui.upgrade();
    let mut asks: Vec<String> = Vec::new();
    let mut drops: Vec<String> = Vec::new();
    P.with(|p| {
        let Ok(mut p) = p.try_borrow_mut() else { return };
        let Some(p) = p.as_mut() else { return };
        let v = p.win.global::<VisStore>();
        let new_track = p.src != src;
        p.src = src.clone();
        let bars = main.as_ref().map_or(true, |u| u.global::<VisStore>().get_bars());
        if p.cover.0 > 0 && bars {
            let key = format!("{}o|{src}", k(st, p.scale, p.cover.0 as f32 * 1.06));
            if key != p.cover_key {
                drops.push(std::mem::replace(&mut p.cover_key, key.clone()));
                match st.imgs.get(&key) {
                    Some(i) => {
                        v.set_cover(i.clone());
                        v.set_has_cover(true);
                    }
                    None => {
                        if new_track {
                            v.set_has_cover(false);
                        }
                        asks.push(key);
                    }
                }
            }
        }
        if p.np_px > 0 && !bars {
            let key = format!("{}|{src}", k(st, p.scale, p.np_px as f32));
            if key != p.np_key {
                drops.push(std::mem::replace(&mut p.np_key, key.clone()));
                match st.imgs.get(&key) {
                    Some(i) => {
                        v.set_np_cover(i.clone());
                        v.set_np_has_cover(true);
                    }
                    None => {
                        if new_track {
                            v.set_np_has_cover(false);
                        }
                        asks.push(key);
                    }
                }
            }
        }
        let (w, h) = p.bg;
        if w > 0 && h > 0 {
            let key = format!("{}x{}b|{src}", k(st, p.scale, w as f32), k(st, p.scale, h as f32));
            if key != p.bg_key {
                drops.push(std::mem::replace(&mut p.bg_key, key.clone()));
                match st.imgs.get(&key) {
                    Some(i) => crate::bg_put(&v, i.clone()),
                    None => asks.push(key),
                }
            }
            let key = format!("{}d|{src}", k(st, p.scale, crate::disc_side(w, h) as f32));
            if key != p.disc_key {
                drops.push(std::mem::replace(&mut p.disc_key, key.clone()));
                match st.imgs.get(&key) {
                    Some(i) => crate::disc_put(&v, i.clone()),
                    None => asks.push(key),
                }
            }
        }
        if p.cover.1 > 0 {
            if let Some(u) = main.as_ref() {
                let mv = u.global::<VisStore>();
                let n = (p.cover.1 as f32 * p.scale).round() as u32;
                let key = (n, mv.get_tint().as_argb_encoded(), mv.get_accent().as_argb_encoded());
                if key != p.halo_key {
                    p.halo_key = key;
                    v.set_halo(crate::halo_image(n, mv.get_tint(), mv.get_accent()));
                }
            }
        }
    });
    for key in drops {
        crate::img_drop(st, &key);
    }
    for key in asks {
        crate::want(st, &key);
    }
}

pub fn arrived(key: &str, img: &Image) {
    P.with(|p| {
        let Ok(p) = p.try_borrow() else { return };
        let Some(p) = p.as_ref() else { return };
        let v = p.win.global::<VisStore>();
        if p.cover_key == key {
            v.set_cover(img.clone());
            v.set_has_cover(true);
        }
        if p.np_key == key {
            v.set_np_cover(img.clone());
            v.set_np_has_cover(true);
        }
        if p.bg_key == key {
            crate::bg_put(&v, img.clone());
        }
        if p.disc_key == key {
            crate::disc_put(&v, img.clone());
        }
    });
}

pub fn failed(key: &str) {
    P.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(p) = p.as_mut() {
                for k in [&mut p.cover_key, &mut p.np_key, &mut p.bg_key, &mut p.disc_key] {
                    if k == key {
                        k.clear();
                    }
                }
            }
        }
    });
}

pub fn canvas_size() -> Option<(u32, u32)> {
    if !is_open() {
        return None;
    }
    P.with(|p| {
        let p = p.try_borrow().ok()?;
        let p = p.as_ref()?;
        (p.bg.0 > 0 && p.bg.1 > 0).then(|| ((p.bg.0 as f32 * p.scale).round() as u32, (p.bg.1 as f32 * p.scale).round() as u32))
    })
}

fn place_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("pip-place"))
}

fn place(main: &AppWindow) -> (i32, i32, i32, i32) {
    if dev::on() {
        return dev::place();
    }
    if let Some(t) = place_file().and_then(|f| std::fs::read_to_string(f).ok()) {
        let v: Vec<i32> = t.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if let [x, y, w, h] = v[..] {
            let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
            if w > 50 && h > 50 && unsafe { !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() } {
                return (x, y, w, h);
            }
        }
    }
    let _ = main;
    unsafe {
        let h = crate::frame::main_hwnd();
        let mon = if h.0.is_null() { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST) } else { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let sc = dx as f32 / 96.0;
        let (w, h) = ((300.0 * sc).round() as i32, (392.0 * sc).round() as i32);
        let m = (24.0 * sc).round() as i32;
        let wa = mi.rcWork;
        (wa.right - w - m, wa.bottom - h - m, w, h)
    }
}

fn save_place() {
    let h = hwnd();
    if h.0.is_null() {
        return;
    }
    let mut r = RECT::default();
    if unsafe { GetWindowRect(h, &mut r) }.is_ok() {
        if let Some(f) = place_file() {
            let _ = std::fs::write(f, format!("{} {} {} {}", r.left, r.top, r.right - r.left, r.bottom - r.top));
        }
    }
}

fn hwnd() -> HWND {
    HWND(HWND_RAW.load(Ordering::Relaxed) as *mut _)
}

fn install(m: &MiniWindow, (x, y, w, h): (i32, i32, i32, i32)) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if OLD_PROC.load(Ordering::Relaxed) != 0 {
        return true;
    }
    let handle = m.window().window_handle();
    let Ok(hd) = handle.window_handle() else { return false };
    let RawWindowHandle::Win32(hd) = hd.as_raw() else { return false };
    let hw = HWND(hd.hwnd.get() as *mut _);
    unsafe {
        let old = SetWindowLongPtrW(hw, GWLP_WNDPROC, proc as *const () as isize);
        if old == 0 {
            return false;
        }
        OLD_PROC.store(old, Ordering::Relaxed);
        HWND_RAW.store(hw.0 as isize, Ordering::Relaxed);
        let ex = GetWindowLongW(hw, GWL_EXSTYLE) as u32;
        let _ = SetWindowLongW(hw, GWL_EXSTYLE, ((ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0) as i32);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hw, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, std::mem::size_of_val(&round) as u32);
        let off = 1i32;
        let _ = DwmSetWindowAttribute(hw, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const i32 as *const _, 4);
        let _ = ShowWindow(hw, SW_HIDE);
        let _ = SetWindowPos(hw, HWND_TOPMOST, x, y, w, h, SWP_FRAMECHANGED | SWP_NOACTIVATE);
        if dev::on() {
            let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
            dev::give_focus_back(hw);
        } else {
            let _ = ShowWindow(hw, SW_SHOW);
        }
    }
    true
}

fn drag_start() {
    let h = hwnd();
    if h.0.is_null() {
        return;
    }
    let mut c = POINT::default();
    let mut r = RECT::default();
    unsafe {
        if GetCursorPos(&mut c).is_err() || GetWindowRect(h, &mut r).is_err() {
            return;
        }
    }
    DRAG.with(|d| d.set(Some((c, r))));
}

fn drag_move() {
    let h = hwnd();
    let Some((c0, r0)) = DRAG.with(|d| d.get()) else { return };
    let mut c = POINT::default();
    unsafe {
        if h.0.is_null() || GetCursorPos(&mut c).is_err() {
            return;
        }
        let _ = SetWindowPos(h, None, r0.left + c.x - c0.x, r0.top + c.y - c0.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn drag_end() {
    if DRAG.with(|d| d.take()).is_none() {
        return;
    }
    let h = hwnd();
    if h.0.is_null() {
        return;
    }
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() {
            let mon = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let wa = mi.rcWork;
                let (w, ht) = (r.right - r.left, r.bottom - r.top);
                let x = r.left.clamp(wa.left, (wa.right - w).max(wa.left));
                let y = r.top.clamp(wa.top, (wa.bottom - ht).max(wa.top));
                if (x, y) != (r.left, r.top) {
                    let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
        }
    }
    save_place();
}

fn lparam_point(l: LPARAM) -> POINT {
    POINT { x: (l.0 & 0xffff) as i16 as i32, y: ((l.0 >> 16) & 0xffff) as i16 as i32 }
}

unsafe fn hit(h: HWND, l: LPARAM) -> u32 {
    let mut p = lparam_point(l);
    let _ = ScreenToClient(h, &mut p);
    let mut rc = RECT::default();
    let _ = GetClientRect(h, &mut rc);
    let dpi = GetDpiForWindow(h);
    let edge = (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)).min((6 * dpi / 96) as i32);
    let corner = (14 * dpi / 96) as i32;
    let (x, y, w, ht) = (p.x, p.y, rc.right, rc.bottom);
    let (l, r, t, b) = (x < edge, x >= w - edge, y < edge, y >= ht - edge);
    let (nl, nr, nt, nb) = (x < corner, x >= w - corner, y < corner, y >= ht - corner);
    if (t && nl) || (l && nt) {
        return HTTOPLEFT;
    }
    if (t && nr) || (r && nt) {
        return HTTOPRIGHT;
    }
    if (b && nl) || (l && nb) {
        return HTBOTTOMLEFT;
    }
    if (b && nr) || (r && nb) {
        return HTBOTTOMRIGHT;
    }
    if l {
        return HTLEFT;
    }
    if r {
        return HTRIGHT;
    }
    if t {
        return HTTOP;
    }
    if b {
        return HTBOTTOM;
    }
    HTCLIENT
}

pub unsafe fn dpi_changed(old: WNDPROC, h: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let r = *(lp.0 as *const RECT);
    DPI_HOLD.store(true, Ordering::Relaxed);
    let res = CallWindowProcW(old, h, WM_DPICHANGED, wp, lp);
    DPI_HOLD.store(false, Ordering::Relaxed);
    if !IsIconic(h).as_bool() {
        let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    res
}

static DPI_HOLD: AtomicBool = AtomicBool::new(false);

pub unsafe fn hold_pos(lp: LPARAM) {
    if DPI_HOLD.load(Ordering::Relaxed) {
        (*(lp.0 as *mut WINDOWPOS)).flags |= SWP_NOMOVE | SWP_NOSIZE;
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
    match msg {
        WM_DPICHANGED => return dpi_changed(old, h, wp, lp),
        WM_WINDOWPOSCHANGING => hold_pos(lp),
        WM_NCCALCSIZE => return LRESULT(0),
        WM_NCHITTEST => return LRESULT(hit(h, lp) as isize),
        WM_NCACTIVATE => return LRESULT(1),
        WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => return LRESULT(0),
        WM_SETTEXT | WM_SETICON => {
            let style = GetWindowLongW(h, GWL_STYLE);
            let visible = style & WS_VISIBLE.0 as i32 != 0;
            if visible {
                SetWindowLongW(h, GWL_STYLE, style & !(WS_VISIBLE.0 as i32));
            }
            let r = CallWindowProcW(old, h, msg, wp, lp);
            if visible {
                SetWindowLongW(h, GWL_STYLE, style);
            }
            return r;
        }
        WM_SYSCOMMAND => {
            let c = (wp.0 & 0xfff0) as u32;
            if c == SC_MINIMIZE || c == SC_MAXIMIZE {
                return LRESULT(0);
            }
        }
        WM_STYLECHANGING if wp.0 as i32 == GWL_EXSTYLE.0 => {
            let s = &mut *(lp.0 as *mut STYLESTRUCT);
            s.styleNew = (s.styleNew | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        }
        WM_GETMINMAXINFO => {
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(h) as i32;
            let (lo, hi) = (PIP_MIN * dpi / 96, PIP_MAX * dpi / 96);
            m.ptMinTrackSize = POINT { x: lo, y: lo };
            m.ptMaxTrackSize = POINT { x: hi, y: hi };
            return LRESULT(0);
        }
        WM_EXITSIZEMOVE => save_place(),
        _ => {}
    }
    CallWindowProcW(old, h, msg, wp, lp)
}

pub mod dev {
    use super::*;
    use std::sync::atomic::AtomicU64;
    use std::sync::OnceLock;

    static FRAMES: AtomicU64 = AtomicU64::new(0);
    static PREV_FG: AtomicIsize = AtomicIsize::new(0);
    thread_local! {
        static T: slint::Timer = slint::Timer::default();
    }

    fn cycles() -> Option<u32> {
        static N: OnceLock<Option<u32>> = OnceLock::new();
        *N.get_or_init(|| std::env::var("HYPERION_DEV_PIP").ok()?.parse().ok().filter(|&n| n > 0))
    }

    pub fn on() -> bool {
        cycles().is_some()
    }

    pub(super) fn place() -> (i32, i32, i32, i32) {
        let (x0, y0) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
        (x0 - 2400, y0 + 100, 300, 392)
    }

    pub(super) fn count_frames(m: &MiniWindow) {
        let _ = m.window().set_rendering_notifier(|s, _| {
            if matches!(s, slint::RenderingState::AfterRendering) {
                FRAMES.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    pub(super) fn give_focus_back(h: HWND) {
        let prev = PREV_FG.load(Ordering::Relaxed);
        unsafe {
            if prev != 0 && GetForegroundWindow() == h {
                let _ = SetForegroundWindow(HWND(prev as *mut _));
            }
        }
    }

    pub(crate) fn memory() -> (f64, f64) {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) }.is_ok();
        let mb = |v: usize| v as f64 / 1048576.0;
        if ok {
            (mb(c.PrivateWorkingSetSize), mb(c.PrivateUsage))
        } else {
            (0.0, 0.0)
        }
    }

    fn line(what: &str) {
        let (ws, commit) = memory();
        let (n, mb) = crate::with(|st| (st.imgs.len(), st.imgs_bytes as f64 / 1048576.0));
        let f = FRAMES.swap(0, Ordering::Relaxed);
        crate::log(&format!("замер мини-плеера: {what}: частный рабочий набор {ws:.1} МБ, выделено {commit:.1} МБ, кадров мини-окна {f}, картинок в кэше {n} ({mb:.1} МБ)"));
    }

    pub fn start(main: &AppWindow) {
        let Some(n) = cycles() else { return };
        let w = main.as_weak();
        let (mut wait, mut i, mut k, mut after) = (100u32, 0u32, 0u32, 0u32);
        T.with(|t| {
            t.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
                let Some(u) = w.upgrade() else { return };
                if wait > 0 {
                    wait -= 1;
                    if wait == 0 {
                        crate::log(&format!("замер мини-плеера: {n} циклов (открыт 1,5 с, закрыт 0,5 с), окно за левым краем экрана"));
                        line("до первого открытия");
                    }
                    return;
                }
                if i == n {
                    after += 1;
                    if after == 50 {
                        line(&format!("через 5 с после {n} циклов"));
                    } else if after == 300 {
                        line(&format!("через 30 с после {n} циклов"));
                        T.with(|t| t.stop());
                    }
                    return;
                }
                if k == 0 {
                    PREV_FG.store(unsafe { GetForegroundWindow() }.0 as isize, Ordering::Relaxed);
                    crate::pip_open(&u);
                } else if k == 15 {
                    crate::pip_close(false);
                }
                k += 1;
                if k == 20 {
                    k = 0;
                    i += 1;
                    if i == 1 || i % 10 == 0 || i == n {
                        line(&format!("после цикла {i}"));
                    }
                }
            });
        });
    }
}
