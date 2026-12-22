// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use slint::fontique_012::fontique::{FallbackKey, FamilyId, Script};

const EXTRA: [&str; 2] = ["Segoe UI Symbol", "Cambria Math"];

const SCRIPTS: [&[u8; 4]; 8] = [b"Latn", b"Cyrl", b"Grek", b"Zyyy", b"Zinh", b"Zzzz", b"Hani", b"Hang"];

pub fn add_fallbacks() -> usize {
    let mut c = slint::fontique_012::shared_collection();
    let extra: Vec<FamilyId> = EXTRA.iter().filter_map(|n| c.family_id(n)).collect();
    if extra.is_empty() {
        return 0;
    }
    for tag in SCRIPTS {
        let key = FallbackKey::new(Script::from_bytes(*tag), None);
        let mut fams: Vec<FamilyId> = c.fallback_families(key).collect();
        for f in &extra {
            if !fams.contains(f) {
                fams.push(*f);
            }
        }
        c.set_fallbacks(key, fams.into_iter());
    }
    extra.len()
}
