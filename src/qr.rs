// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::images::Rgba;

const QUIET: usize = 3;

pub fn modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    let n = code.width();
    let dark = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
    Some((n, dark))
}

pub fn render(text: &str, side: u32) -> Option<Rgba> {
    let (n, dark) = modules(text)?;
    let m = n + 2 * QUIET;
    let k = (side as usize / m).max(1);
    let w = m * k;
    let mut px = vec![255u8; w * w * 4];
    for y in 0..n {
        for x in 0..n {
            if !dark[y * n + x] {
                continue;
            }
            for dy in 0..k {
                let row = ((QUIET + y) * k + dy) * w;
                for dx in 0..k {
                    let i = (row + (QUIET + x) * k + dx) * 4;
                    px[i..i + 3].copy_from_slice(&[18, 18, 18]);
                }
            }
        }
    }
    Some(Rgba { w: w as u32, h: w as u32, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_modules() {
        let url = "https://qr.vk.ru/ca?q=AbC123";
        let (n, _) = modules(url).unwrap();
        let img = render(url, 384).unwrap();
        let m = (n + 2 * QUIET) as u32;
        assert_eq!(img.w % m, 0);
        assert!(img.w <= 384 && img.w > 384 - m);
        let k = img.w / m;
        let at = |x: u32, y: u32| img.px[((y * img.w + x) * 4) as usize];
        assert_eq!(at(0, 0), 255);
        assert_eq!(at(QUIET as u32 * k, QUIET as u32 * k), 18);
    }
}
