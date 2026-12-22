// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::f32::consts::PI;
use std::fmt::Write as _;

pub const AMP: f32 = 15.8;

const APPEAR: f32 = 400.0;
const SPLIT: f32 = 950.0;
const TURN: f32 = 880.0;
const SPLIT_AT: f32 = APPEAR * 0.7;
const TURN_AT: f32 = SPLIT_AT + SPLIT * 0.6;
const TURNED: f32 = TURN_AT + TURN;
const TEXT_AT: f32 = TURN_AT + TURN * 0.6;
const TEXT: f32 = 880.0;
pub const SHAPED: f32 = if TEXT_AT + TEXT > TURNED { TEXT_AT + TEXT } else { TURNED };
const RUN: f32 = 0.011 / 1.7;
const LEAVE_SLOW: f32 = 450.0;
const LEAVE: f32 = 320.0;
const PAGE_RATE: f32 = 1.7;
const SKIP: f32 = 250.0;
const MAX_DT: f32 = 64.0;

pub struct Frame {
    pub sticks: String,
    pub wave: String,
    pub angle: f32,
    pub scale: f32,
    pub alpha: f32,
    pub text: f32,
    pub leaving: bool,
    pub end: bool,
}

pub struct Intro {
    pub start: bool,
    pub window: bool,
    pub page: bool,
    now: f32,
    t: f32,
    skipped: Option<f32>,
    waited: bool,
    leave: Option<(f32, f32)>,
}

impl Intro {
    pub fn new(now: f32) -> Intro {
        Intro { start: false, window: false, page: false, now, t: 0.0, skipped: None, waited: false, leave: None }
    }

    fn splash(&self) -> bool {
        self.start || self.window
    }

    pub fn leaving(&self) -> bool {
        self.leave.is_some()
    }

    #[allow(dead_code)]
    pub fn at(&self) -> f32 {
        self.t
    }

    pub fn skip(&mut self) {
        if self.splash() && self.leave.is_none() && self.t < SHAPED && self.skipped.is_none() {
            self.skipped = Some(((SHAPED - self.t) / SKIP).max(1.0));
        }
    }

    pub fn blocking(&self) -> bool {
        self.splash() && if self.leave.is_some() { !self.waited } else { self.t < SHAPED }
    }

    pub fn waiting(&self) -> bool {
        self.splash() && self.waited
    }

    pub fn step(&mut self, now: f32, start_ready: bool, page_ready: bool) -> Frame {
        let dt = (now - self.now).clamp(0.0, MAX_DT);
        self.now = now;
        if self.leave.is_none() {
            let rate = if self.t >= SHAPED {
                1.0
            } else if let Some(r) = self.skipped {
                r
            } else if self.splash() {
                1.0
            } else {
                PAGE_RATE
            };
            self.t += dt * rate;
            let shaped = self.t >= SHAPED;
            let start_done = !self.start || (start_ready && shaped);
            let page_done = !self.page || page_ready;
            let window_done = !self.window || shaped;
            if start_done && page_done && window_done {
                self.leave = Some((now, self.t.min(SHAPED)));
            } else if shaped {
                self.waited = true;
            }
        }
        let (t, p) = match self.leave {
            None => (self.t, 0.0),
            Some((l0, frozen)) => {
                let dur = if self.splash() && self.skipped.is_none() { LEAVE_SLOW } else { LEAVE };
                (frozen, ((now - l0) / dur).clamp(0.0, 1.0))
            }
        };
        let (sticks, wave, angle, scale, alpha, text) = intro_frame(t, p);
        Frame { sticks, wave, angle, scale, alpha, text, leaving: self.leave.is_some(), end: self.leave.is_some() && p >= 1.0 }
    }
}

pub fn smooth(p: &[(f32, f32)]) -> String {
    let mut s = String::with_capacity(p.len() * 40);
    let _ = write!(s, "M{:.1} {:.1}", p[0].0, p[0].1);
    for i in 0..p.len() - 1 {
        let a = p[i.saturating_sub(1)];
        let (b, c) = (p[i], p[i + 1]);
        let d = p[(i + 2).min(p.len() - 1)];
        let c1 = (b.0 + (c.0 - a.0) / 6.0, b.1 + (c.1 - a.1) / 6.0);
        let c2 = (c.0 - (d.0 - b.0) / 6.0, c.1 - (d.1 - b.1) / 6.0);
        let _ = write!(s, "C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}", c1.0, c1.1, c2.0, c2.1, c.0, c.1);
    }
    s
}

pub fn idle_path(ph: f32) -> String {
    let pts: Vec<(f32, f32)> = (0..=36)
        .map(|i| {
            let u = i as f32 / 36.0;
            (42.0 + 116.0 * u, 100.0 - AMP * (2.0 * PI * 1.5 * u - ph).sin())
        })
        .collect();
    smooth(&pts)
}

pub const IDLE_LINE: f32 = 0.7;

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn ease_in_out(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

fn ease_out_back(x: f32) -> f32 {
    let c = 1.15;
    1.0 + (c + 1.0) * (x - 1.0).powi(3) + c * (x - 1.0).powi(2)
}

fn spring(x: f32) -> f32 {
    if x >= 1.0 {
        return 1.0;
    }
    1.0 - (-5.5 * x).exp() * (10.0 * x).cos() * (1.0 - x)
}

fn intro_frame(t: f32, leave: f32) -> (String, String, f32, f32, f32, f32) {
    let grow = ease_out(clamp01(t / APPEAR));
    let split_lin = clamp01((t - SPLIT_AT) / SPLIT);
    let split = spring(split_lin);
    let turn = ease_out_back(ease_in_out(clamp01((t - TURN_AT) / TURN)));
    let wait = ((t - TURNED) / 1000.0).max(0.0);
    let wig = 6.0 * clamp01(wait * 2.5);

    let (top, bottom) = (85.0 - 43.0 * split, 115.0 + 43.0 * split);
    let half = 68.0 * grow;
    let a = turn * PI / 2.0;
    let (sn, cs) = a.sin_cos();
    let tr = |x: f32, y: f32| {
        let (dx, dy) = (x - 100.0, y - 100.0);
        (100.0 + (dx * cs - dy * sn), 100.0 + (dx * sn + dy * cs))
    };
    let line_w = 30.0;
    let mut sticks = String::with_capacity(256);
    if half > 0.5 {
        for y in [top, bottom] {
            let (p, q) = (tr(100.0 - half, y), tr(100.0 + half, y));
            crate::logo::stick_d(&mut sticks, p, q, line_w, tr(100.0, 100.0));
        }
    } else {
        sticks.push_str("M100 100");
    }
    let amp = AMP * split.max(0.0);
    let pts: Vec<(f32, f32)> = (0..=12)
        .map(|i| {
            let v = i as f32 / 12.0;
            let env = (PI * v).sin();
            let settle = (1.0 - split_lin).powi(2) * 16.0 * split.min(1.0);
            let run = (2.0 * PI * 1.5 * v - t * RUN).sin();
            let off = amp * (2.0 * PI * v).sin() + env * (settle * run + wig * (2.0 * PI * 1.5 * v - wait * 5.0).sin());
            tr(100.0 - off, bottom + (top - bottom) * v)
        })
        .collect();
    let wave = if t > APPEAR { smooth(&pts) } else { "M100 100".to_string() };
    let alpha = grow * (1.0 - ease_in_out(leave));
    let text = ease_out(clamp01((t - TEXT_AT) / TEXT));
    (sticks, wave, 90.0 * turn, 1.0, alpha, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(i: &mut Intro, from: f32, until: f32, ready_at: f32) -> f32 {
        let mut now = from;
        while now < until {
            now += 16.0;
            let f = i.step(now, now >= ready_at, true);
            if f.end {
                return now;
            }
        }
        now
    }

    #[test]
    fn splash_plays_to_the_end_even_if_ready() {
        let mut i = Intro::new(0.0);
        i.start = true;
        let end = run(&mut i, 0.0, 10_000.0, 0.0);
        assert!(end >= SHAPED + LEAVE_SLOW, "{end}");
        assert!(end < SHAPED + LEAVE_SLOW + 40.0, "{end}");
        assert!(!i.waiting());
    }

    #[test]
    fn click_finishes_quickly_and_blocks_until_gone() {
        let mut i = Intro::new(0.0);
        i.start = true;
        run(&mut i, 0.0, 500.0, 0.0);
        assert!(i.blocking());
        i.skip();
        let end = run(&mut i, 500.0, 10_000.0, 0.0);
        assert!(end <= 500.0 + SKIP + LEAVE + 40.0, "{end}");
        assert!(end >= 500.0 + SKIP + LEAVE - 40.0, "{end}");
    }

    #[test]
    fn waiting_for_core_lets_the_mouse_through() {
        let mut i = Intro::new(0.0);
        i.start = true;
        run(&mut i, 0.0, SHAPED + 500.0, f32::MAX);
        assert!(!i.leaving() && !i.blocking() && i.waiting());
        i.skip();
        assert!(!i.blocking());
        let end = run(&mut i, SHAPED + 500.0, SHAPED + 5000.0, SHAPED + 1000.0);
        assert!(end < SHAPED + 1000.0 + LEAVE_SLOW + 40.0, "{end}");
    }

    #[test]
    fn page_keeps_old_speed_and_leaves_at_once() {
        let mut i = Intro::new(0.0);
        i.page = true;
        assert!(!i.blocking());
        let mut now = 0.0;
        while now < 1336.0 {
            now += 16.0;
            i.step(now, false, false);
        }
        assert!(i.at() >= SHAPED - 1.0, "{}", i.at());
        i.skip();
        let f = i.step(now + 16.0, false, true);
        assert!(f.leaving);
    }

    #[test]
    fn stall_does_not_eat_the_animation() {
        let mut i = Intro::new(0.0);
        i.window = true;
        i.step(1000.0, true, true);
        assert!(i.at() <= MAX_DT);
    }
}
