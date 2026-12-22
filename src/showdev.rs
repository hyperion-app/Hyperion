// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::AppWindow;
use slint::ComponentHandle;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static T: slint::Timer = slint::Timer::default();
}
static PREV_FG: AtomicIsize = AtomicIsize::new(0);

fn cycles() -> Option<u32> {
    static N: OnceLock<Option<u32>> = OnceLock::new();
    *N.get_or_init(|| std::env::var("HYPERION_DEV_SHOW").ok()?.parse().ok().filter(|&n| n > 0))
}

pub fn on() -> bool {
    cycles().is_some()
}

pub fn trim_ticks() -> u32 {
    if on() {
        4
    } else {
        60
    }
}

fn line(what: &str) {
    let (ws, commit) = crate::pip::dev::memory();
    let (n, mb) = crate::with(|st| (st.imgs.len(), st.imgs_bytes as f64 / 1048576.0));
    static F0: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let f1 = crate::sys::FRAMES.load(Ordering::Relaxed);
    let f = f1 - F0.swap(f1, Ordering::Relaxed);
    crate::log(&format!("замер показа окна: {what}: частный рабочий набор {ws:.1} МБ, выделено {commit:.1} МБ, кадров окна {f}, картинок в кэше {n} ({mb:.1} МБ)"));
}

fn place() {
    let (x0, y0) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    crate::frame::place_hidden(crate::engine::Place { x: x0 - 3000, y: y0 + 50, w: 1600, h: 1000, max: false });
}

fn hwnd(u: &AppWindow) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = u.window().window_handle();
    let h = handle.window_handle().ok()?;
    match h.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn show(u: &AppWindow) {
    PREV_FG.store(unsafe { GetForegroundWindow() }.0 as isize, Ordering::Relaxed);
    place();
    crate::show_with(&u.as_weak(), false);
    let Some(h) = hwnd(u) else { return };
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let ex = (ex | WS_EX_TOOLWINDOW.0 as isize | WS_EX_NOACTIVATE.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        let _ = SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let prev = PREV_FG.load(Ordering::Relaxed);
        if prev != 0 && GetForegroundWindow() == h {
            let _ = SetForegroundWindow(HWND(prev as *mut _));
        }
    }
}

pub fn hide(u: &AppWindow) {
    crate::with(|st| {
        if crate::vis_open(st) {
            crate::vis_enable(st, false);
        }
    });
    let _ = u.hide();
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
                if wait == 50 {
                    if u.window().is_visible() {
                        hide(&u);
                    }
                    crate::log(&format!("замер показа окна: {n} циклов (показано 3 с за левым краем экрана, спрятано 4 с)"));
                } else if wait == 0 {
                    line("до первого показа");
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
            let report = i == 0 || (i + 1) % 10 == 0 || i + 1 == n;
            if k == 0 {
                show(&u);
            } else if k == 29 && report {
                line(&format!("цикл {}, показано", i + 1));
            } else if k == 30 {
                hide(&u);
            }
            k += 1;
            if k == 70 {
                k = 0;
                i += 1;
                if report {
                    line(&format!("цикл {i}, спрятано"));
                }
            }
        });
    });
}
