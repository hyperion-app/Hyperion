// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

pub struct Done {
    pub key: String,
    pub img: Option<Rgba>,
    pub avg: [u8; 3],
    pub accent: Option<[u8; 3]>,
    pub t: [u64; 4],
    pub net: bool,
    pub gen: u64,
}

pub struct Job {
    pub key: String,
    pub src: String,
    pub px: u32,
    pub h: u32,
    pub circle: bool,
    pub ambient: u8,
    pub gen: u64,
}

pub static GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct Queue(Arc<(Mutex<Pending>, Condvar)>);

struct Pending {
    jobs: Vec<(u64, Instant, Job)>,
    batch: u64,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Queue {
    pub fn send(&self, j: Job) {
        if let Ok(mut q) = self.0 .0.lock() {
            let now = Instant::now();
            let fresh = match (q.first, q.last) {
                (Some(f), Some(l)) => now - l > Duration::from_millis(20) || now - f > Duration::from_millis(150),
                _ => true,
            };
            if fresh {
                q.batch += 1;
                q.first = Some(now);
            }
            q.last = Some(now);
            let b = q.batch;
            q.jobs.push((b, now, j));
            self.0 .1.notify_one();
        }
    }

    fn take(&self) -> Option<(Instant, Job)> {
        let mut q = self.0 .0.lock().ok()?;
        loop {
            if let Some(top) = q.jobs.iter().map(|x| x.0).max() {
                let i = q.jobs.iter().position(|x| x.0 == top)?;
                let (_, t, j) = q.jobs.remove(i);
                return Some((t, j));
            }
            q = self.0 .1.wait(q).ok()?;
        }
    }
}

pub fn spawn(done: Box<dyn Fn(Done) + Send + Sync>) -> Queue {
    let q = Queue(Arc::new((Mutex::new(Pending { jobs: Vec::new(), batch: 0, first: None, last: None }), Condvar::new())));
    let done: Arc<dyn Fn(Done) + Send + Sync> = Arc::from(done);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        trim();
    });
    for _ in 0..6 {
        let q = q.clone();
        let done = done.clone();
        std::thread::spawn(move || loop {
            let Some((t0, j)) = q.take() else { break };
            let t1 = Instant::now();
            let mut tm = [t1.duration_since(t0).as_micros() as u64, 0, 0, 0];
            let mut net = false;
            let mut get = |px: u32| {
                let (d, n) = load(&url_for(&j.src, px), &mut tm);
                net = n;
                d
            };
            let src = if j.ambient > 0 { get(300) } else { get(j.px.max(j.h)) };
            let c = Instant::now();
            let img = if j.ambient > 0 {
                if j.ambient == 2 { src.map(|i| ambient_disc(i, j.px)) } else { src.map(|i| ambient(i, j.px, j.h)) }
            } else {
                src.map(|i| if j.h > 0 { fit_rect(i, j.px, j.h) } else { fit_square(i, j.px) })
            };
            let img = if j.circle { img.map(circle) } else { img };
            let avg = img.as_ref().map(average).unwrap_or([0; 3]);
            let accent = img.as_ref().and_then(accent);
            tm[3] = c.elapsed().as_micros() as u64;
            done(Done { key: j.key, img, avg, accent, t: tm, net, gen: j.gen });
        });
    }
    q
}

fn cache_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("img");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn load(url: &str, tm: &mut [u64; 4]) -> (Option<Rgba>, bool) {
    let mut open = |b: Option<Vec<u8>>, from: Instant| {
        let t = Instant::now();
        tm[1] += (t - from).as_micros() as u64;
        let d = b.and_then(|b| decode(&b));
        tm[2] += t.elapsed().as_micros() as u64;
        d
    };
    let t = Instant::now();
    if let Some(p) = url.strip_prefix("file:") {
        return (open(std::fs::read(p).ok(), t), false);
    }
    let file = cache_dir().map(|d| d.join(cache_name(url)));
    if let Some(b) = file.as_deref().and_then(read_used) {
        if let Some(i) = open(Some(b), t) {
            return (Some(i), false);
        }
        let _ = std::fs::remove_file(file.as_deref().unwrap_or(std::path::Path::new("")));
    }
    let t = Instant::now();
    let b = once(url, || {
        if let Some(b) = file.as_deref().and_then(|f| std::fs::read(f).ok()) {
            return Some(b);
        }
        let b = crate::http::get(url)?;
        if let Some(f) = file.as_deref().filter(|_| known(&b)) {
            store(f, &b);
        }
        Some(b)
    });
    (open(b.map(|b| b.to_vec()), t), true)
}

fn known(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG") || b.starts_with(&[0xff, 0xd8]) || (b.len() > 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP")
}

type Fly = Arc<(Mutex<Option<Option<Arc<Vec<u8>>>>>, Condvar)>;

fn once(url: &str, get: impl FnOnce() -> Option<Vec<u8>>) -> Option<Arc<Vec<u8>>> {
    static FLY: Mutex<Option<HashMap<String, Fly>>> = Mutex::new(None);
    let (fly, first) = {
        let mut g = FLY.lock().unwrap_or_else(|e| e.into_inner());
        let m = g.get_or_insert_with(HashMap::new);
        match m.get(url) {
            Some(f) => (f.clone(), false),
            None => {
                let f = Fly::default();
                m.insert(url.to_string(), f.clone());
                (f, true)
            }
        }
    };
    let mut r = fly.0.lock().unwrap_or_else(|e| e.into_inner());
    if first {
        drop(r);
        let b = get().map(Arc::new);
        if let Some(m) = FLY.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            m.remove(url);
        }
        *fly.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(b.clone());
        fly.1.notify_all();
        return b;
    }
    loop {
        if let Some(b) = r.as_ref() {
            return b.clone();
        }
        r = fly.1.wait(r).unwrap_or_else(|e| e.into_inner());
    }
}

const DISK_MAX: u64 = 300 << 20;
const DISK_KEEP: u64 = 270 << 20;
const DISK_GROW: u64 = 20 << 20;

fn read_used(f: &std::path::Path) -> Option<Vec<u8>> {
    let b = std::fs::read(f).ok()?;
    let old = std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if old.is_some_and(|d| d > Duration::from_secs(24 * 3600)) {
        if let Ok(h) = std::fs::OpenOptions::new().write(true).open(f) {
            let _ = h.set_modified(std::time::SystemTime::now());
        }
    }
    Some(b)
}

fn store(f: &std::path::Path, b: &[u8]) {
    static GROWN: AtomicU64 = AtomicU64::new(0);
    let part = f.with_extension("part");
    if std::fs::write(&part, b).and_then(|_| std::fs::rename(&part, f)).is_err() {
        let _ = std::fs::remove_file(&part);
        return;
    }
    if GROWN.fetch_add(b.len() as u64, Ordering::Relaxed) + b.len() as u64 >= DISK_GROW {
        GROWN.store(0, Ordering::Relaxed);
        std::thread::spawn(trim);
    }
}

fn trim() {
    let Some(rd) = cache_dir().and_then(|d| std::fs::read_dir(d).ok()) else { return };
    let mut files = Vec::new();
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let (at, p) = (m.modified().unwrap_or(std::time::UNIX_EPOCH), e.path());
        if p.extension().is_some_and(|x| x == "part") {
            if at.elapsed().is_ok_and(|d| d > Duration::from_secs(3600)) {
                let _ = std::fs::remove_file(&p);
            }
        } else if m.is_file() {
            files.push((at, m.len(), p));
        }
    }
    for p in oldest(files, DISK_MAX, DISK_KEEP) {
        let _ = std::fs::remove_file(p);
    }
}

fn oldest(mut files: Vec<(std::time::SystemTime, u64, PathBuf)>, max: u64, keep: u64) -> Vec<PathBuf> {
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= max {
        return Vec::new();
    }
    files.sort_by_key(|f| f.0);
    let mut out = Vec::new();
    for (_, len, p) in files {
        if total <= keep {
            break;
        }
        total -= len;
        out.push(p);
    }
    out
}

#[cfg(test)]
mod disk_tests {
    use super::*;

    #[test]
    fn oldest_go_first() {
        let t = |s: u64| std::time::UNIX_EPOCH + Duration::from_secs(s);
        let f = |s: u64, n: u64| (t(s), n, PathBuf::from(format!("{s}")));
        let v = || vec![f(30, 40), f(10, 40), f(20, 40)];
        assert!(oldest(v(), 120, 100).is_empty());
        assert_eq!(oldest(v(), 119, 90), [PathBuf::from("10")]);
        assert_eq!(oldest(v(), 100, 40), [PathBuf::from("10"), PathBuf::from("20")]);
    }

    #[test]
    fn one_download() {
        let n = AtomicU64::new(0);
        let gate = std::sync::Barrier::new(6);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    gate.wait();
                    let b = once("тест:один", || {
                        n.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(300));
                        Some(vec![1, 2, 3])
                    });
                    assert_eq!(b.as_deref().map(Vec::as_slice), Some(&[1u8, 2, 3][..]));
                });
            }
        });
        assert_eq!(n.load(Ordering::SeqCst), 1);
        assert!(once("тест:один", || None).is_none());
    }

    #[test]
    fn only_pictures_kept() {
        assert!(known(&[0xff, 0xd8, 0xff]) && known(b"\x89PNG\r\n") && known(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!known(b"<html>") && !known(b""));
    }
}

pub fn cache_name(url: &str) -> String {
    format!("{:016x}.img", fnv(url))
}

pub fn url_for(src: &str, px: u32) -> String {
    if src.starts_with("file:") {
        return src.to_string();
    }
    if let Some(ids) = src.strip_prefix("spotify:mosaic:") {
        let size = if px <= 60 { 60 } else if px <= 300 { 300 } else { 640 };
        return format!("https://mosaic.scdn.co/{size}/{}", ids.replace(':', ""));
    }
    let mut url = match src.strip_prefix("spotify:image:") {
        Some(id) => format!("https://i.scdn.co/image/{id}"),
        None => src.to_string(),
    };
    if let Some(i) = url.find("/image/") {
        let id = url[i + 7..].to_string();
        if id.len() == 40 && id.starts_with("ab67616d0000") {
            let code = if px <= 64 { "4851" } else if px <= 300 { "1e02" } else { "b273" };
            url = format!("{}{}{}{}", &url[..i + 7], &id[..12], code, &id[16..]);
        } else if id.len() == 40 && id.starts_with("ab676161") {
            let code = if px <= 160 { "0000f178" } else if px <= 320 { "00005174" } else { "0000e5eb" };
            url = format!("{}{}{}{}", &url[..i + 7], &id[..8], code, &id[16..]);
        }
    }
    url
}

pub fn decode(b: &[u8]) -> Option<Rgba> {
    if b.starts_with(b"\x89PNG") {
        png_rgba(b)
    } else if b.starts_with(&[0xff, 0xd8]) {
        jpeg_rgba(b)
    } else if b.len() > 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        webp_rgba(b)
    } else {
        None
    }
}

fn jpeg_rgba(b: &[u8]) -> Option<Rgba> {
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(b), DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA));
    let px = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    (w > 0 && h > 0 && px.len() == w * h * 4).then_some(Rgba { w: w as u32, h: h as u32, px })
}

fn webp_rgba(b: &[u8]) -> Option<Rgba> {
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(b)).ok()?;
    let (w, h) = d.dimensions();
    let mut buf = vec![0u8; d.output_buffer_size()?];
    d.read_image(&mut buf).ok()?;
    let n = (w * h) as usize;
    let px = if d.has_alpha() {
        buf.truncate(n * 4);
        buf
    } else {
        let mut px = Vec::with_capacity(n * 4);
        buf[..n * 3].chunks_exact(3).for_each(|c| px.extend_from_slice(&[c[0], c[1], c[2], 255]));
        px
    };
    (w > 0 && h > 0 && px.len() == n * 4).then_some(Rgba { w, h, px })
}

pub fn png_rgba(b: &[u8]) -> Option<Rgba> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(b));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0u8; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let n = (w * h) as usize;
    let mut px = Vec::with_capacity(n * 4);
    match info.color_type {
        png::ColorType::Rgba => px.extend_from_slice(&buf[..n * 4]),
        png::ColorType::Rgb => buf[..n * 3].chunks_exact(3).for_each(|c| px.extend_from_slice(&[c[0], c[1], c[2], 255])),
        png::ColorType::GrayscaleAlpha => buf[..n * 2].chunks_exact(2).for_each(|c| px.extend_from_slice(&[c[0], c[0], c[0], c[1]])),
        png::ColorType::Grayscale => buf[..n].iter().for_each(|&g| px.extend_from_slice(&[g, g, g, 255])),
        _ => return None,
    }
    (w > 0 && h > 0).then_some(Rgba { w, h, px })
}

pub fn fit_square(img: Rgba, px: u32) -> Rgba {
    fit_square_ref(&img, px)
}

pub fn fit_square_ref(img: &Rgba, px: u32) -> Rgba {
    let side = img.w.min(img.h);
    let (ox, oy) = ((img.w - side) / 2, (img.h - side) / 2);
    let px = px.max(1);
    if side >= px {
        area(img, ox, oy, side, px)
    } else {
        bilinear(img, ox, oy, side, px)
    }
}

pub fn ambient(img: Rgba, w: u32, h: u32) -> Rgba {
    let (w, h) = (w.max(1), h.max(1));
    const N: i32 = 16;
    let small = fit_square(img, N as u32);
    let (mw, mh) = (w.div_ceil(8).max(2), h.div_ceil(8).max(2));
    let side = mw as f32;
    let top = mh as f32 * 0.33 - side / 2.0;
    let mut f = vec![[0f32; 3]; (mw * mh) as usize];
    let mirror = |i: i32| {
        let m = i.rem_euclid(2 * N);
        if m >= N { 2 * N - 1 - m } else { m }
    };
    let at = |x: i32, y: i32, k: usize| small.px[((mirror(y) * N + x.clamp(0, N - 1)) * 4) as usize + k] as f32 / 255.0;
    for y in 0..mh {
        for x in 0..mw {
            let sx = ((x as f32 + 0.5) / side) * N as f32 - 0.5;
            let sy = ((y as f32 + 0.5 - top) / side) * N as f32 - 0.5;
            let (x0, y0) = (sx.floor() as i32, sy.floor() as i32);
            let (tx, ty) = (sx - x0 as f32, sy - y0 as f32);
            let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
            let p = &mut f[(y * mw + x) as usize];
            for k in 0..3 {
                let a = at(x0, y0, k) * (1.0 - tx) + at(x0 + 1, y0, k) * tx;
                let b = at(x0, y0 + 1, k) * (1.0 - tx) + at(x0 + 1, y0 + 1, k) * tx;
                p[k] = a * (1.0 - ty) + b * ty;
            }
        }
    }
    let r = (mw / 7).max(2) as i32;
    for _ in 0..3 {
        f = box_blur(&f, mw, mh, r);
    }
    let mut out = vec![0u8; (w * h * 4) as usize];
    let mut seed = 0x9e37_79b9u32;
    let rad = if h > w { (10.0 * (w as f32 / 340.0)).max(1.0) } else { 0.0 };
    let fat = |x: i32, y: i32| f[(y.clamp(0, mh as i32 - 1) as u32 * mw + x.clamp(0, mw as i32 - 1) as u32) as usize];
    for y in 0..h {
        let fy = (y as f32 + 0.5) / 8.0 - 0.5;
        let y0 = fy.floor() as i32;
        let ty = fy - y0 as f32;
        let v = y as f32 / h as f32;
        let dim = 0.66 - 0.16 * v;
        for x in 0..w {
            let fx = (x as f32 + 0.5) / 8.0 - 0.5;
            let x0 = fx.floor() as i32;
            let tx = fx - x0 as f32;
            let (a, b, c, d) = (fat(x0, y0), fat(x0 + 1, y0), fat(x0, y0 + 1), fat(x0 + 1, y0 + 1));
            let mut p = [0f32; 3];
            for k in 0..3 {
                p[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
            }
            let l = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            let base = [0x10 as f32 / 255.0, 0x14 as f32 / 255.0, 0x1b as f32 / 255.0];
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = ((seed >> 24) as f32 / 255.0 - 0.5) / 255.0 * 1.5;
            let o = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                let s = (l + (p[k] - l) * 1.35).clamp(0.0, 1.0);
                let c = base[k] + (s * dim - base[k]).max(0.0) * 0.9 + noise;
                out[o + k] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            let cx = if (x as f32) < rad { rad } else if (x as f32) > w as f32 - rad { w as f32 - rad } else { x as f32 + 0.5 };
            let cy = if (y as f32) < rad { rad } else if (y as f32) > h as f32 - rad { h as f32 - rad } else { y as f32 + 0.5 };
            let dd = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
            out[o + 3] = if rad <= 0.0 { 255 } else { ((rad - dd + 0.5).clamp(0.0, 1.0) * 255.0) as u8 };
        }
    }
    Rgba { w, h, px: out }
}

pub fn ambient_disc(img: Rgba, n: u32) -> Rgba {
    let n = n.max(2);
    const K: u32 = 24;
    let small = fit_square(img, K);
    let m = n.div_ceil(6).max(2);
    let mut f = vec![[0f32; 3]; (m * m) as usize];
    let at = |x: i32, y: i32, k: usize| small.px[((y.clamp(0, K as i32 - 1) as u32 * K + x.clamp(0, K as i32 - 1) as u32) * 4) as usize + k] as f32 / 255.0;
    for y in 0..m {
        for x in 0..m {
            let sx = (x as f32 + 0.5) / m as f32 * K as f32 - 0.5;
            let sy = (y as f32 + 0.5) / m as f32 * K as f32 - 0.5;
            let (x0, y0) = (sx.floor() as i32, sy.floor() as i32);
            let (tx, ty) = (sx - x0 as f32, sy - y0 as f32);
            let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
            let p = &mut f[(y * m + x) as usize];
            for k in 0..3 {
                let a = at(x0, y0, k) * (1.0 - tx) + at(x0 + 1, y0, k) * tx;
                let b = at(x0, y0 + 1, k) * (1.0 - tx) + at(x0 + 1, y0 + 1, k) * tx;
                p[k] = a * (1.0 - ty) + b * ty;
            }
        }
    }
    let r = (m / 18).max(1) as i32;
    for _ in 0..3 {
        f = box_blur(&f, m, m, r);
    }
    let mut out = vec![0u8; (n * n * 4) as usize];
    let fat = |x: i32, y: i32| f[(y.clamp(0, m as i32 - 1) as u32 * m + x.clamp(0, m as i32 - 1) as u32) as usize];
    let (c, rad) = (n as f32 / 2.0, n as f32 / 2.0);
    let mut seed = 0x1234_5679u32;
    for y in 0..n {
        let fy = (y as f32 + 0.5) / 6.0 - 0.5;
        let y0 = fy.floor() as i32;
        let ty = fy - y0 as f32;
        for x in 0..n {
            let d = ((x as f32 + 0.5 - c).hypot(y as f32 + 0.5 - c)) / rad;
            if d >= 1.0 {
                continue;
            }
            let fx = (x as f32 + 0.5) / 6.0 - 0.5;
            let x0 = fx.floor() as i32;
            let tx = fx - x0 as f32;
            let (a, b, cc, dd) = (fat(x0, y0), fat(x0 + 1, y0), fat(x0, y0 + 1), fat(x0 + 1, y0 + 1));
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = ((seed >> 24) as f32 / 255.0 - 0.5) / 255.0 * 1.5;
            let o = ((y * n + x) * 4) as usize;
            let mut p = [0f32; 3];
            for k in 0..3 {
                p[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (cc[k] * (1.0 - tx) + dd[k] * tx) * ty;
            }
            let l = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
            for k in 0..3 {
                let s = (l + (p[k] - l) * 1.3).clamp(0.0, 1.0) * 0.7 + noise;
                out[o + k] = (s.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            let t = ((1.0 - d) / 0.5).clamp(0.0, 1.0);
            out[o + 3] = (t * t * (3.0 - 2.0 * t) * 255.0) as u8;
        }
    }
    Rgba { w: n, h: n, px: out }
}

fn box_blur(f: &[[f32; 3]], w: u32, h: u32, r: i32) -> Vec<[f32; 3]> {
    let (w, h) = (w as i32, h as i32);
    let n = (2 * r + 1) as f32;
    let mut tmp = vec![[0f32; 3]; f.len()];
    for y in 0..h {
        for x in 0..w {
            let mut s = [0f32; 3];
            for d in -r..=r {
                let p = f[(y * w + (x + d).clamp(0, w - 1)) as usize];
                for k in 0..3 {
                    s[k] += p[k];
                }
            }
            tmp[(y * w + x) as usize] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
    let mut out = vec![[0f32; 3]; f.len()];
    for y in 0..h {
        for x in 0..w {
            let mut s = [0f32; 3];
            for d in -r..=r {
                let p = tmp[((y + d).clamp(0, h - 1) * w + x) as usize];
                for k in 0..3 {
                    s[k] += p[k];
                }
            }
            out[(y * w + x) as usize] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
    out
}

pub fn circle(mut img: Rgba) -> Rgba {
    let n = img.w.min(img.h) as f32;
    let (c, r) = (n / 2.0, n / 2.0);
    for y in 0..img.h {
        for x in 0..img.w {
            let d = (x as f32 + 0.5 - c).hypot(y as f32 + 0.5 - c);
            let k = (r - d + 0.5).clamp(0.0, 1.0);
            if k < 1.0 {
                let i = ((y * img.w + x) * 4 + 3) as usize;
                img.px[i] = (img.px[i] as f32 * k) as u8;
            }
        }
    }
    img
}

pub fn round(mut img: Rgba, r: f32) -> Rgba {
    let (w, h) = (img.w as f32, img.h as f32);
    let r = r.clamp(0.0, w.min(h) / 2.0);
    for y in 0..img.h {
        for x in 0..img.w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = ((r - px).max(px - (w - r)).max(0.0), (r - py).max(py - (h - r)).max(0.0));
            if dx > 0.0 && dy > 0.0 {
                let k = (r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                let i = ((y * img.w + x) * 4 + 3) as usize;
                img.px[i] = (img.px[i] as f32 * k) as u8;
            }
        }
    }
    img
}

pub fn fit_rect(img: Rgba, w: u32, h: u32) -> Rgba {
    let (w, h) = (w.max(1), h.max(1));
    let (sw, sh) = if img.w as u64 * h as u64 > img.h as u64 * w as u64 { ((img.h as u64 * w as u64 / h as u64) as u32, img.h) } else { (img.w, (img.w as u64 * h as u64 / w as u64) as u32) };
    let (ox, oy) = ((img.w - sw) / 2, (img.h - sh) / 2);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let (kx, ky) = (sw as f32 / w as f32, sh as f32 / h as f32);
    for y in 0..h {
        for x in 0..w {
            let (x0, x1) = (x as f32 * kx, (x as f32 + 1.0) * kx);
            let (y0, y1) = (y as f32 * ky, (y as f32 + 1.0) * ky);
            let mut acc = [0f32; 4];
            let mut ws = 0f32;
            let mut sy = y0.floor() as u32;
            while (sy as f32) < y1.max(y0 + 1e-3) && sy < sh {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(1e-3);
                let mut sx = x0.floor() as u32;
                while (sx as f32) < x1.max(x0 + 1e-3) && sx < sw {
                    let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(1e-3);
                    let i = (((oy + sy) * img.w + ox + sx) * 4) as usize;
                    for k in 0..4 {
                        acc[k] += img.px[i + k] as f32 * wx * wy;
                    }
                    ws += wx * wy;
                    sx += 1;
                }
                sy += 1;
            }
            let o = ((y * w + x) * 4) as usize;
            for k in 0..4 {
                out[o + k] = (acc[k] / ws.max(1e-6)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Rgba { w, h, px: out }
}

fn area(img: &Rgba, ox: u32, oy: u32, side: u32, n: u32) -> Rgba {
    let scale = side as f32 / n as f32;
    let mut out = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        let y0 = y as f32 * scale;
        let y1 = y0 + scale;
        for x in 0..n {
            let x0 = x as f32 * scale;
            let x1 = x0 + scale;
            let mut acc = [0f32; 4];
            let mut wsum = 0f32;
            let mut sy = y0.floor() as u32;
            while (sy as f32) < y1 && sy < side {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                let mut sx = x0.floor() as u32;
                while (sx as f32) < x1 && sx < side {
                    let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let w = wx * wy;
                    let i = (((oy + sy) * img.w + ox + sx) * 4) as usize;
                    let a = img.px[i + 3] as f32 / 255.0;
                    for k in 0..3 {
                        acc[k] += img.px[i + k] as f32 * w * a;
                    }
                    acc[3] += img.px[i + 3] as f32 * w;
                    wsum += w;
                    sx += 1;
                }
                sy += 1;
            }
            let o = ((y * n + x) * 4) as usize;
            let aw = acc[3] / 255.0;
            for k in 0..3 {
                out[o + k] = (acc[k] / aw.max(1e-6)).round().clamp(0.0, 255.0) as u8;
            }
            out[o + 3] = (acc[3] / wsum.max(1e-6)).round().clamp(0.0, 255.0) as u8;
        }
    }
    Rgba { w: n, h: n, px: out }
}

fn bilinear(img: &Rgba, ox: u32, oy: u32, side: u32, n: u32) -> Rgba {
    let mut out = vec![0u8; (n * n * 4) as usize];
    let s = side as f32 / n as f32;
    let at = |x: u32, y: u32, k: usize| img.px[(((oy + y.min(side - 1)) * img.w + ox + x.min(side - 1)) * 4) as usize + k] as f32;
    for y in 0..n {
        let fy = ((y as f32 + 0.5) * s - 0.5).max(0.0);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        for x in 0..n {
            let fx = ((x as f32 + 0.5) * s - 0.5).max(0.0);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let o = ((y * n + x) * 4) as usize;
            for k in 0..4 {
                let a = at(x0, y0, k) * (1.0 - tx) + at(x0 + 1, y0, k) * tx;
                let b = at(x0, y0 + 1, k) * (1.0 - tx) + at(x0 + 1, y0 + 1, k) * tx;
                out[o + k] = (a * (1.0 - ty) + b * ty).round() as u8;
            }
        }
    }
    Rgba { w: n, h: n, px: out }
}

pub fn accent(img: &Rgba) -> Option<[u8; 3]> {
    let mut bins = [0f32; 24];
    let mut sum = [[0f32; 3]; 24];
    let mut n = 0f32;
    for p in img.px.chunks_exact(4).step_by(3) {
        let (r, g, b) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        n += 1.0;
        let d = mx - mn;
        if mx < 0.18 || d < 0.12 || d / mx.max(1e-6) < 0.28 {
            continue;
        }
        let h = if mx == r { ((g - b) / d).rem_euclid(6.0) } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
        let i = ((h / 6.0 * 24.0) as usize).min(23);
        let w = d * mx;
        bins[i] += w;
        sum[i][0] += r * w;
        sum[i][1] += g * w;
        sum[i][2] += b * w;
    }
    let score = |i: usize| bins[(i + 23) % 24] * 0.5 + bins[i] + bins[(i + 1) % 24] * 0.5;
    let best = (0..24).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    if score(best) < n * 0.008 {
        return None;
    }
    let mut c = [0f32; 3];
    let mut w = 0f32;
    for i in [(best + 23) % 24, best, (best + 1) % 24] {
        for k in 0..3 {
            c[k] += sum[i][k];
        }
        w += bins[i];
    }
    Some(c.map(|v| (v / w.max(1e-6) * 255.0).clamp(0.0, 255.0) as u8))
}

pub fn average(img: &Rgba) -> [u8; 3] {
    let mut acc = [0u64; 3];
    let mut n = 0u64;
    for p in img.px.chunks_exact(4).step_by(7) {
        for k in 0..3 {
            acc[k] += p[k] as u64;
        }
        n += 1;
    }
    let n = n.max(1);
    [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]
}
