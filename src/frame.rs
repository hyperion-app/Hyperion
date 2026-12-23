// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::{AppWindow, Frame, Store, VisStore};
use slint::ComponentHandle;

pub const PAD: f32 = 8.0;
pub const BTN_W: f32 = 48.0;
pub const BTN_H: f32 = 44.0;
pub const ROW_H: f32 = NOTCH_H;
const NAV_X: f32 = AVA_X;
const NAV_Y: f32 = AVA_Y;
const NAV_W: f32 = 2.0 * AVA + NAV_GAP;
const NAV_H: f32 = AVA;
const NAV_GAP: f32 = 6.0;
pub const LNOTCH_W: f32 = NAV_X + NAV_W + AVA_X;
static UPDATE_SHOWN: AtomicBool = AtomicBool::new(false);

pub fn set_update_shown(on: bool) {
    UPDATE_SHOWN.store(on, Ordering::Relaxed);
}
const TOP_RESIZE: f32 = 4.0;
pub const NOTCH_H: f32 = BTN_H - PAD;
pub const NOTCH_W: f32 = 3.0 * BTN_W + AVA + 2.0 * AVA_X - PAD;
pub const AVA: f32 = 32.0;
pub const AVA_X: f32 = 6.0;
pub const AVA_Y: f32 = (PAD + NOTCH_H - AVA) / 2.0;
pub const LOGO_W: f32 = 320.0;
pub const LOGO_H: f32 = 70.0;
const MIN_W: i32 = 980;
const MIN_H: i32 = 640;
pub const SIDE_W: f32 = 340.0;

static OLD_PROC: AtomicIsize = AtomicIsize::new(0);
static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static SIDES: AtomicU32 = AtomicU32::new(0);
static PREV_FG: AtomicIsize = AtomicIsize::new(0);

pub fn remember_foreground() {
    if std::env::var_os("HYPERION_DEV_NOFOCUS").is_some() {
        PREV_FG.store(unsafe { GetForegroundWindow() }.0 as isize, Ordering::Relaxed);
    }
}

static PLACED: AtomicBool = AtomicBool::new(false);
static STAGE: AtomicBool = AtomicBool::new(false);
static FULL: AtomicBool = AtomicBool::new(false);
static MAX_HOVER: AtomicBool = AtomicBool::new(false);
static MAX_DOWN: AtomicBool = AtomicBool::new(false);

static AUTO: AtomicBool = AtomicBool::new(false);
static AUTO_X: AtomicIsize = AtomicIsize::new(0);
static AUTO_Y: AtomicIsize = AtomicIsize::new(0);
static AUTO_DRAG: AtomicBool = AtomicBool::new(false);
const AUTO_TIMER: usize = 0x4879;

const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
const WM_NCUAHDRAWFRAME: u32 = 0x00AF;

thread_local! {
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
    static RETRY: slint::Timer = slint::Timer::default();
}

pub fn wire(ui: &AppWindow) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    let f = ui.global::<Frame>();
    f.set_pad(PAD);
    f.set_row_h(ROW_H);
    f.set_btn_w(BTN_W);
    f.set_btn_h(BTN_H);
    f.set_notch_h(NOTCH_H);
    f.set_notch_w(NOTCH_W);
    f.set_ava(AVA);
    f.set_ava_x(AVA_X);
    f.set_ava_y(AVA_Y);
    f.set_page_l(PAD + LOGO_W + PAD);
    f.set_lnotch_w(LNOTCH_W);
    f.set_nav_gap(NAV_GAP);
    let w = ui.as_weak();
    f.on_minimize(move || {
        if let Some(u) = w.upgrade() {
            u.window().set_minimized(true);
        }
    });
    f.on_toggle_max(toggle_max);
    let w = ui.as_weak();
    f.on_close(move || {
        if let Some(u) = w.upgrade() {
            u.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
        }
    });
    let w = ui.as_weak();
    f.on_layout_changed(move || {
        if let Some(u) = w.upgrade() {
            sync(&u);
        }
    });
    sync(ui);
}

fn sync(ui: &AppWindow) {
    let mode = ui.global::<VisStore>().get_mode();
    let st = ui.global::<Store>();
    let sides = (st.get_queue_open() || st.get_devices_open() || mode == "mini") as u32;
    SIDES.store(sides, Ordering::Relaxed);
    STAGE.store(mode == "window", Ordering::Relaxed);
    let full = mode == "full";
    if FULL.swap(full, Ordering::Relaxed) != full {
        let _ = slint::Timer::single_shot(std::time::Duration::from_millis(60), || {
            let h = hwnd();
            if !h.0.is_null() {
                unsafe {
                    let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
        });
    }
}

pub fn install_soon(w: &slint::Weak<AppWindow>) {
    if OLD_PROC.load(Ordering::Relaxed) != 0 {
        return;
    }
    let w = w.clone();
    RETRY.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(15), move || {
            let ok = w.upgrade().map(|u| install(&u)).unwrap_or(true);
            if ok {
                RETRY.with(|t| t.stop());
            }
        })
    });
}

fn install(ui: &AppWindow) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if OLD_PROC.load(Ordering::Relaxed) != 0 {
        return true;
    }
    let handle = ui.window().window_handle();
    let Ok(h) = handle.window_handle() else { return false };
    let RawWindowHandle::Win32(h) = h.as_raw() else { return false };
    let hwnd = HWND(h.hwnd.get() as *mut _);
    unsafe {
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc as *const () as isize);
        if old == 0 {
            return false;
        }
        OLD_PROC.store(old, Ordering::Relaxed);
        HWND_RAW.store(hwnd.0 as isize, Ordering::Relaxed);
        let mut flags = SWP_FRAMECHANGED | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let (mut x, mut y) = (0, 0);
        let first = !PLACED.swap(true, Ordering::Relaxed);
        let pending = PENDING.lock().unwrap().take();
        if let Some(p) = pending {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags | SWP_NOMOVE);
            let mut wp = wp_empty();
            let _ = GetWindowPlacement(hwnd, &mut wp);
            wp.flags = WINDOWPLACEMENT_FLAGS(0);
            wp.rcNormalPosition = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.h };
            wp.showCmd = (if p.max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL }).0 as u32;
            let _ = SetWindowPlacement(hwnd, &wp);
            flags |= SWP_NOMOVE;
        }
        let (mut w, mut ht) = (0, 0);
        match (first && pending.is_none()).then(|| centered(hwnd)).flatten() {
            Some(r) => {
                (x, y, w, ht) = r;
                flags &= !SWP_NOSIZE;
            }
            None => flags |= SWP_NOMOVE,
        }
        let _ = SetWindowPos(hwnd, None, x, y, w, ht, flags);
        let prev = PREV_FG.swap(0, Ordering::Relaxed);
        if prev != 0 {
            let _ = SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = SetForegroundWindow(HWND(prev as *mut _));
        }
        post_max(IsZoomed(hwnd).as_bool());
        if pending.is_some() {
            bring_forward(hwnd);
            crate::log(&format!("окно Hyperion при первом показе на заданном месте: {:?}", placement_of(hwnd)));
        }
    }
    PLACE_READY.store(true, Ordering::Relaxed);
    crate::thumbbar::add(hwnd);
    true
}

unsafe fn centered(h: HWND) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
    let mut r = Default::default();
    GetWindowRect(h, &mut r).ok()?;
    let (wa, _) = monitor_rects(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST))?;
    let (w, ht) = ((r.right - r.left).min(wa.right - wa.left), (r.bottom - r.top).min(wa.bottom - wa.top));
    Some((wa.left + (wa.right - wa.left - w) / 2, wa.top + (wa.bottom - wa.top - ht) / 2, w, ht))
}

unsafe fn monitor_rects(mon: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<(windows::Win32::Foundation::RECT, windows::Win32::Foundation::RECT)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(mon, &mut mi).as_bool() {
        return None;
    }
    Some((mi.rcWork, mi.rcMonitor))
}

fn fit_place(p: Place, at: (i32, i32), work: (i32, i32)) -> Place {
    let side = |x: i32, w: i32, at: i32, max: i32| if w > max { (at, max) } else { (x, w) };
    let ((x, w), (y, h)) = (side(p.x, p.w, at.0, work.0), side(p.y, p.h, at.1, work.1));
    Place { x, y, w, h, max: p.max }
}

fn fitted(p: Place) -> Place {
    use windows::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONEAREST};
    let r = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.h };
    match unsafe { monitor_rects(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST)) } {
        Some((wa, m)) => fit_place(p, (m.left, m.top), (wa.right - wa.left, wa.bottom - wa.top)),
        None => p,
    }
}

#[cfg(test)]
mod place_tests {
    use super::{fit_place, Place};

    #[test]
    fn fits_work_area() {
        let t = |x, y, w, h| {
            let p = fit_place(Place { x, y, w, h, max: false }, (0, 0), (1366, 728));
            (p.x, p.y, p.w, p.h)
        };
        assert_eq!(t(-300, 200, 1336, 700), (-300, 200, 1336, 700));
        assert_eq!(t(20, 78, 1336, 879), (20, 0, 1336, 728));
        assert_eq!(t(20, 78, 2004, 1318), (0, 0, 1366, 728));
        let p = fit_place(Place { x: -1800, y: 40, w: 2004, h: 700, max: true }, (-1920, 0), (1920, 1040));
        assert_eq!((p.x, p.y, p.w, p.h, p.max), (-1920, 40, 1920, 700, true));
    }
}

pub fn refresh_hz() -> Option<u32> {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
    let h = hwnd();
    if h.0.is_null() {
        return None;
    }
    unsafe {
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(mon, &mut mi as *mut _ as *mut _).as_bool() {
            return None;
        }
        let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(windows::core::PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            return None;
        }
        (dm.dmDisplayFrequency > 1).then_some(dm.dmDisplayFrequency)
    }
}

fn hwnd() -> HWND {
    HWND(HWND_RAW.load(Ordering::Relaxed) as *mut _)
}

fn toggle_max() {
    let h = hwnd();
    if h.0.is_null() {
        return;
    }
    unsafe {
        let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
    }
}

fn frame_px(h: HWND) -> (i32, i32) {
    unsafe {
        let dpi = GetDpiForWindow(h);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad)
    }
}

fn post_max(on: bool) {
    let _ = slint::invoke_from_event_loop(move || {
        UI.with(|u| {
            if let Some(u) = u.borrow().as_ref().and_then(|w| w.upgrade()) {
                u.global::<Frame>().set_maximized(on);
            }
        })
    });
}

fn set_max_state(hover: bool, down: bool) {
    let changed = MAX_HOVER.swap(hover, Ordering::Relaxed) != hover;
    let changed = (MAX_DOWN.swap(down, Ordering::Relaxed) != down) || changed;
    if changed {
        let _ = slint::invoke_from_event_loop(move || {
            UI.with(|u| {
                if let Some(u) = u.borrow().as_ref().and_then(|w| w.upgrade()) {
                    let f = u.global::<Frame>();
                    f.set_max_hover(hover);
                    f.set_max_down(down);
                }
            })
        });
    }
}

static HEAD_HOVER: AtomicBool = AtomicBool::new(false);

fn set_head_hover(on: bool) {
    if HEAD_HOVER.swap(on, Ordering::Relaxed) != on {
        let _ = slint::invoke_from_event_loop(move || {
            UI.with(|u| {
                if let Some(u) = u.borrow().as_ref().and_then(|w| w.upgrade()) {
                    u.global::<VisStore>().set_head_hot(on);
                }
            })
        });
    }
}

unsafe fn over_side_head(h: HWND, l: LPARAM) -> bool {
    let mut p = lparam_point(l);
    let _ = ScreenToClient(h, &mut p);
    let mut rc = Default::default();
    let _ = GetClientRect(h, &mut rc);
    let scale = GetDpiForWindow(h) as f32 / 96.0;
    let (x, y) = (p.x as f32 / scale, p.y as f32 / scale);
    let w = rc.right as f32 / scale;
    SIDES.load(Ordering::Relaxed) > 0 && !STAGE.load(Ordering::Relaxed) && x >= w - PAD - SIDE_W && x < w - PAD && y < PAD + NOTCH_H
}

fn set_auto_cursor() {
    unsafe {
        if let Ok(c) = LoadCursorW(None, IDC_SIZEALL) {
            SetCursor(c);
        }
    }
}

unsafe fn auto_stop(h: HWND) {
    AUTO.store(false, Ordering::Relaxed);
    let _ = KillTimer(h, AUTO_TIMER);
    if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
        SetCursor(c);
    }
}

unsafe fn auto_tick(h: HWND) {
    let mut p = POINT::default();
    if GetCursorPos(&mut p).is_err() {
        return;
    }
    let mut c = p;
    let _ = ScreenToClient(h, &mut c);
    let scale = GetDpiForWindow(h) as f32 / 96.0;
    let (ax, ay) = (AUTO_X.load(Ordering::Relaxed) as i32, AUTO_Y.load(Ordering::Relaxed) as i32);
    let dy = (c.y - ay) as f32 / scale;
    let dx = (c.x - ax) as f32 / scale;
    if dx.abs() > 6.0 || dy.abs() > 6.0 {
        AUTO_DRAG.store(windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x04) < 0, Ordering::Relaxed);
    }
    let dead = 10.0;
    if dy.abs() <= dead {
        return;
    }
    let v = (dy.abs() - dead).powf(1.15) * 6.0 * dy.signum();
    let delta = (-v * 0.016 * 120.0 / 60.0).round().clamp(-1200.0, 1200.0) as i16;
    if delta == 0 {
        return;
    }
    let mut a = POINT { x: ax, y: ay };
    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut a);
    let l = ((a.y as u32 & 0xffff) << 16) | (a.x as u32 & 0xffff);
    let w = ((delta as u16 as u32) << 16) as usize | AUTO_WHEEL;
    let _ = PostMessageW(h, WM_MOUSEWHEEL, WPARAM(w), LPARAM(l as isize));
}

const AUTO_WHEEL: usize = 0x0080;

fn wheel_factor() -> f32 {
    let mut lines: u32 = 3;
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut u32 as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    let lines = if lines == 0 || lines > 100 { 3 } else { lines };
    lines as f32 * (100.0 / 3.0) / 60.0
}

fn post_click(x: f32, y: f32, right: bool) {
    let _ = slint::invoke_from_event_loop(move || {
        UI.with(|u| {
            if let Some(u) = u.borrow().as_ref().and_then(|w| w.upgrade()) {
                let f = u.global::<Frame>();
                f.set_click_x(x);
                f.set_click_y(y);
                f.set_click_right(right);
                f.set_click_seq(f.get_click_seq().wrapping_add(1));
            }
        })
    });
}

fn lparam_point(l: LPARAM) -> POINT {
    POINT { x: (l.0 & 0xffff) as i16 as i32, y: ((l.0 >> 16) & 0xffff) as i16 as i32 }
}

unsafe fn hit(h: HWND, l: LPARAM) -> u32 {
    if FULL.load(Ordering::Relaxed) {
        return HTCLIENT;
    }
    let mut p = lparam_point(l);
    let _ = ScreenToClient(h, &mut p);
    let mut rc = Default::default();
    let _ = GetClientRect(h, &mut rc);
    let scale = GetDpiForWindow(h) as f32 / 96.0;
    let (x, y) = (p.x as f32 / scale, p.y as f32 / scale);
    let (w, ht) = (rc.right as f32 / scale, rc.bottom as f32 / scale);
    let zoomed = IsZoomed(h).as_bool();

    if !zoomed {
        let (fx, fy) = frame_px(h);
        let (fx, fy) = ((fx as f32 / scale).min(PAD), (fy as f32 / scale).min(PAD));
        let corner = 16.0;
        let left = x < fx;
        let right = x >= w - fx;
        let top = y < fy.min(TOP_RESIZE);
        let bottom = y >= ht - fy;
        let near_l = x < corner;
        let near_r = x >= w - corner;
        let near_t = y < corner;
        let near_b = y >= ht - corner;
        if (top && near_l) || (left && near_t) {
            return HTTOPLEFT;
        }
        if (top && near_r) || (right && near_t) {
            return HTTOPRIGHT;
        }
        if (bottom && near_l) || (left && near_b) {
            return HTBOTTOMLEFT;
        }
        if (bottom && near_r) || (right && near_b) {
            return HTBOTTOMRIGHT;
        }
        if left {
            return HTLEFT;
        }
        if right {
            return HTRIGHT;
        }
        if top {
            return HTTOP;
        }
        if bottom {
            return HTBOTTOM;
        }
    }
    if y < BTN_H && x >= w - 3.0 * BTN_W {
        return if x >= w - 2.0 * BTN_W && x < w - BTN_W { HTMAXBUTTON } else { HTCLIENT };
    }
    if STAGE.load(Ordering::Relaxed) {
        return if y < BTN_H { HTCAPTION } else { HTCLIENT };
    }
    if y < PAD {
        return HTCAPTION;
    }
    if x >= PAD && x < PAD + LOGO_W && y < PAD + LOGO_H {
        return HTCAPTION;
    }
    let page_l = PAD + LOGO_W + PAD;
    if x >= PAD + LOGO_W && x < page_l {
        return HTCAPTION;
    }
    if x >= w - PAD - NOTCH_W && y < PAD + NOTCH_H {
        let (ax, ay) = (w - PAD - NOTCH_W + AVA_X, AVA_Y);
        if x >= ax && x < ax + AVA && y >= ay && y < ay + AVA {
            return HTCLIENT;
        }
        return HTCAPTION;
    }
    let sides = SIDES.load(Ordering::Relaxed) as f32;
    let page_r = w - PAD - sides * (SIDE_W + PAD);
    if x >= page_l && x < page_r && y < PAD + ROW_H {
        let (nx, ny) = (page_l + NAV_X, NAV_Y);
        let nw = NAV_W + if UPDATE_SHOWN.load(Ordering::Relaxed) { AVA + NAV_GAP } else { 0.0 };
        if x >= nx && x < nx + nw && y >= ny && y < ny + NAV_H {
            return HTCLIENT;
        }
        return HTCAPTION;
    }
    if sides > 0.0 && x >= w - PAD - SIDE_W && y < PAD + NOTCH_H {
        return HTCAPTION;
    }
    HTCLIENT
}

pub fn occluded() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, NULLREGION};
    let h = main_hwnd();
    if h.0.is_null() {
        return false;
    }
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let rgn = CreateRectRgn(r.left, r.top, r.right, r.bottom);
        let mut w = GetWindow(h, GW_HWNDPREV).unwrap_or_default();
        let mut empty = false;
        let mut n = 0;
        while !w.0.is_null() && n < 400 {
            n += 1;
            let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
            let see_through = ex & (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) != 0;
            if IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() && cloaked == 0 && !see_through {
                let mut o = RECT::default();
                if GetWindowRect(w, &mut o).is_ok() && o.right > o.left && o.bottom > o.top {
                    let cut = CreateRectRgn(o.left, o.top, o.right, o.bottom);
                    let k = CombineRgn(rgn, rgn, cut, RGN_DIFF);
                    let _ = DeleteObject(cut);
                    if k == NULLREGION {
                        empty = true;
                        break;
                    }
                }
            }
            w = GetWindow(w, GW_HWNDPREV).unwrap_or_default();
        }
        let _ = DeleteObject(rgn);
        empty
    }
}

fn taskbar_created() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(windows::core::w!("TaskbarButtonCreated")) })
}

pub fn main_hwnd() -> HWND {
    hwnd()
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != 0 && msg == taskbar_created() {
        crate::thumbbar::button_created(h);
    }
    if msg == WM_COMMAND && (wp.0 >> 16) & 0xffff == 0x1800 {
        crate::thumbbar::clicked((wp.0 & 0xffff) as u32);
        return LRESULT(0);
    }
    if AUTO.load(Ordering::Relaxed) && (msg == WM_KILLFOCUS || (msg == WM_SHOWWINDOW && wp.0 == 0) || (msg == WM_SIZE && wp.0 as u32 == SIZE_MINIMIZED)) {
        auto_stop(h);
    }
    match msg {
        WM_DPICHANGED if !FULL.load(Ordering::Relaxed) => {
            let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
            return crate::pip::dpi_changed(old, h, wp, lp);
        }
        WM_WINDOWPOSCHANGING => crate::pip::hold_pos(lp),
        WM_GETMINMAXINFO => {
            let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
            let r = CallWindowProcW(old, h, msg, wp, lp);
            use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
            if let Some((wa, _)) = monitor_rects(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)) {
                let dpi = GetDpiForWindow(h) as i32;
                let m = &mut *(lp.0 as *mut MINMAXINFO);
                m.ptMinTrackSize = POINT { x: (MIN_W * dpi / 96).min(wa.right - wa.left), y: (MIN_H * dpi / 96).min(wa.bottom - wa.top) };
            }
            return r;
        }
        WM_NCCALCSIZE => {
            if wp.0 != 0 && IsZoomed(h).as_bool() && !FULL.load(Ordering::Relaxed) {
                let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                let (fx, fy) = frame_px(h);
                p.rgrc[0].left += fx;
                p.rgrc[0].right -= fx;
                p.rgrc[0].top += fy;
                p.rgrc[0].bottom -= fy;
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            return LRESULT(hit(h, lp) as isize);
        }
        WM_NCACTIVATE => {
            return LRESULT(1);
        }
        WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => {
            return LRESULT(0);
        }
        WM_SETTEXT | WM_SETICON => {
            let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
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
        WM_SIZE => {
            post_max(wp.0 as u32 == SIZE_MAXIMIZED);
            let _ = slint::invoke_from_event_loop(crate::view_changed);
            if (wp.0 as u32 == SIZE_MAXIMIZED || wp.0 as u32 == SIZE_RESTORED) && !IN_MOVE.load(Ordering::Relaxed) {
                save_place();
            }
        }
        WM_MOVE if !IN_MOVE.load(Ordering::Relaxed) => save_place(),
        WM_ENTERSIZEMOVE => IN_MOVE.store(true, Ordering::Relaxed),
        WM_EXITSIZEMOVE => {
            IN_MOVE.store(false, Ordering::Relaxed);
            save_place();
        }
        WM_ACTIVATE if wp.0 & 0xffff != 0 => {
            crate::update::window_shown();
            let _ = slint::invoke_from_event_loop(unstick);
        }
        WM_SHOWWINDOW => {
            if wp.0 != 0 {
                crate::update::window_shown();
                let _ = slint::invoke_from_event_loop(unstick);
            }
            let _ = slint::invoke_from_event_loop(crate::view_changed);
        }
        WM_MBUTTONDOWN => {
            if AUTO.load(Ordering::Relaxed) {
                auto_stop(h);
            } else {
                let p = lparam_point(lp);
                AUTO_X.store(p.x as isize, Ordering::Relaxed);
                AUTO_Y.store(p.y as isize, Ordering::Relaxed);
                AUTO_DRAG.store(false, Ordering::Relaxed);
                AUTO.store(true, Ordering::Relaxed);
                let _ = SetTimer(h, AUTO_TIMER, 16, None);
                set_auto_cursor();
            }
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            if AUTO_DRAG.load(Ordering::Relaxed) {
                auto_stop(h);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
            let vk = (wp.0 & 0xffff) as u32;
            if (0x41..=0x5A).contains(&vk) && GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_MENU.0 as i32) >= 0 {
                let scan = ((lp.0 >> 16) & 0xff) as u32;
                let latin = (vk as u8 as char).to_ascii_lowercase();
                if layout_char(vk, scan, None).map(|c| c.to_lowercase().next() != Some(latin)).unwrap_or(true) {
                    let letter = if GetKeyState(VK_SHIFT.0 as i32) < 0 { latin.to_ascii_uppercase() } else { latin }.to_string();
                    let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
                    let r = CallWindowProcW(old, h, msg, wp, lp);
                    let _ = slint::invoke_from_event_loop(move || {
                        UI.with(|u| {
                            if let Some(u) = u.borrow().as_ref().and_then(|w| w.upgrade()) {
                                let w = u.window();
                                w.dispatch_event(slint::platform::WindowEvent::KeyPressed { text: letter.as_str().into() });
                                w.dispatch_event(slint::platform::WindowEvent::KeyReleased { text: letter.as_str().into() });
                            }
                        })
                    });
                    return r;
                }
            }
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN if AUTO.load(Ordering::Relaxed) => {
            auto_stop(h);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let p = lparam_point(lp);
            let scale = GetDpiForWindow(h) as f32 / 96.0;
            post_click(p.x as f32 / scale, p.y as f32 / scale, msg == WM_RBUTTONDOWN);
        }
        WM_MOUSEWHEEL => {
            let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
            if wp.0 & AUTO_WHEEL != 0 {
                return CallWindowProcW(old, h, msg, WPARAM(wp.0 & !AUTO_WHEEL), lp);
            }
            let delta = ((wp.0 >> 16) & 0xffff) as u16 as i16 as f32;
            let scaled = (delta * wheel_factor()).round().clamp(-32000.0, 32000.0) as i16;
            let w = ((scaled as u16 as usize) << 16) | (wp.0 & 0xffff);
            return CallWindowProcW(old, h, msg, WPARAM(w), lp);
        }
        WM_SETCURSOR if AUTO.load(Ordering::Relaxed) => {
            set_auto_cursor();
            return LRESULT(1);
        }
        WM_TIMER if wp.0 == AUTO_TIMER => {
            auto_tick(h);
            return LRESULT(0);
        }
        WM_NCMOUSEMOVE => {
            let on = wp.0 as u32 == HTMAXBUTTON;
            let head = wp.0 as u32 == HTCAPTION && over_side_head(h, lp);
            set_head_hover(head);
            if on || head {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
            }
            set_max_state(on, on && MAX_DOWN.load(Ordering::Relaxed));
        }
        WM_NCMOUSELEAVE | WM_MOUSEMOVE => {
            set_max_state(false, false);
            set_head_hover(false);
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => {
            set_max_state(true, true);
            return LRESULT(0);
        }
        WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
            let was = MAX_DOWN.load(Ordering::Relaxed);
            set_max_state(true, false);
            if was {
                toggle_max();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Ordering::Relaxed));
    CallWindowProcW(old, h, msg, wp, lp)
}

use crate::engine::Place;

static PENDING: std::sync::Mutex<Option<Place>> = std::sync::Mutex::new(None);

fn wp_empty() -> WINDOWPLACEMENT {
    WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() }
}

pub fn placement_of(h: HWND) -> Option<Place> {
    let mut wp = wp_empty();
    unsafe {
        GetWindowPlacement(h, &mut wp).ok()?;
        let iconic = IsIconic(h).as_bool();
        let max = IsZoomed(h).as_bool() || (iconic && wp.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0);
        let mut r = wp.rcNormalPosition;
        if !iconic && !max {
            use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
            let mut wr = Default::default();
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetWindowRect(h, &mut wr).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                let (dx, dy) = (mi.rcWork.left - mi.rcMonitor.left, mi.rcWork.top - mi.rcMonitor.top);
                r = windows::Win32::Foundation::RECT { left: wr.left - dx, top: wr.top - dy, right: wr.right - dx, bottom: wr.bottom - dy };
            }
        }
        Some(Place { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, max })
    }
}

pub fn placement() -> Option<Place> {
    let h = hwnd();
    if h.0.is_null() || !unsafe { IsWindowVisible(h) }.as_bool() {
        return None;
    }
    placement_of(h)
}

pub fn show_at(h: HWND, place: Option<Place>) {
    unsafe {
        match place {
            Some(p) => {
                let mut wp = wp_empty();
                let _ = GetWindowPlacement(h, &mut wp);
                wp.flags = WINDOWPLACEMENT_FLAGS(0);
                wp.rcNormalPosition = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.h };
                wp.showCmd = (if p.max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL }).0 as u32;
                let _ = SetWindowPlacement(h, &wp);
            }
            None => {
                let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
            }
        }
    }
    bring_forward(h);
}

pub fn bring_forward(h: HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    if std::env::var_os("HYPERION_DEV_NOFOCUS").is_some() {
        unsafe {
            let _ = SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        return;
    }
    unsafe {
        let fg = GetForegroundWindow();
        let me = GetCurrentThreadId();
        let other = if fg.0.is_null() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let attached = other != 0 && other != me && AttachThreadInput(me, other, true).as_bool();
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        if attached {
            let _ = AttachThreadInput(me, other, false);
        }
    }
}

static IN_MOVE: AtomicBool = AtomicBool::new(false);

fn place_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("window.txt"))
}

static PLACE_READY: AtomicBool = AtomicBool::new(false);

fn dev_run() -> bool {
    static DEV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DEV.get_or_init(|| std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("HYPERION_")))
}

pub fn save_place() {
    if !PLACE_READY.load(Ordering::Relaxed) || dev_run() {
        return;
    }
    if FULL.load(Ordering::Relaxed) {
        return;
    }
    let (Some(p), Some(f)) = (placement(), place_file()) else { return };
    if p.w >= 400 && p.h >= 300 && on_screen(&p) {
        let _ = std::fs::write(f, format!("{},{},{},{},{}", p.x, p.y, p.w, p.h, p.max as i32));
    }
}

pub fn saved_place() -> Option<Place> {
    let s = std::fs::read_to_string(place_file()?).ok()?;
    let v: Vec<i32> = s.trim().split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [x, y, w, h, max] = v[..] else { return None };
    let p = Place { x, y, w, h, max: max != 0 };
    (p.w >= 400 && p.h >= 300 && on_screen(&p)).then(|| fitted(p))
}

fn on_screen(p: &Place) -> bool {
    use windows::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL};
    let top = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + 40 };
    !unsafe { MonitorFromRect(&top, MONITOR_DEFAULTTONULL) }.is_invalid()
}

pub fn place_hidden(p: Place) {
    let h = hwnd();
    if h.0.is_null() {
        *PENDING.lock().unwrap() = Some(p);
        return;
    }
    let mut wp = wp_empty();
    unsafe {
        let _ = GetWindowPlacement(h, &mut wp);
        wp.flags = WINDOWPLACEMENT_FLAGS(0);
        wp.rcNormalPosition = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.h };
        wp.showCmd = if IsWindowVisible(h).as_bool() { SW_SHOWNORMAL.0 as u32 } else { SW_HIDE.0 as u32 };
        let _ = SetWindowPlacement(h, &wp);
    }
}

pub fn unstick() {
    let h = hwnd();
    if h.0.is_null() {
        return;
    }
    let mut wp = wp_empty();
    unsafe {
        let mut r = windows::Win32::Foundation::RECT::default();
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() || r.left > -30000 {
            return;
        }
        let _ = GetWindowPlacement(h, &mut wp);
        let was = wp.rcNormalPosition;
        wp.flags = WINDOWPLACEMENT_FLAGS(0);
        let p = saved_place().unwrap_or_else(|| fitted(Place { x: 80, y: 80, w: 1336, h: 879, max: false }));
        wp.rcNormalPosition = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.h };
        wp.showCmd = (if p.max { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL }).0 as u32;
        let ok = SetWindowPlacement(h, &wp).is_ok();
        crate::log(&format!("окно застряло за экраном ({}, {}, обычное {}, {}), возвращено: {p:?}, {ok}", r.left, r.top, was.left, was.top));
    }
}

pub fn after_show(p: Option<Place>) {
    let h = hwnd();
    if h.0.is_null() {
        return;
    }
    if let Some(p) = p {
        unsafe {
            use windows::Win32::Graphics::Gdi::{MonitorFromRect, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
            let target = windows::Win32::Foundation::RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.h };
            let other_monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) != MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST);
            if p.max && IsZoomed(h).as_bool() && other_monitor {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            if p.max && !IsZoomed(h).as_bool() {
                use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
                let on: i32 = 1;
                let off: i32 = 0;
                let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const i32 as *const _, 4);
                let _ = ShowWindow(h, SW_MAXIMIZE);
                let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const i32 as *const _, 4);
            } else if !p.max && IsZoomed(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
        }
    }
    bring_forward(h);
}

fn layout_char(vk: u32, scan: u32, hkl: Option<windows::Win32::UI::Input::KeyboardAndMouse::HKL>) -> Option<char> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, ToUnicodeEx};
    let hkl = hkl.unwrap_or_else(|| unsafe { GetKeyboardLayout(0) });
    let keys = [0u8; 256];
    let mut buf = [0u16; 8];
    let n = unsafe { ToUnicodeEx(vk, scan, &keys, &mut buf, 4, hkl) };
    if n == 1 {
        char::from_u32(buf[0] as u32)
    } else {
        None
    }
}

#[cfg(test)]
mod layout_tests {
    use super::layout_char;
    use windows::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC};

    #[test]
    fn letter_of_v_key() {
        let scan = unsafe { MapVirtualKeyW(0x56, MAPVK_VK_TO_VSC) };
        let c = layout_char(0x56, scan, None);
        assert!(c.is_some(), "клавиша V ничего не печатает");
        assert!(matches!(c, Some('v') | Some('V') | Some('м') | Some('М')), "{c:?}");
    }
}
