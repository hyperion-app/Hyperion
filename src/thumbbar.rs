// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList, THBF_ENABLED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, SM_CXSMICON};

use crate::icons::{self, Kind};
use crate::tr;

pub const PREV: u32 = 1;
pub const TOGGLE: u32 = 2;
pub const NEXT: u32 = 3;

struct State {
    list: Option<ITaskbarList3>,
    added: bool,
    playing: bool,
    icons: Option<(u32, [isize; 4])>,
    click: Option<Box<dyn Fn(u32)>>,
}

thread_local! {
    static ST: RefCell<State> = const { RefCell::new(State { list: None, added: false, playing: false, icons: None, click: None }) };
}

pub fn on_click(f: impl Fn(u32) + 'static) {
    ST.with(|s| s.borrow_mut().click = Some(Box::new(f)));
}

pub fn clicked(id: u32) {
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        let f = ST.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.click.take()));
        if let Some(f) = f {
            f(id);
            ST.with(|s| {
                if let Ok(mut s) = s.try_borrow_mut() {
                    s.click = Some(f);
                }
            });
        }
    });
}

pub fn button_created(h: HWND) {
    ST.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.added = false;
            s.list = None;
        }
    });
    add(h);
}

fn tip(text: &str) -> [u16; 260] {
    let mut t = [0u16; 260];
    for (i, c) in text.encode_utf16().take(259).enumerate() {
        t[i] = c;
    }
    t
}

fn icon(kind: Kind, px: u32) -> isize {
    crate::logo::hicon(&icons::render(kind, px, [0xff, 0xff, 0xff])).map(|h| h.0 as isize).unwrap_or(0)
}

fn icons_for(s: &mut State, h: HWND) -> [isize; 4] {
    let dpi = unsafe { GetDpiForWindow(h) }.max(96);
    let px = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
    if let Some((p, ic)) = s.icons {
        if p == px {
            return ic;
        }
        for i in ic {
            unsafe {
                let _ = DestroyIcon(HICON(i as *mut _));
            }
        }
    }
    let ic = [icon(Kind::Prev, px), icon(Kind::Play, px), icon(Kind::Pause, px), icon(Kind::Next, px)];
    s.icons = Some((px, ic));
    ic
}

fn buttons(ic: [isize; 4], playing: bool) -> [THUMBBUTTON; 3] {
    let b = |id: u32, icon: isize, text: &str| THUMBBUTTON {
        dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
        iId: id,
        hIcon: HICON(icon as *mut _),
        szTip: tip(text),
        dwFlags: THBF_ENABLED,
        ..Default::default()
    };
    [
        b(PREV, ic[0], &tr!("Предыдущий трек")),
        if playing { b(TOGGLE, ic[2], &tr!("Пауза")) } else { b(TOGGLE, ic[1], &tr!("Играть")) },
        b(NEXT, ic[3], &tr!("Следующий трек")),
    ]
}

fn list(s: &mut State) -> Option<ITaskbarList3> {
    if s.list.is_none() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let l: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            l.HrInit().ok()?;
            s.list = Some(l);
        }
    }
    s.list.clone()
}

fn prepare(h: HWND, need_new: bool) -> Option<(ITaskbarList3, [THUMBBUTTON; 3])> {
    ST.with(|s| {
        let mut s = s.try_borrow_mut().ok()?;
        if need_new && s.added {
            return None;
        }
        if !need_new && !s.added {
            return None;
        }
        let l = list(&mut s)?;
        let ic = icons_for(&mut s, h);
        Some((l, buttons(ic, s.playing)))
    })
}

pub fn add(h: HWND) {
    if h.0.is_null() {
        return;
    }
    let raw = h.0 as isize;
    slint::Timer::single_shot(std::time::Duration::ZERO, move || add_now(HWND(raw as *mut _)));
}

fn add_now(h: HWND) {
    let Some((l, b)) = prepare(h, true) else { return };
    match unsafe { l.ThumbBarAddButtons(h, &b) } {
        Ok(()) => {
            ST.with(|s| {
                if let Ok(mut s) = s.try_borrow_mut() {
                    s.added = true;
                }
            });
            crate::log("кнопки миниатюры на панели задач добавлены");
        }
        Err(e) => crate::log(&format!("кнопки миниатюры: {e}")),
    }
}

pub fn refresh(h: HWND) {
    if h.0.is_null() {
        return;
    }
    let raw = h.0 as isize;
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        let h = HWND(raw as *mut _);
        let Some((l, b)) = prepare(h, false) else { return };
        let _ = unsafe { l.ThumbBarUpdateButtons(h, &b) };
    });
}

pub fn set_playing(h: HWND, playing: bool) {
    let changed = ST.with(|s| match s.try_borrow_mut() {
        Ok(mut s) if s.playing != playing => {
            s.playing = playing;
            true
        }
        _ => false,
    });
    if !changed || h.0.is_null() {
        return;
    }
    let raw = h.0 as isize;
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        let h = HWND(raw as *mut _);
        let Some((l, b)) = prepare(h, false) else { return };
        let _ = unsafe { l.ThumbBarUpdateButtons(h, &b) };
    });
}
