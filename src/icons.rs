// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

use crate::images::Rgba;

const PIN: &str = "M16,12V4H17V2H7V4H8V12L6,14V16H11.2V22H12.8V16H18V14L16,12Z";
const ARROW: &str = "M11,6H13V13.17L15.59,10.59L17,12L12,17L7,12L8.41,10.59L11,13.17V6Z";

pub enum Kind {
    Pin,
    Downloaded,
    Prev,
    Play,
    Pause,
    Next,
}

pub fn render(kind: Kind, px: u32, rgb: [u8; 3]) -> Rgba {
    let px = px.max(1);
    let Some(mut pm) = Pixmap::new(px, px) else { return Rgba { w: 1, h: 1, px: vec![0; 4] } };
    let mut pb = PathBuilder::new();
    match kind {
        Kind::Pin => parse(&mut pb, PIN),
        Kind::Downloaded => {
            pb.push_circle(12.0, 12.0, 10.0);
            parse(&mut pb, ARROW);
        }
        Kind::Prev => parse(&mut pb, "M6,18V6H8V18H6M9.5,12L18,6V18L9.5,12Z"),
        Kind::Play => parse(&mut pb, "M8,5.14V19.14L19,12.14L8,5.14Z"),
        Kind::Pause => parse(&mut pb, "M14,19H18V5H14M6,19H10V5H6V19Z"),
        Kind::Next => parse(&mut pb, "M16,18H18V6H16M6,18L14.5,12L6,6V18Z"),
    }
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color_rgba8(rgb[0], rgb[1], rgb[2], 255);
    if let Some(path) = pb.finish() {
        let s = px as f32 / 24.0;
        pm.fill_path(&path, &paint, FillRule::EvenOdd, Transform::from_scale(s, s), None);
    }
    let mut out = pm.take();
    for p in out.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Rgba { w: px, h: px, px: out }
}

fn parse(pb: &mut PathBuilder, d: &str) {
    let mut nums: Vec<f32> = Vec::new();
    let mut cmd = ' ';
    let (mut x, mut y, mut sx, mut sy) = (0f32, 0f32, 0f32, 0f32);
    let flush = |cmd: char, nums: &mut Vec<f32>, x: &mut f32, y: &mut f32, sx: &mut f32, sy: &mut f32, pb: &mut PathBuilder| {
        let rel = cmd.is_ascii_lowercase();
        let (bx, by) = if rel { (*x, *y) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => {
                for (i, c) in nums.chunks_exact(2).enumerate() {
                    let (px, py) = if rel { (*x + c[0], *y + c[1]) } else { (c[0], c[1]) };
                    if i == 0 {
                        pb.move_to(px, py);
                        (*sx, *sy) = (px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                    (*x, *y) = (px, py);
                }
            }
            'L' => {
                for c in nums.chunks_exact(2) {
                    let (px, py) = if rel { (*x + c[0], *y + c[1]) } else { (c[0], c[1]) };
                    pb.line_to(px, py);
                    (*x, *y) = (px, py);
                }
            }
            'H' => {
                for &v in nums.iter() {
                    *x = if rel { *x + v } else { v };
                    pb.line_to(*x, *y);
                }
            }
            'V' => {
                for &v in nums.iter() {
                    *y = if rel { *y + v } else { v };
                    pb.line_to(*x, *y);
                }
            }
            'C' => {
                for c in nums.chunks_exact(6) {
                    pb.cubic_to(bx + c[0], by + c[1], bx + c[2], by + c[3], bx + c[4], by + c[5]);
                    (*x, *y) = (bx + c[4], by + c[5]);
                }
            }
            'Z' => {
                pb.close();
                (*x, *y) = (*sx, *sy);
            }
            _ => {}
        }
        nums.clear();
    };
    let mut num = String::new();
    let push = |num: &mut String, nums: &mut Vec<f32>| {
        if !num.is_empty() {
            if let Ok(v) = num.parse() {
                nums.push(v);
            }
            num.clear();
        }
    };
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            push(&mut num, &mut nums);
            if cmd != ' ' {
                flush(cmd, &mut nums, &mut x, &mut y, &mut sx, &mut sy, pb);
            }
            cmd = ch;
            if ch == 'Z' || ch == 'z' {
                flush(cmd, &mut nums, &mut x, &mut y, &mut sx, &mut sy, pb);
                cmd = ' ';
            }
        } else if ch == ',' || ch == ' ' {
            push(&mut num, &mut nums);
        } else if ch == '-' && !num.is_empty() && !num.ends_with('e') {
            push(&mut num, &mut nums);
            num.push(ch);
        } else {
            num.push(ch);
        }
    }
    push(&mut num, &mut nums);
    if cmd != ' ' {
        flush(cmd, &mut nums, &mut x, &mut y, &mut sx, &mut sy, pb);
    }
}
