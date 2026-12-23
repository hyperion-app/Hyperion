// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::{AppWindow, LogoStore, Store};
use slint::ComponentHandle;
use std::cell::RefCell;
use crate::logo_intro::{idle_path, smooth, Intro, IDLE_LINE};
use std::f32::consts::PI;
use std::time::{Duration, Instant};

const WAVE_REST: &str = "M42 100C64 78 82 80 100 100S136 122 158 100";

#[derive(Clone, Copy)]
pub enum Why {
    Start,
    Window,
    Page,
}

struct Anim {
    ui: Option<slint::Weak<AppWindow>>,
    fast: slint::Timer,
    slow: slint::Timer,
    slow_ms: u64,
    last: Instant,
    epoch: Instant,
    intro: Option<Intro>,
    ph1: f32,
    band_t: f32,
    lite: bool,
    lite_try: Option<Instant>,
}

thread_local! {
    static AN: RefCell<Anim> = RefCell::new(Anim {
        ui: None,
        fast: slint::Timer::default(),
        slow: slint::Timer::default(),
        slow_ms: 0,
        last: Instant::now(),
        epoch: Instant::now(),
        intro: None,
        ph1: 0.0,
        band_t: 0.0,
        lite: false,
        lite_try: None,
    });
}

pub fn init(ui: &AppWindow) {
    AN.with(|a| a.borrow_mut().ui = Some(ui.as_weak()));
    ui.global::<LogoStore>().on_page_wait(|| intro(Why::Page));
    ui.global::<LogoStore>().on_skip(|| {
        AN.with(|a| {
            if let Some(i) = a.borrow_mut().intro.as_mut() {
                i.skip();
            }
        })
    });
}

fn ms(a: &Anim) -> f32 {
    a.epoch.elapsed().as_secs_f32() * 1000.0
}

pub fn intro(why: Why) {
    AN.with(|a| {
        let mut a = a.borrow_mut();
        let fresh = !matches!(&a.intro, Some(i) if !i.leaving());
        if fresh {
            let now = ms(&a);
            a.intro = Some(Intro::new(now));
        }
        if let Some(i) = a.intro.as_mut() {
            match why {
                Why::Start => i.start = true,
                Why::Window => i.window = true,
                Why::Page => i.page = true,
            }
        }
    });
    if let Some(u) = ui() {
        let l = u.global::<LogoStore>();
        AN.with(|a| {
            if let Some(i) = &a.borrow().intro {
                l.set_splash_on(i.start || i.window);
                l.set_cover(i.start || i.window);
                l.set_page_on(i.page);
                l.set_page_hold(i.page);
            }
        });
        tick_intro(&u);
    }
    AN.with(|a| {
        let a = a.borrow();
        if !a.fast.running() {
            a.fast.start(slint::TimerMode::Repeated, Duration::from_millis(16), || {
                if let Some(u) = ui() {
                    tick_intro(&u);
                }
            });
        }
    });
}

pub fn poll(u: &AppWindow) {
    let w = u.window();
    let shown = w.is_visible() && !w.is_minimized() && !crate::vis::unseen();
    let want = false;
    let retry = AN.with(|a| {
        let mut a = a.borrow_mut();
        let changed = a.lite != want;
        a.lite = want;
        let stale = want && !crate::vis::running() && a.lite_try.map(|t| t.elapsed() > Duration::from_secs(10)).unwrap_or(true);
        if changed || stale {
            a.lite_try = Some(Instant::now());
        }
        changed || stale
    });
    if retry {
        crate::vis::set_lite(want);
    }
    if shown {
        let ms = if u.global::<Store>().get_p_playing() { 16 } else { 33 };
        AN.with(|a| {
            let mut a = a.borrow_mut();
            if !a.slow.running() || a.slow_ms != ms {
                if !a.slow.running() {
                    a.last = Instant::now();
                }
                a.slow_ms = ms;
                a.slow.start(slint::TimerMode::Repeated, Duration::from_millis(ms), || {
                    if let Some(u) = ui() {
                        tick_idle(&u);
                    }
                });
            }
        });
    }
}

fn ui() -> Option<AppWindow> {
    AN.with(|a| a.borrow().ui.as_ref().and_then(|w| w.upgrade()))
}

fn tick_idle(u: &AppWindow) {
    let l = u.global::<LogoStore>();
    let w = u.window();
    let shown = w.is_visible() && !w.is_minimized();
    let now = Instant::now();
    if !shown {
        l.set_wave(WAVE_REST.into());
        l.set_wave_line(1.0);
        AN.with(|a| a.borrow().slow.stop());
        return;
    }
    if crate::vis::unseen() {
        AN.with(|a| a.borrow().slow.stop());
        return;
    }
    let (ph, bt) = AN.with(|a| {
        let mut a = a.borrow_mut();
        let dt = now.duration_since(a.last).as_secs_f32().min(0.1);
        a.last = now;
        a.ph1 += dt * 4.7;
        a.band_t = (a.band_t + dt) % 1800.0;
        (a.ph1, a.band_t)
    });
    l.set_wave(idle_path(ph).into());
    l.set_wave_line(IDLE_LINE);
    let s = u.global::<Store>();
    #[cfg(feature = "prof")]
    let eq = !crate::prof::FREEZE_EQ.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "prof"))]
    let eq = true;
    if s.get_p_playing() {
        if eq {
            s.set_eq_t(bt);
        }
        crate::with(|st| crate::tick_position(st));
    }
    let [a, b, c] = band_paths(bt);
    l.set_band_a(a.into());
    l.set_band_b(b.into());
    l.set_band_c(c.into());
}

fn band_paths(t: f32) -> [String; 3] {
    const L: [(f32, f32, f32, f32, f32); 3] = [(150.0, 13.0, 18.0, 0.0, 0.0), (110.0, 9.0, -12.0, 3.0, 1.7), (84.0, 6.0, 26.0, -4.0, 4.1)];
    L.map(|(period, amp, speed, dy, ph0)| {
        let pts: Vec<(f32, f32)> = (0..=25)
            .map(|i| {
                let x = 104.0 + i as f32 * 8.0;
                (x, 112.0 + dy + amp * (2.0 * PI * (x - speed * t) / period + ph0).sin())
            })
            .collect();
        smooth(&pts)
    })
}

fn tick_intro(u: &AppWindow) {
    let l = u.global::<LogoStore>();
    let s = u.global::<Store>();
    let w = u.window();
    let shown = w.is_visible() && !w.is_minimized();
    let ready = s.get_ready();
    let page_ready = !(s.get_page() == "detail" && s.get_loading() && s.get_d_title().is_empty());
    let frame = AN.with(|a| {
        let mut a = a.borrow_mut();
        let now = ms(&a);
        let i = a.intro.as_mut()?;
        let f = i.step(now, ready, page_ready);
        Some((f, i.blocking(), i.waiting()))
    });
    match frame {
        Some((f, block, wait)) => {
            l.set_i_block(block && !f.end);
            l.set_i_wait(wait && !f.end);
            if f.leaving {
                l.set_cover(false);
                l.set_page_hold(false);
            }
            if f.end {
                l.set_i_sticks("".into());
                l.set_i_alpha(0.0);
                l.set_i_text(0.0);
                l.set_splash_on(false);
                l.set_page_on(false);
                AN.with(|a| {
                    let mut a = a.borrow_mut();
                    a.intro = None;
                    a.fast.stop();
                });
            } else if shown || f.leaving {
                l.set_i_sticks(f.sticks.into());
                l.set_i_wave(f.wave.into());
                l.set_i_angle(f.angle);
                l.set_i_scale(f.scale);
                l.set_i_alpha(f.alpha);
                l.set_i_text(f.text);
                l.set_i_leaving(f.leaving);
            }
        }
        None => {
            l.set_i_block(false);
            l.set_i_wait(false);
            AN.with(|a| a.borrow().fast.stop());
        }
    }
}
