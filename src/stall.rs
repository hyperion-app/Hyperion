// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

const LOADING: f64 = 4.0;
const SILENT: f64 = 5.0;
const PLAYED: f64 = 15.0;
const BACK: f64 = 2.0;
const HOLD: f64 = 8.0;

#[derive(Clone, Copy, Default)]
pub struct Core {
    pub loading: bool,
    pub pos: f64,
}

static CORE: Mutex<Core> = Mutex::new(Core { loading: false, pos: 0.0 });
static ZERO: AtomicBool = AtomicBool::new(false);

pub fn core(c: Core) {
    *CORE.lock().unwrap_or_else(|e| e.into_inner()) = c;
}

pub fn core_now() -> Core {
    *CORE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn volume(v: f32) {
    ZERO.store(v <= 0.001, Relaxed);
}

pub fn volume_zero() -> bool {
    ZERO.load(Relaxed)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shown {
    pub hold: Option<f64>,
    pub songs: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Skipped,
    Off,
    Quiet,
    Loud,
}

#[derive(Default)]
pub struct Stall {
    key: String,
    loading: Option<f64>,
    silent: Option<f64>,
    asked: bool,
    heard: bool,
    ended: Option<f64>,
    sound: f64,
    run: f64,
    last: f64,
    failed: bool,
    gave_up: bool,
    songs: u32,
    shown: Option<Shown>,
}

pub struct Tick<'a> {
    pub t: f64,
    pub key: &'a str,
    pub playing: bool,
    pub core: Core,
    pub level: Level,
}

#[derive(Default, Debug, PartialEq)]
pub struct Act {
    pub ask: bool,
    pub show: Option<Option<Shown>>,
}

impl Stall {
    pub fn wants_level(&self, n: u32) -> bool {
        (self.silent.is_some() && !self.asked) || self.shown.is_some() || n % 4 == 0
    }

    fn fail(&mut self) {
        if !self.failed {
            self.failed = true;
            self.songs += 1;
        }
    }

    pub fn again(&mut self) {
        (self.sound, self.run) = (0.0, 0.0);
    }

    pub fn restarted(&mut self) -> bool {
        self.fail();
        self.gave_up = self.songs >= 2;
        !self.gave_up
    }

    pub fn tick(&mut self, i: Tick) -> Act {
        let dt = (i.t - self.last).clamp(0.0, 3.0);
        self.last = i.t;
        if i.key != self.key {
            *self = Stall { key: i.key.to_string(), songs: self.songs, shown: self.shown, heard: self.heard, last: i.t, ..Default::default() };
        }
        if i.core.loading {
            self.loading = self.loading.or(Some(i.t));
        } else if self.loading.take().is_some_and(|from| i.t - from >= LOADING) {
            (self.ended, self.asked) = (Some(i.t), false);
        }
        let mut act = Act::default();
        if !i.playing && !i.core.loading {
            (self.silent, self.run, self.gave_up) = (None, 0.0, false);
            return self.show(None, act);
        }
        match i.level {
            Level::Loud => {
                (self.silent, self.asked, self.heard) = (None, false, true);
                self.sound += dt;
                self.run += dt;
            }
            Level::Quiet if i.core.loading => (self.silent, self.run) = (None, 0.0),
            Level::Quiet => {
                self.run = 0.0;
                let from = *self.silent.get_or_insert(i.t);
                if self.heard && !self.asked && i.t - from >= SILENT {
                    self.asked = true;
                    act.ask = true;
                }
            }
            Level::Off => (self.silent, self.run, self.gave_up, self.ended) = (None, 0.0, false, None),
            Level::Skipped if self.run > 0.0 => {
                self.sound += dt;
                self.run += dt;
            }
            Level::Skipped => {}
        }
        if self.sound >= PLAYED && self.run > 0.0 {
            (self.songs, self.failed, self.gave_up) = (0, false, false);
        }
        let stuck = self.loading.is_some_and(|from| i.t - from >= LOADING);
        if stuck {
            self.fail();
        }
        let hold = stuck.then_some(i.core.pos);
        let just = self.ended.is_some_and(|at| i.t - at < HOLD) && self.run < BACK;
        let keep = self.gave_up || (just && self.shown.is_some());
        let show = (stuck || keep).then_some(Shown { hold, songs: self.songs });
        self.show(show, act)
    }

    fn show(&mut self, s: Option<Shown>, mut act: Act) -> Act {
        if s != self.shown {
            self.shown = s;
            act.show = Some(s);
        }
        act
    }
}

pub fn text(songs: u32) -> String {
    if !online() {
        crate::tr!("Нет подключения к интернету")
    } else if songs >= 2 {
        crate::tr!("Песни не загружаются, похоже, у Spotify сбой")
    } else {
        crate::tr!("Песня не загружается")
    }
}

fn online() -> bool {
    use windows::Networking::Connectivity::*;
    match NetworkInformation::GetInternetConnectionProfile() {
        Ok(p) => p.GetNetworkConnectivityLevel().map_or(true, |l| l != NetworkConnectivityLevel::None),
        Err(e) => e.code().is_err(),
    }
}

#[cfg(test)]
mod tests {
    use super::Level::*;
    use super::*;

    struct Sim {
        s: Stall,
        t: f64,
        shown: Option<Shown>,
        asks: u32,
    }

    impl Sim {
        fn new() -> Self {
            Sim { s: Stall::default(), t: 100.0, shown: None, asks: 0 }
        }
        fn run(&mut self, secs: f64, key: &str, playing: bool, loading: Option<f64>, level: Level) {
            for _ in 0..(secs * 2.0) as u32 {
                self.t += 0.5;
                let core = Core { loading: loading.is_some(), pos: loading.unwrap_or(0.0) };
                let a = self.s.tick(Tick { t: self.t, key, playing, core, level });
                self.asks += a.ask as u32;
                if let Some(s) = a.show {
                    self.shown = s;
                }
            }
        }
    }

    #[test]
    fn silent_core_is_asked_then_shown() {
        let mut m = Sim::new();
        m.run(3.0, "a", true, None, Loud);
        m.run(4.5, "a", true, None, Quiet);
        assert_eq!((m.asks, m.shown), (0, None));
        m.run(2.0, "a", true, None, Quiet);
        assert_eq!((m.asks, m.shown), (1, None));
        m.run(5.0, "a", true, Some(12.0), Quiet);
        assert_eq!((m.asks, m.shown), (1, Some(Shown { hold: Some(12.0), songs: 1 })));
    }

    #[test]
    fn quiet_song_is_left_alone() {
        let mut m = Sim::new();
        m.run(3.0, "a", true, None, Loud);
        m.run(60.0, "a", true, None, Quiet);
        assert_eq!((m.asks, m.shown), (1, None));
        m.run(1.0, "a", true, None, Loud);
        m.run(6.0, "a", true, None, Quiet);
        assert_eq!((m.asks, m.shown), (2, None));
    }

    #[test]
    fn nothing_to_measure_and_short_loading() {
        let mut m = Sim::new();
        m.run(60.0, "a", true, None, Off);
        m.run(3.0, "a", true, Some(5.0), Quiet);
        m.run(20.0, "a", true, None, Loud);
        assert_eq!((m.asks, m.shown), (0, None));
    }

    #[test]
    fn songs_in_a_row() {
        let mut m = Sim::new();
        m.run(6.0, "a", true, Some(3.0), Quiet);
        m.run(3.0, "b", true, None, Loud);
        assert_eq!(m.shown, None);
        m.run(6.0, "b", true, Some(9.0), Quiet);
        assert_eq!(m.shown, Some(Shown { hold: Some(9.0), songs: 2 }));
        m.run(1.0, "b", false, None, Quiet);
        assert_eq!(m.shown, None);
        m.run(20.0, "c", true, None, Loud);
        m.run(6.0, "d", true, Some(1.0), Quiet);
        assert_eq!(m.shown, Some(Shown { hold: Some(1.0), songs: 1 }));
        m.run(3.0, "d", true, None, Loud);
        assert_eq!(m.shown, None);
    }

    #[test]
    fn second_song_is_not_skipped() {
        let mut m = Sim::new();
        m.run(3.0, "a", true, None, Loud);
        assert!(m.s.restarted());
        m.run(3.0, "b", true, None, Loud);
        assert!(!m.s.restarted());
        m.run(4.0, "b", true, None, Loud);
        assert_eq!(m.shown, Some(Shown { hold: None, songs: 2 }));
        m.run(12.0, "b", true, None, Loud);
        assert_eq!(m.shown, None);
        assert!(m.s.restarted());
    }

    #[test]
    fn retries_do_not_count_as_played() {
        let mut m = Sim::new();
        for key in ["a", "b"] {
            for _ in 0..3 {
                m.run(6.0, key, true, None, Loud);
                m.s.again();
            }
            assert_eq!(m.s.restarted(), key == "a");
        }
        for _ in 0..5 {
            m.run(6.0, "b", true, None, Loud);
            m.s.again();
        }
        assert_eq!(m.shown, Some(Shown { hold: None, songs: 2 }));
    }

    #[test]
    fn slow_start_is_not_asked() {
        let mut m = Sim::new();
        m.run(20.0, "a", true, None, Loud);
        m.run(8.0, "b", true, Some(0.0), Quiet);
        m.run(4.0, "b", true, None, Quiet);
        assert_eq!(m.asks, 0);
        m.run(3.0, "b", true, None, Loud);
        assert_eq!((m.asks, m.shown), (0, None));
    }

    #[test]
    fn message_does_not_stay() {
        let mut m = Sim::new();
        m.run(6.0, "a", true, Some(3.0), Quiet);
        assert!(m.shown.is_some());
        m.run(1.0, "a", true, None, Off);
        assert_eq!(m.shown, None);
        m.run(6.0, "a", true, Some(3.0), Quiet);
        assert!(m.shown.is_some());
        m.run(9.0, "a", true, None, Quiet);
        assert_eq!(m.shown, None);
    }

    #[test]
    fn never_heard_is_never_asked() {
        let mut m = Sim::new();
        m.run(60.0, "a", true, None, Quiet);
        m.run(60.0, "b", true, None, Quiet);
        assert_eq!((m.asks, m.shown), (0, None));
    }
}
