// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::f32::consts::PI;
use std::fmt::Write as _;

pub const BANDS: usize = 48;
pub const N: usize = 4096;
pub const RATE: f32 = 48000.0;
const WL: usize = 2048;

pub struct VisFrame {
    pub bands: Vec<f32>,
    pub bass: f32,
    pub energy: f32,
    pub shock: f32,
    pub shock_alpha: f32,
    pub ring: String,
    pub glow: String,
    pub wave: String,
    pub parts: [String; 6],
    pub spin: f32,
    pub breath: f32,
    pub drift: f32,
    pub halo_a: f32,
    pub glow_a: f32,
    pub echo: [(String, f32, f32, f32); ECHO_MAX],
    pub tips: String,
    pub tips_a: f32,
    pub blob: String,
    pub blob_edge: String,
    pub blob_a: f32,
    pub blob_shadow_a: f32,
    pub front: [(f32, f32); 2],
    pub front_a: f32,
}

pub fn frame_dt(elapsed: std::time::Duration) -> f32 {
    elapsed.as_secs_f32().clamp(0.001, 0.12)
}

pub fn rest() -> VisFrame {
    let mut f = Scene::new().step(&[0.0; BANDS], &[0.0; N], 1.0 / 30.0);
    f.spin = f32::NAN;
    f.drift = f32::NAN;
    f
}

pub struct Analyzer {
    window: Vec<f32>,
    edges: Vec<usize>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Analyzer {
    pub fn new() -> Self {
        let window = (0..WL).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (WL - 1) as f32).cos()).collect();
        let mut edges: Vec<usize> = (0..=BANDS)
            .map(|i| {
                let f = 35.0 * (16000.0f32 / 35.0).powf(i as f32 / BANDS as f32);
                ((f / RATE * N as f32) as usize).clamp(1, N / 2 - 1)
            })
            .collect();
        for i in 1..edges.len() {
            if edges[i] <= edges[i - 1] {
                edges[i] = edges[i - 1] + 1;
            }
        }
        Analyzer { window, edges, re: vec![0.0; N], im: vec![0.0; N] }
    }

    pub fn bands(&mut self, lin: &[f32], out: &mut [f32]) {
        let (re, im) = (&mut self.re, &mut self.im);
        re[..N - WL].fill(0.0);
        for i in 0..WL {
            re[N - WL + i] = lin[N - WL + i] * self.window[i];
        }
        im.fill(0.0);
        fft(re, im);
        for b in 0..BANDS {
            let (lo, hi) = (self.edges[b], self.edges[b + 1].max(self.edges[b] + 1));
            let mut m = 0f32;
            for k in lo..hi {
                m = m.max((re[k] * re[k] + im[k] * im[k]).sqrt());
            }
            let db = 20.0 * (m * 4.0 / WL as f32 + 1e-9).log10();
            let tilt = 14.0 * b as f32 / BANDS as f32;
            out[b] = ((db + tilt + 62.0) / 56.0).clamp(0.0, 1.0);
        }
    }
}

fn low_level(lin: &[f32]) -> f32 {
    const A: f32 = 0.0143;
    let (mut a, mut b, mut peak) = (0f32, 0f32, 0f32);
    for (i, &x) in lin[N - 2048..].iter().enumerate() {
        a += (x - a) * A;
        b += (a - b) * A;
        if i >= 2048 - 600 {
            peak = peak.max(b.abs());
        }
    }
    let db = 20.0 * (peak + 1e-6).log10() - 3.0;
    ((db + 46.0) / 40.0).clamp(0.0, 1.0)
}

pub struct Agc {
    ms: f32,
    ms_now: f32,
    pub level: f32,
    hold: f32,
    fast: f32,
    guard: bool,
}

pub const AGC_TARGET: f32 = -8.0;
const AGC_UP: f32 = 0.3;
const AGC_HOLD: f32 = 12.0;
const AGC_DOWN: f32 = 0.25;
const AGC_FAST: f32 = 2.0;
const AGC_FAST_T: f32 = 0.25;
const AGC_GATE: f32 = -90.0;
const AGC_GATE_REL: f32 = 30.0;
const AGC_MIN: f32 = -12.0;
const AGC_MAX: f32 = 45.0;
const AGC_FLOOR: f32 = AGC_TARGET - AGC_MAX;
const AGC_NOW_T: f32 = 0.05;
const AGC_OVER: f32 = 12.0;
const AGC_SETTLE: f32 = 6.0;

fn agc_hold() -> f32 {
    if old_262() {
        6.0
    } else {
        AGC_HOLD
    }
}

fn agc_down() -> f32 {
    if old_262() {
        0.5
    } else {
        AGC_DOWN
    }
}

impl Agc {
    pub fn new(level: f32) -> Self {
        if level.is_finite() {
            Agc { ms: 0.0, ms_now: 0.0, level, hold: agc_hold(), fast: 0.0, guard: true }
        } else {
            Agc { ms: 0.0, ms_now: 0.0, level: AGC_TARGET, hold: agc_hold(), fast: AGC_FAST, guard: true }
        }
    }

    pub fn settling(&self) -> bool {
        self.guard && 10.0 * (self.ms + 1e-12).log10() > self.level + AGC_SETTLE
    }

    pub fn still(&self) -> bool {
        self.ms.max(self.ms_now) < 1e-10
    }

    pub fn hint(&mut self) {
        self.fast = AGC_FAST;
    }

    pub fn apply(&mut self, lin: &mut [f32], dt: f32) {
        let n = ((dt * RATE) as usize).clamp(64, WL);
        let ms = lin[N - n..].iter().map(|x| x * x).sum::<f32>() / n as f32;
        self.ms += (ms - self.ms) * (1.0 - (-dt / 0.3).exp());
        self.ms_now += (ms - self.ms_now) * (1.0 - (-dt / AGC_NOW_T).exp());
        let db = 10.0 * (self.ms + 1e-12).log10();
        let now = 10.0 * (self.ms_now + 1e-12).log10();
        if self.guard && now > AGC_GATE && now - AGC_OVER > self.level {
            self.level = now - AGC_OVER;
            self.hold = agc_hold();
        }
        if db > AGC_GATE && (self.fast > 0.0 || db > self.level - AGC_GATE_REL) {
            if self.fast > 0.0 {
                self.level += (db - self.level) * (1.0 - (-dt / AGC_FAST_T).exp());
                self.hold = agc_hold();
            } else if db > self.level {
                self.level += (db - self.level) * (1.0 - (-dt / AGC_UP).exp());
                self.hold = agc_hold();
            } else if db > self.level - 1.0 {
                self.hold = agc_hold();
            } else if self.hold > 0.0 {
                self.hold -= dt;
            } else {
                self.level = (self.level - agc_down() * dt).max(db);
            }
            self.fast = (self.fast - dt).max(0.0);
            if self.guard {
                self.level = self.level.max(AGC_FLOOR);
            }
        }
        let g =10f32.powf((AGC_TARGET - self.level).clamp(AGC_MIN, AGC_MAX) / 20.0);
        for x in lin.iter_mut() {
            *x *= g;
        }
    }
}

pub const SHADOW: f32 = 1.0;
pub const ECHO: f32 = 1.0;
pub const ECHO_MAX: usize = 6;
const ECHO_LIFE: f32 = 1.5;
const ECHO_GROW: f32 = 0.6;
const BLOB_BARS: f32 = 3.0;
const BLOB_EVERY: f32 = 20.0;
const BLOB_FIRST: f32 = 3.0;
const BLOB_JOIN: f32 = 1.3;
const BLOB_SPLIT: f32 = 1.6;
const BLOB_WIN: f32 = 0.45;
const BLOB_BASS_ON: f32 = 0.42;
const BLOB_LOUD_ON: f32 = 0.55;
const BLOB_LOUD_OFF: f32 = 0.3;
const BLOB_LOUD_NEAR: f32 = 0.12;
const BLOB_PEAK_FALL: f32 = 0.004;
const BSM: usize = 1152;
const BNB: usize = 2 * SIDE;
const BD: f32 = 2.0 * PI / BNB as f32;
const BLOB_EDGE: f32 = 549.0;
const TIPS_EDGE: f32 = 449.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Bars,
    Join,
    Blob,
    Split,
}

struct Echo {
    path: String,
    age: f32,
    power: f32,
}

#[derive(Clone, Copy)]
struct Drop {
    a: f32,
    r: f32,
    v: f32,
    size: f32,
    age: f32,
}

struct Blob {
    mode: Mode,
    front: f32,
    hold: f32,
    cool: f32,
    loud: f32,
    loud_peak: f32,
    settling: bool,
    ibi: f32,
    last_kick: f32,
    m: [f32; SIDE],
    pm: [f32; SIDE],
    y: Vec<f32>,
    v: Vec<f32>,
    tg: Vec<f32>,
    inn: Vec<f32>,
    e: Vec<f32>,
    gap: Vec<bool>,
    init: bool,
    sin: Vec<f32>,
    cos: Vec<f32>,
    dist: Vec<[f32; 5]>,
    l: [f32; BNB],
    sig: [f32; BNB],
    soft: [f32; BNB],
    ek: [f32; BNB],
    e_avg: f32,
    drops: Vec<Drop>,
    echoes: Vec<Echo>,
    tips: [f32; BNB],
    glow: [f32; BNB],
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Blob {
    fn new() -> Self {
        let th = |s: usize| (s as f32 + 0.5) / BSM as f32 * 2.0 * PI;
        Blob {
            mode: Mode::Bars,
            front: 0.0,
            hold: 0.0,
            cool: BLOB_FIRST,
            loud: 0.0,
            loud_peak: 0.0,
            settling: false,
            ibi: 0.47,
            last_kick: 9.0,
            m: [0.0; SIDE],
            pm: [0.0; SIDE],
            y: vec![0.0; BSM],
            v: vec![0.0; BSM],
            tg: vec![0.0; BSM],
            inn: vec![0.0; BSM],
            e: vec![0.0; BSM],
            gap: vec![false; BSM],
            init: false,
            sin: (0..BSM).map(|s| th(s).sin()).collect(),
            dist: (0..BSM)
                .map(|s| {
                    let kc = s * BNB / BSM;
                    std::array::from_fn(|n| {
                        let kk = (kc + BNB + n - 2) % BNB;
                        let d = th(s) - (kk as f32 + 0.5) * BD;
                        (d - 2.0 * PI * (d / (2.0 * PI)).round()).abs()
                    })
                })
                .collect(),
            cos: (0..BSM).map(|s| th(s).cos()).collect(),
            l: [0.0; BNB],
            sig: [0.0; BNB],
            soft: [0.0; BNB],
            ek: [0.0; BNB],
            e_avg: 0.0,
            drops: Vec::with_capacity(80),
            echoes: Vec::with_capacity(ECHO_MAX),
            tips: [0.0; BNB],
            glow: [0.0; BNB],
        }
    }

    fn on(&self) -> bool {
        self.mode != Mode::Bars
    }

    fn advance(&mut self, kick: bool, bass: f32, energy: f32, dt: f32, k: &impl Fn(f32) -> f32) {
        self.last_kick += dt;
        if kick {
            self.last_kick = 0.0;
        }
        if !self.settling {
            self.loud += (energy - self.loud) * (1.0 - k(0.985));
        }
        self.loud_peak = self.loud.max(self.loud_peak - BLOB_PEAK_FALL * dt);
        self.cool -= dt;
        let span = 1.0 + 2.0 * BLOB_WIN;
        match self.mode {
            Mode::Bars => {
                let loud = self.loud > BLOB_LOUD_ON && self.loud > self.loud_peak - BLOB_LOUD_NEAR;
                if kick && bass > BLOB_BASS_ON && loud && self.cool <= 0.0 {
                    self.mode = Mode::Join;
                    self.front = -BLOB_WIN;
                    self.init = false;
                }
            }
            Mode::Join => {
                self.front += dt * span / BLOB_JOIN;
                if self.front > 1.0 + BLOB_WIN {
                    self.mode = Mode::Blob;
                    self.hold = BLOB_BARS * 4.0 * self.ibi;
                }
            }
            Mode::Blob => {
                self.hold -= dt;
                if (self.hold <= 0.0 && (kick || self.hold < -self.ibi)) || self.loud < BLOB_LOUD_OFF {
                    self.mode = Mode::Split;
                    self.front = -BLOB_WIN;
                }
            }
            Mode::Split => {
                self.front += dt * span / BLOB_SPLIT;
                if self.front > 1.0 + BLOB_WIN {
                    self.mode = Mode::Bars;
                    self.cool = BLOB_EVERY;
                }
            }
        }
        for i in 0..SIDE {
            let tm = match self.mode {
                Mode::Bars => 0.0,
                Mode::Blob => 1.0,
                _ => {
                    let q = sstep(0.0, 1.0, (self.front - i as f32 / (SIDE - 1) as f32) / BLOB_WIN);
                    if self.mode == Mode::Join {
                        q
                    } else {
                        1.0 - q
                    }
                }
            };
            self.pm[i] = self.m[i];
            self.m[i] = tm;
        }
    }

    fn shape(&mut self, bars: &[f32; SIDE], bass: f32, r0: f32, kick: bool, dt: f32) {
        let w0 = 5.8 + 3.0 * bass;
        let mut e_avg = 0.0;
        for kk in 0..BNB {
            let i = if kk < SIDE { kk } else { BNB - 1 - kk };
            let e = self.m[i];
            let l = 5.0 + bars[i] * 178.0 * (1.0 - 0.12 * e) + e * bass * 26.0;
            self.l[kk] = l;
            self.ek[kk] = e;
            let s0 = 0.577 * w0 / (r0 + l * 0.5);
            self.sig[kk] = s0 + (BD * 0.95 - s0) * e;
            self.soft[kk] = 2.5 + 17.5 * e;
            e_avg += e;
        }
        self.e_avg = e_avg / BNB as f32;
        let mut nb = [(0f32, 0f32, 0f32); 5];
        let outer = |nb: &[(f32, f32, f32)], r: f32| {
            let mut f = 0.0;
            for &(w, a, inv) in nb {
                let t = ((r - a) * inv).clamp(0.0, 1.0);
                f += w * (1.0 - t * t * (3.0 - 2.0 * t));
            }
            f
        };
        let mut inv = [0f32; BNB];
        for kk in 0..BNB {
            inv[kk] = 1.0 / (self.sig[kk] * 1.6);
        }
        for s in 0..BSM {
            let kc = s * BNB / BSM;
            let (mut ws, mut cnt, mut top, mut bottom) = (0.0, 0, 0f32, f32::MAX);
            for n in 0..5 {
                let kk = (kc + BNB + n - 2) % BNB;
                let u = self.dist[s][n] * inv[kk];
                if u < 1.0 {
                    let w = (1.0 - u * u) * (1.0 - u * u);
                    let so = self.soft[kk];
                    nb[cnt] = (w, r0 + self.l[kk] - so, 0.5 / so);
                    top = top.max(r0 + self.l[kk] + so);
                    bottom = bottom.min(r0 + self.l[kk] - so);
                    cnt += 1;
                    ws += w;
                }
            }
            let nb = &nb[..cnt];
            self.e[s] = self.ek[kc];
            if ws < 0.5 || outer(nb, r0 + 3.0) < 0.5 {
                self.gap[s] = true;
                self.tg[s] = r0 + 3.0;
                self.inn[s] = r0;
                continue;
            }
            self.gap[s] = false;
            let (mut lo, mut hi) = (bottom.max(r0 + 3.0), top.max(r0 + 3.0));
            let mut flo = if bottom >= r0 + 3.0 { ws - 0.5 } else { outer(nb, lo) - 0.5 };
            let mut fhi = if top > r0 + 3.0 { -0.5 } else { outer(nb, hi) - 0.5 };
            let mut side = 0;
            let mut edge = (lo + hi) / 2.0;
            for _ in 0..20 {
                if hi - lo <= 0.15 || fhi >= 0.0 {
                    edge = (lo + hi) / 2.0;
                    break;
                }
                let w = hi - lo;
                let mid = ((lo * fhi - hi * flo) / (fhi - flo)).clamp(lo + 0.02 * w, hi - 0.02 * w);
                let fm = outer(nb, mid) - 0.5;
                edge = mid;
                if fm.abs() < 1e-3 {
                    break;
                }
                if fm >= 0.0 {
                    (lo, flo) = (mid, fm);
                    if side == -1 {
                        fhi *= 0.5;
                    }
                    side = -1;
                } else {
                    (hi, fhi) = (mid, fm);
                    if side == 1 {
                        flo *= 0.5;
                    }
                    side = 1;
                }
                edge = (lo + hi) / 2.0;
            }
            self.tg[s] = edge;
            let w_base = outer(nb, r0);
            let (mut lo, mut hi) = (r0 - 3.0, r0 + 3.0);
            for _ in 0..7 {
                let mid = (lo + hi) / 2.0;
                if w_base * sstep(r0 - 3.0, r0 + 3.0, mid) >= 0.5 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            self.inn[s] = (lo + hi) / 2.0;
        }
        if !self.init {
            self.y.copy_from_slice(&self.tg);
            self.v.fill(0.0);
            self.init = true;
        }
        if kick && self.e_avg > 0.2 {
            for s in 0..BSM {
                if !self.gap[s] {
                    self.v[s] += 380.0 * bass * self.e[s] * (0.55 + 0.45 * self.cos[s]);
                }
            }
        }
        let n = ((dt * 480.0).ceil() as usize).max(1);
        let h = dt / n as f32;
        for _ in 0..n {
            for s in 0..BSM {
                if self.gap[s] || self.e[s] < 0.01 {
                    self.y[s] = self.tg[s];
                    self.v[s] = 0.0;
                    continue;
                }
                let a = self.y[if s == 0 { BSM - 1 } else { s - 1 }];
                let b = self.y[if s + 1 == BSM { 0 } else { s + 1 }];
                self.v[s] += (260.0 * (self.tg[s] - self.y[s]) + 30000.0 * (a + b - 2.0 * self.y[s]) - 7.0 * self.v[s]) * h;
            }
            for s in 0..BSM {
                if self.gap[s] || self.e[s] < 0.01 {
                    continue;
                }
                self.y[s] = (self.y[s] + self.v[s] * h).clamp(r0 - 2.0, r0 + 470.0);
            }
        }
    }

    fn out_r(&self, s: usize) -> f32 {
        self.tg[s] + (self.y[s] - self.tg[s]) * self.e[s]
    }

    fn paths(&self, sway: f32, fill: &mut String, edge: &mut String) {
        let (ss, cs) = sway.sin_cos();
        let pt = |s: usize, r: f32| {
            let r = r.min(BLOB_EDGE);
            (C + r * (self.sin[s] * cs + self.cos[s] * ss), C - r * (self.cos[s] * cs - self.sin[s] * ss))
        };
        let at = |th: f32, r: f32| polar(r.min(BLOB_EDGE), th + sway);
        let full = |s: usize| self.e[s] >= 0.99 && self.e[(s + 1) % BSM] >= 0.99 && self.e[(s + BSM - 1) % BSM] >= 0.99;
        let keep = |s: usize, j: usize, n: usize, every: usize| j == 0 || j + 1 == n || j % every == 0 || !full(s);
        let (mut pf, mut pe) = (Pen::new(fill), Pen::new(edge));
        let Some(g0) = self.gap.iter().position(|&g| g) else {
            for s in (0..BSM).filter(|&s| keep(s, s, BSM, 2)) {
                let p = pt(s, self.out_r(s));
                if s == 0 {
                    pf.move_to(p);
                } else {
                    pf.line_to(p);
                }
            }
            pf.close();
            pe.s.push_str(pf.s.as_str());
            for (j, s) in (0..BSM).rev().enumerate().filter(|&(j, s)| keep(s, j, BSM, 6)) {
                let p = pt(s, self.inn[s]);
                if j == 0 {
                    pf.move_to(p);
                } else {
                    pf.line_to(p);
                }
            }
            pf.close();
            return;
        };
        let step = 2.0 * PI / BSM as f32;
        let mut run_start = usize::MAX;
        let mut len = 0usize;
        for c in 1..=BSM {
            let s = (g0 + c) % BSM;
            if !self.gap[s] {
                if len == 0 {
                    run_start = c;
                }
                len += 1;
            }
            if (self.gap[s] || c == BSM) && len > 0 {
                let run = (run_start..run_start + len).map(|c| (g0 + c) % BSM);
                let (s0, s1) = ((g0 + run_start) % BSM, (g0 + run_start + len - 1) % BSM);
                pf.move_to(at((s0 as f32 + 0.5) * step - step * 0.5, (self.out_r(s0) + self.inn[s0]) / 2.0));
                for (_, s) in run.clone().enumerate().filter(|&(j, s)| keep(s, j, len, 2)) {
                    pf.line_to(pt(s, self.out_r(s)));
                }
                pf.line_to(at((s1 as f32 + 0.5) * step + step * 0.5, (self.out_r(s1) + self.inn[s1]) / 2.0));
                for (_, s) in run.clone().rev().enumerate().filter(|&(j, s)| keep(s, j, len, 6)) {
                    pf.line_to(pt(s, self.inn[s]));
                }
                pf.close();
                if len > 40 {
                    for (j, s) in run.enumerate().filter(|&(j, s)| keep(s, j, len, 2)) {
                        let p = pt(s, self.out_r(s));
                        if j == 0 {
                            pe.move_to(p);
                        } else {
                            pe.line_to(p);
                        }
                    }
                }
                len = 0;
            }
        }
    }

    fn drops_step(&mut self, r0: f32, bass: f32, dt: f32, k: &impl Fn(f32) -> f32, rnd: &mut impl FnMut() -> f32) {
        if self.mode == Mode::Split {
            for i in 0..SIDE {
                if self.pm[i] > 0.5 && self.m[i] <= 0.5 && self.l[i] > 40.0 && self.drops.len() < 80 {
                    for sd in [1.0, -1.0] {
                        if rnd() < 0.7 {
                            let (v, size) = (120.0 + rnd() * 200.0 + bass * 150.0, 2.5 + rnd() * 4.0);
                            self.drops.push(Drop { a: sd * (i as f32 + 0.5) / SIDE as f32 * PI, r: r0 + self.l[i] + 4.0, v, size, age: 0.0 });
                        }
                    }
                }
            }
        }
        let relax = k(0.9);
        for d in self.drops.iter_mut() {
            d.r += d.v * dt;
            d.v = 30.0 + (d.v - 30.0) * relax;
            d.age += dt;
        }
        self.drops.retain(|d| d.r < EDGE);
    }
}

const GROUPS: [(usize, usize); 4] = [(0, 46), (0, 14), (14, 32), (32, 46)];
const PULSE_T: [f32; 4] = [0.16, 0.18, 0.13, 0.09];
const KICK_GAP: f32 = 0.15;
const ONSET_A: f32 = 0.015;
const ONSET_PEAK: f32 = 0.997;

#[derive(Clone, Copy, Default)]
struct Onset {
    mean: f32,
    dev: f32,
    peak: f32,
    armed: bool,
    n: u32,
    last: f32,
}

impl Onset {
    fn feed(&mut self, x: f32) -> (f32, bool) {
        let base = self.mean + self.dev;
        let ready = self.n > 30;
        let s = if ready && x > base { ((x - base) / (self.peak - base).max(1e-4)).min(1.0) } else { 0.0 };
        let mut strong = false;
        if ready && self.armed && s > 0.5 && x > self.mean + 2.0 * self.dev {
            strong = true;
            self.armed = false;
        } else if x < base {
            self.armed = true;
        }
        self.last = x;
        self.peak = x.max(self.peak * ONSET_PEAK);
        self.mean += (x - self.mean) * ONSET_A;
        self.dev += ((x - self.mean).abs() - self.dev) * ONSET_A;
        self.n += 1;
        (s, strong)
    }
}

struct Tempo {
    hist: Vec<f32>,
    pos: usize,
    n: usize,
    cur: f32,
    cand: f32,
}

const TEMPO_LEN: usize = 600;

impl Tempo {
    fn new() -> Self {
        Tempo { hist: vec![0.0; TEMPO_LEN], pos: 0, n: 0, cur: 0.0, cand: 0.0 }
    }

    fn feed(&mut self, x: f32) -> Option<f32> {
        self.hist[self.pos] = x;
        self.pos = (self.pos + 1) % TEMPO_LEN;
        self.n += 1;
        if self.n < TEMPO_LEN || self.n % 50 != 0 {
            return None;
        }
        let mean = self.hist.iter().sum::<f32>() / TEMPO_LEN as f32;
        let at = |i: usize| self.hist[(self.pos + i) % TEMPO_LEN] - mean;
        let zero: f32 = (0..TEMPO_LEN).map(|i| at(i) * at(i)).sum();
        if zero <= 1e-9 {
            return None;
        }
        let (mut best, mut lag) = (0f32, 0usize);
        for l in 30..=100 {
            let c: f32 = (0..TEMPO_LEN - l).map(|i| at(i) * at(i + l)).sum::<f32>() / (TEMPO_LEN - l) as f32 * TEMPO_LEN as f32 / zero;
            let oct = (l as f32 / 50.0).log2();
            let w = c * (-0.5 * oct * oct / 0.8).exp();
            if w > best {
                (best, lag) = (w, l);
            }
        }
        if best <= 0.1 {
            return None;
        }
        let p = lag as f32 / 100.0;
        let near = |a: f32| (p / a - 1.0).abs() < 0.08;
        if self.cur == 0.0 || near(self.cur) || near(self.cand) {
            self.cur = p;
        }
        self.cand = p;
        Some(self.cur)
    }
}

#[cfg(test)]
thread_local! {
    static OLD_262: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn old_262() -> bool {
    #[cfg(test)]
    return OLD_262.with(|c| c.get());
    #[cfg(not(test))]
    false
}

fn soft(x: f32) -> f32 {
    if old_262() {
        return x.min(1.0);
    }
    if x <= BAR_KNEE {
        x
    } else {
        BAR_KNEE + (1.0 - BAR_KNEE) * (1.0 - (-(x - BAR_KNEE) / (1.0 - BAR_KNEE)).exp())
    }
}

const SIDE: usize = 64;
const TOP_BAND: f32 = 44.0;
const KICK_BARS: usize = 12;
const BAR_SHIFT: f32 = 5.0 / 56.0;
const BAR_KNEE: f32 = 0.6;
const PUMP_BASE: f32 = 0.5;
const PUMP_GAIN: f32 = 1.2;
const PUMP_ALL: f32 = 0.45;
const REL_W: f32 = 0.7;
const ABS_W: f32 = 0.3;
const REL_SHARED: f32 = 0.7;
const TR_W: f32 = 0.35;
const REL_FLOOR: f32 = 0.95;
const LOBE: f32 = 0.9;
const BASS_ATTACK: f32 = 0.01;
const BAR_ATTACK: f32 = 0.006;
const WPTS: usize = 48;
const MODES: usize = 10;
const WOB_ZETA: f32 = 0.4;
const WOB_HIT: f32 = 7.0;
const WOB_STIR: f32 = 1.5;
const WOB_OUT: f32 = 13.0;
const WOB_IN: f32 = 6.0;

fn wob_w(n: usize) -> f32 {
    2.0 * PI * (1.7 + 0.5 * n as f32)
}
const PARTS: usize = 40;
const C: f32 = 500.0;
const EDGE: f32 = 492.0;

#[derive(Clone, Copy, Default)]
struct Part {
    on: bool,
    a: f32,
    r: f32,
    v: f32,
    size: f32,
    spin: f32,
    age: f32,
}

pub struct Scene {
    shaped: [f32; BANDS],
    avg: [f32; BANDS],
    hi: [f32; BANDS],
    peak: [f32; SIDE],
    bass: f32,
    bass_avg: f32,
    bass_out: f32,
    prev_rise: f32,
    energy: f32,
    since_kick: f32,
    raw1: [f32; BANDS],
    raw2: [f32; BANDS],
    onset: [Onset; 4],
    tempo: Tempo,
    packet: Option<bool>,
    pulse: [f32; 4],
    shock: f32,
    shock_power: f32,
    wob_x: [f32; MODES],
    wob_v: [f32; MODES],
    wave_amp: f32,
    t: f32,
    drift: f32,
    breath: f32,
    rng: u32,
    parts: [Part; PARTS],
    blob: Box<Blob>,
    tips: String,
    ring_bars: [f32; SIDE],
}

impl Scene {
    pub fn new() -> Self {
        Scene {
            shaped: [0.0; BANDS],
            avg: [0.0; BANDS],
            hi: [0.0; BANDS],
            peak: [0.0; SIDE],
            bass: 0.0,
            bass_avg: 0.0,
            bass_out: 0.0,
            prev_rise: 0.0,
            energy: 0.0,
            since_kick: 1.0,
            raw1: [0.0; BANDS],
            raw2: [0.0; BANDS],
            onset: [Onset::default(); 4],
            tempo: Tempo::new(),
            packet: None,
            pulse: [0.0; 4],
            shock: 1.0,
            shock_power: 0.0,
            wob_x: [0.0; MODES],
            wob_v: [0.0; MODES],
            wave_amp: 0.0,
            t: 0.0,
            drift: 0.0,
            breath: 0.0,
            rng: 0x9E37_79B9,
            parts: [Part::default(); PARTS],
            blob: Box::new(Blob::new()),
            tips: String::new(),
            ring_bars: [0.0; SIDE],
        }
    }

    fn rnd(&mut self) -> f32 {
        xorshift(&mut self.rng)
    }

    pub fn loud_peak(&self) -> f32 {
        self.blob.loud_peak
    }

    pub fn set_loud_peak(&mut self, p: f32) {
        self.blob.loud_peak = p;
    }

    pub fn new_audio(&mut self, yes: bool) {
        self.packet = Some(yes);
    }

    pub fn set_settling(&mut self, on: bool) {
        self.blob.settling = on;
    }

    pub fn quiet(&self) -> bool {
        self.energy < 0.003
            && self.bass < 0.003
            && self.breath < 0.003
            && self.shaped.iter().chain(self.peak.iter()).all(|&v| v < 0.003)
            && self.shock >= 1.0
            && self.wave_amp < 0.2
            && !self.parts.iter().any(|p| p.on)
            && !self.blob.on()
            && self.blob.echoes.is_empty()
            && self.blob.drops.is_empty()
    }

    pub fn still(&self) -> bool {
        self.quiet() && self.bass_avg < 1e-4 && self.wob_x.iter().all(|x| x.abs() < 1e-3) && self.wob_v.iter().all(|v| v.abs() < 1e-2)
    }

    pub fn skip(&mut self, secs: f32, step: f32, packets: u32) {
        let old = secs * (step.max(0.01) / step.max(1e-4));
        let k = |per_frame: f32| per_frame.powf(old * 30.0);
        self.energy *= k(0.88);
        self.bass_avg *= k(0.95);
        self.bass *= k(0.78);
        self.bass_out = self.bass;
        self.breath = 0.0;
        self.since_kick += secs;
        for b in 0..BANDS {
            self.avg[b] *= k(0.985);
            self.hi[b] *= k(0.996);
        }
        self.shaped = [0.0; BANDS];
        self.peak = [0.0; SIDE];
        for (p, t) in self.pulse.iter_mut().zip(PULSE_T) {
            *p *= (-secs / t).exp();
        }
        let b = &mut *self.blob;
        b.last_kick += secs;
        b.cool -= secs;
        b.loud *= 0.985f32.powf(secs * 30.0);
        b.loud_peak = b.loud.max(b.loud_peak - BLOB_PEAK_FALL * secs);
        for _ in 0..packets.min((secs / step.max(1e-4)).round() as u32).min(6000) {
            for o in self.onset.iter_mut() {
                o.feed(0.0);
            }
            if let Some(p) = self.tempo.feed(0.0) {
                self.blob.ibi = p;
            }
        }
        if packets > 1 {
            self.raw1 = [0.0; BANDS];
            self.raw2 = [0.0; BANDS];
        }
    }

    pub fn step(&mut self, raw: &[f32], lin: &[f32], real_dt: f32) -> VisFrame {
        let dt = real_dt.max(0.01);
        let k = |per_frame: f32| per_frame.powf(dt * 30.0);
        let kr = |per_frame: f32| per_frame.powf(real_dt * 30.0);
        let calm = self.quiet();
        if !calm {
            self.t += dt;
            self.drift += dt * (0.5 + self.energy);
        }

        let mean = raw.iter().sum::<f32>() / BANDS as f32;
        let et = ((mean - 0.14) / 0.5).clamp(0.0, 1.0);
        self.energy += (et - self.energy) * if et > self.energy { 1.0 - k(0.1) } else { 1.0 - k(0.88) };

        let low = low_level(lin);
        self.bass_avg += (low - self.bass_avg) * (1.0 - k(0.95));
        let rise = ((low - self.bass_avg) * 5.0).clamp(0.0, 1.0);
        let punch = rise * low;
        let level = ((low - 0.45) / 0.5).clamp(0.0, 1.0);
        let bt = (punch * 0.9 + level * level * 0.3).clamp(0.0, 1.0);
        self.bass = if bt > self.bass { bt } else { self.bass * k(0.78) };
        self.since_kick += real_dt;
        let mut hit = [0f32; 4];
        let mut strong = false;
        let fresh = self.packet.take().unwrap_or(true);
        if fresh {
            for (g, &(a, b)) in GROUPS.iter().enumerate() {
                let flux = (a..b).map(|i| (raw[i] - self.raw2[i]).max(0.0)).sum::<f32>() / (b - a) as f32;
                let (sg, st) = self.onset[g].feed(flux);
                hit[g] = sg;
                strong |= g == 0 && st;
            }
            self.raw2 = self.raw1;
            self.raw1.copy_from_slice(raw);
            if let Some(p) = self.tempo.feed(self.onset[0].last) {
                self.blob.ibi = p;
            }
        }
        let early = rise > 0.4 && self.prev_rise <= 0.4 && low > 0.35;
        let kick = (early || strong) && self.since_kick > KICK_GAP;
        self.prev_rise = rise;
        let ks = if kick { punch.max(hit[0]).max(hit[1]) } else { 0.0 };
        self.bass = self.bass.max(0.9 * hit[1].powf(1.5));
        self.bass_out = if self.bass > self.bass_out { self.bass_out + (self.bass - self.bass_out) * (1.0 - (-real_dt / BASS_ATTACK).exp()) } else { self.bass };
        if kick {
            self.since_kick = 0.0;
            self.shock = 0.0;
            self.shock_power = 0.4 + 0.6 * ks;
        }
        for g in 0..4 {
            self.pulse[g] = (self.pulse[g] * (-real_dt / PULSE_T[g]).exp()).max(hit[g].powf(1.5));
        }

        let br = (0.6 * self.bass + 0.5 * self.energy).min(1.0);
        self.breath += (br - self.breath) * if br > self.breath { 1.0 - k(0.6) } else { 1.0 - k(0.94) };
        if self.breath < 0.002 {
            self.breath = 0.0;
        }

        let fall = k(0.66);
        let att = 1.0 - (-real_dt / BAR_ATTACK).exp();
        let loud = 0.55 + 0.45 * self.energy;
        let span = (0..BANDS).map(|b| self.hi[b] - self.avg[b] * REL_FLOOR).sum::<f32>() / BANDS as f32;
        for b in 0..BANDS {
            let v = (raw[b] - if old_262() { 0.0 } else { BAR_SHIFT }).max(0.0);
            self.avg[b] += (v - self.avg[b]) * (1.0 - k(0.985));
            self.hi[b] = if v > self.hi[b] { v } else { self.hi[b] * k(0.996) };
            let tr = ((v - self.avg[b]) / (1.0 - self.avg[b] + 1e-3) * 2.0).clamp(0.0, 1.0);
            let lo = self.avg[b] * REL_FLOOR;
            let own = self.hi[b] - lo;
            let rel = ((v - lo) / (own + (span - own) * REL_SHARED + 0.08)).clamp(0.0, 1.0);
            let t = soft((REL_W * rel.powf(1.3) + ABS_W * v.powf(1.6) + TR_W * tr * v) * loud);
            let s = &mut self.shaped[b];
            *s = if t > *s { *s + (t - *s) * att } else { *s * fall + t * (1.0 - fall) };
            if *s < 0.002 {
                *s = 0.0;
            }
        }

        let sway = 0.09 * (self.t * 0.31).sin();
        let r0 = 236.0 + self.bass_out * 16.0;
        let mut bars = smooth_side(&self.shaped);
        for (i, x) in bars.iter_mut().enumerate() {
            let p = i as f32 / (SIDE - 1) as f32 * TOP_BAND;
            let wl = 1.0 - sstep(10.0, 18.0, p);
            let wh = sstep(28.0, 36.0, p);
            let wm = (1.0 - wl - wh).max(0.0);
            let local = self.pulse[1] * wl + self.pulse[2] * wm + self.pulse[3] * wh;
            *x = soft(*x * PUMP_GAIN * (PUMP_BASE + (1.0 - PUMP_BASE) * (PUMP_ALL * self.pulse[0]).max(local)));
        }
        {
            let m = bars.iter().sum::<f32>() / SIDE as f32;
            let mut lobe = [0f32; SIDE];
            for (i, l) in lobe.iter_mut().enumerate() {
                let (mut sum, mut ws) = (0f32, 0f32);
                for d in -6i32..=6 {
                    let j = (i as i32 + d).clamp(0, SIDE as i32 - 1) as usize;
                    let w = 1.0 - (d.abs() as f32 / 7.0);
                    sum += bars[j] * w;
                    ws += w;
                }
                *l = sum / ws - m;
            }
            for (x, l) in bars.iter_mut().zip(lobe) {
                *x = soft((*x + LOBE * l).max(0.0));
            }
        }
        for (i, x) in bars.iter_mut().take(KICK_BARS).enumerate() {
            *x = soft(*x + self.pulse[1] * 0.35 * (1.0 - i as f32 / KICK_BARS as f32));
        }
        self.ring_bars = bars;
        let gfall = k(0.93);
        for (p, &x) in self.peak.iter_mut().zip(bars.iter()) {
            *p = if x > *p { x } else { *p * gfall };
            if *p < 0.002 {
                *p = 0.0;
            }
        }
        self.blob.advance(kick, self.bass, self.energy, real_dt, &kr);
        let on = self.blob.on();
        if on {
            self.blob.shape(&bars, self.bass, r0, kick, real_dt);
        } else {
            self.blob.e_avg = 0.0;
        }
        let mut rng = self.rng;
        self.blob.drops_step(r0, self.bass, real_dt, &kr, &mut || xorshift(&mut rng));
        self.rng = rng;
        let ring = if on { String::new() } else { bars_path(&bars, r0, 5.0, 178.0, sway) };

        let wave = self.wave_path(&hit, fresh, real_dt, sway);

        self.shock = (self.shock + dt * 1.9).min(1.0);
        let (shock, shock_alpha) = if self.shock < 1.0 {
            let e = 1.0 - (1.0 - self.shock) * (1.0 - self.shock);
            (0.42 + 0.5 * e, (1.0 - self.shock).max(0.0).powf(1.5) * 0.85 * self.shock_power)
        } else {
            (0.0, 0.0)
        };

        let mut particles = self.particles(dt, kick, &k);
        for d in &self.blob.drops {
            let alpha = ((EDGE - d.r) / 120.0).clamp(0.0, 1.0) * (d.age / 0.05).min(1.0);
            let (x, y) = polar(d.r, d.a + sway);
            particles.push([x / 1000.0, y / 1000.0, d.size / 1000.0, alpha]);
        }
        let parts = parts_paths(&particles);
        let combo = self.combo(on, &bars, r0, sway, kick, calm, real_dt);
        let shock_alpha = shock_alpha * (1.0 - ECHO).clamp(0.0, 1.0);
        let shock = if shock_alpha > 0.0 { shock } else { 0.0 };

        VisFrame {
            bands: self.shaped.to_vec(),
            bass: self.bass_out,
            energy: self.energy,
            shock,
            shock_alpha,
            ring,
            glow: combo.glow,
            wave,
            parts,
            spin: 3.2 * (self.t * 0.9).sin() + 1.4 * (self.t * 0.37 + 1.0).sin(),
            breath: self.breath,
            drift: self.drift,
            halo_a: ((0.25 + 0.75 * self.bass_out) * SHADOW).clamp(0.0, 1.0),
            glow_a: ((0.08 + 0.30 * self.energy) * SHADOW).clamp(0.0, 1.0),
            echo: combo.echo,
            tips: combo.tips,
            tips_a: combo.tips_a,
            blob: combo.blob,
            blob_edge: combo.blob_edge,
            blob_a: self.blob.e_avg,
            blob_shadow_a: if on { ((0.08 + 0.30 * self.energy) * SHADOW * self.blob.e_avg).clamp(0.0, 1.0) } else { 0.0 },
            front: combo.front,
            front_a: combo.front_a,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn combo(&mut self, on: bool, bars: &[f32; SIDE], r0: f32, sway: f32, kick: bool, calm: bool, dt: f32) -> Combo {
        let b = &mut *self.blob;
        for kk in 0..BNB {
            let i = if kk < SIDE { kk } else { BNB - 1 - kk };
            b.tips[kk] = r0 + 8.0 + bars[i] * 178.0;
            if on && b.ek[kk] > 0.0 {
                let edge = b.out_r(kk * (BSM / BNB) + BSM / BNB / 2) + 3.0;
                b.tips[kk] += (edge - b.tips[kk]) * b.ek[kk];
            }
        }
        for kk in 0..BNB {
            let i = if kk < SIDE { kk } else { BNB - 1 - kk };
            let g = r0 + 5.0 + self.peak[i] * 184.0;
            b.glow[kk] = if on && b.ek[kk] > 0.0 {
                let edge = b.out_r(kk * (BSM / BNB) + BSM / BNB / 2);
                (g + (edge - g) * b.ek[kk]).min(TIPS_EDGE)
            } else {
                g
            };
        }
        let glow = rays_path(&b.glow, r0, sway);
        for e in b.echoes.iter_mut() {
            e.age += dt;
        }
        b.echoes.retain(|e| e.age < ECHO_LIFE);
        if kick && ECHO > 0.0 {
            if b.echoes.len() == ECHO_MAX {
                b.echoes.remove(0);
            }
            let mut pts = [(0f32, 0f32); BNB];
            for (kk, p) in pts.iter_mut().enumerate() {
                *p = polar(b.tips[kk].min(BLOB_EDGE), (kk as f32 + 0.5) * BD + sway);
            }
            b.echoes.push(Echo { path: smooth_loop(&pts), age: 0.0, power: 0.5 + 0.5 * self.bass });
        }
        let mut echo: [(String, f32, f32, f32); ECHO_MAX] = Default::default();
        for (slot, e) in echo.iter_mut().zip(b.echoes.iter()) {
            let a = e.age / ECHO_LIFE;
            let alpha = e.power * (1.0 - a).powf(1.6) * 0.8 * ECHO;
            if alpha <= 0.004 {
                continue;
            }
            let sc = 1.0 + ECHO_GROW * (1.0 - (1.0 - a) * (1.0 - a));
            *slot = (e.path.clone(), alpha.min(1.0), a, sc);
        }
        if !calm || self.tips.is_empty() {
            let mut pts = [(0f32, 0f32); BNB];
            for (kk, p) in pts.iter_mut().enumerate() {
                *p = polar(b.tips[kk].min(TIPS_EDGE), (kk as f32 + 0.5) * BD + sway);
            }
            self.tips = smooth_loop(&pts);
        }
        let tips_a = 0.22 * ECHO.min(1.0) * (1.0 - b.e_avg);
        let (mut blob, mut blob_edge) = (String::new(), String::new());
        let (mut front, mut front_a) = ([(C, C); 2], 0.0);
        if on {
            blob.reserve(BSM * 2 * 13 + 64);
            blob_edge.reserve(BSM * 13 + 16);
            b.paths(sway, &mut blob, &mut blob_edge);
            if matches!(b.mode, Mode::Join | Mode::Split) {
                let f = b.front.clamp(0.0, 1.0);
                front_a = 0.4 * (f * PI).sin() * 0.8;
                front = [polar(r0 + 110.0, f * PI + sway), polar(r0 + 110.0, -f * PI + sway)];
            }
        }
        Combo { glow, echo, tips: self.tips.clone(), tips_a, blob, blob_edge, front, front_a }
    }

    fn wave_path(&mut self, hit: &[f32; 4], fresh: bool, real_dt: f32, sway: f32) -> String {
        if fresh {
            for n in 1..=MODES {
                let g = if n <= 3 {
                    1
                } else if n <= 6 {
                    2
                } else {
                    3
                };
                let s = hit[g].max(0.5 * hit[0]).powf(1.5);
                let w = wob_w(n);
                let (r1, r2) = (self.rnd(), self.rnd());
                let v = &mut self.wob_v[n - 1];
                let dir = if v.abs() > 1.0 {
                    v.signum()
                } else if r1 < 0.5 {
                    -1.0
                } else {
                    1.0
                };
                *v += (dir * s * WOB_HIT / (n as f32).sqrt() + (r2 - 0.5) * WOB_STIR * self.energy) * w;
            }
        }
        let steps = ((real_dt * 600.0).ceil() as usize).max(1);
        let h = real_dt / steps as f32;
        for _ in 0..steps {
            for n in 1..=MODES {
                let w = wob_w(n);
                let (x, v) = (&mut self.wob_x[n - 1], &mut self.wob_v[n - 1]);
                *v += (-w * w * *x - 2.0 * WOB_ZETA * w * *v) * h;
                *x += *v * h;
            }
        }
        let rw = 214.0 + self.bass_out * 16.0;
        let mut amp = 0f32;
        let mut pts = [(0f32, 0f32); 2 * WPTS - 2];
        for j in 0..WPTS {
            let th = j as f32 / (WPTS - 1) as f32 * PI;
            let sum: f32 = (1..=MODES).map(|n| self.wob_x[n - 1] * (n as f32 * th).cos()).sum();
            let lim = if sum > 0.0 { WOB_OUT } else { WOB_IN };
            let d = lim * (sum / lim).tanh();
            amp = amp.max(d.abs());
            let r = rw + d;
            pts[j] = polar(r, th + sway);
            if j > 0 && j < WPTS - 1 {
                pts[2 * WPTS - 2 - j] = polar(r, -th + sway);
            }
        }
        self.wave_amp = amp;
        smooth_loop(&pts)
    }

    fn particles(&mut self, dt: f32, kick: bool, k: &impl Fn(f32) -> f32) -> Vec<[f32; 4]> {
        let swirl = 0.10 + 0.55 * self.energy;
        let push = 1.0 + 7.0 * self.bass;
        let relax = k(0.93);
        let silent = self.energy < 0.03;
        for i in 0..PARTS {
            let extra = if kick { 200.0 + self.rnd() * 220.0 } else { 0.0 };
            let p = &mut self.parts[i];
            if !p.on {
                continue;
            }
            p.v += extra;
            p.r += p.v * dt * push;
            p.v = 30.0 + (p.v - 30.0) * relax;
            if silent {
                p.v = p.v.max(120.0);
            }
            p.a += swirl * p.spin * dt;
            p.age += dt;
            if p.r > EDGE {
                p.on = false;
            }
        }
        let alive = self.parts.iter().filter(|p| p.on).count();
        let target = if self.energy > 0.03 { (PARTS as f32 * (0.25 + 0.75 * self.energy)) as usize } else { 0 };
        let mut spawn = (if kick { 9 } else { 2 }).min(target.saturating_sub(alive));
        for i in 0..PARTS {
            if spawn == 0 {
                break;
            }
            if self.parts[i].on {
                continue;
            }
            spawn -= 1;
            let (a, r, v, s, sp) = (self.rnd(), self.rnd(), self.rnd(), self.rnd(), self.rnd());
            self.parts[i] = Part {
                on: true,
                a: a * 2.0 * PI,
                r: 240.0 + r * 25.0,
                v: 25.0 + v * 45.0 + if kick { 160.0 } else { 0.0 },
                size: 3.0 + s * s * 7.0,
                spin: 0.6 + sp * 0.8,
                age: 0.0,
            };
        }
        let dim = 0.35 + 0.65 * self.energy;
        self.parts
            .iter()
            .map(|p| {
                if !p.on {
                    return [0.5, 0.5, 0.0, 0.0];
                }
                let (x, y) = polar(p.r, p.a);
                let fade_in = (p.age / 0.4).min(1.0);
                let fade_out = ((EDGE - p.r) / 140.0).clamp(0.0, 1.0);
                let alpha = fade_in * fade_out * dim * (0.55 + 0.45 * (p.size - 3.0) / 7.0);
                [x / 1000.0, y / 1000.0, p.size / 1000.0, alpha]
            })
            .collect()
    }
}

struct Combo {
    glow: String,
    echo: [(String, f32, f32, f32); ECHO_MAX],
    tips: String,
    tips_a: f32,
    blob: String,
    blob_edge: String,
    front: [(f32, f32); 2],
    front_a: f32,
}

fn xorshift(x: &mut u32) -> f32 {
    *x ^= *x << 13;
    *x ^= *x >> 17;
    *x ^= *x << 5;
    (*x >> 8) as f32 / (1u32 << 24) as f32
}

fn polar(r: f32, th: f32) -> (f32, f32) {
    (C + r * th.sin(), C - r * th.cos())
}

fn smooth_side(v: &[f32; BANDS]) -> [f32; SIDE] {
    let mut s = [0f32; SIDE];
    for (i, x) in s.iter_mut().enumerate() {
        let p = i as f32 / (SIDE - 1) as f32 * TOP_BAND;
        let b = p as usize;
        let f = p - b as f32;
        *x = v[b] * (1.0 - f) + v[(b + 1).min(BANDS - 1)] * f;
    }
    let mut out = [0f32; SIDE];
    for i in 0..SIDE {
        let a = s[i.saturating_sub(1)];
        let c = s[(i + 1).min(SIDE - 1)];
        out[i] = 0.2 * a + 0.6 * s[i] + 0.2 * c;
    }
    out
}

fn bars_path(v: &[f32; SIDE], r0: f32, min: f32, len: f32, sway: f32) -> String {
    let mut s = String::with_capacity(SIDE * 2 * 20);
    let mut p = Pen::new(&mut s);
    for (i, &x) in v.iter().enumerate() {
        let th = (i as f32 + 0.5) / SIDE as f32 * PI;
        let r1 = r0 + min + x * len;
        for t in [th + sway, -th + sway] {
            p.move_to(polar(r0, t));
            p.line_to(polar(r1, t));
        }
    }
    s
}

fn rays_path(r: &[f32; BNB], r0: f32, sway: f32) -> String {
    let mut s = String::with_capacity(BNB * 20);
    let mut p = Pen::new(&mut s);
    for (kk, &r1) in r.iter().enumerate() {
        let t = (kk as f32 + 0.5) * BD + sway;
        p.move_to(polar(r0, t));
        p.line_to(polar(r1, t));
    }
    s
}

struct Pen<'a> {
    s: &'a mut String,
    at: (i32, i32),
    start: (i32, i32),
    first: bool,
}

impl<'a> Pen<'a> {
    fn new(s: &'a mut String) -> Self {
        Pen { s, at: (0, 0), start: (0, 0), first: true }
    }

    fn q(p: (f32, f32)) -> (i32, i32) {
        ((p.0 * 10.0).round() as i32, (p.1 * 10.0).round() as i32)
    }

    fn num(&mut self, n: i32, lead: bool) {
        if n < 0 {
            self.s.push('-');
        } else if !lead {
            self.s.push(' ');
        }
        let a = n.unsigned_abs();
        let mut buf = [0u8; 12];
        let mut p = buf.len();
        let mut i = a / 10;
        loop {
            p -= 1;
            buf[p] = b'0' + (i % 10) as u8;
            i /= 10;
            if i == 0 {
                break;
            }
        }
        self.s.push_str(std::str::from_utf8(&buf[p..]).unwrap_or("0"));
        if a % 10 != 0 {
            self.s.push('.');
            self.s.push((b'0' + (a % 10) as u8) as char);
        }
    }

    fn cmd(&mut self, c: char, d: &[i32]) {
        self.s.push(c);
        for (k, &n) in d.iter().enumerate() {
            self.num(n, k == 0);
        }
    }

    fn move_to(&mut self, p: (f32, f32)) {
        let p = Self::q(p);
        if self.first {
            self.cmd('M', &[p.0, p.1]);
            self.first = false;
        } else {
            self.cmd('m', &[p.0 - self.at.0, p.1 - self.at.1]);
        }
        (self.at, self.start) = (p, p);
    }

    fn line_to(&mut self, p: (f32, f32)) {
        let p = Self::q(p);
        self.cmd('l', &[p.0 - self.at.0, p.1 - self.at.1]);
        self.at = p;
    }

    fn quad_to(&mut self, c: (f32, f32), p: (f32, f32)) {
        let (c, p) = (Self::q(c), Self::q(p));
        self.cmd('q', &[c.0 - self.at.0, c.1 - self.at.1, p.0 - self.at.0, p.1 - self.at.1]);
        self.at = p;
    }

    fn close(&mut self) {
        self.s.push('Z');
        self.at = self.start;
    }
}

fn smooth_loop(p: &[(f32, f32)]) -> String {
    let n = p.len();
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let mut s = String::with_capacity(n * 20);
    let mut pen = Pen::new(&mut s);
    pen.move_to(mid(p[n - 1], p[0]));
    for i in 0..n {
        pen.quad_to(p[i], mid(p[i], p[(i + 1) % n]));
    }
    pen.close();
    s
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

fn parts_paths(ps: &[[f32; 4]]) -> [String; 6] {
    let mut out: [String; 6] = Default::default();
    for p in ps {
        let [x, y, size, alpha] = *p;
        if alpha <= 0.02 || size <= 0.0 {
            continue;
        }
        let kind = if size > 0.0065 { 0 } else { 3 };
        let level = if alpha > 0.6 { 0 } else if alpha > 0.3 { 1 } else { 2 };
        let r = (size * 1000.0 / 2.0).max(0.9);
        let (cx, cy) = (x * 1000.0, y * 1000.0);
        let _ = write!(out[kind + level], "M{:.1} {:.1}a{r:.1} {r:.1} 0 1 0 {:.1} 0a{r:.1} {r:.1} 0 1 0 {:.1} 0Z", cx - r, cy, 2.0 * r, -2.0 * r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    include!("vis_demo.rs");

    #[derive(Default, Clone, Copy)]
    struct Stat {
        bars: f32,
        energy: f32,
        bass: f32,
        kicks: u32,
        n: u32,
        ring: f32,
        top: f32,
        full: f32,
        hit: f32,
        tall: f32,
    }

    struct Run {
        stats: Vec<Stat>,
        us: f64,
        us_plain: f64,
        us_blob: f64,
        events: Vec<(f32, Mode)>,
        max_len: [usize; 4],
        calm: u32,
        level: Vec<f32>,
        echo_life: f32,
        peak: f32,
        sat: f32,
        early: Vec<f32>,
    }

    const STARTS: [f32; 6] = [0.0, 4.0, 14.0, 24.0, 28.0, 31.0];
    const NAMES: [&str; 6] = ["вступление", "куплет", "припев", "тихо", "пауза", "припев 2"];

    const SONG: f32 = 41.0;

    thread_local! {
        static NO_GUARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn run(track: &[f32], vol: impl Fn(f32) -> f32, hints: &[f32], agc: bool, reopen: bool) -> Run {
        run_at(track, vol, hints, agc, if reopen { SONG } else { f32::INFINITY }, 0.01)
    }

    fn run_at(track: &[f32], vol: impl Fn(f32) -> f32, hints: &[f32], agc: bool, reopen_at: f32, step: f32) -> Run {
        let track: Vec<f32> = track.iter().chain(track.iter()).copied().collect();
        let mut an = Analyzer::new();
        let mut sc = Scene::new();
        let mut ag = Agc::new(f32::NAN);
        let guard = !NO_GUARD.with(|g| g.get());
        ag.guard = guard;
        let mut bands = vec![0f32; BANDS];
        let mut lin = vec![0f32; N];
        let hop = (RATE * 0.01) as usize;
        let dt = frame_dt(std::time::Duration::from_secs_f32(step));
        let mut r = Run { stats: vec![Stat::default(); 6], us: 0.0, us_plain: 0.0, us_blob: 0.0, events: vec![], max_len: [0; 4], calm: 0, level: vec![0.0; 6], echo_life: 0.0, peak: 0.0, sat: 0.0, early: vec![] };
        let (mut n_plain, mut n_blob, mut frames) = (0u32, 0u32, 0u32);
        let mut mode = Mode::Bars;
        let mut hint = 0;
        let mut reopened = false;
        let mut echo_seen: std::collections::HashMap<String, (f32, f32)> = Default::default();
        let mut k = 0u64;
        let mut last_pos = 0usize;
        loop {
            let tf = k as f32 * step;
            k += 1;
            let pos = N + ((tf * 100.0 + 1e-3) as usize) * hop;
            if pos > track.len() {
                break;
            }
            let t = tf + N as f32 / RATE;
            if !reopened && t >= reopen_at {
                reopened = true;
                let peak = sc.loud_peak();
                sc = Scene::new();
                sc.set_loud_peak(peak);
                ag = Agc::new(ag.level);
                ag.guard = guard;
            }
            for i in 0..N {
                let ti = (pos - N + i) as f32 / RATE;
                lin[i] = track[pos - N + i] * vol(ti);
            }
            if hint < hints.len() && t >= hints[hint] {
                ag.hint();
                hint += 1;
            }
            let t0 = Instant::now();
            if agc {
                ag.apply(&mut lin, dt);
            }
            an.bands(&lin, &mut bands);
            sc.set_settling(agc && ag.settling());
            sc.new_audio(pos != last_pos);
            last_pos = pos;
            let f = sc.step(&bands, &lin, dt);
            for e in f.echo.iter().filter(|e| e.1 > 0.0) {
                echo_seen.entry(e.0.clone()).or_insert((t, t)).1 = t;
            }
            let el = t0.elapsed().as_secs_f64();
            r.us += el;
            frames += 1;
            if sc.blob.on() {
                r.us_blob += el;
                n_blob += 1;
            } else {
                r.us_plain += el;
                n_plain += 1;
            }
            if sc.blob.mode != mode {
                mode = sc.blob.mode;
                if t >= SONG {
                    r.events.push((t - SONG, mode));
                }
            }
            if sc.quiet() && t >= SONG {
                r.calm += 1;
            }
            if t >= SONG {
                r.peak = r.peak.max(sc.loud_peak());
                let mean = f.bands.iter().sum::<f32>() / BANDS as f32;
                if mean > 0.9 {
                    r.sat += step;
                }
                let q = (t - SONG - 3.0) / 0.25;
                if (0.0..12.0).contains(&q) && (q - q.round()).abs() * 0.25 < step * 0.5 {
                    r.early.push(((t - SONG - 3.0 + 0.001) * 100.0).round() / 100.0);
                    r.early.push((ag.level * 10.0).round() / 10.0);
                    r.early.push((mean * 100.0).round() / 100.0);
                }
            }
            let echo_len: usize = f.echo.iter().map(|e| e.0.len()).sum();
            for (m, l) in r.max_len.iter_mut().zip([f.ring.len(), f.blob.len(), f.blob_edge.len(), echo_len]) {
                *m = (*m).max(l);
            }
            let ts = t - SONG;
            let sec = STARTS.iter().rposition(|&s| ts >= s).unwrap_or(0);
            if ts >= 0.0 && ts - STARTS[sec] >= 2.0 {
                let s = &mut r.stats[sec];
                s.bars += f.bands.iter().sum::<f32>() / BANDS as f32;
                s.energy += f.energy;
                s.bass += f.bass;
                s.n += 1;
                if sc.since_kick == 0.0 {
                    s.kicks += 1;
                }
                let rb = &sc.ring_bars;
                let over = rb.iter().filter(|&&x| x > 0.9).count();
                s.ring += rb.iter().sum::<f32>() / SIDE as f32;
                s.top += over as f32 / SIDE as f32;
                if over * 2 >= SIDE {
                    s.full += 1.0;
                }
                if rb.iter().any(|&x| x > 0.75) {
                    s.tall += 1.0;
                }
                if over > 0 {
                    s.hit += 1.0;
                }
                r.level[sec] += ag.level;
            }
        }
        r.echo_life = echo_seen.values().map(|(a, b)| b - a).fold(0.0, f32::max);
        for (s, l) in r.stats.iter_mut().zip(r.level.iter_mut()) {
            let n = s.n.max(1) as f32;
            s.bars /= n;
            s.energy /= n;
            s.bass /= n;
            s.ring /= n;
            s.top /= n;
            s.full /= n;
            s.hit /= n;
            s.tall /= n;
            *l /= n;
        }
        r.us = r.us / frames as f64 * 1e6;
        r.us_plain = r.us_plain / n_plain.max(1) as f64 * 1e6;
        r.us_blob = r.us_blob / n_blob.max(1) as f64 * 1e6;
        r
    }

    #[test]
    fn skip_equals_steps() {
        let track = song();
        let at = |s: f32| (s * RATE) as usize;
        for (step, pause) in [(1.0 / 60.0, 20.0f32), (1.0 / 240.0, 20.0), (1.0 / 60.0, 90.0)] {
            let mut snd = vec![0f32; N];
            snd.extend_from_slice(&track[at(14.0)..at(24.0)]);
            snd.resize(snd.len() + at(pause), 0.0);
            let music = snd.len();
            snd.extend_from_slice(&track[at(31.0)..at(41.0)]);
            let dt = frame_dt(std::time::Duration::from_secs_f32(step));
            let hop = (RATE * 0.01) as usize;
            let run = |fast: bool| {
                let (mut an, mut sc, mut ag) = (Analyzer::new(), Scene::new(), Agc::new(f32::NAN));
                let (mut bands, mut lin) = (vec![0f32; BANDS], vec![0f32; N]);
                let mut out: Vec<([f32; SIDE], f32, f32, Mode)> = vec![];
                let (mut last, mut idle, mut skipped) = (0usize, None::<(f32, u32)>, 0.0f32);
                for k in 0u64.. {
                    let t = k as f32 * step;
                    let pos = N + (t * 100.0 + 1e-3) as usize * hop;
                    if pos > snd.len() {
                        break;
                    }
                    let packets = ((pos - last) / hop) as u32;
                    last = pos;
                    if let Some((t0, n)) = idle {
                        if pos <= music {
                            idle = Some((t0, n + packets));
                            continue;
                        }
                        sc.skip(t - step - t0, step, n);
                        skipped = t - t0;
                        idle = None;
                    }
                    lin.copy_from_slice(&snd[pos - N..pos]);
                    ag.apply(&mut lin, dt);
                    an.bands(&lin, &mut bands);
                    sc.set_settling(ag.settling());
                    sc.new_audio(packets > 0);
                    sc.step(&bands, &lin, dt);
                    if pos > music {
                        out.push((sc.ring_bars, sc.energy, sc.bass, sc.blob.mode));
                    }
                    if fast && t > 10.0 && pos <= music && sc.quiet() && ag.still() && sc.still() {
                        idle = Some((t, 0));
                    }
                }
                (out, skipped)
            };
            let ((a, _), (b, skipped)) = (run(false), run(true));
            assert!(skipped > pause * 0.4, "пауза {pause} с: сцена стояла только {skipped} с");
            assert_eq!(a.len(), b.len());
            let mut worst = 0f32;
            for (x, y) in a.iter().zip(&b) {
                for (p, q) in x.0.iter().zip(&y.0) {
                    worst = worst.max((p - q).abs());
                }
                worst = worst.max((x.1 - y.1).abs()).max((x.2 - y.2).abs());
                assert_eq!(x.3, y.3, "клякса: шаг {step}, пауза {pause}");
            }
            eprintln!("пауза {pause} с, шаг {:.1} мс: стояла {skipped:.1} с, наибольшая разница {worst:.6}", step * 1000.0);
            assert!(worst < 2e-3, "шаг {step}, пауза {pause}: {worst}");
        }
    }

    fn print(name: &str, r: &Run) {
        eprintln!("{name}: кадр {:.0} мкс (без кляксы {:.0}, с кляксой {:.0}), строки {:?}, кадров покоя {}", r.us, r.us_plain, r.us_blob, r.max_len, r.calm);
        for ((s, n), l) in r.stats.iter().zip(NAMES).zip(&r.level) {
            eprintln!("  {n:>10}: полосы {:.3} громкость {:.3} бас {:.3} ударов {:>2} опора {l:.1} дБ; кольцо {:.3}, выше 0,9 {:.1}%, полный круг {:.1}%", s.bars, s.energy, s.bass, s.kicks, s.ring, s.top * 100.0, s.full * 100.0);
        }
        let ev: Vec<String> = r.events.iter().map(|(t, m)| format!("{t:.1} {m:?}")).collect();
        eprintln!("  клякса: {}", ev.join(", "));
    }

    #[test]
    fn volume_independent() {
        let track = song();
        for vol in [1.0, 0.3, 0.1] {
            print(&format!("без выравнивания, громкость {vol}"), &run(&track, |_| vol, &[], false, false));
        }
        let vols = [1.0f32, 0.3, 0.1, 0.01];
        let runs: Vec<Run> = vols.iter().map(|&v| run(&track, move |_| v, &[], true, false)).collect();
        for (r, v) in runs.iter().zip(vols) {
            print(&format!("с выравниванием, громкость {v}"), r);
        }
        let base = &runs[0];
        for r in &runs[1..3] {
            for (sec, (a, b)) in base.stats.iter().zip(&r.stats).enumerate() {
                if sec == 4 {
                    continue;
                }
                let tol = 0.01;
                assert!((a.bars - b.bars).abs() < tol, "{}: полосы {} против {}", NAMES[sec], a.bars, b.bars);
                assert!((a.energy - b.energy).abs() < tol, "{}: громкость {} против {}", NAMES[sec], a.energy, b.energy);
                assert!((a.bass - b.bass).abs() < tol, "{}: бас {} против {}", NAMES[sec], a.bass, b.bass);
                assert!((a.kicks as i32 - b.kicks as i32).abs() <= 1, "{}: ударов {} против {}", NAMES[sec], a.kicks, b.kicks);
            }
            assert_eq!(base.events.len(), r.events.len(), "клякса: {:?} против {:?}", base.events, r.events);
            for (a, b) in base.events.iter().zip(&r.events) {
                assert!(a.1 == b.1 && (a.0 - b.0).abs() < 0.5, "клякса: {:?} против {:?}", base.events, r.events);
            }
        }
        let s = &base.stats;
        assert!(s[1].bars < s[2].bars * 0.8 && s[3].bars < s[2].bars * 0.5, "куплет {} тихо {} припев {}", s[1].bars, s[3].bars, s[2].bars);
        assert!(s[4].bars < 0.01);
        let ev: Vec<(f32, Mode)> = base.events.iter().skip_while(|e| e.1 != Mode::Join).copied().collect();
        for (j, &(t, m)) in ev.iter().enumerate() {
            if m == Mode::Join {
                assert!((14.0..24.0).contains(&t) || t >= 31.0, "клякса не в припеве: {ev:?}");
                if j >= 1 {
                    assert!(t - ev[j - 1].0 >= BLOB_EVERY - 0.05, "{ev:?}");
                }
            }
        }
        assert!(ev.len() >= 4 && ev[0].1 == Mode::Join, "{ev:?}");
        assert!(ev[1].1 == Mode::Blob && ev[2].1 == Mode::Split && ev[3].1 == Mode::Bars, "{ev:?}");
        for v in [1.0, 0.1] {
            let r = run(&track, |_| v, &[], true, true);
            print(&format!("открыли заново, громкость {v}"), &r);
            let ev: Vec<(f32, Mode)> = r.events.iter().skip_while(|e| e.1 != Mode::Join).copied().collect();
            assert!(ev.len() >= 4 && (14.0..24.0).contains(&ev[0].0), "{ev:?}");
            assert!(ev[1].1 == Mode::Blob && ev[2].1 == Mode::Split && ev[3].1 == Mode::Bars, "{ev:?}");
            assert!((ev[1].0 - ev[0].0 - BLOB_JOIN).abs() < 0.05, "{ev:?}");
            assert!(ev[2].0 - ev[1].0 > 5.0 && ev[2].0 - ev[1].0 < 6.6, "{ev:?}");
            assert!((ev[3].0 - ev[2].0 - BLOB_SPLIT).abs() < 0.05, "{ev:?}");
        }
    }

    fn slint_points(s: &str) -> Vec<(f32, f32)> {
        use slint::private_unstable_api::re_exports::PathData;
        PathData::Commands(s.into())
            .iter()
            .unwrap()
            .iter()
            .filter_map(|e| {
                let d = format!("{e:?}");
                if d.starts_with("End") {
                    return None;
                }
                let nums: Vec<f32> = d.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e')).filter_map(|x| x.parse().ok()).collect();
                let n = nums.len();
                (n >= 2).then(|| (nums[n - 2], nums[n - 1]))
            })
            .collect()
    }

    #[test]
    fn pen_parses() {
        let mut rng = 0x2545_F491u32;
        let pts: Vec<(f32, f32)> = (0..3000).map(|_| (xorshift(&mut rng) * 1100.0 - 50.0, xorshift(&mut rng) * 1100.0 - 50.0)).collect();
        let mut s = String::new();
        let mut p = Pen::new(&mut s);
        let mut want = vec![];
        for (i, &q) in pts.iter().enumerate() {
            match i % 500 {
                0 => {
                    if i > 0 {
                        p.close();
                    }
                    p.move_to(q);
                }
                _ if i % 3 == 0 => p.quad_to((q.0 + 3.3, q.1 - 7.7), q),
                _ => p.line_to(q),
            }
            want.push(q);
        }
        p.close();
        let got = slint_points(&s);
        assert!(got.len() >= want.len(), "{} событий из {}", got.len(), want.len());
        let mut j = 0;
        for w in &want {
            while j < got.len() && ((got[j].0 - w.0).abs() > 0.051 || (got[j].1 - w.1).abs() > 0.051) {
                j += 1;
            }
            assert!(j < got.len(), "точка {w:?} не найдена");
            j += 1;
        }
    }

    #[test]
    fn path_cost() {
        use slint::private_unstable_api::re_exports::PathData;
        let parse = |s: &str| -> usize {
            if s.is_empty() {
                return 0;
            }
            let it = PathData::Commands(s.into()).iter().unwrap();
            it.iter().count()
        };
        let track = song();
        let track: Vec<f32> = track.iter().chain(track.iter()).copied().collect();
        let (mut an, mut sc, mut ag) = (Analyzer::new(), Scene::new(), Agc::new(f32::NAN));
        let (mut bands, mut lin) = (vec![0f32; BANDS], vec![0f32; N]);
        let hop = (RATE * 0.01) as usize;
        let mut pos = N;
        let (mut us_plain, mut n_plain, mut us_blob, mut n_blob, mut ev_blob) = (0f64, 0u32, 0f64, 0u32, 0usize);
        let (mut worst_us, mut worst_bytes) = (0f64, 0usize);
        let mut worst: Vec<String> = vec![];
        let (mut abs_plain, mut abs_blob, mut old_bytes) = (0f64, 0f64, 0usize);
        while pos <= track.len() {
            lin.copy_from_slice(&track[pos - N..pos]);
            ag.apply(&mut lin, 0.01);
            an.bands(&lin, &mut bands);
            let f = sc.step(&bands, &lin, 0.01);
            pos += hop;
            let mut all: Vec<&str> = vec![&f.ring, &f.glow, &f.wave, &f.tips, &f.blob, &f.blob_edge, &f.blob_edge, &f.blob_edge];
            all.extend(f.parts.iter().map(|s| s.as_str()));
            all.extend(f.echo.iter().filter(|e| e.1 > 0.0).map(|e| e.0.as_str()));
            let bytes: usize = all.iter().map(|s| s.len()).sum();
            let t0 = Instant::now();
            let mut events = 0;
            for _ in 0..3 {
                events = all.iter().map(|s| parse(s)).sum::<usize>();
            }
            let us = t0.elapsed().as_secs_f64() * 1e6 / 3.0;
            let old: Vec<String> = all.iter().map(|s| abs_of(s)).collect();
            let t0 = Instant::now();
            for _ in 0..3 {
                old.iter().for_each(|s| {
                    parse(s);
                });
            }
            let us_abs = t0.elapsed().as_secs_f64() * 1e6 / 3.0;
            if f.blob.is_empty() {
                us_plain += us;
                abs_plain += us_abs;
                n_plain += 1;
            } else {
                us_blob += us;
                abs_blob += us_abs;
                old_bytes = old_bytes.max(old.iter().map(|s| s.len()).sum());
                n_blob += 1;
                ev_blob = ev_blob.max(events);
                if bytes > worst_bytes {
                    worst_bytes = bytes;
                    worst_us = us;
                    worst = vec![f.blob.clone(), f.blob_edge.clone(), f.ring.clone(), f.glow.clone(), f.wave.clone(), f.tips.clone()];
                    worst.extend(f.echo.iter().filter(|e| e.1 > 0.0).map(|e| e.0.clone()));
                }
            }
        }
        eprintln!(
            "разбор путей Slint на кадр: без кляксы {:.0} мкс, с кляксой {:.0} мкс; самый тяжёлый кадр {} КБ строк, {:.0} мкс; событий до {}",
            us_plain / n_plain.max(1) as f64,
            us_blob / n_blob.max(1) as f64,
            worst_bytes / 1024,
            worst_us,
            ev_blob
        );
        eprintln!("  строки тяжёлого кадра (клякса, край, кольцо, послесвечение, волна, линия, эхо…): {:?}", worst.iter().map(|s| s.len()).collect::<Vec<_>>());
        eprintln!(
            "  те же точки абсолютной записью: без кляксы {:.0} мкс, с кляксой {:.0} мкс, самый тяжёлый кадр до {} КБ",
            abs_plain / n_plain.max(1) as f64,
            abs_blob / n_blob.max(1) as f64,
            old_bytes / 1024
        );
    }

    fn abs_of(s: &str) -> String {
        use std::fmt::Write as _;
        if s.contains('a') {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len() * 3 / 2);
        let (mut at, mut start) = ((0f32, 0f32), (0f32, 0f32));
        let mut cmd = ' ';
        let mut nums: Vec<f32> = vec![];
        let flush =|cmd: char, nums: &mut Vec<f32>, out: &mut String, at: &mut (f32, f32), start: &mut (f32, f32)| {
            match cmd {
                'M' | 'm' => {
                    *at = if cmd == 'M' { (nums[0], nums[1]) } else { (at.0 + nums[0], at.1 + nums[1]) };
                    *start = *at;
                    let _ = write!(out, "M{:.1} {:.1}", at.0, at.1);
                }
                'l' => {
                    *at = (at.0 + nums[0], at.1 + nums[1]);
                    let _ = write!(out, "L{:.1} {:.1}", at.0, at.1);
                }
                'q' => {
                    let c = (at.0 + nums[0], at.1 + nums[1]);
                    *at = (at.0 + nums[2], at.1 + nums[3]);
                    let _ = write!(out, "Q{:.1} {:.1} {:.1} {:.1}", c.0, c.1, at.0, at.1);
                }
                'Z' => {
                    out.push('Z');
                    *at = *start;
                }
                _ => {}
            }
            nums.clear();
        };
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let c = b[i] as char;
            if c.is_ascii_alphabetic() {
                if cmd != ' ' {
                    flush(cmd, &mut nums, &mut out, &mut at, &mut start);
                }
                cmd = c;
                i += 1;
            } else if c == ' ' {
                i += 1;
            } else {
                let st = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                nums.push(s[st..i].parse().unwrap());
            }
        }
        if cmd != ' ' {
            flush(cmd, &mut nums, &mut out, &mut at, &mut start);
        }
        out
    }

    #[test]
    fn frame_240hz() {
        let track = song();
        let slow = run_at(&track, |_| 1.0, &[], true, SONG, 0.01);
        let fast = run_at(&track, |_| 1.0, &[], true, SONG, 0.0043);
        print("кадр 10 мс", &slow);
        print("кадр 4,3 мс", &fast);
        eprintln!("эхо видно: 10 мс {:.2} с, 4,3 мс {:.2} с", slow.echo_life, fast.echo_life);
        for r in [&slow, &fast] {
            let ev: Vec<(f32, Mode)> = r.events.iter().skip_while(|e| e.1 != Mode::Join).copied().collect();
            assert!(ev.len() >= 4 && (14.0..24.0).contains(&ev[0].0), "{ev:?}");
            assert!(ev[1].1 == Mode::Blob && ev[2].1 == Mode::Split && ev[3].1 == Mode::Bars, "{ev:?}");
            assert!((ev[1].0 - ev[0].0 - BLOB_JOIN).abs() < 0.05, "склейка: {ev:?}");
            assert!(ev[2].0 - ev[1].0 > 5.0 && ev[2].0 - ev[1].0 < 6.6, "держится: {ev:?}");
            assert!((ev[3].0 - ev[2].0 - BLOB_SPLIT).abs() < 0.05, "разрыв: {ev:?}");
            if let Some(next) = ev.iter().skip(4).find(|e| e.1 == Mode::Join) {
                assert!(next.0 - ev[3].0 >= BLOB_EVERY - 0.05, "{ev:?}");
            }
            assert!(r.echo_life > 1.3 && r.echo_life < 1.5, "эхо {:.2} с", r.echo_life);
        }
        let (a, b) = (&slow.events, &fast.events);
        assert_eq!(a.len(), b.len(), "{a:?} против {b:?}");
        for (x, y) in a.iter().zip(b) {
            assert!(x.1 == y.1 && (x.0 - y.0).abs() < 0.5, "{a:?} против {b:?}");
        }
        for (x, y) in slow.stats.iter().zip(&fast.stats) {
            assert!((x.kicks as i32 - y.kicks as i32).abs() <= 2, "ударов {} против {}", x.kicks, y.kicks);
        }
    }

    #[test]
    fn volume_changed_while_closed() {
        let track = song();
        let at = SONG + 14.0;
        let vol = |t: f32| if t < at { 1.0 } else { 0.1 };
        let with = run_at(&track, vol, &[at], true, at, 0.01);
        let without = run_at(&track, vol, &[], true, at, 0.01);
        let steady = run_at(&track, |_| 1.0, &[], true, at, 0.01);
        print("закрыт, 100% на 10%, с подсказкой", &with);
        print("то же без подсказки", &without);
        let (w, wo, st) = (with.stats[2].bars, without.stats[2].bars, steady.stats[2].bars);
        eprintln!("припев (с 16 с): с подсказкой {w:.3}, без {wo:.3}, ровная громкость {st:.3}");
        assert!((w - st).abs() < 0.03, "с подсказкой {w} против {st}");
        assert!(wo < st * 0.7, "без подсказки {wo} против {st}");
    }

    #[test]
    fn quiet_tail_then_song() {
        let one = song();
        let mut track: Vec<f32> = one[(15.0 * RATE) as usize..(18.0 * RATE) as usize].iter().map(|x| x * 0.003).collect();
        track.extend_from_slice(&one[..one.len() - (3.0 * RATE) as usize]);
        let r = run(&track, |_| 1.0, &[SONG + 0.5], true, true);
        let steady = run(&one, |_| 1.0, &[], true, true);
        NO_GUARD.with(|g| g.set(true));
        let old = run(&track, |_| 1.0, &[SONG + 0.5], true, true);
        NO_GUARD.with(|g| g.set(false));
        let shift = |r: &Run| -> Vec<(f32, Mode)> { r.events.iter().map(|&(t, m)| (t - 3.0, m)).collect() };
        let ev = shift(&r);
        eprintln!("хвост, затем трек (секунды трека): клякса {ev:?}; пик громкости {:.3}, без хвоста {:.3}; полосы в пределе {:.2} с, без хвоста {:.2} с", r.peak, steady.peak, r.sat, steady.sat);
        for (name, x) in [("с защитой", &r), ("без защиты", &old)] {
            eprintln!("  {name}: опора и полосы в первые 3 с трека: {:?}", x.early);
        }
        eprintln!("  как было (без защиты): клякса {:?}; пик {:.3}; полосы в пределе {:.2} с", shift(&old), old.peak, old.sat);
        assert!(r.peak < steady.peak + 0.02, "пик {} против {}", r.peak, steady.peak);
        let join = ev.iter().find(|e| e.1 == Mode::Join && e.0 > 0.0).map(|e| e.0);
        assert!(join.is_some_and(|t| t < 24.0), "клякса: {ev:?}");
    }

    #[test]
    fn volume_change() {
        let track = song();
        let vol = |t: f32| if t < SONG + 15.0 { 1.0 } else { 0.1 };
        let with = run(&track, vol, &[SONG + 15.0], true, false);
        let without = run(&track, vol, &[], true, false);
        let steady = run(&track, |_| 1.0, &[], true, false);
        print("смена 100% на 10% на 15 с, с подсказкой", &with);
        print("то же без подсказки", &without);
        assert!((with.stats[2].bars - steady.stats[2].bars).abs() < 0.03, "{} против {}", with.stats[2].bars, steady.stats[2].bars);
    }

    fn phonk() -> Vec<f32> {
        let spb = 60.0 / 130.0;
        let len = (SONG * RATE) as usize;
        let mut out = vec![0f32; len];
        let mut rng = 0x2468_ace1u32;
        let mut noise = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        };
        let roots = [41.2f32, 49.0, 43.65, 36.7];
        let bell = [0, 3, 5, 3, 7, 5, 3, 0];
        let (mut kph, mut bph, mut prev_n) = (0f32, 0f32, 0f32);
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE;
            let beat = t / spb;
            let tb = beat.fract() * spb;
            let bar = (beat / 4.0) as usize % 4;
            let n = noise();
            let hp = n - prev_n;
            prev_n = n;
            let mut x = 0.0;
            let f = 50.0 + 110.0 * (-tb / 0.02).exp();
            kph += 2.0 * PI * f / RATE;
            x += 0.7 * (-tb / 0.12).exp() * kph.sin();
            let t8 = (beat % 2.0) * spb;
            bph += 2.0 * PI * roots[bar] / RATE;
            x += 0.55 * (3.0 * (-t8 / 0.9).exp() * bph.sin()).tanh();
            let tc = (beat - 1.0).rem_euclid(2.0) * spb;
            x += 0.35 * (-tc / 0.09).exp() * n;
            let th = (beat * 4.0).fract() * spb / 4.0;
            x += 0.18 * (-th / 0.015).exp() * hp;
            let q = beat * 2.0;
            let tq = q.fract() * spb / 2.0;
            let semi = bell[q as usize % 8] as f32;
            let fb = 540.0 * 2f32.powf(semi / 12.0);
            let sq = |f: f32| (2.0 * PI * f * t).sin().signum();
            x += 0.12 * (-tq / 0.07).exp() * (sq(fb) + 0.6 * sq(fb * 1.48));
            *o = x;
        }
        let mut ms = 0f32;
        let a = 1.0 - (-1.0 / (0.05 * RATE)).exp();
        for o in out.iter_mut() {
            ms += (*o * *o - ms) * a;
            let g = (0.355 / (ms.sqrt() + 1e-4)).min(4.0);
            *o = (*o * g * 1.2).tanh() * 0.95;
        }
        out
    }

    fn dense(track: &[f32], db: f32) -> Vec<f32> {
        let mut rng = 0x1357_9bdfu32;
        let mut white = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        };
        let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
        let (mut ms, a) = (0f32, 1.0 - (-1.0 / (0.1 * RATE)).exp());
        let k = 10f32.powf(db / 20.0);
        track
            .iter()
            .map(|&x| {
                let w = white();
                b0 = 0.99886 * b0 + w * 0.0555179;
                b1 = 0.99332 * b1 + w * 0.0750759;
                b2 = 0.96900 * b2 + w * 0.1538520;
                b3 = 0.86650 * b3 + w * 0.3104856;
                b4 = 0.55000 * b4 + w * 0.5329522;
                b5 = -0.7616 * b5 - w * 0.0168980;
                let pink = (b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362) * 0.11;
                b6 = w * 0.115926;
                ms += (x * x - ms) * a;
                x + pink * ms.sqrt() / 0.17 * k
            })
            .collect()
    }

    #[test]
    fn headroom() {
        let song = song();
        let tracks = [("условный", song.clone()), ("плотный", dense(&song, -12.0)), ("фонк", dense(&phonk(), -12.0))];
        let line = |r: &Run| -> String {
            let s = &r.stats;
            let one = |i: usize| format!("{:.3}, выше 0,9 {:.1}%, полный круг {:.1}%, удар до предела {:.0}%, выше 0,75 {:.0}%", s[i].ring, s[i].top * 100.0, s[i].full * 100.0, s[i].hit * 100.0, s[i].tall * 100.0);
            format!("куплет {}; припев {}; тихо {:.3}; припев 2 {}", one(1), one(2), s[3].ring, one(5))
        };
        for (name, tr) in &tracks {
            OLD_262.with(|c| c.set(true));
            let old = run(tr, |_| 1.0, &[], true, false);
            OLD_262.with(|c| c.set(false));
            let new = run(tr, |_| 1.0, &[], true, false);
            eprintln!("{name}\n  было:  {}\n  стало: {}", line(&old), line(&new));
            let loud = if *name == "фонк" { vec![1, 2, 5] } else { vec![2, 5] };
            for &i in &loud {
                let (o, n) = (&old.stats[i], &new.stats[i]);
                let _ = o;
                assert!(n.top < 0.03, "{name} {}: выше 0,9 {:.3}", NAMES[i], n.top);
                assert!(n.full == 0.0, "{name} {}: полный круг {:.3}", NAMES[i], n.full);
                assert!((0.22..0.40).contains(&n.ring), "{name} {}: средняя высота {:.3}", NAMES[i], n.ring);
                assert!(n.tall > 0.25, "{name} {}: удары не раскрывают кольцо: {:.3}", NAMES[i], n.tall);
                assert!(n.hit > 0.01, "{name} {}: до предела не доходит: {:.3}", NAMES[i], n.hit);
            }
            if *name != "фонк" {
                let s = &new.stats;
                assert!(s[1].ring < 0.82 * s[2].ring && s[3].ring < 0.4 * s[2].ring, "{name}: куплет {} тихо {} припев {}", s[1].ring, s[3].ring, s[2].ring);
            }
        }
        let a = run(&tracks[2].1, |_| 1.0, &[], true, false);
        let b = run(&tracks[2].1, |_| 0.1, &[], true, false);
        eprintln!("фонк на 10%: {}", line(&b));
        for (x, y) in a.stats.iter().zip(&b.stats) {
            assert!((x.ring - y.ring).abs() < 0.01 && (x.top - y.top).abs() < 0.005, "{} против {}", x.ring, y.ring);
        }
    }

    #[test]
    fn glow_follows_blob() {
        let track = song();
        let (mut an, mut sc, mut ag) = (Analyzer::new(), Scene::new(), Agc::new(f32::NAN));
        let (mut bands, mut lin) = (vec![0f32; BANDS], vec![0f32; N]);
        let hop = (RATE * 0.01) as usize;
        let mut pos = N;
        let (mut frames, mut blob_frames, mut part_frames) = (0, 0, 0);
        let (mut worst, mut teeth, mut teeth_now) = (0f32, 0f32, 0f32);
        while pos <= track.len() {
            lin.copy_from_slice(&track[pos - N..pos]);
            ag.apply(&mut lin, 0.01);
            an.bands(&lin, &mut bands);
            let f = sc.step(&bands, &lin, 0.01);
            pos += hop;
            frames += 1;
            let pts = slint_points(&f.glow);
            assert_eq!(pts.len(), 2 * BNB);
            let b = &sc.blob;
            let r0 = 236.0 + sc.bass_out * 16.0;
            let glued = b.on() && b.ek.iter().any(|&e| e > 0.0);
            if glued {
                blob_frames += 1;
                if b.ek.iter().any(|&e| e == 0.0) {
                    part_frames += 1;
                }
            }
            for kk in 0..BNB {
                let (x, y) = pts[2 * kk + 1];
                let got = (x - C).hypot(y - C);
                let i = if kk < SIDE { kk } else { BNB - 1 - kk };
                let g = r0 + 5.0 + sc.peak[i] * 184.0;
                let want = if glued && b.ek[kk] > 0.0 {
                    let edge = b.out_r(kk * (BSM / BNB) + BSM / BNB / 2);
                    if b.ek[kk] >= 1.0 && edge < TIPS_EDGE {
                        teeth = teeth.max(g - edge);
                        teeth_now = teeth_now.max(got - edge);
                    }
                    (g + (edge - g) * b.ek[kk]).min(TIPS_EDGE)
                } else {
                    g
                };
                worst = worst.max((got - want).abs());
            }
        }
        eprintln!("кадров {frames}, с кляксой {blob_frames} (склеено не всё {part_frames}); отклонение конца тени {worst:.2}; пики за краем склеенной части: были бы до {teeth:.1}, сейчас до {teeth_now:.2} (из 1000)");
        assert!(blob_frames > 300 && part_frames > 100, "клякса {blob_frames}, переход {part_frames}");
        assert!(worst < 0.2, "конец тени не там: {worst}");
        assert!(teeth > 10.0, "зубцов и до правки не было бы: {teeth}");
        assert!(teeth_now < 0.2, "тень торчит за край кляксы: {teeth_now}");
    }

    #[test]
    #[ignore]
    fn real_music() {
        let dir = std::path::PathBuf::from(std::env::var("HYPERION_TRACKS").unwrap());
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "f32")).collect();
        files.sort();
        let step = 1.0 / 240.0;
        for path in files {
            let bytes = std::fs::read(&path).unwrap();
            let track: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            let (mut an, mut sc, mut ag) = (Analyzer::new(), Scene::new(), Agc::new(f32::NAN));
            let (mut bands, mut lin) = (vec![0f32; BANDS], vec![0f32; N]);
            let hop = (RATE * 0.01) as usize;
            let dt = frame_dt(std::time::Duration::from_secs_f32(step));
            let mut rows: Vec<(f32, f32, f32, bool)> = vec![];
            let (mut wave_prev, mut wave_prev2): (Vec<f32>, Vec<f32>) = (vec![], vec![]);
            let (mut bar_prev, mut bar_prev2) = ([0f32; SIDE], [0f32; SIDE]);
            let (mut wj, mut wv, mut bj, mut nj) = (0f64, 0f64, 0f64, 0u32);
            let (mut cov_prev, mut cov_jump) = (0f32, 0f32);
            let mut img: Vec<[f32; SIDE]> = vec![];
            let mut tempos: Vec<f32> = vec![];
            let mut k = 0u64;
            let mut last_pos = 0usize;
            loop {
                let tf = k as f32 * step;
                k += 1;
                let pos = N + ((tf * 100.0 + 1e-3) as usize) * hop;
                if pos > track.len() {
                    break;
                }
                lin.copy_from_slice(&track[pos - N..pos]);
                ag.apply(&mut lin, dt);
                an.bands(&lin, &mut bands);
                sc.set_settling(ag.settling());
                sc.new_audio(pos != last_pos);
                last_pos = pos;
                let f = sc.step(&bands, &lin, dt);
                if tf < 10.0 {
                    continue;
                }
                let rb = sc.ring_bars;
                let mean = rb.iter().sum::<f32>() / SIDE as f32;
                let rr: Vec<f32> = rb.iter().map(|x| 244.0 + x * 178.0).collect();
                let rm = rr.iter().sum::<f32>() / SIDE as f32;
                let sd = (rr.iter().map(|r| (r - rm) * (r - rm)).sum::<f32>() / SIDE as f32).sqrt() / rm;
                rows.push((tf, mean, sd, sc.since_kick == 0.0));
                cov_jump = cov_jump.max((f.bass - cov_prev).abs() * 0.06);
                cov_prev = f.bass;
                if k % 2400 == 0 {
                    tempos.push(sc.blob.ibi);
                }
                if k % 2 == 0 {
                    img.push(rb);
                }
                let w: Vec<f32> = slint_points(&f.wave).iter().map(|&(x, y)| (x - C).hypot(y - C)).collect();
                if wave_prev2.len() == w.len() && wave_prev.len() == w.len() {
                    let n = w.len() as f64;
                    wj += w.iter().zip(&wave_prev).zip(&wave_prev2).map(|((a, b), c)| ((a - 2.0 * b + c) as f64).powi(2)).sum::<f64>() / n;
                    wv += w.iter().zip(&wave_prev).map(|(a, b)| ((a - b) as f64).powi(2)).sum::<f64>() / n;
                    bj += rb.iter().zip(&bar_prev).zip(&bar_prev2).map(|((a, b), c)| (((a - 2.0 * b + c) * 178.0) as f64).powi(2)).sum::<f64>() / SIDE as f64;
                    nj += 1;
                }
                wave_prev2 = std::mem::replace(&mut wave_prev, w);
                bar_prev2 = bar_prev;
                bar_prev = rb;
            }
            let secs = rows.len() as f32 * step;
            let kicks: Vec<f32> = rows.iter().filter(|r| r.3).map(|r| r.0).collect();
            let mut ibi: Vec<f32> = kicks.windows(2).map(|w| w[1] - w[0]).filter(|&d| (0.25..1.2).contains(&d)).collect();
            ibi.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let med = ibi.get(ibi.len() / 2).copied().unwrap_or(0.0);
            let on_grid = ibi.iter().filter(|&&d| [0.5, 1.0, 2.0].iter().any(|m| (d / (med * m) - 1.0).abs() < 0.12)).count() as f32 / ibi.len().max(1) as f32;
            let ring = rows.iter().map(|r| r.1).sum::<f32>() / rows.len() as f32;
            let spread = rows.iter().map(|r| r.2).sum::<f32>() / rows.len() as f32;
            let round = rows.iter().filter(|r| r.2 < 0.06 && r.1 > 0.35).count() as f32 / rows.len() as f32;
            let (mut hi, mut lo, mut np) = (0f32, 0f32, 0u32);
            for w in kicks.windows(2) {
                let d = w[1] - w[0];
                if !(0.3..1.0).contains(&d) {
                    continue;
                }
                let avg = |a: f32, b: f32| {
                    let v: Vec<f32> = rows.iter().filter(|r| r.0 >= a && r.0 < b).map(|r| r.1).collect();
                    v.iter().sum::<f32>() / v.len().max(1) as f32
                };
                hi += avg(w[0], w[0] + 0.06);
                lo += avg(w[1] - 0.1, w[1]);
                np += 1;
            }
            let pump = if np > 0 { hi / lo.max(1e-3) } else { 0.0 };
            let nj = nj.max(1) as f64;
            eprintln!("  темп по 10 с: {tempos:?}; обложка: наибольший рывок за кадр {:.1}% размера", cov_jump * 100.0);
            eprintln!(
                "{}: ударов {:.2}/с, промежуток {:.3} с, ровных {:.0}%; кольцо {:.3}, разброс по кругу {:.3}, круглых {:.1}%; подскок ×{:.2}; волна: скорость {:.2}, дёрганье {:.2}; полосы: дёрганье {:.2}",
                path.file_name().unwrap().to_string_lossy(),
                kicks.len() as f32 / secs,
                med,
                on_grid * 100.0,
                ring,
                spread,
                round * 100.0,
                pump,
                (wv / nj).sqrt(),
                (wj / nj).sqrt(),
                (bj / nj).sqrt()
            );
            if std::env::var_os("HYPERION_TRACKS_PNG").is_some() {
                let wd = img.len().min(960);
                let ht = SIDE * 3 + 8;
                let mut px = vec![0u8; wd * ht * 3];
                for x in 0..wd {
                    for (i, v) in img[x].iter().enumerate() {
                        let c = (v.clamp(0.0, 1.0) * 255.0) as u8;
                        for d in 0..3 {
                            let o = ((i * 3 + d) * wd + x) * 3;
                            px[o..o + 3].copy_from_slice(&[c, c, c]);
                        }
                    }
                    if rows.get(x * 2).is_some_and(|r| r.3) || rows.get(x * 2 + 1).is_some_and(|r| r.3) {
                        for y in SIDE * 3..ht {
                            let o = (y * wd + x) * 3;
                            px[o..o + 3].copy_from_slice(&[255, 40, 40]);
                        }
                    }
                }
                let out = path.with_extension("png");
                let f = std::fs::File::create(out).unwrap();
                let mut e = png::Encoder::new(std::io::BufWriter::new(f), wd as u32, ht as u32);
                e.set_color(png::ColorType::Rgb);
                e.write_header().unwrap().write_image_data(&px).unwrap();
            }
        }
    }
}
