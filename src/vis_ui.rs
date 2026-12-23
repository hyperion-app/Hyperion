// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::vis::VisFrame;
use crate::{AppWindow, Store, VisEcho, VisStore};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

struct Shared {
    bands: Vec<f32>,
    parts: [SharedString; 6],
    ring: SharedString,
    glow: SharedString,
    wave: SharedString,
    bass: f32,
    energy: f32,
    shock: f32,
    shock_alpha: f32,
    spin: f32,
    breath: f32,
    drift: f32,
    halo_a: f32,
    glow_a: f32,
    echoes: Vec<VisEcho>,
    tips: SharedString,
    tips_a: f32,
    blob: SharedString,
    blob_edge: SharedString,
    blob_a: f32,
    blob_shadow_a: f32,
    front: [(f32, f32); 2],
    front_a: f32,
}

pub fn apply(ui: &AppWindow, f: VisFrame) {
    crate::vis::set_volume(ui.global::<Store>().get_p_volume());
    let [a, b, c, d, e, g] = f.parts;
    let sh = Shared {
        bands: f.bands,
        parts: [a.into(), b.into(), c.into(), d.into(), e.into(), g.into()],
        ring: f.ring.into(),
        glow: f.glow.into(),
        wave: f.wave.into(),
        bass: f.bass,
        energy: f.energy,
        shock: f.shock,
        shock_alpha: f.shock_alpha,
        spin: f.spin,
        breath: f.breath,
        drift: f.drift,
        halo_a: f.halo_a,
        glow_a: f.glow_a,
        echoes: f.echo.into_iter().map(|(d, a, t, sc)| VisEcho { d: d.into(), a, t, sc }).collect(),
        tips: f.tips.into(),
        tips_a: f.tips_a,
        blob: f.blob.into(),
        blob_edge: f.blob_edge.into(),
        blob_a: f.blob_a,
        blob_shadow_a: f.blob_shadow_a,
        front: f.front,
        front_a: f.front_a,
    };
    put(&ui.global::<VisStore>(), &sh);
    crate::pip::each(|m| put(&m.global::<VisStore>(), &sh));
}

fn put(s: &VisStore, f: &Shared) {
    let bands = s.get_bands();
    match bands.as_any().downcast_ref::<VecModel<f32>>() {
        Some(m) if m.row_count() == f.bands.len() => {
            for (i, &b) in f.bands.iter().enumerate() {
                if m.row_data(i) != Some(b) {
                    m.set_row_data(i, b);
                }
            }
        }
        _ => s.set_bands(ModelRc::new(VecModel::from(f.bands.clone()))),
    }

    let [a, b, c, d, e, g] = &f.parts;
    s.set_parts_a(a.clone());
    s.set_parts_b(b.clone());
    s.set_parts_c(c.clone());
    s.set_parts_d(d.clone());
    s.set_parts_e(e.clone());
    s.set_parts_f(g.clone());

    s.set_bass(f.bass);
    s.set_energy(f.energy);
    s.set_shock(f.shock);
    s.set_shock_alpha(f.shock_alpha);
    let echoes = s.get_echoes();
    match echoes.as_any().downcast_ref::<VecModel<VisEcho>>() {
        Some(m) if m.row_count() == f.echoes.len() => {
            for (i, e) in f.echoes.iter().enumerate() {
                if m.row_data(i).as_ref() != Some(e) {
                    m.set_row_data(i, e.clone());
                }
            }
        }
        _ => s.set_echoes(ModelRc::new(VecModel::from(f.echoes.clone()))),
    }
    s.set_halo_a(f.halo_a);
    s.set_glow_a(f.glow_a);
    s.set_tips(f.tips.clone());
    s.set_tips_a(f.tips_a);
    s.set_blob(f.blob.clone());
    s.set_blob_edge(f.blob_edge.clone());
    s.set_blob_a(f.blob_a);
    s.set_blob_shadow_a(f.blob_shadow_a);
    s.set_front_a(f.front_a);
    s.set_front_x1(f.front[0].0);
    s.set_front_y1(f.front[0].1);
    s.set_front_x2(f.front[1].0);
    s.set_front_y2(f.front[1].1);
    s.set_ring(f.ring.clone());
    s.set_glow(f.glow.clone());
    s.set_wave(f.wave.clone());
    if !f.spin.is_nan() {
        s.set_spin(f.spin);
    }
    let tone = |b: f32| (0.07 * b * 255.0).round();
    if tone(s.get_breath()) != tone(f.breath) {
        s.set_breath(f.breath);
    }
    s.set_breath_full(f.breath);
    if !f.drift.is_nan() {
        s.set_drift(f.drift);
    }
}
