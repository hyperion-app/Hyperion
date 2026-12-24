// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::{cli, sys};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static FRESH: AtomicBool = AtomicBool::new(false);
static NEW: Mutex<Option<(f32, Instant)>> = Mutex::new(None);
const QUIET: Duration = Duration::from_millis(800);

pub fn launched() {
    FRESH.store(true, SeqCst);
}

pub fn restore() -> Option<String> {
    if !FRESH.load(SeqCst) {
        return None;
    }
    let Some(v) = sys::volume() else {
        FRESH.store(false, SeqCst);
        return None;
    };
    (!elsewhere()).then(|| format!("__h.call('spotify.playback_esperanto.proto.PlaybackService','setVolume',{{volume:{v}}})"))
}

pub fn restored() {
    FRESH.store(false, SeqCst);
}

pub fn changed(v: f32) {
    if FRESH.load(SeqCst) || !(0.0..=1.0).contains(&v) {
        return;
    }
    let idle = NEW.lock().unwrap_or_else(|e| e.into_inner()).replace((v, Instant::now())).is_none();
    if idle {
        std::thread::spawn(|| loop {
            std::thread::sleep(QUIET);
            let mut g = NEW.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((v, at)) = *g {
                if at.elapsed() < QUIET {
                    continue;
                }
                *g = None;
                drop(g);
                keep(v);
            }
            return;
        });
    }
}

fn keep(v: f32) {
    if !FRESH.load(SeqCst) && sys::volume().is_none_or(|o| (o - v).abs() > 0.002) && !elsewhere() {
        sys::set_volume(v);
    }
}

pub fn flush() {
    let v = NEW.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((v, _)) = v {
        keep(v);
    }
}

pub fn waiting() -> bool {
    static AT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut at = AT.lock().unwrap_or_else(|e| e.into_inner());
    let due = FRESH.load(SeqCst) && at.is_none_or(|t| t.elapsed() > Duration::from_secs(15));
    if due {
        *at = Some(Instant::now());
    }
    due
}

pub fn elsewhere() -> bool {
    cli::run(&["devices", "list"]).is_ok_and(|d| other_active(&d))
}

fn other_active(d: &Value) -> bool {
    let id = d["active_device_id"].as_str().unwrap_or_default();
    !id.is_empty() && d["devices"].as_array().into_iter().flatten().any(|x| x["device_id"] == id && x["is_self"] != true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn whose_volume() {
        let d = |active: &str| json!({"active_device_id":active,"devices":[{"device_id":"pc","is_self":true},{"device_id":"phone","is_self":false}]});
        assert!(other_active(&d("phone")));
        assert!(!other_active(&d("pc")) && !other_active(&d("")) && !other_active(&json!({})));
    }

    #[test]
    fn fresh_is_not_kept() {
        launched();
        changed(1.0);
        assert!(NEW.lock().unwrap().is_none());
        restored();
        changed(7.0);
        assert!(NEW.lock().unwrap().is_none());
    }
}
