// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING, PROPVARIANT};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{D3D11CreateDevice, ID3D11Device, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

pub const CACHE_MB: u64 = 150;

const ZOOM: f32 = 1.3;

const FEATHER: f32 = 16.0;

const GRID: u32 = 48;
const BLUR: usize = 4;

#[derive(Clone)]
pub struct Want {
    pub gen: u64,
    pub url: String,
    pub w: u32,
    pub h: u32,
    pub radius: f32,
    pub random: bool,
    pub paused: bool,
    pub stage: bool,
    pub scale: f32,
}

pub enum Cmd {
    Play(Want),
    Pause(bool),
    Stop,
}

pub struct Frame {
    pub gen: u64,
    pub w: u32,
    pub h: u32,
    pub px: Pixels,
    pub place: Option<(i32, i32, u32, u32)>,
    pub bg: Option<Pixels>,
}

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fail {
    Net,
    Video,
}

pub static BUSY: AtomicBool = AtomicBool::new(false);

pub fn spawn(sink: Box<dyn Fn(Frame) + Send>, fail: Box<dyn Fn(u64, Fail) + Send>, visible: Box<dyn Fn() -> bool + Send>) -> mpsc::Sender<Cmd> {
    let (tx, rx) = mpsc::channel::<Cmd>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
                crate::log("canvas: Media Foundation не запустился");
                return;
            }
        }
        run(rx, sink, fail, visible);
    });
    tx
}

fn latest(first: Option<Cmd>, rx: &mpsc::Receiver<Cmd>) -> (Option<Cmd>, Option<bool>) {
    let (mut act, mut pause) = (None, None);
    for c in first.into_iter().chain(rx.try_iter()) {
        match (c, &mut act) {
            (Cmd::Pause(p), Some(Cmd::Play(w))) => w.paused = p,
            (Cmd::Pause(p), _) => pause = Some(p),
            (c, _) => (act, pause) = (Some(c), None),
        }
    }
    (act, pause)
}

struct Playing {
    video: Video,
    want: Want,
    path: PathBuf,
    again: bool,
}

fn open(path: &Path, w: &Want, bars: &mut HashMap<PathBuf, [f32; 4]>, gpu: &mut Option<Gpu>, cpu_only: bool) -> Result<Video, String> {
    if !cpu_only && !gpu.as_ref().is_some_and(Gpu::alive) {
        if gpu.is_some() {
            crate::log("canvas: видеокарта сброшена, беру её заново");
        }
        *gpu = gpu_manager();
    }
    let mgr = gpu.as_ref().map(|g| &g.mgr);
    let b = *bars.entry(path.to_path_buf()).or_insert_with(|| detect(path, mgr));
    match Video::open(path, w, b, mgr) {
        Err(e) if mgr.is_some() => {
            crate::log(&format!("canvas: на видеокарте не открылось ({e}), на процессоре"));
            Video::open(path, w, b, None)
        }
        r => r,
    }
}

fn run(rx: mpsc::Receiver<Cmd>, sink: Box<dyn Fn(Frame) + Send>, fail: Box<dyn Fn(u64, Fail) + Send>, visible: Box<dyn Fn() -> bool + Send>) {
    let mut video: Option<Playing> = None;
    let mut paused = false;
    let mut first = false;
    let mut gpu: Option<Gpu> = None;
    let cpu_only = std::env::var_os("HYPERION_CANVAS_CPU").is_some();
    let mut bars: HashMap<PathBuf, [f32; 4]> = HashMap::new();
    let mut due = Instant::now();
    let mut last_ts: Option<i64> = None;
    let mut queued: Option<Cmd> = None;
    loop {
        let cmd = if queued.is_some() {
            queued.take()
        } else if video.is_some() && (!paused || first) {
            match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };
        if cmd.is_some() {
            let (act, pause) = latest(cmd, &rx);
            if act.is_some() {
                video = None;
            }
            if let Some(p) = pause {
                paused = p;
                due = Instant::now();
            }
            let Some(Cmd::Play(mut w)) = act else { continue };
            let gen = w.gen;
            let mut got = fetch(&w.url);
            let (act, pause) = latest(None, &rx);
            if act.is_some() {
                queued = act;
                continue;
            }
            if let Some(p) = pause {
                w.paused = p;
            }
            let opened = loop {
                match got {
                    Err(e) => break Err((e, Fail::Net)),
                    Ok((path, cached)) => match open(&path, &w, &mut bars, &mut gpu, cpu_only) {
                        Ok(v) => break Ok((v, path)),
                        Err(e) => {
                            crate::log(&format!("canvas: файл не открылся ({e}), удалён"));
                            let _ = std::fs::remove_file(&path);
                            bars.remove(&path);
                            if !cached {
                                break Err((e, Fail::Video));
                            }
                            got = fetch(&w.url);
                        }
                    },
                }
            };
            match opened {
                Ok((v, path)) => {
                    paused = w.paused;
                    video = Some(Playing { video: v, want: w, path, again: false });
                    first = true;
                    due = Instant::now();
                    last_ts = None;
                }
                Err((e, why)) => {
                    crate::log(&format!("canvas: {e}"));
                    fail(gen, why);
                }
            }
            continue;
        }
        let Some(p) = video.as_mut() else { continue };
        if !visible() {
            due = Instant::now() + Duration::from_millis(250);
            continue;
        }
        let v = &mut p.video;
        let bad = match v.next() {
            Ok((ts, sample)) => {
                let step = match last_ts {
                    Some(p) if ts > p && ts - p < 10_000_000 => Duration::from_nanos((ts - p) as u64 * 100),
                    _ => v.frame_dur,
                };
                last_ts = Some(ts);
                let now = Instant::now();
                due = if due + step < now { now + step } else { due + step };
                if BUSY.load(Ordering::Acquire) && !first {
                    continue;
                }
                match v.render(&sample) {
                    Ok((px, bg)) => {
                        first = false;
                        BUSY.store(true, Ordering::Release);
                        let l = &v.lay;
                        let place = l.stage.then_some(l.place);
                        let (w, h) = l.out_size();
                        sink(Frame { gen: p.want.gen, w, h, px, place, bg });
                        continue;
                    }
                    Err(e) => format!("кадр: {e}"),
                }
            }
            Err(e) => format!("чтение: {e}"),
        };
        crate::log(&format!("canvas: {bad}"));
        let Some(Playing { video: old, want, path, again }) = video.take() else { continue };
        drop(old);
        if !again {
            if let Ok(v) = open(&path, &want, &mut bars, &mut gpu, cpu_only) {
                video = Some(Playing { video: v, want, path, again: true });
                due = Instant::now();
                last_ts = None;
                continue;
            }
        }
        let _ = std::fs::remove_file(&path);
        bars.remove(&path);
        fail(want.gen, Fail::Video);
    }
}

struct Gpu {
    dev: ID3D11Device,
    mgr: IMFDXGIDeviceManager,
}

impl Gpu {
    fn alive(&self) -> bool {
        unsafe { self.dev.GetDeviceRemovedReason().is_ok() }
    }
}

fn gpu_manager() -> Option<Gpu> {
    unsafe {
        let mut dev = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).ok()?;
        let dev: ID3D11Device = dev?;
        if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let (mut token, mut mgr) = (0u32, None);
        MFCreateDXGIDeviceManager(&mut token, &mut mgr).ok()?;
        let mgr = mgr?;
        mgr.ResetDevice(&dev, token).ok()?;
        Some(Gpu { dev, mgr })
    }
}

fn cache_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("canvas");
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

fn fetch(url: &str) -> Result<(PathBuf, bool), String> {
    if !url.starts_with("https://") {
        return Err(format!("адрес не https: {}", crate::http::head(url, 80)));
    }
    let dir = cache_dir().ok_or("нет папки кэша")?;
    let file = dir.join(format!("{:016x}.mp4", fnv(url)));
    if file.exists() {
        if let Ok(f) = std::fs::File::options().write(true).open(&file) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        return Ok((file, true));
    }
    let body = crate::http::get(url).ok_or_else(|| format!("не скачалось: {}", crate::http::head(url, 120)))?;
    let part = file.with_extension("part");
    std::fs::File::create(&part)
        .and_then(|mut f| {
            std::io::Write::write_all(&mut f, &body)?;
            f.sync_all()
        })
        .map_err(|e| format!("запись: {e}"))?;
    std::fs::rename(&part, &file).map_err(|e| format!("запись: {e}"))?;
    trim(&dir, &file);
    Ok((file, false))
}

fn trim(dir: &Path, keep: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, p) in files {
        if total <= CACHE_MB * 1024 * 1024 {
            break;
        }
        if p != keep && std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn reader(path: &Path, gpu: Option<&IMFDXGIDeviceManager>) -> Result<IMFSourceReader, String> {
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 3).map_err(|e| format!("атрибуты: {e}"))?;
        let attrs = attrs.ok_or("атрибуты")?;
        if let Some(m) = gpu {
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, m).map_err(|e| format!("видеокарта: {e}"))?;
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
        }
        let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
        let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs).map_err(|e| format!("открыть видео: {e}"))?;
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        reader.SetStreamSelection(STREAM, true).map_err(|e| format!("нет видео: {e}"))?;
        Ok(reader)
    }
}

fn native(reader: &IMFSourceReader) -> Result<(u32, u32, f64), String> {
    unsafe {
        let native = reader.GetNativeMediaType(STREAM, 0).map_err(|e| format!("тип видео: {e}"))?;
        let fs = native.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|e| format!("размер видео: {e}"))?;
        let (sw, sh) = (((fs >> 32) as u32).max(1), ((fs & 0xffff_ffff) as u32).max(1));
        let fr = native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
        let (num, den) = ((fr >> 32) as u32, (fr & 0xffff_ffff) as u32);
        let fps = if num > 0 && den > 0 { (num as f64 / den as f64).clamp(1.0, 60.0) } else { 30.0 };
        Ok((sw, sh, fps))
    }
}

fn output(reader: &IMFSourceReader, fw: u32, fh: u32, sw: u32, sh: u32) -> Result<(u32, u32, i32), String> {
    unsafe {
        let set = |fw: u32, fh: u32| -> windows::core::Result<()> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, ((fw as u64) << 32) | fh as u64)?;
            reader.SetCurrentMediaType(STREAM, None, &t)
        };
        if set(fw, fh).is_err() {
            set(sw, sh).map_err(|e| format!("RGB32: {e}"))?;
        }
        let cur = reader.GetCurrentMediaType(STREAM).map_err(|e| format!("тип кадра: {e}"))?;
        let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(((sw as u64) << 32) | sh as u64);
        let (dw, dh) = (((fs >> 32) as u32).max(1), ((fs & 0xffff_ffff) as u32).max(1));
        let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((dw * 4) as i32);
        Ok((dw, dh, stride))
    }
}

fn duration(reader: &IMFSourceReader) -> u64 {
    unsafe {
        reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|d| u64::try_from(&d).ok())
            .unwrap_or(0)
    }
}

fn with_rows<'b, R>(sample: &IMFSample, dw: u32, dh: u32, stride: i32, f: impl FnOnce(&dyn Fn(u32) -> &'b [u8]) -> R) -> Result<R, String> {
    unsafe {
        let buf = sample.ConvertToContiguousBuffer().map_err(|e| format!("буфер: {e}"))?;
        let two: Option<IMF2DBuffer> = buf.cast().ok();
        let (mut p0, mut pitch) = (std::ptr::null_mut::<u8>(), 0i32);
        let mut len = 0u32;
        let locked2d = match &two {
            Some(b) => b.Lock2D(&mut p0, &mut pitch).is_ok(),
            None => false,
        };
        if !locked2d {
            buf.Lock(&mut p0, None, Some(&mut len)).map_err(|e| format!("кадр: {e}"))?;
            pitch = stride;
            if pitch < 0 {
                p0 = p0.add(((dh as i32 - 1) * -pitch) as usize);
            }
        }
        let need = (dh as usize - 1) * pitch.unsigned_abs() as usize + dw as usize * 4;
        let ok = locked2d || len as usize >= need;
        let out = if ok {
            let row = |y: u32| -> &'b [u8] { std::slice::from_raw_parts(p0.offset(y.min(dh - 1) as isize * pitch as isize), dw as usize * 4) };
            Some(f(&row))
        } else {
            None
        };
        if locked2d {
            if let Some(b) = &two {
                let _ = b.Unlock2D();
            }
        } else {
            let _ = buf.Unlock();
        }
        out.ok_or_else(|| format!("короткий буфер {len} из {need}"))
    }
}

fn detect(path: &Path, gpu: Option<&IMFDXGIDeviceManager>) -> [f32; 4] {
    let run = || -> Result<[f32; 4], String> {
        let r = reader(path, gpu)?;
        let (sw, sh, _) = native(&r)?;
        let k = 160.0 / sw.max(sh) as f32;
        let even = |v: f32| ((v.round() as u32 + 1) & !1).max(2);
        let (dw, dh, stride) = output(&r, even(sw as f32 * k), even(sh as f32 * k), sw, sh)?;
        let sx = (dw / 160).max(1);
        let sy = (dh / 160).max(1);
        let (cols, rows) = (dw.div_ceil(sx), dh.div_ceil(sy));
        let mut row_lit = vec![0u32; rows as usize];
        let mut col_lit = vec![0u32; cols as usize];
        let dur = duration(&r);
        let mut seen = 0;
        for i in 0..6u64 {
            if dur > 0 {
                let t = dur * (8 + 84 * i / 5) / 100;
                unsafe {
                    let _ = r.SetCurrentPosition(&windows::core::GUID::zeroed(), &PROPVARIANT::from(t as i64));
                }
            }
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            unsafe {
                r.ReadSample(STREAM, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).map_err(|e| format!("{e}"))?;
            }
            let Some(s) = sample else { continue };
            with_rows(&s, dw, dh, stride, |row| lit(row, rows, cols, sx, sy, &mut row_lit, &mut col_lit))?;
            seen += 1;
        }
        if seen == 0 {
            return Ok([0.0; 4]);
        }
        Ok(bars_of(&row_lit, &col_lit))
    };
    match run() {
        Ok(b) => {
            if b.iter().any(|&v| v > 0.0) {
                crate::log(&format!("canvas: поля в ролике: слева {:.0}%, сверху {:.0}%, справа {:.0}%, снизу {:.0}%", b[0] * 100.0, b[1] * 100.0, b[2] * 100.0, b[3] * 100.0));
            }
            b
        }
        Err(e) => {
            crate::log(&format!("canvas: поля не проверены: {e}"));
            [0.0; 4]
        }
    }
}

fn lit<'a>(row: &dyn Fn(u32) -> &'a [u8], rows: u32, cols: u32, sx: u32, sy: u32, row_lit: &mut [u32], col_lit: &mut [u32]) {
    for ry in 0..rows {
        let line = row(ry * sy);
        for cx in 0..cols {
            let p = &line[(cx * sx * 4) as usize..(cx * sx * 4 + 3) as usize];
            if p[0].max(p[1]).max(p[2]) > 40 {
                row_lit[ry as usize] += 1;
                col_lit[cx as usize] += 1;
            }
        }
    }
}

fn bars_of(row_lit: &[u32], col_lit: &[u32]) -> [f32; 4] {
    let side = |lit: &[u32], across: usize| -> (f32, f32) {
        let n = lit.len();
        let on = |v: u32| v > (across as u32 / 100).max(1);
        let a = lit.iter().take_while(|&&v| !on(v)).count();
        if a == n {
            return (0.0, 0.0);
        }
        let b = lit.iter().rev().take_while(|&&v| !on(v)).count();
        let (fa, fb) = (a as f32 / n as f32, b as f32 / n as f32);
        let fair = (fa - fb).abs() <= fa.max(fb) * 0.5 + 0.02;
        let sharp = lit[a] as usize >= across / 3 && lit[n - 1 - b] as usize >= across / 3;
        if fa >= 0.03 && fb >= 0.03 && fair && sharp && 1.0 - fa - fb >= 0.2 {
            ((a + 1) as f32 / n as f32, (b + 1) as f32 / n as f32)
        } else {
            (0.0, 0.0)
        }
    };
    let (t, b) = side(row_lit, col_lit.len());
    let (l, r) = side(col_lit, row_lit.len());
    if t > 0.0 && l > 0.0 {
        return [0.0; 4];
    }
    [l, t, r, b]
}

#[allow(dead_code)]
pub fn still_bars(bgrx: &[u8], w: u32, h: u32) -> [f32; 4] {
    let (sx, sy) = ((w / 160).max(1), (h / 160).max(1));
    let (cols, rows) = (w.div_ceil(sx), h.div_ceil(sy));
    let (mut rl, mut cl) = (vec![0u32; rows as usize], vec![0u32; cols as usize]);
    let row = |y: u32| -> &[u8] { &bgrx[(y.min(h - 1) * w * 4) as usize..((y.min(h - 1) + 1) * w * 4) as usize] };
    lit(&row, rows, cols, sx, sy, &mut rl, &mut cl);
    bars_of(&rl, &cl)
}

#[allow(dead_code)]
pub fn still(want: &Want, bars: [f32; 4], sw: u32, sh: u32, bgrx: &[u8]) -> Frame {
    let (mut lay, fw, fh) = plan(sw, sh, bars, want);
    let mut frame = vec![0u8; (fw * fh * 4) as usize];
    for y in 0..fh {
        let (y0, y1) = (y * sh / fh, ((y + 1) * sh / fh).max(y * sh / fh + 1).min(sh));
        for x in 0..fw {
            let (x0, x1) = (x * sw / fw, ((x + 1) * sw / fw).max(x * sw / fw + 1).min(sw));
            let mut acc = [0u32; 4];
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = ((yy * sw + xx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += bgrx[p + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y * fw + x) * 4) as usize;
            for c in 0..4 {
                frame[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    lay.bind(sw, sh, fw, fh);
    let row = |y: u32| -> &[u8] { &frame[(y.min(fh - 1) * fw * 4) as usize..((y.min(fh - 1) + 1) * fw * 4) as usize] };
    let (px, bg) = lay.compose(&row, fw);
    let (w, h) = lay.out_size();
    Frame { gen: 0, w, h, px, place: lay.stage.then_some(lay.place), bg }
}

pub struct Layout {
    tw: u32,
    th: u32,
    stage: bool,
    pub place: (i32, i32, u32, u32),
    pub iw: u32,
    pub ih: u32,
    cols: Vec<u32>,
    rows: Vec<u32>,
    ax: Vec<u8>,
    ay: Vec<u8>,
    mul: Vec<u16>,
    fields: bool,
    gw: u32,
    gh: u32,
    src: (f32, f32, f32, f32),
    gmul: Vec<u16>,
    gx: Vec<(u16, u16)>,
    gy: Vec<(u16, u16)>,
    base: [u16; 3],
    corner: Vec<u8>,
    r: u32,
}

fn shade(v: f32) -> f32 {
    (0.62 - 0.22 * v * v) * 0.9
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn plan(sw: u32, sh: u32, bars: [f32; 4], want: &Want) -> (Layout, u32, u32) {
    let (tw, th) = (want.w.max(2), want.h.max(2));
    let (wf, hf) = (tw as f32, th as f32);
    let cx0 = bars[0] * sw as f32;
    let cy0 = bars[1] * sh as f32;
    let cw = (sw as f32 * (1.0 - bars[0] - bars[2])).max(2.0);
    let ch = (sh as f32 * (1.0 - bars[1] - bars[3])).max(2.0);
    let kn = (wf / cw).min(hf / ch);
    let kc = (wf / cw).max(hf / ch);
    let fields = kc / kn > ZOOM;
    let k = if fields { kn * ZOOM } else { kc };
    let (rx, ry) = ((wf - cw * k) / 2.0, (hf - ch * k) / 2.0);
    let vx0 = rx.round().max(0.0) as i32;
    let vy0 = ry.round().max(0.0) as i32;
    let vx1 = ((rx + cw * k).round() as i32).min(tw as i32);
    let vy1 = ((ry + ch * k).round() as i32).min(th as i32);
    let (vw, vh) = ((vx1 - vx0).max(1) as u32, (vy1 - vy0).max(1) as u32);
    let s_img = if want.stage { (1.0 / k).min(1.0) } else { 1.0 };
    let (iw, ih) = (((vw as f32 * s_img).round() as u32).max(1), ((vh as f32 * s_img).round() as u32).max(1));
    let fk = k * s_img;
    let even = |v: f32| ((v.round() as u32 + 1) & !1).max(2);
    let (fw, fh) = (even(sw as f32 * fk), even(sh as f32 * fk));
    let fe = (FEATHER * want.scale.max(1.0)).min(vw.min(vh) as f32 / 6.0).max(1.0);
    let edge = |n: u32, s: f32, lo: bool, hi: bool, len: f32| -> Vec<u8> {
        (0..n)
            .map(|i| {
                let t = (i as f32 + 0.5) / s;
                let mut a = 1.0;
                if lo {
                    a *= smooth(t / fe);
                }
                if hi {
                    a *= smooth((len - t) / fe);
                }
                (a * 255.0).round() as u8
            })
            .collect()
    };
    let ax = edge(iw, s_img, rx > 0.5, rx + cw * k < wf - 0.5, vw as f32);
    let ay = edge(ih, s_img, ry > 0.5, ry + ch * k < hf - 0.5, vh as f32);
    let mul = (0..ih).map(|y| (shade((vy0 as f32 + (y as f32 + 0.5) / s_img) / hf) * 256.0).round() as u16).collect();
    let (gw, gh) = if tw >= th { (((GRID * tw) as f32 / hf).round() as u32, GRID) } else { (GRID, ((GRID * th) as f32 / wf).round() as u32) };
    let (gw, gh) = (gw.max(1), gh.max(1));
    let (sx, sy) = if cw / ch > wf / hf { (ch * wf / hf, ch) } else { (cw, cw * hf / wf) };
    let src = (cx0 + (cw - sx) / 2.0, cy0 + (ch - sy) / 2.0, sx, sy);
    let gmul = if want.stage {
        (0..gh).map(|y| (shade((y as f32 + 0.5) / gh as f32) * 0.7 * 256.0).round() as u16).collect()
    } else {
        (0..th).map(|y| (shade((y as f32 + 0.5) / hf) * 0.7 * 256.0).round() as u16).collect()
    };
    let lerp = |n: u32, g: u32| -> Vec<(u16, u16)> {
        (0..n)
            .map(|i| {
                let p = ((i as f32 + 0.5) * g as f32 / n as f32 - 0.5).clamp(0.0, (g - 1) as f32);
                (p.floor() as u16, ((p - p.floor()) * 256.0).round() as u16)
            })
            .collect()
    };
    let (gx, gy) = if want.stage || !fields { (Vec::new(), Vec::new()) } else { (lerp(tw, gw), lerp(th, gh)) };
    let base = [0x10u16, 0x14, 0x1b].map(|c| (c as f32 * 0.1 * 256.0).round() as u16);
    let r = want.radius.max(1.0).ceil() as u32;
    let rad = want.radius.max(1.0);
    let mut corner = vec![255u8; (r * r) as usize];
    for y in 0..r {
        for x in 0..r {
            let d = (x as f32 + 0.5 - rad).hypot(y as f32 + 0.5 - rad);
            let inside = x as f32 + 0.5 >= rad || y as f32 + 0.5 >= rad;
            corner[(y * r + x) as usize] = if inside { 255 } else { ((rad - d + 0.5).clamp(0.0, 1.0) * 255.0) as u8 };
        }
    }
    let mut lay = Layout {
        tw,
        th,
        stage: want.stage,
        place: (vx0, vy0, vw, vh),
        iw,
        ih,
        cols: Vec::new(),
        rows: Vec::new(),
        ax,
        ay,
        mul,
        fields,
        gw,
        gh,
        src,
        gmul,
        gx,
        gy,
        base,
        corner,
        r,
    };
    lay.cols = vec![0; iw as usize];
    lay.rows = vec![0; ih as usize];
    let ox = cx0 + (vx0 as f32 - rx) / k;
    let oy = cy0 + (vy0 as f32 - ry) / k;
    let per = 1.0 / (k * s_img);
    for (i, c) in lay.cols.iter_mut().enumerate() {
        *c = ((ox + (i as f32 + 0.5) * per) * 65536.0) as u32;
    }
    for (i, c) in lay.rows.iter_mut().enumerate() {
        *c = ((oy + (i as f32 + 0.5) * per) * 65536.0) as u32;
    }
    (lay, fw, fh)
}

impl Layout {
    pub fn out_size(&self) -> (u32, u32) {
        if self.stage {
            (self.iw, self.ih)
        } else {
            (self.tw, self.th)
        }
    }

    fn bind(&mut self, sw: u32, sh: u32, dw: u32, dh: u32) {
        let (fx, fy) = (dw as f32 / sw as f32, dh as f32 / sh as f32);
        for c in self.cols.iter_mut() {
            *c = ((*c as f32 / 65536.0 * fx) as u32).min(dw - 1);
        }
        for r in self.rows.iter_mut() {
            *r = ((*r as f32 / 65536.0 * fy) as u32).min(dh - 1);
        }
        self.src = (self.src.0 * fx, self.src.1 * fy, self.src.2 * fx, self.src.3 * fy);
    }

    fn blur<'a>(&self, row: &dyn Fn(u32) -> &'a [u8], dw: u32) -> Vec<[u16; 3]> {
        let (gw, gh) = (self.gw as usize, self.gh as usize);
        let (x0, y0, sw, sh) = self.src;
        let mut g = vec![[0u16; 3]; gw * gh];
        for j in 0..gh {
            for i in 0..gw {
                let mut acc = [0u32; 3];
                for sy in 0..3 {
                    let y = y0 + (j as f32 + (sy as f32 + 0.5) / 3.0) * sh / gh as f32;
                    let line = row(y.max(0.0) as u32);
                    for sx in 0..3 {
                        let x = ((x0 + (i as f32 + (sx as f32 + 0.5) / 3.0) * sw / gw as f32).max(0.0) as u32).min(dw - 1) as usize * 4;
                        acc[0] += line[x + 2] as u32;
                        acc[1] += line[x + 1] as u32;
                        acc[2] += line[x] as u32;
                    }
                }
                g[j * gw + i] = acc.map(|v| (v / 9) as u16);
            }
        }
        let mut tmp = vec![[0u16; 3]; gw.max(gh)];
        for _ in 0..3 {
            for j in 0..gh {
                box1(&mut g[j * gw..(j + 1) * gw], 1, &mut tmp);
            }
            for i in 0..gw {
                box_col(&mut g, i, gw, gh, &mut tmp);
            }
        }
        g
    }

    fn compose<'a>(&self, row: &dyn Fn(u32) -> &'a [u8], dw: u32) -> (Pixels, Option<Pixels>) {
        let grid = self.fields.then(|| self.blur(row, dw));
        let [b0, b1, b2] = self.base.map(|v| v as u32);
        if self.stage {
            let mut out = Pixels::new(self.iw, self.ih);
            for (y, o) in out.make_mut_bytes().chunks_exact_mut((self.iw * 4) as usize).enumerate() {
                let src = row(self.rows[y]);
                let m = self.mul[y] as u32;
                let ay = self.ay[y] as u32;
                for (x, d) in o.chunks_exact_mut(4).enumerate() {
                    let s = self.cols[x] as usize * 4;
                    d[0] = ((src[s + 2] as u32 * m + b0) >> 8) as u8;
                    d[1] = ((src[s + 1] as u32 * m + b1) >> 8) as u8;
                    d[2] = ((src[s] as u32 * m + b2) >> 8) as u8;
                    d[3] = ((self.ax[x] as u32 * ay + 127) / 255) as u8;
                }
            }
            let bg = grid.map(|g| {
                let mut px = Pixels::new(self.gw, self.gh);
                for (j, o) in px.make_mut_bytes().chunks_exact_mut((self.gw * 4) as usize).enumerate() {
                    let m = self.gmul[j] as u32;
                    for (i, d) in o.chunks_exact_mut(4).enumerate() {
                        let c = g[j * self.gw as usize + i];
                        d[0] = ((c[0] as u32 * m + b0) >> 8) as u8;
                        d[1] = ((c[1] as u32 * m + b1) >> 8) as u8;
                        d[2] = ((c[2] as u32 * m + b2) >> 8) as u8;
                        d[3] = 255;
                    }
                }
                px
            });
            return (out, bg);
        }
        let (w, h, r) = (self.tw, self.th, self.r);
        let (vx0, vy0, vw, vh) = (self.place.0 as u32, self.place.1 as u32, self.place.2, self.place.3);
        let mut buf = Pixels::new(w, h);
        let out = buf.make_mut_bytes();
        for y in 0..h {
            let o = &mut out[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
            let inside = y >= vy0 && y < vy0 + vh;
            if let Some(g) = &grid {
                let (j, fy) = self.gy[y as usize];
                let j1 = (j as usize + 1).min(self.gh as usize - 1);
                let (fy, m) = (fy as u32, self.gmul[y as usize] as u32);
                let gw = self.gw as usize;
                for x in 0..w {
                    if inside && x >= vx0 && x < vx0 + vw && self.ax[(x - vx0) as usize] == 255 && self.ay[(y - vy0) as usize] == 255 {
                        continue;
                    }
                    let (i, fx) = self.gx[x as usize];
                    let i1 = (i as usize + 1).min(gw - 1);
                    let fx = fx as u32;
                    let (a, b) = (g[j as usize * gw + i as usize], g[j as usize * gw + i1]);
                    let (c, d) = (g[j1 * gw + i as usize], g[j1 * gw + i1]);
                    let d4 = &mut o[(x * 4) as usize..(x * 4 + 4) as usize];
                    for ch in 0..3 {
                        let top = a[ch] as u32 * (256 - fx) + b[ch] as u32 * fx;
                        let bot = c[ch] as u32 * (256 - fx) + d[ch] as u32 * fx;
                        let v = (top * (256 - fy) + bot * fy) >> 16;
                        let bc = [b0, b1, b2][ch];
                        d4[ch] = ((v * m + bc) >> 8) as u8;
                    }
                    d4[3] = 255;
                }
            }
            if inside {
                let iy = (y - vy0) as usize;
                let src = row(self.rows[iy]);
                let m = self.mul[iy] as u32;
                let ay = self.ay[iy] as u32;
                for ix in 0..vw as usize {
                    let s = self.cols[ix] as usize * 4;
                    let d = &mut o[(vx0 as usize + ix) * 4..(vx0 as usize + ix) * 4 + 4];
                    let px = [((src[s + 2] as u32 * m + b0) >> 8), ((src[s + 1] as u32 * m + b1) >> 8), ((src[s] as u32 * m + b2) >> 8)];
                    let a = (self.ax[ix] as u32 * ay + 127) / 255;
                    if a >= 255 {
                        d[0] = px[0] as u8;
                        d[1] = px[1] as u8;
                        d[2] = px[2] as u8;
                    } else {
                        for ch in 0..3 {
                            d[ch] = ((px[ch] * a + d[ch] as u32 * (255 - a) + 127) / 255) as u8;
                        }
                    }
                    d[3] = 255;
                }
            }
            let cy = if y < r { Some(y) } else if y >= h - r { Some(h - 1 - y) } else { None };
            if let Some(cy) = cy {
                for x in 0..r.min(w) {
                    let a = self.corner[(cy * r + x) as usize];
                    o[(x * 4 + 3) as usize] = a;
                    o[((w - 1 - x) * 4 + 3) as usize] = a;
                }
            }
        }
        (buf, None)
    }
}

fn box1(v: &mut [[u16; 3]], step: usize, tmp: &mut [[u16; 3]]) {
    let n = v.len() / step.max(1);
    if n == 0 {
        return;
    }
    let at = |i: isize| -> usize { (i.clamp(0, n as isize - 1) as usize) * step };
    let k = (2 * BLUR + 1) as u32;
    let mut acc = [0u32; 3];
    for i in -(BLUR as isize)..=(BLUR as isize) {
        let p = v[at(i)];
        for c in 0..3 {
            acc[c] += p[c] as u32;
        }
    }
    for i in 0..n {
        tmp[i] = acc.map(|a| (a / k) as u16);
        let (out, inn) = (v[at(i as isize - BLUR as isize)], v[at(i as isize + BLUR as isize + 1)]);
        for c in 0..3 {
            acc[c] = acc[c] + inn[c] as u32 - out[c] as u32;
        }
    }
    for i in 0..n {
        v[i * step] = tmp[i];
    }
}

fn box_col(g: &mut [[u16; 3]], i: usize, gw: usize, gh: usize, tmp: &mut [[u16; 3]]) {
    let mut col: Vec<[u16; 3]> = (0..gh).map(|j| g[j * gw + i]).collect();
    box1(&mut col, 1, tmp);
    for (j, p) in col.into_iter().enumerate() {
        g[j * gw + i] = p;
    }
}

pub struct Video {
    reader: IMFSourceReader,
    dw: u32,
    dh: u32,
    stride: i32,
    pub frame_dur: Duration,
    pub lay: Layout,
}

impl Video {
    pub fn open(path: &Path, want: &Want, bars: [f32; 4], gpu: Option<&IMFDXGIDeviceManager>) -> Result<Video, String> {
        let reader = reader(path, gpu)?;
        let (sw, sh, fps) = native(&reader)?;
        let (mut lay, fw, fh) = plan(sw, sh, bars, want);
        let (dw, dh, stride) = output(&reader, fw, fh, sw, sh)?;
        lay.bind(sw, sh, dw, dh);
        if want.random {
            let dur = duration(&reader);
            let span = dur.saturating_sub(10_000_000).min(80_000_000);
            if span > 0 {
                let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as u64).unwrap_or(0);
                unsafe {
                    let _ = reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &PROPVARIANT::from((seed * 2654435761 % span) as i64));
                }
            }
        }
        crate::log(&format!(
            "canvas: видео {sw}×{sh} {fps:.0} к/с, кадр {dw}×{dh}{}, место {}×{}{}, видео {}×{} на {}×{}{}, {}",
            if (dw, dh) != (fw, fh) { " (читатель не уменьшил)" } else { "" },
            lay.tw,
            lay.th,
            if lay.stage { " (сцена)" } else { "" },
            lay.iw,
            lay.ih,
            lay.place.2,
            lay.place.3,
            if lay.fields { ", поля размыты" } else { "" },
            if gpu.is_some() { "видеокарта" } else { "процессор" }
        ));
        Ok(Video { reader, dw, dh, stride, frame_dur: Duration::from_secs_f64(1.0 / fps), lay })
    }

    pub fn next(&mut self) -> Result<(i64, IMFSample), String> {
        for _ in 0..3 {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            unsafe {
                self.reader.ReadSample(STREAM, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).map_err(|e| format!("{e}"))?;
            }
            if let Some(s) = sample {
                return Ok((ts, s));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                unsafe {
                    self.reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &PROPVARIANT::from(0i64)).map_err(|e| format!("в начало: {e}"))?;
                }
            }
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("ошибка потока".into());
            }
        }
        Err("кадров нет".into())
    }

    pub fn render(&self, sample: &IMFSample) -> Result<(Pixels, Option<Pixels>), String> {
        let dw = self.dw;
        with_rows(sample, self.dw, self.dh, self.stride, |row| self.lay.compose(row, dw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(w: u32, h: u32, stage: bool) -> Want {
        Want { gen: 0, url: String::new(), w, h, radius: 10.0, random: false, paused: false, stage, scale: 1.0 }
    }

    #[test]
    fn only_last_command_counts() {
        let (tx, rx) = mpsc::channel();
        let play = |gen| Cmd::Play(Want { gen, ..want(340, 495, false) });
        for c in [Cmd::Stop, play(2), Cmd::Stop, play(3), Cmd::Pause(true)] {
            let _ = tx.send(c);
        }
        let (act, pause) = latest(Some(play(1)), &rx);
        assert!(matches!(act, Some(Cmd::Play(w)) if w.gen == 3 && w.paused) && pause.is_none());
        let (act, pause) = latest(Some(Cmd::Pause(false)), &rx);
        assert!(act.is_none() && pause == Some(false));
        let _ = tx.send(Cmd::Stop);
        let (act, pause) = latest(Some(Cmd::Pause(true)), &rx);
        assert!(matches!(act, Some(Cmd::Stop)) && pause.is_none());
    }

    #[test]
    fn vertical_fills_short_drawer() {
        let (l, fw, fh) = plan(720, 1280, [0.0; 4], &want(340, 495, false));
        assert!(!l.fields);
        assert_eq!(l.place, (0, 0, 340, 495));
        assert_eq!((l.iw, l.ih), (340, 495));
        assert!(fw >= 340 && fh >= 495);
    }

    #[test]
    fn letterboxed_clip_gets_fields() {
        let bars = [0.0, 0.342, 0.0, 0.342];
        let (l, _, _) = plan(1080, 1920, bars, &want(340, 648, false));
        assert!(l.fields);
        assert_eq!(l.place.2, 340);
        assert!((l.place.3 as i32 - 249).abs() <= 2, "{:?}", l.place);
        assert!(l.place.1 > 150);
    }

    #[test]
    fn stage_caps_picture_at_video_size() {
        let (l, fw, fh) = plan(720, 1280, [0.0; 4], &want(1920, 1032, true));
        assert!(l.fields);
        assert!(l.iw <= 720 && l.ih <= 1280);
        assert_eq!(l.place.1, 0);
        assert_eq!(l.place.3, 1032);
        assert!(fw <= 720 && fh <= 1280);
        assert!(l.gw > l.gh);
    }

    #[test]
    fn finds_letterbox_and_fills_fields() {
        let (w, h) = (360u32, 640u32);
        let band = 202;
        let y0 = (h - band) / 2;
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in y0..y0 + band {
            for x in 0..w {
                let p = ((y * w + x) * 4) as usize;
                px[p] = 200;
                px[p + 1] = 120;
                px[p + 2] = 60;
            }
        }
        let b = still_bars(&px, w, h);
        assert_eq!((b[0], b[2]), (0.0, 0.0));
        assert!((b[1] - 0.342).abs() < 0.02 && (b[3] - 0.342).abs() < 0.02, "{b:?}");
        let f = still(&want(340, 648, false), b, w, h, &px);
        assert_eq!((f.w, f.h), (340, 648));
        assert!(f.place.is_none() && f.bg.is_none());
        let at = |x: u32, y: u32| f.px.as_bytes()[((y * f.w + x) * 4 + 2) as usize] as u32;
        assert!(at(170, 60) > 20, "поле пустое");
        assert!(at(170, 324) > at(170, 60));
        assert_eq!(f.px.as_bytes()[3], 0);
        let s = still(&want(1920, 1032, true), b, w, h, &px);
        assert!(s.place.is_some());
        assert!(s.bg.is_none(), "16:9 во всё окно 16:9 заполняет его, поле не нужно");
    }

    #[test]
    fn plain_dark_edges_are_not_bars() {
        let (w, h) = (360u32, 640u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 100..h {
            for x in 0..w {
                px[((y * w + x) * 4) as usize] = 180;
            }
        }
        assert_eq!(still_bars(&px, w, h), [0.0; 4]);
    }

    #[test]
    fn object_on_black_is_not_bars() {
        let (w, h) = (360u32, 640u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 - 180.0).hypot(y as f32 - 320.0) / 150.0).min(1.0);
                px[((y * w + x) * 4) as usize] = (220.0 * (1.0 - d)) as u8;
            }
        }
        assert_eq!(still_bars(&px, w, h), [0.0; 4]);
    }

    #[test]
    fn blur_box_keeps_flat() {
        let mut v = vec![[100u16, 50, 25]; 20];
        let mut tmp = vec![[0u16; 3]; 20];
        box1(&mut v, 1, &mut tmp);
        assert!(v.iter().all(|p| *p == [100, 50, 25]));
    }
}
