// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::stall::{self, Level};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc;
use std::time::Duration;
use windows::core::Interface;
use windows::Media::Control::*;
use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Storage::Streams::{DataReader, IInputStream};

pub static TURN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default, PartialEq)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub pos: f64,
    pub at: f64,
    pub dur: f64,
    pub shuffle: bool,
    pub repeat: i32,
}

pub enum Cmd {
    Toggle,
    Next,
    Prev,
    Shuffle(bool),
    Repeat(i32),
}

pub struct Update {
    pub now: Option<Now>,
    pub thumb: Option<Vec<u8>>,
    pub changed_track: bool,
    pub stalled: Option<String>,
    pub stuck: Option<Option<(Option<f64>, String)>>,
}

pub fn spawn(on: Box<dyn Fn(Update) + Send>) -> mpsc::Sender<Cmd> {
    let (tx, rx) = mpsc::channel::<Cmd>();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        let mut mgr: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
        let mut last: Option<Now> = None;
        let mut last_key = String::new();
        let mut thumb_retry: Option<std::time::Instant> = None;
        let mut thumb_len = 0usize;
        let mut stall_upd = 0f64;
        let mut stall_resets = 0u32;
        let mut stall_skipped = String::new();
        let mut stall = stall::Stall::default();
        let mut ticks = 0u32;
        loop {
            if mgr.is_none() {
                mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|op| op.get()).ok();
            }
            let session = mgr.as_ref().and_then(find_spotify);
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(cmd) => {
                    stall_resets = 0;
                    TURN.fetch_add(1, Relaxed);
                    if let Some(s) = &session {
                        let _ = run_cmd(s, cmd);
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let Some(s) = session else {
                if last.is_some() {
                    last = None;
                    last_key.clear();
                    stall = Default::default();
                    on(Update { now: None, thumb: None, changed_track: false, stalled: None, stuck: Some(None) });
                }
                continue;
            };
            let Some(now) = read(&s) else { continue };
            crate::update::note_playing(now.playing);
            let key = format!("{}\u{1}{}", now.title, now.artist);
            let changed_track = key != last_key;
            if changed_track {
                stall_resets = 0;
                stall_upd = now.at;
            } else if now.playing && now.pos < 1.0 && (now.at - stall_upd) > 2.0 {
                let ran = now.at - stall_upd;
                let played = ran > 30.0 || (now.dur > 0.0 && ran > now.dur * 0.8);
                stall_upd = now.at;
                stall_resets = if played { 0 } else { stall_resets + 1 };
                if !played {
                    stall.again();
                }
                if stall_resets >= 3 && stall_skipped != key {
                    stall_skipped = key.clone();
                    stall_resets = 0;
                    if stall.restarted() {
                        crate::log(&format!("трек не играет ({} — {}), перехожу к следующему", now.title, now.artist));
                        let _ = s.TrySkipNextAsync().and_then(|op| op.get());
                        let msg = crate::tr!("«{}» не воспроизводится, включаю следующий", now.title);
                        on(Update { now: Some(now.clone()), thumb: None, changed_track: false, stalled: Some(msg), stuck: None });
                    } else {
                        crate::log(&format!("трек не играет ({} — {}), второй подряд: остаюсь на нём", now.title, now.artist));
                    }
                }
            } else if now.pos > 5.0 {
                stall_resets = 0;
            }
            ticks = ticks.wrapping_add(1);
            if changed_track || last.as_ref().is_some_and(|l| l.playing != now.playing) {
                TURN.fetch_add(1, Relaxed);
            }
            let level = if stall::volume_zero() {
                Level::Off
            } else if !now.playing || !stall.wants_level(ticks) {
                Level::Skipped
            } else {
                match crate::sys::spotify_level() {
                    None => Level::Off,
                    Some(v) if v > 0.0 => Level::Loud,
                    Some(_) => Level::Quiet,
                }
            };
            let act = stall.tick(stall::Tick { t: unix_now(), key: &key, playing: now.playing, core: stall::core_now(), level });
            if act.ask {
                let (n, turn) = (now.clone(), TURN.load(Relaxed));
                std::thread::spawn(move || {
                    if crate::volume::elsewhere() {
                        return;
                    }
                    let at = predict(&n) + 0.3;
                    if TURN.load(Relaxed) == turn && n.dur - at > 6.0 {
                        crate::log(&format!("«{}» играет без звука, проверяю с {at:.0} с", n.title));
                        let _ = crate::cli::run(&["seek", &format!("{}", (at * 1000.0) as u64)]);
                    }
                });
            }
            let mut stuck = act.show.map(|k| k.map(|k| (k.hold, stall::text(k.songs))));
            match &stuck {
                Some(Some((at, msg))) => crate::log(&format!("«{}»: {msg}, полоса {at:?}", now.title)),
                Some(None) => crate::log(&format!("«{}»: сообщение о загрузке убрано", now.title)),
                None => {}
            }
            if !changed_track && stuck.is_some() {
                on(Update { now: Some(now.clone()), thumb: None, changed_track: false, stalled: None, stuck: stuck.take() });
            }
            if !changed_track && thumb_retry.is_some_and(|t| t.elapsed() > Duration::from_millis(1500)) {
                thumb_retry = None;
                if let Some(b) = read_thumb(&s) {
                    if b.len() != thumb_len {
                        thumb_len = b.len();
                        on(Update { now: Some(now.clone()), thumb: Some(b), changed_track: false, stalled: None, stuck: None });
                    }
                }
            }
            let same = last.as_ref().is_some_and(|l| {
                l.title == now.title && l.artist == now.artist && l.playing == now.playing && l.shuffle == now.shuffle && l.repeat == now.repeat && (l.dur - now.dur).abs() < 0.5 && (predict(l) - predict(&now)).abs() < 1.5
            });
            if same && !changed_track {
                continue;
            }
            let thumb = if changed_track { read_thumb(&s) } else { None };
            if changed_track {
                thumb_len = thumb.as_ref().map(|b| b.len()).unwrap_or(0);
                thumb_retry = Some(std::time::Instant::now());
            }
            last_key = key;
            last = Some(now.clone());
            on(Update { now: Some(now), thumb, changed_track, stalled: None, stuck });
        }
    });
    tx
}

pub fn predict(n: &Now) -> f64 {
    if !n.playing {
        return n.pos;
    }
    let p = n.pos + (unix_now() - n.at);
    if n.dur > 0.0 {
        p.min(n.dur)
    } else {
        p
    }
}

pub fn unix_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn find_spotify(m: &GlobalSystemMediaTransportControlsSessionManager) -> Option<GlobalSystemMediaTransportControlsSession> {
    let list = m.GetSessions().ok()?;
    let n = list.Size().ok()?;
    for i in 0..n {
        let s = list.GetAt(i).ok()?;
        let id = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
        if id.to_ascii_lowercase().contains("spotify") {
            return Some(s);
        }
    }
    None
}

fn read(s: &GlobalSystemMediaTransportControlsSession) -> Option<Now> {
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let tl = s.GetTimelineProperties().ok()?;
    let pb = s.GetPlaybackInfo().ok()?;
    let playing = pb.PlaybackStatus().ok() == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let pos = tl.Position().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
    let dur = tl.EndTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
    let upd = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
    let at = if upd > 0 { (upd - 116_444_736_000_000_000) as f64 / 1e7 } else { unix_now() };
    let shuffle = pb.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false);
    let repeat = match pb.AutoRepeatMode().and_then(|r| r.Value()) {
        Ok(MediaPlaybackAutoRepeatMode::Track) => 2,
        Ok(MediaPlaybackAutoRepeatMode::List) => 1,
        _ => 0,
    };
    Some(Now {
        title: props.Title().map(|h| h.to_string()).unwrap_or_default(),
        artist: props.Artist().map(|h| h.to_string()).unwrap_or_default(),
        album: props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default(),
        playing,
        pos,
        at,
        dur,
        shuffle,
        repeat,
    })
}

fn read_thumb(s: &GlobalSystemMediaTransportControlsSession) -> Option<Vec<u8>> {
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let th = props.Thumbnail().ok()?;
    let st = th.OpenReadAsync().ok()?.get().ok()?;
    let size = st.Size().ok()? as u32;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let input: IInputStream = st.cast().ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader.LoadAsync(size).ok()?.get().ok()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

fn run_cmd(s: &GlobalSystemMediaTransportControlsSession, cmd: Cmd) -> windows::core::Result<bool> {
    match cmd {
        Cmd::Toggle => s.TryTogglePlayPauseAsync()?.get(),
        Cmd::Next => s.TrySkipNextAsync()?.get(),
        Cmd::Prev => s.TrySkipPreviousAsync()?.get(),
        Cmd::Shuffle(on) => s.TryChangeShuffleActiveAsync(on)?.get(),
        Cmd::Repeat(m) => {
            let mode = match m {
                2 => MediaPlaybackAutoRepeatMode::Track,
                1 => MediaPlaybackAutoRepeatMode::List,
                _ => MediaPlaybackAutoRepeatMode::None,
            };
            s.TryChangeAutoRepeatModeAsync(mode)?.get()
        }
    }
}
