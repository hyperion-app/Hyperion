// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::{implement, Interface, IUnknown, HRESULT};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

static ON: AtomicBool = AtomicBool::new(false);
static UNSEEN: AtomicBool = AtomicBool::new(false);

pub fn set_unseen(on: bool) -> bool {
    UNSEEN.swap(on, Ordering::Relaxed)
}

pub fn unseen() -> bool {
    UNSEEN.load(Ordering::Relaxed)
}

pub fn hidden() -> bool {
    unseen() && !crate::pip::OPEN.load(Ordering::Relaxed)
}
static LITE: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "prof")]
pub static GAPS: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "prof")]
pub static DISCONT: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "prof")]
pub static SAMPLES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BEAT_E: AtomicU32 = AtomicU32::new(0);
static BEAT_B: AtomicU32 = AtomicU32::new(0);
static GEN: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
pub static PID: AtomicU32 = AtomicU32::new(0);
static VOLUME: AtomicU32 = AtomicU32::new(0);
static LEVEL: AtomicU32 = AtomicU32::new(0x7fc0_0000);
static PEAK: AtomicU32 = AtomicU32::new(0);

static VOL_SEEN: AtomicU32 = AtomicU32::new(0x7fc0_0000);

pub fn set_volume(v: f32) {
    VOLUME.store(v.to_bits(), Ordering::Relaxed);
}

fn volume_changed() -> bool {
    let v = VOLUME.load(Ordering::Relaxed);
    VOL_SEEN.swap(v, Ordering::Relaxed) != v
}

pub use crate::vis_scene::{rest, VisFrame};
use crate::vis_scene::{frame_dt, Agc, Analyzer, Scene, BANDS, N};

pub type Frame = Box<dyn Fn(VisFrame) + Send + Sync>;

pub fn set(on: bool, on_frame: impl FnOnce() -> Frame) {
    let was = ON.swap(on, Ordering::Relaxed);
    if on && (!was || !RUNNING.load(Ordering::Relaxed)) {
        start(on_frame());
    }
}

pub fn set_lite(on: bool) {
    LITE.store(on, Ordering::Relaxed);
    if !on {
        BEAT_E.store(0, Ordering::Relaxed);
        BEAT_B.store(0, Ordering::Relaxed);
    } else if !RUNNING.load(Ordering::Relaxed) && PID.load(Ordering::Relaxed) != 0 {
        start(Box::new(|_| {}));
    }
}

pub fn running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn beat() -> (f32, f32) {
    if !RUNNING.load(Ordering::Relaxed) {
        return (0.0, 0.0);
    }
    (f32::from_bits(BEAT_E.load(Ordering::Relaxed)), f32::from_bits(BEAT_B.load(Ordering::Relaxed)))
}

fn start(cb: Frame) {
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    RUNNING.store(true, Ordering::Relaxed);
    std::thread::spawn(move || {
        if let Err(e) = run(&cb, gen) {
            crate::log(&format!("визуализатор: {e}"));
        }
        if GEN.load(Ordering::Relaxed) == gen {
            cb(rest());
            RUNNING.store(false, Ordering::Relaxed);
        }
    });
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _op: Option<&IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

#[repr(C)]
struct Blob {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    cb: u32,
    pad: u32,
    ptr: *const u8,
}

struct Capture {
    client: IAudioClient,
    cap: IAudioCaptureClient,
    ev: Event,
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

struct Event(windows::Win32::Foundation::HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

unsafe fn open(pid: u32) -> Result<Capture, String> {
    unsafe {
        let params = Box::into_raw(Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE },
            },
        }));
        let blob = Box::into_raw(Box::new(Blob { vt: 65, r1: 0, r2: 0, r3: 0, cb: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pad: 0, ptr: params as *const u8 }));
        let (tx, rx) = mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
        let op = ActivateAudioInterfaceAsync(windows::core::w!("VAD\\Process_Loopback"), &IAudioClient::IID, Some(blob as *const _), &handler).map_err(|e| format!("activate: {e}"))?;
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "activate: нет ответа")?;
        drop((Box::from_raw(blob), Box::from_raw(params)));
        let mut hr = HRESULT(0);
        let mut unk: Option<IUnknown> = None;
        op.GetActivateResult(&mut hr, &mut unk).map_err(|e| format!("result: {e}"))?;
        hr.ok().map_err(|e| format!("result: {e}"))?;
        let client: IAudioClient = unk.ok_or("нет IAudioClient")?.cast().map_err(|e| format!("cast: {e}"))?;
        let fmt = WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 48000 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 200_000, 0, &fmt, None)
            .map_err(|e| format!("init: {e}"))?;
        let ev = Event(CreateEventW(None, false, false, None).map_err(|e| format!("event: {e}"))?);
        client.SetEventHandle(ev.0).map_err(|e| format!("event: {e}"))?;
        let cap: IAudioCaptureClient = client.GetService().map_err(|e| format!("capture: {e}"))?;
        client.Start().map_err(|e| format!("start: {e}"))?;
        Ok(Capture { client, cap, ev })
    }
}

fn stopped(gen: u32) -> bool {
    !(ON.load(Ordering::Relaxed) || LITE.load(Ordering::Relaxed)) || GEN.load(Ordering::Relaxed) != gen
}

enum End {
    Off,
    Again(Option<String>),
}

const RETRY: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);
const RETRY_OK: Duration = Duration::from_secs(60);

fn run(cb: &Frame, gen: u32) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut w = Work::new();
    let mut pause = RETRY;
    let mut said = String::new();
    while !stopped(gen) {
        let pid = PID.load(Ordering::Relaxed);
        let t0 = Instant::now();
        let end = if pid == 0 { Err(String::new()) } else { unsafe { open(pid) } };
        let err = match end {
            Ok(c) => match w.capture(cb, gen, &c, pid) {
                End::Off => break,
                End::Again(e) => {
                    cb(rest());
                    w.rest_sent = false;
                    e
                }
            },
            Err(e) => Some(e),
        };
        let Some(err) = err else {
            crate::log("визуализатор: Spotify перезапущен, звук берётся у нового");
            continue;
        };
        if t0.elapsed() > RETRY_OK {
            pause = RETRY;
        }
        if !err.is_empty() && err != said {
            crate::log(&format!("визуализатор: {err}, открою захват снова"));
            said = err;
        }
        let t0 = Instant::now();
        while t0.elapsed() < pause && !stopped(gen) {
            let now = PID.load(Ordering::Relaxed);
            if now != pid && now != 0 {
                pause = RETRY;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if pid != 0 {
            pause = (pause * 2).min(RETRY_MAX);
        }
    }
    w.finish();
    Ok(())
}

const NO_PACKETS: Duration = Duration::from_millis(100);
const PACKET: Duration = Duration::from_millis(10);

struct Work {
    ring: Vec<f32>,
    pos: usize,
    zeros: usize,
    bands: Vec<f32>,
    lin: Vec<f32>,
    an: Analyzer,
    scene: Scene,
    agc: Agc,
    rest_sent: bool,
    idle: Option<(Instant, u32)>,
}

impl Work {
    fn new() -> Self {
        let mut scene = Scene::new();
        scene.set_loud_peak(f32::from_bits(PEAK.load(Ordering::Relaxed)));
        Work {
            ring: vec![0f32; N],
            pos: 0,
            zeros: 0,
            bands: vec![0f32; BANDS],
            lin: vec![0f32; N],
            an: Analyzer::new(),
            scene,
            agc: Agc::new(f32::from_bits(LEVEL.load(Ordering::Relaxed))),
            rest_sent: false,
            idle: None,
        }
    }

    fn push(&mut self, x: f32) {
        self.ring[self.pos] = x;
        self.pos = (self.pos + 1) % N;
        self.zeros = if x == 0.0 { self.zeros + 1 } else { 0 };
    }

    fn wake(&mut self, step: Duration) {
        if let Some((t0, packets)) = self.idle.take() {
            self.scene.skip(t0.elapsed().as_secs_f32(), step.as_secs_f32(), packets);
        }
    }

    fn finish(&mut self) {
        self.wake(frame_time());
        PEAK.store(self.scene.loud_peak().to_bits(), Ordering::Relaxed);
    }

    fn capture(&mut self, cb: &Frame, gen: u32, c: &Capture, pid: u32) -> End {
        let mut last = Instant::now();
        let mut last_packet = Instant::now();
        let mut lite = Lite::default();
        let mut was_on = ON.load(Ordering::Relaxed);
        let mut packet = false;
        #[cfg(feature = "prof")]
        let (mut zrun, mut last_abs, mut loud_before) = (0u32, 0f32, false);
        while !stopped(gen) {
            let now_pid = PID.load(Ordering::Relaxed);
            if now_pid != pid && now_pid != 0 {
                return End::Again(None);
            }
            let on = ON.load(Ordering::Relaxed) && !hidden();
            if was_on && !on {
                cb(rest());
            }
            was_on = on;
            let step = if on { frame_time() } else { LITE_STEP };
            let left = if on && self.idle.is_some() { 100 } else { step.saturating_sub(last.elapsed()).as_millis() as u32 };
            unsafe { WaitForSingleObject(c.ev.0, left.clamp(1, 100)) };
            let mut came = 0u32;
            loop {
                let n = match unsafe { c.cap.GetNextPacketSize() } {
                    Ok(n) => n,
                    Err(e) => return End::Again(Some(format!("захват закрыт: {e}"))),
                };
                if n == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if let Err(e) = unsafe { c.cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None) } {
                    return End::Again(Some(format!("пакет звука: {e}")));
                }
                let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                #[cfg(feature = "prof")]
                if flags & (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32) != 0 {
                    DISCONT.fetch_add(1, Ordering::Relaxed);
                }
                for f in 0..frames as usize {
                    let x = if silent {
                        0.0
                    } else {
                        let p = data as *const f32;
                        unsafe { (*p.add(f * 2) + *p.add(f * 2 + 1)) * 0.5 }
                    };
                    #[cfg(feature = "prof")]
                    {
                        SAMPLES.fetch_add(1, Ordering::Relaxed);
                        if x == 0.0 {
                            if zrun == 0 {
                                loud_before = last_abs > 0.02;
                            }
                            zrun += 1;
                        } else {
                            if zrun >= 96 && loud_before && x.abs() > 0.02 {
                                GAPS.fetch_add(1, Ordering::Relaxed);
                                crate::log(&format!("проверка звука: провал {:.1} мс", zrun as f32 / 48.0));
                            }
                            zrun = 0;
                            last_abs = x.abs();
                        }
                    }
                    self.push(x);
                    if !on {
                        lite.push(x);
                    }
                }
                let _ = unsafe { c.cap.ReleaseBuffer(frames) };
                came += 1;
                last_packet = Instant::now();
            }
            if last_packet.elapsed() > Duration::from_secs(1) {
                for _ in 0..N {
                    self.push(0.0);
                }
                came += 1;
                last_packet = Instant::now().checked_sub(NO_PACKETS).unwrap_or(last_packet);
            }
            while last_packet.elapsed() > NO_PACKETS + PACKET {
                for _ in 0..PACKET.as_millis() * 48 {
                    self.push(0.0);
                }
                came += 1;
                last_packet += PACKET;
            }
            packet |= came > 0;
            if on && self.idle.is_some() {
                if self.zeros >= N {
                    if let Some(i) = self.idle.as_mut() {
                        i.1 += came;
                    }
                    packet = false;
                    continue;
                }
                self.wake(step);
                last = Instant::now().checked_sub(step).unwrap_or(last);
            }
            let dt = last.elapsed();
            if dt < step {
                continue;
            }
            last = Instant::now();
            if !on {
                if LITE.load(Ordering::Relaxed) {
                    let (e, b) = lite.frame();
                    BEAT_E.store(e.to_bits(), Ordering::Relaxed);
                    BEAT_B.store(b.to_bits(), Ordering::Relaxed);
                }
                continue;
            }
            self.frame(cb, frame_dt(dt), std::mem::take(&mut packet));
        }
        End::Off
    }

    fn frame(&mut self, cb: &Frame, dt: f32, packet: bool) {
        let head = N - self.pos;
        self.lin[..head].copy_from_slice(&self.ring[self.pos..]);
        self.lin[head..].copy_from_slice(&self.ring[..self.pos]);
        if volume_changed() {
            self.agc.hint();
        }
        self.agc.apply(&mut self.lin, dt);
        LEVEL.store(self.agc.level.to_bits(), Ordering::Relaxed);
        self.an.bands(&self.lin, &mut self.bands);
        self.scene.set_settling(self.agc.settling());
        self.scene.new_audio(packet);
        let quiet = self.scene.quiet();
        let frame = self.scene.step(&self.bands, &self.lin, dt);
        PEAK.store(self.scene.loud_peak().to_bits(), Ordering::Relaxed);
        BEAT_E.store(frame.energy.to_bits(), Ordering::Relaxed);
        BEAT_B.store(frame.bass.to_bits(), Ordering::Relaxed);
        if quiet && self.scene.quiet() {
            if self.rest_sent {
                if self.zeros >= N && self.agc.still() && self.scene.still() {
                    self.idle = Some((Instant::now(), 0));
                }
                return;
            }
            self.rest_sent = true;
        } else {
            self.rest_sent = false;
        }
        cb(frame);
    }
}

const LITE_STEP: Duration = Duration::from_millis(33);

#[derive(Default)]
struct Lite {
    sum: f32,
    low_sum: f32,
    n: u32,
    lp: f32,
    energy: f32,
    bass: f32,
    bass_avg: f32,
}

impl Lite {
    fn push(&mut self, x: f32) {
        self.lp += (x - self.lp) * 0.0194;
        self.sum += x * x;
        self.low_sum += self.lp * self.lp;
        self.n += 1;
    }

    fn frame(&mut self) -> (f32, f32) {
        let n = self.n.max(1) as f32;
        let db = |ms: f32| 10.0 * (ms + 1e-12).log10();
        let et = ((db(self.sum / n) + 36.0) / 28.0).clamp(0.0, 1.0);
        let low = ((db(self.low_sum / n) + 40.0) / 30.0).clamp(0.0, 1.0);
        (self.sum, self.low_sum, self.n) = (0.0, 0.0, 0);
        self.energy += (et - self.energy) * if et > self.energy { 0.5 } else { 0.1 };
        self.bass_avg += (low - self.bass_avg) * 0.04;
        let punch = ((low - self.bass_avg) * 3.5).clamp(0.0, 1.0);
        let bt = (punch * 0.8 + low * low * 0.3).clamp(0.0, 1.0);
        self.bass = if bt > self.bass { self.bass + (bt - self.bass) * 0.8 } else { self.bass * 0.85 };
        (self.energy, self.bass)
    }
}

static HZ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_refresh(hz: u32) {
    HZ.store(hz, Ordering::Relaxed);
}

fn frame_time() -> Duration {
    static ENV: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let env = *ENV.get_or_init(|| std::env::var("HYPERION_VIS_FPS").ok().and_then(|v| v.parse::<u64>().ok()));
    let fps = env.unwrap_or(match HZ.load(Ordering::Relaxed) {
        0 => 60,
        hz => hz as u64 * 115 / 100,
    });
    Duration::from_micros(1_000_000 / fps.clamp(10, 360))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn record() {
        let pid: u32 = std::env::var("HYPERION_REC_PID").unwrap().parse().unwrap();
        let out = std::env::var("HYPERION_REC_OUT").unwrap();
        let secs: f32 = std::env::var("HYPERION_REC_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(30.0);
        let mut buf: Vec<f32> = Vec::new();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let c = open(pid).unwrap();
            while (buf.len() as f32) < secs * 48000.0 {
                WaitForSingleObject(c.ev.0, 100);
                loop {
                    let n = c.cap.GetNextPacketSize().unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                    c.cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).unwrap();
                    let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
                    let s = std::slice::from_raw_parts(data as *const f32, frames as usize * 2);
                    for f in 0..frames as usize {
                        buf.push(if silent { 0.0 } else { (s[f * 2] + s[f * 2 + 1]) * 0.5 });
                    }
                    let _ = c.cap.ReleaseBuffer(frames);
                }
            }
        }
        let bytes: Vec<u8> = buf.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(out, bytes).unwrap();
    }

    #[test]
    fn volume_changed_while_closed() {
        set_volume(1.0);
        assert!(volume_changed());
        assert!(!volume_changed());
        set_volume(0.1);
        assert!(volume_changed());
        assert!(!volume_changed());
        set_volume(0.1);
        assert!(!volume_changed());
    }
}
