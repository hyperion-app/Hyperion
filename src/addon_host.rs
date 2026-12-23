// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::addon_page::{Item, Kind, Menu, Ui};
use crate::addon_vm::{self, Cfg, Guard, In, State, Why};
use crate::cdp::Cdp;
use hyperion_shared::addon::{Manifest, Package};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

struct Live {
    id: String,
    tx: Sender<In>,
    guard: Arc<Guard>,
    ended: Option<Receiver<()>>,
    stopping: bool,
    man: Arc<Manifest>,
    page: Arc<Vec<Item>>,
    menus: Vec<Menu>,
}

#[derive(Default)]
struct Host {
    live: HashMap<u64, Live>,
    failed: HashMap<String, Why>,
    link: Option<Sender<Value>>,
    runs: u64,
    ready: bool,
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);

fn host() -> MutexGuard<'static, Option<Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    f(host().get_or_insert_with(Host::default))
}

const PREV_WAIT: Duration = Duration::from_secs(7);

pub fn page_ready() {
    let packs: Vec<Package> = crate::sys::addons_on().iter().filter_map(|id| crate::addons::runnable(id)).collect();
    with(|h| {
        h.ready = true;
        let mut old: Vec<(u64, Live)> = h.live.drain().collect();
        old.sort_by_key(|(run, _)| *run);
        let mut prev: HashMap<String, Receiver<()>> = HashMap::new();
        for (run, l) in old {
            if let Some(k) = &h.link {
                let _ = k.send(json!({ "op": "drop", "run": run }));
            }
            if let Some(e) = l.ended {
                prev.insert(l.id, e);
            }
        }
        for p in packs {
            let was = prev.remove(&p.manifest.id);
            h.start(p, was);
        }
        h.link_off();
    });
    crate::addons_ui::poke();
}

pub fn set(id: &str, on: bool) {
    let pack = if on { crate::addons::runnable(id) } else { None };
    with(|h| {
        h.failed.remove(id);
        h.stop(id);
        if let (Some(p), true) = (pack, h.ready) {
            let prev = h.ended(id);
            h.start(p, prev);
        }
    });
}

pub fn forget(id: &str) {
    let ended = with(|h| {
        h.failed.remove(id);
        h.stop(id);
        h.ended(id)
    });
    let path = crate::addons::store_path(id);
    std::thread::spawn(move || {
        if let Some(e) = ended {
            let _ = e.recv_timeout(PREV_WAIT);
        }
        let _ = std::fs::remove_file(path);
    });
}

pub fn failed(id: &str) -> Option<Why> {
    host().as_ref()?.failed.get(id).copied()
}

pub fn locale_changed() {
    let l = crate::addons::lang();
    if let Some(h) = host().as_ref() {
        for x in h.live.values() {
            let _ = x.tx.send(In::Locale(l.into()));
        }
    }
    crate::addons_ui::poke();
}

pub fn usage(id: &str) -> Option<(u64, usize, u64)> {
    let g = host();
    let (run, l) = g.as_ref()?.live.iter().find(|(_, l)| l.id == id && !l.stopping)?;
    l.guard.usage().map(|(mem, cpu)| (*run, mem, cpu))
}

pub fn page(id: &str) -> Arc<Vec<Item>> {
    host().as_ref().and_then(|h| h.live.values().find(|l| l.id == id && !l.stopping)).map(|l| l.page.clone()).unwrap_or_default()
}

pub fn menus() -> Vec<(String, String, Menu)> {
    let g = host();
    let Some(h) = g.as_ref() else { return Vec::new() };
    let mut runs: Vec<(&u64, &Live)> = h.live.iter().filter(|(_, l)| !l.stopping).collect();
    runs.sort_by_key(|(r, _)| **r);
    runs.iter().flat_map(|(_, l)| l.menus.iter().map(|m| (l.id.clone(), l.name(), m.clone()))).collect()
}

pub fn change(id: &str, cb: u64, on: bool, index: i32, value: &str) -> Option<Value> {
    let mut g = host();
    let l = g.as_mut()?.live.values_mut().find(|l| l.id == id && !l.stopping)?;
    let n = l.page.iter().position(|i| i.cb == cb && cb != 0)?;
    let v = crate::addon_page::changed(&l.page[n], on, index, value)?;
    let i = &mut Arc::make_mut(&mut l.page)[n];
    match (i.kind, &v) {
        (Kind::Switch, _) => i.on = on,
        (Kind::Select, _) => i.index = index,
        (Kind::Input, Value::String(s)) => i.value = s.clone(),
        _ => {}
    }
    Some(v)
}

pub fn act(id: &str, cb: u64, v: &Value) {
    let run = host().as_ref().and_then(|h| h.live.iter().find(|(_, l)| l.id == id && !l.stopping).map(|(r, _)| *r));
    if let Some(run) = run {
        deliver(run, In::Act { id: cb, json: v.to_string() });
    }
}

fn on_ui(run: u64, u: Ui) {
    let said = with(|h| {
        let l = h.live.get_mut(&run)?;
        match u {
            Ui::Page(p) => l.page = Arc::new(p),
            Ui::Menu(m) => l.menus.push(m),
            Ui::Unmenu(cb) => l.menus.retain(|m| m.cb != cb),
            Ui::Toast(t) => return Some(format!("{}: {t}", l.name())),
        }
        None
    });
    match said {
        Some(t) => crate::addons_ui::say(t),
        None => crate::addons_ui::poke(),
    }
}

pub fn running(id: &str) -> bool {
    host().as_ref().is_some_and(|h| h.live.values().any(|l| l.id == id && !l.stopping))
}

impl Live {
    fn name(&self) -> String {
        self.man.text(crate::addons::lang()).0.to_string()
    }
}

impl Host {
    fn stop(&mut self, id: &str) {
        let Some(l) = self.live.values_mut().find(|l| l.id == id && !l.stopping) else { return };
        l.stopping = true;
        crate::addons_ui::poke();
        let _ = l.tx.send(In::Stop);
    }

    fn ended(&mut self, id: &str) -> Option<Receiver<()>> {
        self.live.iter_mut().filter(|(_, l)| l.id == id && l.ended.is_some()).max_by_key(|(run, _)| **run)?.1.ended.take()
    }

    fn start(&mut self, p: Package, prev: Option<Receiver<()>>) {
        self.runs += 1;
        let run = self.runs;
        let id = p.manifest.id.clone();
        self.failed.remove(&id);
        if self.link.is_none() {
            let (tx, rx) = channel();
            self.link = Some(tx);
            std::thread::Builder::new().name("дополнения".into()).spawn(move || link(rx)).ok();
        }
        let (tx, rx) = channel();
        let (alive, ended) = channel::<()>();
        let guard = Arc::new(Guard::default());
        let cfg_guard = guard.clone();
        let name = id.clone();
        let shown = Arc::new(p.manifest.clone());
        let t = std::thread::Builder::new().name(format!("дополнение {id}")).stack_size(addon_vm::STACK_THREAD).spawn(move || {
            if let Some(e) = prev {
                let _ = e.recv_timeout(PREV_WAIT);
            }
            let id = name.clone();
            let verified = crate::addons::verified(&p);
            let man = Arc::new(p.manifest.clone());
            let cfg = Cfg {
                store: Some(crate::addons::store_path(&id)),
                manifest: p.manifest,
                main: p.main,
                locale: crate::addons::lang().into(),
                locales: p.locales,
                guard: cfg_guard,
                send: Box::new(move |mut op| {
                    op["run"] = run.into();
                    with(|h| {
                        if let (true, Some(l)) = (h.live.contains_key(&run), &h.link) {
                            let _ = l.send(op);
                        }
                    });
                }),
                ui: Box::new(move |u| on_ui(run, u)),
                net: Box::new(move |id, r| {
                    if !verified && !crate::sys::addons_dev() {
                        return Err("есть только у дополнений из каталога".into());
                    }
                    let man = man.clone();
                    std::thread::spawn(move || {
                        let (ok, json) = match crate::addon_net::run(&man, r) {
                            Ok(v) => (true, v.to_string()),
                            Err(e) => (false, e),
                        };
                        deliver(run, In::Reply { id, ok, json });
                    });
                    Ok(())
                }),
                log: Box::new(move |t| crate::log(&format!("дополнение {id}: {t}"))),
            };
            let r = addon_vm::run(cfg, rx, &|s| {
                if let State::Started(t) = s {
                    crate::log(&format!("дополнение {name}: включено {t}"));
                }
            });
            ended_run(run, r);
            drop(alive);
        });
        match t {
            Ok(_) => {
                self.live.insert(run, Live { id, tx, guard, ended: Some(ended), stopping: false, man: shown, page: Arc::default(), menus: Vec::new() });
            }
            Err(e) => crate::log(&format!("дополнение {id}: поток не запущен: {e}")),
        }
    }

    fn end(&mut self, run: u64) -> Option<Live> {
        let l = self.live.remove(&run)?;
        crate::addons_ui::poke();
        if let Some(k) = &self.link {
            let _ = k.send(json!({ "op": "drop", "run": run }));
        }
        self.link_off();
        Some(l)
    }

    fn link_off(&mut self) {
        if self.live.is_empty() {
            self.link = None;
        }
    }
}

fn ended_run(run: u64, r: Option<State>) {
    with(|h| {
        let Some(l) = h.end(run) else { return };
        match r {
            Some(State::Failed(why, t)) => {
                crate::log(&format!("дополнение {}: остановлено ({why:?}): {t}", l.id));
                if !l.stopping && !(why == Why::Error && h.failed.get(&l.id) == Some(&Why::Spotify)) {
                    h.failed.insert(l.id, why);
                }
            }
            Some(State::Stopped(t)) => crate::log(&format!("дополнение {}: выключено {t}", l.id)),
            _ => {}
        }
    });
}

pub fn on_page(m: &Value) {
    let (Some(run), Some(id), Some(v)) = (m["run"].as_u64(), m["id"].as_u64(), m["v"].as_str()) else { return };
    if m["miss"] == true {
        with(|h| {
            let Some(id) = h.live.get(&run).filter(|l| !l.stopping).map(|l| l.id.clone()) else { return };
            if h.failed.insert(id.clone(), Why::Spotify) != Some(Why::Spotify) {
                crate::log(&format!("дополнение {id}: не работает с этой версией Spotify: {v}"));
            }
        });
    }
    let msg = if m["ev"] == true { In::Event { id, json: v.into() } } else { In::Reply { id, ok: m["ok"] == true, json: v.into() } };
    deliver(run, msg);
}

fn deliver(run: u64, msg: In) {
    let mut g = host();
    let Some(l) = g.as_mut().and_then(|h| h.live.get(&run)) else { return };
    let msg = match msg {
        In::Reply { id, .. } if l.guard.queued.load(SeqCst) + msg.size() > addon_vm::MAX_QUEUED => In::Reply { id, ok: false, json: "ответов больше, чем дополнение успевает разобрать".into() },
        m => m,
    };
    let n = msg.size();
    let reply = matches!(msg, In::Reply { .. });
    if reply || l.guard.queued.load(SeqCst) + n <= addon_vm::MAX_QUEUED {
        l.guard.queued.fetch_add(n, SeqCst);
        let _ = l.tx.send(msg);
    }
}

fn link(rx: Receiver<Value>) {
    let mut page: Option<(Cdp, String)> = None;
    let mut looked = std::time::Instant::now();
    crate::addons_catalog::daily();
    let mut asked = std::time::Instant::now();
    loop {
        if asked.elapsed() >= Duration::from_secs(3600) {
            asked = std::time::Instant::now();
            crate::addons_catalog::daily();
        }
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(op) => {
                if let Err(e) = post(&mut page, &op) {
                    if let (Some(run), Some(id), true) = (op["run"].as_u64(), op["id"].as_u64(), op["op"] == "call" || op["op"] == "sub") {
                        deliver(run, In::Reply { id, ok: false, json: format!("нет связи со Spotify: {e}") });
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if looked.elapsed() >= Duration::from_secs(1) {
            looked = std::time::Instant::now();
            watch_runs();
        }
    }
}

fn watch_runs() {
    let all: Vec<(u64, Arc<Guard>)> = with(|h| h.live.iter().map(|(r, l)| (*r, l.guard.clone())).collect());
    for (run, g) in all {
        if g.overdue() {
            ended_run(run, Some(State::Failed(Why::Heavy, "код не возвращается, поток оборван".into())));
        }
    }
}

fn post(page: &mut Option<(Cdp, String)>, op: &Value) -> Result<(), String> {
    let t = Duration::from_secs(5);
    let text = op.to_string();
    let mut last = String::new();
    for n in 0..10 {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        if page.is_none() {
            let mut c = match Cdp::attach(crate::engine::PORT) {
                Ok(c) => c,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let r = c.call("Runtime.evaluate", json!({ "expression": "window.__h" }), t)?;
            match r["result"]["objectId"].as_str() {
                Some(o) => *page = Some((c, o.to_string())),
                None => {
                    last = "нет помощника".into();
                    continue;
                }
            }
        }
        let Some((c, obj)) = page else { continue };
        let r = c.call("Runtime.callFunctionOn", json!({ "objectId": obj, "functionDeclaration": "function (s) { return this.addonOp(s); }", "arguments": [{ "value": text }], "returnByValue": true }), t);
        match r {
            Ok(r) if r["result"]["value"] == "ok" => return Ok(()),
            Ok(r) if r["result"]["value"] == "нет привязки" => last = "нет привязки".into(),
            Ok(r) => return Err(format!("ответ страницы: {}", r["result"]["description"].as_str().or(r["result"]["value"].as_str()).unwrap_or("нет"))),
            Err(e) => {
                *page = None;
                let gone = e.contains("find object") || e.contains("find context") || e.contains("send:");
                last = e;
                if !gone {
                    return Err(last);
                }
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_toggle_waits() {
        let mut h = Host::default();
        let mut keep = Vec::new();
        let mut add = |h: &mut Host, run: u64| {
            let ((tx, rx), (alive, ended)) = (channel(), channel::<()>());
            keep.push(rx);
            h.live.insert(run, Live { id: "t".into(), tx, guard: Arc::new(Guard::default()), ended: Some(ended), stopping: false, man: Arc::default(), page: Arc::default(), menus: Vec::new() });
            alive
        };
        let first = add(&mut h, 1);
        h.stop("t");
        let wait = h.ended("t").expect("есть чего ждать");
        assert!(h.ended("t").is_none());
        assert_eq!(wait.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        let second = add(&mut h, 2);
        h.stop("t");
        let wait2 = h.ended("t").unwrap();
        drop(first);
        assert_eq!(wait.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
        assert_eq!(wait2.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        drop(second);
        assert_eq!(wait2.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
        assert!(h.ended("нет").is_none());
    }

    #[test]
    fn spotify_changed() {
        let add = |run: u64, stopping: bool| {
            let (tx, rx) = channel();
            with(|h| h.live.insert(run, Live { id: format!("t{run}"), tx, guard: Arc::new(Guard::default()), ended: None, stopping, man: Arc::default(), page: Arc::default(), menus: Vec::new() }));
            rx
        };
        let fail = |run: u64, why| ended_run(run, Some(State::Failed(why, String::new())));
        let say = |run: u64, miss: bool| {
            let mut m = json!({"k":"addon","run":run,"id":1,"ok":false,"v":"отказ"});
            if miss {
                m["miss"] = true.into();
            }
            on_page(&m);
        };
        let rx = add(9001, false);
        say(9001, false);
        assert_eq!(failed("t9001"), None);
        say(9001, true);
        assert_eq!(failed("t9001"), Some(Why::Spotify));
        assert_eq!(rx.try_iter().filter(|m| matches!(m, In::Reply { ok: false, .. })).count(), 2);
        fail(9001, Why::Error);
        assert_eq!(failed("t9001"), Some(Why::Spotify));
        let _b = add(9002, false);
        say(9002, true);
        fail(9002, Why::Heavy);
        assert_eq!(failed("t9002"), Some(Why::Heavy));
        let _c = add(9003, true);
        say(9003, true);
        say(9004, true);
        assert_eq!(failed("t9003"), None);
        with(|h| h.live.remove(&9003));
    }
}
