// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::cdp::Cdp;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum Ev {
    Player { ctx: String },
    Volume(f32),
    Library,
    Liked { uri: String, on: bool },
}

pub fn spawn(out: Box<dyn Fn(Ev) + Send>) {
    std::thread::spawn(move || {
        let mut fails = 0u32;
        loop {
            let e = run(&out, &mut fails);
            fails += 1;
            if fails == 1 || fails % 60 == 0 {
                crate::log(&format!("изменения ядра: {e}"));
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn run(out: &dyn Fn(Ev), fails: &mut u32) -> String {
    let r = session(out, fails);
    crate::stall::core(Default::default());
    match r {
        Ok(()) => "подключение закрыто".into(),
        Err(e) => e,
    }
}

fn session(out: &dyn Fn(Ev), fails: &mut u32) -> Result<(), String> {
    let mut c = Cdp::attach(crate::engine::PORT)?;
    c.call("Runtime.enable", json!({}), Duration::from_secs(5))?;
    c.call("Runtime.addBinding", json!({ "name": "__hpush" }), Duration::from_secs(5))?;
    let mut started = false;
    let mut next_try = Instant::now();
    let mut no_binding = 0u32;
    loop {
        if !started && Instant::now() >= next_try {
            let r = c.eval("window.__h && __h.watch ? __h.watch() : 'нет помощника'", Duration::from_secs(5))?;
            started = r == "ok";
            if started {
                *fails = 0;
                no_binding = 0;
                crate::log("изменения ядра: подписки заведены");
            } else if r == "нет привязки" {
                no_binding += 1;
                if no_binding >= 3 {
                    return Err("в странице нет привязки __hpush".into());
                }
            }
            next_try = Instant::now() + Duration::from_secs(3);
        }
        let Some(ev) = c.next_event(Duration::from_millis(500))? else { continue };
        if ev["method"] == "Runtime.executionContextCreated" && ev["params"]["context"]["auxData"]["isDefault"] == true {
            if started {
                crate::log("изменения ядра: страница загружена заново");
            }
            started = false;
            crate::stall::core(Default::default());
            next_try = Instant::now() + Duration::from_secs(1);
            continue;
        }
        if ev["method"] != "Runtime.bindingCalled" || ev["params"]["name"] != "__hpush" {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(ev["params"]["payload"].as_str().unwrap_or("")) else { continue };
        if v["k"] == "addon" {
            crate::addon_host::on_page(&v);
        } else if let Some(e) = parse(&v) {
            out(e);
        }
    }
}

fn parse(v: &Value) -> Option<Ev> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Some(match v["k"].as_str()? {
        "player" => {
            let at = v["at"].as_f64();
            crate::stall::core(crate::stall::Core { loading: at.is_some(), pos: at.unwrap_or(0.0).max(0.0) / 1000.0 });
            Ev::Player { ctx: s("ctx") }
        }
        "volume" => {
            let x = v["v"].as_f64()?;
            if !(0.0..=1.0).contains(&x) {
                return None;
            }
            crate::stall::volume(x as f32);
            Ev::Volume(x as f32)
        }
        "library" => Ev::Library,
        "liked" => Ev::Liked { uri: s("uri"), on: v["on"].as_bool()? },
        "error" => {
            crate::log(&format!("изменения ядра: подписка {} не завелась: {}", s("where"), s("e")));
            return None;
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert!(matches!(parse(&json!({"k":"player","ctx":"spotify:playlist:1","track":"spotify:track:2","paused":false})), Some(Ev::Player { ctx }) if ctx == "spotify:playlist:1"));
        assert!(matches!(parse(&json!({"k":"volume","v":0.28})), Some(Ev::Volume(v)) if (v - 0.28).abs() < 1e-6));
        assert!(parse(&json!({"k":"volume","v":-1})).is_none());
        assert!(matches!(parse(&json!({"k":"library"})), Some(Ev::Library)));
        assert!(matches!(parse(&json!({"k":"liked","uri":"spotify:track:2","on":true})), Some(Ev::Liked { on: true, .. })));
    }
}
