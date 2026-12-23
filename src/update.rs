// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::tr;
use hyperion_shared as hs;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const AGENT: &str = concat!("Hyperion/", env!("CARGO_PKG_VERSION"));
const FIRST_CHECK: Duration = Duration::from_secs(15);
const EVERY: Duration = Duration::from_secs(10 * 60);
const ON_SHOW: Duration = Duration::from_secs(2 * 60);
const TICK: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(10 * 60);

static READY: AtomicBool = AtomicBool::new(false);
static AUTO: AtomicBool = AtomicBool::new(true);
static LAST_PLAY: AtomicU64 = AtomicU64::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static TX: std::sync::OnceLock<mpsc::Sender<Cmd>> = std::sync::OnceLock::new();

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct State {
    #[serde(default = "yes")]
    auto: bool,
    #[serde(default)]
    last_check: u64,
    #[serde(default)]
    staged: Option<Staged>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Staged {
    version: String,
    notes: String,
    file: String,
    sha256: String,
    size: u64,
}

impl Staged {
    fn path(&self) -> PathBuf {
        hs::update_dir().join(&self.version).join(&self.file)
    }

    fn intact(&self) -> bool {
        hs::sha256_file(&self.path()).map(|(h, n)| h == self.sha256 && n == self.size).unwrap_or(false)
    }
}

fn state_path() -> PathBuf {
    hs::update_dir().join("state.json")
}

fn load() -> State {
    std::fs::read(state_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(State { auto: true, ..Default::default() })
}

fn save(s: &State) {
    let _ = std::fs::create_dir_all(hs::update_dir());
    let _ = std::fs::write(state_path(), serde_json::to_vec_pretty(s).unwrap_or_default());
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn enabled() -> bool {
    hs::updates_configured() && std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(hs::MARKER).exists())).unwrap_or(false)
}

#[derive(Clone, Default)]
pub struct View {
    pub on: bool,
    pub hint: String,
    pub button: String,
    pub notes: String,
    pub auto: bool,
    pub toast: String,
    pub progress: f32,
    pub busy: bool,
    pub failed: bool,
    pub tip: String,
    pub install: bool,
    pub newer: String,
    pub ready: bool,
}

impl View {
    pub fn arrow(&self) -> bool {
        self.ready
    }
}

pub enum Cmd {
    CheckNow,
    SetAuto(bool),
    Install,
    Shown,
    Updated,
}

pub type PushFn = Box<dyn Fn(View) + Send>;

pub fn window_shown() {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Cmd::Shown);
    }
}

fn wait_left(first_done: bool, up: Duration, now: u64, last: u64) -> Duration {
    if !first_done {
        return FIRST_CHECK.saturating_sub(up);
    }
    if last > now {
        return Duration::ZERO;
    }
    EVERY.saturating_sub(Duration::from_secs(now - last))
}

fn shown_due(first_done: bool, now: u64, last: u64) -> bool {
    first_done && (last > now || now - last >= ON_SHOW.as_secs())
}

pub fn spawn(push: PushFn) -> mpsc::Sender<Cmd> {
    START.get_or_init(Instant::now);
    let (tx, rx) = mpsc::channel();
    let _ = TX.set(tx.clone());
    std::thread::Builder::new()
        .name("обновления".into())
        .spawn(move || run(rx, push))
        .expect("поток обновлений");
    tx
}

fn run(rx: mpsc::Receiver<Cmd>, push: PushFn) {
    if !enabled() {
        push(View { on: false, hint: tr!("Копия запущена не из установленной программы: обновления не проверяются."), ..Default::default() });
        while rx.recv().is_ok() {}
        return;
    }
    let mut st = load();
    st.auto = false;
    AUTO.store(false, Ordering::Relaxed);
    let mut view = View { on: true, auto: st.auto, progress: -1.0, ..Default::default() };
    let mut avail: Option<hs::Manifest> = None;
    let last_path = hs::update_dir().join("last.json");
    if let Some(l) = std::fs::read(&last_path).ok().and_then(|b| serde_json::from_slice::<hs::LastApply>(&b).ok()) {
        let _ = std::fs::remove_file(&last_path);
        if !l.ok {
            crate::log(&format!("обновление: {} {} ({}), стоит {CURRENT}", l.to, if l.started { "не запустилась" } else { "не установлена" }, l.error));
            view.hint = failed_text(&l);
            view.toast = view.hint.clone();
        }
    }
    if st.staged.as_ref().is_some_and(|s| !hs::newer(&s.version, CURRENT) || !s.intact()) {
        st.staged = None;
        save(&st);
    }
    if let Some(s) = &st.staged {
        ready(&mut view, s);
    } else if view.button.is_empty() {
        view.button = tr!("Проверить");
        view.ready = false;
    }
    push(view.clone());
    view.toast.clear();
    cleanup(&st);

    let started = Instant::now();
    let mut first_done = false;
    let mut installing: Option<Instant> = None;
    loop {
        let left = wait_left(first_done, started.elapsed(), now(), st.last_check);
        if left.is_zero() {
            check(&mut st, &mut view, &push, &mut avail, false);
            first_done = true;
            continue;
        }
        let cmd = match rx.recv_timeout(left.min(TICK)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        match cmd {
            Cmd::SetAuto(on) => {
                st.auto = on;
                AUTO.store(on, Ordering::Relaxed);
                save(&st);
                view.auto = on;
                if let Some(s) = st.staged.clone() {
                    ready(&mut view, &s);
                }
                push(view.clone());
            }
            Cmd::CheckNow => {
                check(&mut st, &mut view, &push, &mut avail, true);
                first_done = true;
            }
            Cmd::Updated => {
                view.toast = tr!("Hyperion обновлён до {}", CURRENT);
                push(view.clone());
                view.toast.clear();
            }
            Cmd::Shown => {
                if shown_due(first_done, now(), st.last_check) {
                    check(&mut st, &mut view, &push, &mut avail, false);
                }
            }
            Cmd::Install => {
                if installing.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
                    continue;
                }
                if !st.staged.as_ref().is_some_and(|s| s.intact()) {
                    if avail.is_none() {
                        check(&mut st, &mut view, &push, &mut avail, false);
                        first_done = true;
                    }
                    if let Some(m) = avail.clone() {
                        if download(&mut st, &mut view, &push, &m) {
                            avail = None;
                        }
                    }
                }
                if st.staged.as_ref().is_some_and(|s| s.intact()) {
                    installing = Some(Instant::now());
                    view.install = true;
                    view.hint = tr!("Ставлю обновление…");
                    push(view.clone());
                    view.install = false;
                }
            }
        }
    }
}

fn failed_text(l: &hs::LastApply) -> String {
    if l.started {
        tr!("Версия {} не запустилась, оставлена {}.", l.to, CURRENT)
    } else {
        tr!("Не удалось установить версию {}, оставлена {}.", l.to, CURRENT)
    }
}

fn ready(view: &mut View, s: &Staged) {
    READY.store(true, Ordering::Relaxed);
    view.tip = tr!("Обновить до версии {}", s.version);
    view.progress = -1.0;
    view.failed = false;
    view.hint = tr!("Готова версия {}. Поставить можно стрелкой рядом с кнопками «назад» и «вперёд».", s.version);
    view.button = tr!("Обновить");
    view.ready = true;
    view.newer = s.version.clone();
    view.notes = if s.notes.is_empty() { String::new() } else { tr!("Что нового в {}:\n{}", s.version, s.notes) };
}

fn human(e: &str) -> String {
    if e.contains("404") {
        tr!("выпусков пока нет")
    } else if e.contains("подпись") || e.contains("ключ") {
        tr!("файл обновления не прошёл проверку подписи")
    } else if e.contains("связ") || e.contains("соединен") || e.contains("ответа") {
        tr!("нет связи с GitHub")
    } else if e.contains("ответ") || e.contains("не с того места") || e.contains("байт") {
        tr!("GitHub не отдал файл")
    } else {
        e.to_string()
    }
}

fn check(st: &mut State, view: &mut View, push: &PushFn, avail: &mut Option<hs::Manifest>, manual: bool) {
    check_with(st, view, push, avail, manual, &fetch_manifest);
}

fn check_with(st: &mut State, view: &mut View, push: &PushFn, avail: &mut Option<hs::Manifest>, manual: bool, fetch: &dyn Fn() -> Result<hs::Manifest, String>) {
    if manual {
        view.hint = tr!("Проверяю обновления…");
        view.button.clear();
        push(view.clone());
    }
    let r = fetch();
    st.last_check = now();
    save(st);
    let m = match r {
        Ok(m) => m,
        Err(e) => {
            crate::log(&format!("обновление: проверка не удалась: {e}"));
            if let Some(s) = st.staged.clone() {
                ready(view, &s);
            } else if let Some(m) = avail.as_ref() {
                view.hint = tr!("Вышла версия {}. «Обновить» скачает её и сразу поставит.", m.version);
                view.button = tr!("Обновить");
                view.ready = true;
            } else {
                view.hint = tr!("Не удалось проверить: {}.", human(&e));
                view.button = tr!("Проверить");
                view.ready = false;
            }
            push(view.clone());
            return;
        }
    };
    if !hs::newer(&m.version, CURRENT) {
        crate::log(&format!("обновление: последняя версия {}, стоит {CURRENT}", m.version));
        st.staged = None;
        save(st);
        READY.store(false, Ordering::Relaxed);
        cleanup(st);
        *avail = None;
        *view = View { on: true, auto: st.auto, hint: tr!("Это последняя версия."), button: tr!("Проверить"), ..Default::default() };
        push(view.clone());
        return;
    }
    if hs::bad_versions().contains(&m.version) {
        view.hint = tr!("Версия {} не запустилась, оставлена {}.", m.version, CURRENT);
        view.button = tr!("Проверить");
        view.ready = false;
        view.newer.clear();
        view.notes.clear();
        *avail = None;
        push(view.clone());
        return;
    }
    let staged = Staged { version: m.version.clone(), notes: m.notes.clone(), file: m.setup.clone(), sha256: m.sha256.clone(), size: m.size };
    if st.staged.as_ref() == Some(&staged) && staged.intact() {
        ready(view, &staged);
        push(view.clone());
        return;
    }
    if avail.as_ref().is_some_and(|a| a.version == m.version) && view.arrow() {
        *avail = Some(m);
        return;
    }
    crate::log(&format!("обновление: вышла {}, стоит {CURRENT}", m.version));
    view.hint = tr!("Вышла версия {}. «Обновить» скачает её и сразу поставит.", m.version);
    view.button = tr!("Обновить");
    view.ready = true;
    view.tip = tr!("Обновить до версии {}", m.version);
    view.newer = m.version.clone();
    view.progress = -1.0;
    view.failed = false;
    view.notes = if m.notes.is_empty() { String::new() } else { tr!("Что нового в {}:\n{}", m.version, m.notes) };
    *avail = Some(m);
    push(view.clone());
}

fn download(st: &mut State, view: &mut View, push: &PushFn, m: &hs::Manifest) -> bool {
    let staged = Staged { version: m.version.clone(), notes: m.notes.clone(), file: m.setup.clone(), sha256: m.sha256.clone(), size: m.size };
    let dir = hs::update_dir().join(&m.version);
    let _ = std::fs::create_dir_all(&dir);
    let size = m.size.max(1);
    let url = hs::setup_url(&m.version, &m.setup);
    let t0 = Instant::now();
    let mut rate = Rate::default();
    let mut first: Option<u64> = None;
    let mut last_pct = u64::MAX;
    let mut last_push = Instant::now();
    let mut done = 0u64;
    view.busy = true;
    view.failed = false;
    view.progress = view.progress.max(0.0);
    push(view.clone());
    let r = hs::net::download(&url, AGENT, &staged.path(), m.size, &hs::net::Opts::default(), &mut |step| match step {
        hs::net::Step::Start(from) => {
            if first.is_none() {
                first = Some(from);
                if from == 0 {
                    crate::log(&format!("обновление: скачиваю {} ({} КБ)", m.version, m.size / 1024));
                } else {
                    crate::log(&format!("обновление: продолжаю скачивать {} с {} из {} КБ", m.version, from / 1024, m.size / 1024));
                }
            } else {
                crate::log(&format!("обновление: докачиваю {} с {} КБ", m.version, from / 1024));
            }
            rate.clear();
            rate.add(Instant::now(), from);
        }
        hs::net::Step::Got(got) => {
            done = got;
            let now = Instant::now();
            rate.add(now, got);
            let pct = got * 100 / size;
            if pct != last_pct || now.duration_since(last_push) >= Duration::from_secs(1) || got == m.size {
                last_pct = pct;
                last_push = now;
                view.hint = tr!("Скачиваю версию {}: {}%", m.version, pct);
                view.progress = got as f32 / size as f32;
                view.tip = got_tip(got, m.size, rate.left(m.size.saturating_sub(got)));
                push(view.clone());
            }
        }
        hs::net::Step::Retry { got, error, wait } => {
            crate::log(&format!("обновление: связь прервалась на {} из {} КБ ({error}), продолжу через {} с", got / 1024, m.size / 1024, wait.as_secs()));
            view.tip = tr!("{}. Связь прервалась, пробую снова", got_tip(got, m.size, None));
            push(view.clone());
        }
    });
    view.busy = false;
    let r = r.and_then(|_| {
        if staged.intact() {
            Ok(())
        } else {
            let _ = std::fs::remove_file(staged.path());
            Err(tr!("скачанный файл не совпал с манифестом"))
        }
    });
    match r {
        Ok(()) => {
            let secs = t0.elapsed().as_secs_f64().max(0.001);
            let bytes = m.size.saturating_sub(first.unwrap_or(0));
            crate::log(&format!("обновление: {} скачано и проверено за {secs:.0} с, в среднем {:.0} КБ/с", m.version, bytes as f64 / 1024.0 / secs));
            st.staged = Some(staged.clone());
            save(st);
            cleanup(st);
            ready(view, &staged);
            push(view.clone());
            true
        }
        Err(e) => {
            crate::log(&format!("обновление: скачать {} не удалось на {} из {} КБ за {:.0} с: {e}", m.version, done / 1024, m.size / 1024, t0.elapsed().as_secs_f64()));
            let part = staged.path().with_extension("part");
            let have = std::fs::metadata(&part).map(|x| x.len()).unwrap_or(0);
            view.failed = true;
            view.progress = have as f32 / size as f32;
            view.hint = tr!("Не удалось скачать версию {}: {}. «Обновить» продолжит скачивание.", m.version, human(&e));
            view.tip = if have > 0 {
                tr!("Скачивание прервалось на {}%. Нажмите, чтобы продолжить", have * 100 / size)
            } else {
                tr!("Не удалось скачать обновление. Нажмите, чтобы попробовать снова")
            };
            view.button = tr!("Обновить");
            view.ready = true;
            push(view.clone());
            false
        }
    }
}

fn got_tip(got: u64, size: u64, left: Option<Duration>) -> String {
    let mb = |b: u64| format!("{:.1}", b as f64 / 1024.0 / 1024.0).replace('.', ",");
    let mut s = tr!("Скачано {} из {} МБ ({}%)", mb(got), mb(size), got * 100 / size.max(1));
    if let Some(l) = left {
        let m = l.as_secs().div_ceil(60);
        if m <= 1 {
            s.push_str(&tr!(", осталось меньше минуты"));
        } else {
            s.push_str(&tr!(", осталось около {} мин", m));
        }
    }
    s
}

#[derive(Default)]
struct Rate {
    samples: std::collections::VecDeque<(Instant, u64)>,
}

impl Rate {
    const SPAN: Duration = Duration::from_secs(10);
    const MIN: Duration = Duration::from_secs(3);

    fn clear(&mut self) {
        self.samples.clear();
    }

    fn add(&mut self, t: Instant, got: u64) {
        if self.samples.back().is_some_and(|&(_, g)| got < g) {
            self.samples.clear();
        }
        self.samples.push_back((t, got));
        while self.samples.len() > 2 && self.samples.get(1).is_some_and(|&(t1, _)| t.duration_since(t1) >= Self::SPAN) {
            self.samples.pop_front();
        }
    }

    fn speed(&self) -> Option<f64> {
        let (&(t0, g0), &(t1, g1)) = (self.samples.front()?, self.samples.back()?);
        let dt = t1.duration_since(t0);
        (dt >= Self::MIN && g1 > g0).then(|| (g1 - g0) as f64 / dt.as_secs_f64())
    }

    fn left(&self, rest: u64) -> Option<Duration> {
        self.speed().map(|v| Duration::from_secs_f64(rest as f64 / v))
    }
}

fn fetch_manifest() -> Result<hs::Manifest, String> {
    let bytes = hs::net::get_small(&hs::manifest_url(), AGENT, 64 * 1024)?;
    let ver = serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(|v| v["version"].as_str().map(String::from)).unwrap_or_default();
    if !hs::valid_version(&ver) {
        return Err(tr!("манифест: номер версии «{}»", ver));
    }
    let sig = hs::net::get_small(&hs::sig_url(&ver), AGENT, 4096)?;
    let m = hs::verify_manifest(&bytes, &String::from_utf8_lossy(&sig))?;
    if m.version != ver {
        return Err(tr!("манифест: версия не совпала"));
    }
    Ok(m)
}

fn cleanup(st: &State) {
    let keep = st.staged.as_ref().map(|s| s.version.clone()).unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir(hs::update_dir()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if e.path().is_dir() && hs::valid_version(&n) && n != keep {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

pub struct How {
    pub hidden: bool,
    pub adopt: bool,
    pub place: Option<crate::engine::Place>,
}

pub fn start_apply(how: &How) -> Result<String, String> {
    let st = load();
    let s = st.staged.ok_or_else(|| tr!("обновление не скачано"))?;
    if !hs::newer(&s.version, CURRENT) {
        return Err(tr!("эта версия уже стоит"));
    }
    if !s.intact() {
        return Err(tr!("скачанный файл повреждён, скачаю заново"));
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut args: Vec<String> = vec!["--apply".into(), "--pid".into(), std::process::id().to_string(), "--exe".into(), me.display().to_string()];
    if how.hidden {
        args.push("--hidden".into());
    }
    if how.adopt {
        args.push("--adopt".into());
    }
    if let Some(p) = how.place {
        args.push("--place".into());
        args.push(format!("{},{},{},{},{}", p.x, p.y, p.w, p.h, p.max as u8));
    }
    {
        use std::os::windows::process::CommandExt;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let path = s.path();
        let spawn = |flags: u32| std::process::Command::new(&path).args(&args).current_dir(hs::update_dir()).creation_flags(flags).spawn();
        spawn(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(0)).map_err(|e| tr!("запуск установщика: {}", e))?;
    }
    if !how.hidden {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
        }
    }
    crate::log(&format!("обновление: ставлю {} (окно {}, Spotify {})", s.version, if how.hidden { "спрятано" } else { "на экране" }, if how.adopt { "остаётся" } else { "перезапустится" }));
    Ok(s.version)
}

pub fn at_start() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--updated") || !enabled() {
        return false;
    }
    let st = load();
    if !st.auto || !st.staged.as_ref().is_some_and(|s| hs::newer(&s.version, CURRENT) && !hs::bad_versions().contains(&s.version)) {
        return false;
    }
    let how = How { hidden: args.iter().any(|a| a == "--hidden"), adopt: false, place: None };
    match start_apply(&how) {
        Ok(_) => true,
        Err(e) => {
            crate::log(&format!("обновление при запуске: {e}"));
            false
        }
    }
}

pub fn mark_started() {
    slint::Timer::single_shot(Duration::from_secs(8), || {
        if mark_ok() {
            if let Some(tx) = TX.get() {
                let _ = tx.send(Cmd::Updated);
            }
        }
    });
}

pub fn mark_exit() {
    mark_ok();
}

fn mark_ok() -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !std::env::args().any(|a| a == "--updated") || DONE.swap(true, Ordering::Relaxed) {
        return false;
    }
    let _ = hs::save_file(&hs::update_dir().join(format!("ok-{CURRENT}")), CURRENT.as_bytes(), false);
    crate::log(&format!("обновление: версия {CURRENT} запустилась"));
    true
}

pub fn note_playing(playing: bool) {
    if playing {
        let t = START.get_or_init(Instant::now).elapsed().as_secs();
        LAST_PLAY.store(t, Ordering::Relaxed);
    }
}

pub fn idle_due(window_shown: bool) -> bool {
    if !READY.load(Ordering::Relaxed) || !AUTO.load(Ordering::Relaxed) || window_shown {
        return false;
    }
    let t = START.get_or_init(Instant::now).elapsed().as_secs();
    t.saturating_sub(LAST_PLAY.load(Ordering::Relaxed)) >= IDLE.as_secs()
}

pub fn applying() {
    READY.store(false, Ordering::Relaxed);
}

pub fn place_arg() -> Option<crate::engine::Place> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--place")?;
    let v: Vec<i32> = args.get(i + 1)?.split(',').map(|x| x.parse().unwrap_or(0)).collect();
    (v.len() == 5 && v[2] > 100 && v[3] > 100).then(|| crate::engine::Place { x: v[0], y: v[1], w: v[2], h: v[3], max: v[4] != 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_timing() {
        let s = Duration::from_secs;
        let t = 1_800_000_000u64;
        assert_eq!(wait_left(false, s(0), t, t), s(15));
        assert_eq!(wait_left(false, s(10), t, t - 5), s(5));
        assert_eq!(wait_left(false, s(20), t, t), Duration::ZERO);
        assert_eq!(wait_left(true, s(100), t, t), s(600));
        assert_eq!(wait_left(true, s(100), t + 240, t), s(360));
        assert_eq!(wait_left(true, s(100), t + 600, t), Duration::ZERO);
        assert_eq!(wait_left(true, s(120), t + 3 * 3600, t), Duration::ZERO);
        assert_eq!(wait_left(true, s(100), t, t + 86_400), Duration::ZERO);
        assert_eq!(wait_left(true, s(100), t, t + 1), Duration::ZERO);
        assert!(wait_left(true, s(100), t, t).min(TICK) <= s(60));
    }

    #[test]
    fn background_check_shows_arrow() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("upd239").join("la");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("LOCALAPPDATA", &root);
        let pushed = std::sync::Arc::new(std::sync::Mutex::new(Vec::<View>::new()));
        let p2 = pushed.clone();
        let push: PushFn = Box::new(move |v| p2.lock().unwrap().push(v));
        let last = || pushed.lock().unwrap().last().cloned().unwrap();
        let count = || pushed.lock().unwrap().len();
        let man = |v: &str| hs::Manifest { version: v.into(), notes: String::new(), setup: "Hyperion-Setup.exe".into(), sha256: "00".into(), size: 16 << 20 };
        let mut st = State::default();
        let mut view = View { on: true, button: tr!("Проверить"), progress: -1.0, ..Default::default() };
        let mut avail = None;
        assert!(!view.arrow());

        check_with(&mut st, &mut view, &push, &mut avail, false, &|| Ok(man("99.0.0")));
        assert_eq!(count(), 1);
        let v = last();
        assert!(v.arrow());
        assert_eq!(v.tip, "Обновить до версии 99.0.0");
        assert_eq!(v.newer, "99.0.0");
        assert!(v.progress < 0.0 && !v.busy && !v.failed);
        assert!(st.last_check > 0);

        check_with(&mut st, &mut view, &push, &mut avail, false, &|| Err("нет связи с github.com: 12002".into()));
        assert!(pushed.lock().unwrap().iter().all(|v| v.arrow()));
        assert_eq!(last().newer, "99.0.0");

        view.failed = true;
        view.progress = 0.26;
        view.tip = "Скачивание прервалось на 26%. Нажмите, чтобы продолжить".into();
        let n = count();
        check_with(&mut st, &mut view, &push, &mut avail, false, &|| Ok(man("99.0.0")));
        assert_eq!(count(), n);
        assert!(view.arrow() && view.failed && view.progress > 0.25);

        check_with(&mut st, &mut view, &push, &mut avail, false, &|| Ok(man("99.0.1")));
        let v = last();
        assert!(v.arrow() && !v.failed && v.progress < 0.0);
        assert_eq!(v.tip, "Обновить до версии 99.0.1");

        check_with(&mut st, &mut view, &push, &mut avail, false, &|| Ok(man(CURRENT)));
        assert!(!last().arrow());
        assert!(avail.is_none());

        let n = count();
        check_with(&mut st, &mut view, &push, &mut avail, true, &|| Ok(man("99.0.0")));
        assert_eq!(count(), n + 2);
        assert_eq!(pushed.lock().unwrap()[n].hint, "Проверяю обновления…");
        assert!(last().arrow());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn check_on_show() {
        let t = 1_800_000_000u64;
        assert!(!shown_due(false, t + 3600, t));
        assert!(!shown_due(true, t + 60, t));
        assert!(!shown_due(true, t + 119, t));
        assert!(shown_due(true, t + 120, t));
        assert!(shown_due(true, t + 5 * 3600, t));
        assert!(shown_due(true, t, t + 600));
    }

    #[test]
    fn tip_text() {
        let mb = 1024 * 1024;
        assert_eq!(got_tip(4_300_000, 16_460_000, None), "Скачано 4,1 из 15,7 МБ (26%)");
        assert_eq!(got_tip(0, 15 * mb, Some(Duration::from_secs(200))), "Скачано 0,0 из 15,0 МБ (0%), осталось около 4 мин");
        assert_eq!(got_tip(15 * mb - 1, 15 * mb, Some(Duration::from_secs(1))), "Скачано 15,0 из 15,0 МБ (99%), осталось меньше минуты");
    }

    #[test]
    fn rate_smooth() {
        let t = Instant::now();
        let mut r = Rate::default();
        r.add(t, 0);
        r.add(t + Duration::from_secs(2), 100_000);
        assert!(r.speed().is_none());
        for i in 3..=20u64 {
            r.add(t + Duration::from_secs(i), i * 50_000);
        }
        let v = r.speed().unwrap();
        assert!((v - 50_000.0).abs() < 1.0, "{v}");
        r.add(t + Duration::from_millis(20_100), 20 * 50_000 + 64 * 1024);
        let v2 = r.speed().unwrap();
        assert!(v2 < 60_000.0, "{v2}");
        r.add(t + Duration::from_secs(21), 1000);
        assert!(r.speed().is_none());
    }

    #[test]
    fn part_kept_between_clicks() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("upd218").join("part");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Hyperion-Setup.exe");
        std::fs::write(path.with_extension("part"), b"0123456789").unwrap();
        let mut starts = 0;
        let r = hs::net::download("https://invalid.invalid/x", AGENT, &path, 10, &hs::net::Opts::default(), &mut |s| {
            if let hs::net::Step::Start(_) = s {
                starts += 1;
            }
        });
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(starts, 0);
        assert_eq!(std::fs::read(&path).unwrap(), b"0123456789");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn resume_real() {
        let m = fetch_manifest().expect("манифест");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("upd218").join("dl");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(&m.setup);
        let opts = hs::net::Opts { cut_at: Some(m.size / 2), ..Default::default() };
        let (mut starts, mut last, mut back, mut retries) = (Vec::new(), 0u64, false, 0);
        let t0 = Instant::now();
        let r = hs::net::download(&hs::setup_url(&m.version, &m.setup), AGENT, &path, m.size, &opts, &mut |s| match s {
            hs::net::Step::Start(from) => starts.push(from),
            hs::net::Step::Got(g) => {
                back |= g < last;
                last = g;
            }
            hs::net::Step::Retry { got, error, wait } => {
                retries += 1;
                println!("обрыв на {got}: {error}, пауза {wait:?}");
            }
        });
        let secs = t0.elapsed().as_secs_f64();
        println!("версия {}, {} байт, начала соединений {starts:?}, попыток после обрыва {retries}, {secs:.1} с", m.version, m.size);
        r.expect("скачивание");
        let (h, n) = hs::sha256_file(&path).unwrap();
        println!("sha256 {h}, манифест {}", m.sha256);
        assert_eq!((h.as_str(), n), (m.sha256.as_str(), m.size));
        assert!(starts.len() >= 2 && starts[0] == 0 && starts[1] >= m.size / 2, "{starts:?}");
        assert!(!back);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
