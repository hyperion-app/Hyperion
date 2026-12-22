// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

pub fn song() -> Vec<f32> {
    use std::f32::consts::PI;
    const RATE: f32 = 48000.0;
    let spb = 60.0 / 128.0;
    let len = (41.0 * RATE) as usize;
    let mut out = vec![0f32; len];
    let mut rng = 0x1234_5678u32;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    };
    let (mut kph, mut prev_n) = (0f32, 0f32);
    let chords = [[220.0, 261.6, 329.6], [174.6, 220.0, 261.6], [261.6, 329.6, 392.0], [196.0, 246.9, 293.7]];
    let roots = [55.0, 43.65, 65.41, 49.0];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        let (kick, snare, hat, bass, pad, lead, g) = match t {
            t if t < 4.0 => (0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.5),
            t if t < 14.0 => (1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.55),
            t if t < 24.0 => (1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0),
            t if t < 28.0 => (0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.35),
            t if t < 31.0 => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            _ => (1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0),
        };
        let beat = t / spb;
        let tb = beat.fract() * spb;
        let bar = (beat / 4.0) as usize % 4;
        let n = noise();
        let hp = n - prev_n;
        prev_n = n;
        let mut x = 0.0;
        if kick > 0.0 {
            let f = 48.0 + 120.0 * (-tb / 0.025).exp();
            kph += 2.0 * PI * f / RATE;
            x += 0.8 * (-tb / 0.17).exp() * kph.sin();
        }
        if bass > 0.0 {
            let f = roots[bar];
            let duck = if kick > 0.0 { 1.0 - 0.75 * (-tb / 0.12).exp() } else { 1.0 };
            x += 0.22 * duck * ((2.0 * PI * f * t).sin() + 0.4 * (4.0 * PI * f * t).sin());
        }
        if pad > 0.0 {
            for f in chords[bar] {
                x += 0.04 * (2.0 * PI * f * t).sin() + 0.015 * (4.0 * PI * f * t).sin();
            }
        }
        if snare > 0.0 {
            let ts = (beat - 1.0).rem_euclid(2.0) * spb;
            x += (-ts / 0.13).exp() * (0.25 * n + 0.12 * (2.0 * PI * 190.0 * t).sin());
        }
        if hat > 0.0 {
            let th = (beat - 0.5).rem_euclid(1.0) * spb;
            x += 0.12 * (-th / 0.05).exp() * hp;
        }
        if lead > 0.0 {
            let q = beat * 4.0;
            let f = chords[bar][q as usize % 3] * 4.0;
            let a = 0.06 * (-(q.fract() * spb / 4.0) / 0.09).exp() + 0.01;
            x += a * (2.0 * PI * f * t).sin().signum() * 0.5;
        }
        *o = x * g * 0.7;
    }
    out
}
