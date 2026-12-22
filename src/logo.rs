// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use tiny_skia::{Color, FillRule, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, Point, SpreadMode, Stroke, Transform};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{CreateIcon, DestroyIcon, SendMessageW, HICON, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, WM_SETICON};

use crate::images::Rgba;

pub type Rgb = [u8; 3];
pub type Wave = (Rgb, Rgb);
pub const BRAND: Wave = ([0x35, 0xb6, 0xff], [0x8d, 0xf0, 0xff]);

struct State {
    wave: Wave,
    win: Option<(isize, u32, Wave, [isize; 2])>,
    tray: Option<tray_icon::TrayIcon>,
    tray_wave: Option<Wave>,
}

thread_local! {
    static ST: RefCell<State> = const { RefCell::new(State { wave: BRAND, win: None, tray: None, tray_wave: None }) };
}

pub fn wave() -> Wave {
    ST.with(|s| s.borrow().wave)
}

pub fn set_wave(w: Wave) -> bool {
    ST.with(|s| {
        let mut s = s.borrow_mut();
        let changed = s.wave != w;
        s.wave = w;
        changed
    })
}

pub fn render(px: u32, plate: bool, wave: Wave) -> Rgba {
    let px = px.max(1);
    let Some(mut pm) = Pixmap::new(px, px) else { return Rgba { w: 1, h: 1, px: vec![0; 4] } };
    let mut ts = Transform::from_scale(px as f32 / 200.0, px as f32 / 200.0);
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    if plate {
        if let Some(p) = rounded_square(200.0, 45.0) {
            paint.set_color_rgba8(0x08, 0x13, 0x1f, 0xff);
            pm.fill_path(&p, &paint, FillRule::Winding, ts, None);
        }
        ts = ts.pre_translate(30.0, 30.0).pre_scale(0.7, 0.7);
    }
    let mut pb = PathBuilder::new();
    pb.move_to(42.0, 100.0);
    pb.cubic_to(64.0, 78.0, 82.0, 80.0, 100.0, 100.0);
    pb.cubic_to(118.0, 120.0, 136.0, 122.0, 158.0, 100.0);
    let c = |c: Rgb| Color::from_rgba8(c[0], c[1], c[2], 0xff);
    if let (Some(p), Some(sh)) = (
        pb.finish(),
        LinearGradient::new(Point::from_xy(50.0, 0.0), Point::from_xy(150.0, 0.0), vec![GradientStop::new(0.0, c(wave.0)), GradientStop::new(1.0, c(wave.1))], SpreadMode::Pad, Transform::identity()),
    ) {
        paint.shader = sh;
        pm.stroke_path(&p, &paint, &Stroke { width: 30.0, line_cap: LineCap::Butt, ..Stroke::default() }, ts, None);
    }
    let mut pb = PathBuilder::new();
    for (p, q) in [((42.0, 32.0), (42.0, 168.0)), ((158.0, 32.0), (158.0, 168.0))] {
        stick(&mut pb, p, q, 30.0, (100.0, 100.0));
    }
    if let Some(p) = pb.finish() {
        paint.set_color_rgba8(0xee, 0xf7, 0xff, 0xff);
        pm.fill_path(&p, &paint, FillRule::Winding, ts, None);
    }
    Rgba { w: px, h: px, px: pm.take_demultiplied() }
}

fn stick_pts(p: (f32, f32), q: (f32, f32), w: f32, toward: (f32, f32)) -> Vec<[(f32, f32); 3]> {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-6);
    let d = (dx / len, dy / len);
    let h = w / 2.0;
    let mid = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
    let mut n = (-d.1, d.0);
    if n.0 * (toward.0 - mid.0) + n.1 * (toward.1 - mid.1) < 0.0 {
        n = (-n.0, -n.1);
    }
    let at = |o: (f32, f32), a: f32, b: f32| (o.0 + n.0 * a + d.0 * b, o.1 + n.1 * a + d.1 * b);
    let k = h * 0.552_284_8;
    let line = |e: (f32, f32)| [e, e, e];
    vec![
        line(at(p, h, -h)),
        line(at(q, h, h)),
        line(at(q, 0.0, h)),
        [at(q, -k, h), at(q, -h, k), at(q, -h, 0.0)],
        line(at(p, -h, 0.0)),
        [at(p, -h, -k), at(p, -k, -h), at(p, 0.0, -h)],
    ]
}

fn stick(pb: &mut PathBuilder, p: (f32, f32), q: (f32, f32), w: f32, toward: (f32, f32)) {
    let v = stick_pts(p, q, w, toward);
    pb.move_to(v[0][0].0, v[0][0].1);
    for s in &v[1..] {
        if s[0] == s[2] && s[1] == s[2] {
            pb.line_to(s[2].0, s[2].1);
        } else {
            pb.cubic_to(s[0].0, s[0].1, s[1].0, s[1].1, s[2].0, s[2].1);
        }
    }
    pb.close();
}

pub fn stick_d(out: &mut String, p: (f32, f32), q: (f32, f32), w: f32, toward: (f32, f32)) {
    use std::fmt::Write as _;
    let v = stick_pts(p, q, w, toward);
    let _ = write!(out, "M{:.2} {:.2}", v[0][0].0, v[0][0].1);
    for s in &v[1..] {
        if s[0] == s[2] && s[1] == s[2] {
            let _ = write!(out, "L{:.2} {:.2}", s[2].0, s[2].1);
        } else {
            let _ = write!(out, "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}", s[0].0, s[0].1, s[1].0, s[1].1, s[2].0, s[2].1);
        }
    }
    out.push('Z');
}

fn rounded_square(n: f32, r: f32) -> Option<tiny_skia::Path> {
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(r, 0.0);
    pb.line_to(n - r, 0.0);
    pb.cubic_to(n - r + k, 0.0, n, r - k, n, r);
    pb.line_to(n, n - r);
    pb.cubic_to(n, n - r + k, n - r + k, n, n - r, n);
    pb.line_to(r, n);
    pb.cubic_to(r - k, n, 0.0, n - r + k, 0.0, n - r);
    pb.line_to(0.0, r);
    pb.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
    pb.close();
    pb.finish()
}

pub fn tray_image() -> Option<tray_icon::Icon> {
    let px = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) }.max(16) as u32;
    let r = render(px, true, wave());
    tray_icon::Icon::from_rgba(r.px, r.w, r.h).ok()
}

pub fn set_tray(t: tray_icon::TrayIcon) {
    ST.with(|s| {
        let mut s = s.borrow_mut();
        s.tray_wave = Some(s.wave);
        s.tray = Some(t);
    });
}

pub fn update_tray() {
    let Some((tray, w)) = ST.with(|s| {
        let s = s.borrow();
        let t = s.tray.clone()?;
        (s.tray_wave != Some(s.wave)).then_some((t, s.wave))
    }) else {
        return;
    };
    if let Some(i) = tray_image() {
        let _ = tray.set_icon(Some(i));
    }
    ST.with(|s| s.borrow_mut().tray_wave = Some(w));
}

pub fn update_window(w: &slint::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = w.window_handle();
    let Ok(h) = handle.window_handle() else { return };
    let RawWindowHandle::Win32(h) = h.as_raw() else { return };
    let hwnd = HWND(h.hwnd.get() as *mut _);
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        return;
    }
    let wave = wave();
    let raw = hwnd.0 as isize;
    if ST.with(|s| matches!(s.borrow().win, Some((h, d, c, _)) if h == raw && d == dpi && c == wave)) {
        return;
    }
    let big = unsafe { GetSystemMetricsForDpi(SM_CXICON, dpi) }.max(16) as u32;
    let small = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
    let (Some(hb), Some(hs)) = (hicon(&render(big, true, wave)), hicon(&render(small, true, wave))) else { return };
    unsafe {
        SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(hb.0 as isize));
        SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(hs.0 as isize));
        use windows::Win32::UI::WindowsAndMessaging::{SetClassLongPtrW, GCLP_HICON, GCLP_HICONSM};
        SetClassLongPtrW(hwnd, GCLP_HICON, hb.0 as isize);
        SetClassLongPtrW(hwnd, GCLP_HICONSM, hs.0 as isize);
    }
    let old = ST.with(|s| s.borrow_mut().win.replace((raw, dpi, wave, [hb.0 as isize, hs.0 as isize])));
    if let Some((_, _, _, old)) = old {
        for i in old {
            unsafe {
                let _ = DestroyIcon(HICON(i as *mut _));
            }
        }
    }
}

pub fn hicon(r: &Rgba) -> Option<HICON> {
    let bgra: Vec<u8> = r.px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    let mask = vec![0u8; r.w.div_ceil(16) as usize * 2 * r.h as usize];
    unsafe { CreateIcon(HINSTANCE::default(), r.w as i32, r.h as i32, 1, 32, mask.as_ptr(), bgra.as_ptr()).ok() }
}
