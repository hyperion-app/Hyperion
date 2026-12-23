// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::addon_net::{self, Req};
use crate::addon_page::{self, Ui};
use hyperion_shared::addon::{args_ok, Manifest};
use rquickjs::allocator::Allocator;
use rquickjs::context::{intrinsic as i, EvalOptions};
use rquickjs::{Context, Ctx, Function, Persistent, Runtime, Value as Js};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, FILETIME, HANDLE};
use windows::Win32::System::Memory::{HeapAlloc, HeapCreate, HeapDestroy, HeapFree, HeapReAlloc, HEAP_NO_SERIALIZE, HEAP_ZERO_MEMORY};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetThreadTimes};

const PRELUDE: &str = include_str!("addon_vm.js");
const MEMORY: usize = 16 * 1024 * 1024;
const STACK_JS: usize = 256 * 1024;
pub const STACK_THREAD: usize = 2 * 1024 * 1024;
const RUN_MS: u64 = 2000;
const BUDGET_MS: f64 = 5000.0;
const BUDGET_SHARE: f64 = 0.1;
const HARD_MS: u64 = 5000;
const CALLS: f64 = 400.0;
const CALLS_PER_SEC: f64 = 5.0;
const WAITING: usize = 300;
const SUBS: usize = 100;
const TIMERS: usize = 500;
const TIMER_MIN: Duration = Duration::from_millis(10);
const MAX_ARGS: usize = 256 * 1024;
pub const MAX_QUEUED: usize = 16 * 1024 * 1024;
const STORAGE: usize = 256 * 1024;
const NETS: f64 = 60.0;
const NETS_PER_SEC: f64 = 1.0;
const NETS_WAITING: usize = 6;
const TOASTS: f64 = 3.0;
const TOASTS_PER_SEC: f64 = 0.1;
const STOP_WAIT: Duration = Duration::from_secs(5);

pub enum In {
    Stop,
    Reply { id: u64, ok: bool, json: String },
    Event { id: u64, json: String },
    Locale(String),
    Act { id: u64, json: String },
}

impl In {
    pub fn size(&self) -> usize {
        match self {
            In::Stop | In::Locale(_) => 0,
            In::Reply { json, .. } | In::Event { json, .. } | In::Act { json, .. } => json.len() + 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Error,
    Heavy,
    Memory,
    Spotify,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Started(String),
    Stopped(String),
    Failed(Why, String),
}

pub struct Cfg {
    pub manifest: Manifest,
    pub main: String,
    pub locale: String,
    pub locales: BTreeMap<String, BTreeMap<String, String>>,
    pub store: Option<PathBuf>,
    pub guard: Arc<Guard>,
    pub send: Box<dyn Fn(Value)>,
    pub ui: Box<dyn Fn(Ui)>,
    pub net: Box<dyn Fn(u64, Req) -> Result<(), String>>,
    pub log: Box<dyn Fn(&str)>,
}

fn cpu_ms(h: HANDLE) -> u64 {
    let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    if unsafe { GetThreadTimes(h, &mut a, &mut b, &mut k, &mut u) }.is_err() {
        return 0;
    }
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    (t(k) + t(u)) / 10_000
}

fn my_cpu() -> u64 {
    cpu_ms(unsafe { GetCurrentThread() })
}

#[derive(Default)]
pub struct Guard {
    thread: Mutex<isize>,
    heap: AtomicIsize,
    busy: AtomicU64,
    host: AtomicU32,
    pub queued: AtomicUsize,
    mem: AtomicUsize,
    full: AtomicBool,
}

impl Guard {
    fn thread(&self) -> MutexGuard<'_, isize> {
        self.thread.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn usage(&self) -> Option<(usize, u64)> {
        let h = *self.thread();
        (h != 0).then(|| (self.mem.load(Relaxed), cpu_ms(HANDLE(h as _))))
    }

    fn close(&self, h: &mut isize) {
        let raw = std::mem::take(h);
        if raw != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(raw as _));
            }
        }
    }

    fn enter_thread(&self) {
        let mut h = HANDLE::default();
        unsafe {
            if DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut h, 0, false, DUPLICATE_SAME_ACCESS).is_ok() {
                *self.thread() = h.0 as isize;
            }
        }
    }

    pub fn overdue(&self) -> bool {
        use windows::Win32::System::Diagnostics::Debug::{GetThreadContext, CONTEXT, CONTEXT_CONTROL_AMD64};
        use windows::Win32::System::Threading::{ResumeThread, SuspendThread, TerminateThread};
        #[repr(C, align(16))]
        struct Aligned(CONTEXT);
        let mut raw = self.thread();
        let busy = self.busy.load(SeqCst);
        if busy == 0 || *raw == 0 {
            return false;
        }
        let h = HANDLE(*raw as _);
        if cpu_ms(h) < busy - 1 + HARD_MS {
            return false;
        }
        let (from, to) = exe_range();
        for _ in 0..200 {
            unsafe {
                if SuspendThread(h) == u32::MAX {
                    return false;
                }
                let mut c = Aligned(std::mem::zeroed());
                c.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                let here = GetThreadContext(h, &mut c.0).is_ok() && (from..to).contains(&(c.0.Rip as usize));
                if here && self.host.load(SeqCst) == 0 && self.busy.load(SeqCst) == busy {
                    let done = TerminateThread(h, 1).is_ok();
                    if done {
                        self.busy.store(0, SeqCst);
                        windows::Win32::System::Threading::WaitForSingleObject(h, 5000);
                        self.free_heap();
                        self.close(&mut raw);
                    } else {
                        ResumeThread(h);
                    }
                    return done;
                }
                ResumeThread(h);
            }
            std::thread::sleep(Duration::from_millis(5));
            if self.busy.load(SeqCst) != busy {
                return false;
            }
        }
        false
    }

    fn free_heap(&self) {
        let h = self.heap.swap(0, SeqCst);
        if h != 0 {
            unsafe {
                let _ = HeapDestroy(HANDLE(h as _));
            }
        }
    }
}

fn exe_range() -> (usize, usize) {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    unsafe {
        let base = GetModuleHandleW(None).map(|m| m.0 as usize).unwrap_or(0);
        if base == 0 {
            return (0, 0);
        }
        let pe = *((base + 0x3c) as *const u32) as usize;
        (base, base + *((base + pe + 24 + 56) as *const u32) as usize)
    }
}

struct InHost(Arc<Guard>);

impl InHost {
    fn new(g: &Arc<Guard>) -> InHost {
        g.host.fetch_add(1, SeqCst);
        InHost(g.clone())
    }
}

impl Drop for InHost {
    fn drop(&mut self) {
        self.0.host.fetch_sub(1, SeqCst);
    }
}

struct Heap(HANDLE, Arc<Guard>);

const HEAD: usize = 16;

unsafe impl Allocator for Heap {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        self.get(size, false)
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        match count.checked_mul(size) {
            Some(n) => self.get(n, true),
            None => std::ptr::null_mut(),
        }
    }

    unsafe fn dealloc(&mut self, ptr: *mut u8) {
        if !ptr.is_null() {
            self.1.mem.fetch_sub(Self::usable_size(ptr) + HEAD, Relaxed);
            let _ = HeapFree(self.0, HEAP_NO_SERIALIZE, Some(ptr.sub(HEAD) as _));
        }
    }

    unsafe fn realloc(&mut self, ptr: *mut u8, new_size: usize) -> *mut u8 {
        if ptr.is_null() {
            return self.get(new_size, false);
        }
        if new_size == 0 {
            self.dealloc(ptr);
            return std::ptr::null_mut();
        }
        let was = Self::usable_size(ptr) + HEAD;
        let Some(n) = self.fit(new_size, was) else { return std::ptr::null_mut() };
        let p = HeapReAlloc(self.0, HEAP_NO_SERIALIZE, Some(ptr.sub(HEAD) as _), n) as *mut u8;
        if p.is_null() {
            return p;
        }
        self.1.mem.fetch_add(n, Relaxed);
        self.1.mem.fetch_sub(was, Relaxed);
        (p as *mut usize).write(new_size);
        p.add(HEAD)
    }

    unsafe fn usable_size(ptr: *mut u8) -> usize {
        if ptr.is_null() {
            0
        } else {
            (ptr.sub(HEAD) as *const usize).read()
        }
    }
}

impl Heap {
    fn fit(&self, size: usize, was: usize) -> Option<usize> {
        let n = size.checked_add(HEAD).filter(|n| (self.1.mem.load(Relaxed) - was).saturating_add(*n) <= MEMORY);
        if n.is_none() {
            self.1.full.store(true, Relaxed);
        }
        n
    }

    fn get(&mut self, size: usize, zero: bool) -> *mut u8 {
        let Some(n) = self.fit(size, 0) else { return std::ptr::null_mut() };
        let flags = if zero { HEAP_NO_SERIALIZE | HEAP_ZERO_MEMORY } else { HEAP_NO_SERIALIZE };
        unsafe {
            let p = HeapAlloc(self.0, flags, n) as *mut u8;
            if p.is_null() {
                return p;
            }
            self.1.mem.fetch_add(n, Relaxed);
            (p as *mut usize).write(size);
            p.add(HEAD)
        }
    }
}

struct Bucket {
    left: f64,
    cap: f64,
    per_sec: f64,
    at: Instant,
}

impl Bucket {
    fn new(cap: f64, per_sec: f64) -> Bucket {
        Bucket { left: cap, cap, per_sec, at: Instant::now() }
    }

    fn refill(&mut self) -> f64 {
        let now = Instant::now();
        self.left = (self.left + now.duration_since(self.at).as_secs_f64() * self.per_sec).min(self.cap);
        self.at = now;
        self.left
    }

    fn take(&mut self) -> bool {
        let ok = self.refill() >= 1.0;
        if ok {
            self.left -= 1.0;
        }
        ok
    }
}

struct Timer {
    at: Instant,
    every: Option<Duration>,
}

struct Env {
    manifest: Manifest,
    locale: String,
    locales: BTreeMap<String, BTreeMap<String, String>>,
    send: Box<dyn Fn(Value)>,
    ui: Box<dyn Fn(Ui)>,
    net: Box<dyn Fn(u64, Req) -> Result<(), String>>,
    log: Box<dyn Fn(&str)>,
    calls: Bucket,
    nets: Bucket,
    toasts: Bucket,
    fetching: HashSet<u64>,
    menus: HashSet<u64>,
    lines: Bucket,
    waiting: HashSet<u64>,
    subs: HashSet<u64>,
    timers: HashMap<u64, Timer>,
    store: BTreeMap<String, String>,
    store_path: Option<PathBuf>,
    dirty: Option<Instant>,
    state: Vec<State>,
    refused: HashSet<String>,
}

impl Env {
    fn say(&mut self, text: &str) {
        if self.lines.take() {
            let t: String = text.chars().take(1000).map(|c| if c.is_control() { ' ' } else { c }).collect();
            (self.log)(&t);
        }
    }

    fn refuse(&mut self, why: String) -> String {
        if self.refused.len() < 200 && self.refused.insert(why.clone()) {
            (self.log)(&format!("отказано: {why}"));
        }
        format!("!{why}")
    }

    fn call(&mut self, op: &str, id: u64, target: &str, args: &str) -> String {
        let Ok((service, method)) = serde_json::from_str::<(String, String)>(target) else { return "!имя службы и метода".into() };
        if !self.manifest.allows(&service, &method) {
            let short = |s: &str| s.chars().filter(|c| c.is_ascii_graphic()).take(160).collect::<String>();
            return self.refuse(format!("нет разрешения на {} {}", short(&service), short(&method)));
        }
        if args.len() > MAX_ARGS {
            return self.refuse("слишком большие данные вызова".into());
        }
        let Ok(args) = serde_json::from_str::<Value>(args) else { return "!данные вызова".into() };
        if !args.is_object() {
            return "!данные вызова: нужен объект".into();
        }
        if let Err(e) = args_ok(&args) {
            return self.refuse(format!("{service} {method}: {e}"));
        }
        if !self.calls.take() {
            return self.refuse("слишком частые вызовы".into());
        }
        let list = if op == "sub" { &mut self.subs } else { &mut self.waiting };
        if list.len() >= if op == "sub" { SUBS } else { WAITING } {
            return self.refuse("слишком много вызовов сразу".into());
        }
        list.insert(id);
        (self.send)(json!({ "op": op, "id": id, "service": service, "method": method, "args": args }));
        String::new()
    }

    fn fetch(&mut self, id: u64, a: &str) -> String {
        if a.len() > addon_net::MAX_ASK {
            return self.refuse("интернет: слишком большой запрос".into());
        }
        let Ok(v) = serde_json::from_str::<Value>(a) else { return "!данные запроса".into() };
        let req = match addon_net::parse(&self.manifest, &v) {
            Ok(r) => r,
            Err(e) => return self.refuse(format!("интернет: {e}")),
        };
        if self.fetching.len() >= NETS_WAITING || !self.nets.take() {
            return self.refuse("интернет: слишком частые запросы".into());
        }
        if let Err(e) = (self.net)(id, req) {
            return self.refuse(format!("интернет: {e}"));
        }
        self.fetching.insert(id);
        String::new()
    }

    fn show(&mut self, what: Result<Ui, String>) -> String {
        match what {
            Ok(u) => {
                (self.ui)(u);
                String::new()
            }
            Err(e) => format!("!{e}"),
        }
    }

    fn host(&mut self, op: &str, id: u64, a: &str, b: &str) -> String {
        match op {
            "fetch" => return self.fetch(id, a),
            "page" => return self.show(addon_page::page(a).map(Ui::Page)),
            "menu" => {
                if self.menus.len() >= addon_page::MENUS {
                    return format!("!не больше {} пунктов меню", addon_page::MENUS);
                }
                let m = addon_page::menu(id, a).map(Ui::Menu);
                if m.is_ok() {
                    self.menus.insert(id);
                }
                return self.show(m);
            }
            "unmenu" => {
                if self.menus.remove(&id) {
                    (self.ui)(Ui::Unmenu(id));
                }
            }
            "toast" => {
                let t = addon_page::toast(a).map(Ui::Toast);
                if t.is_ok() && !self.toasts.take() {
                    return self.refuse("слишком частые сообщения".into());
                }
                return self.show(t);
            }
            "call" | "sub" => return self.call(op, id, a, b),
            "cancel" => {
                if self.subs.remove(&id) {
                    (self.send)(json!({ "op": "cancel", "id": id }));
                }
            }
            "log" => self.say(a),
            "lang" => return if a.is_empty() { self.locale.clone() } else { self.manifest.default_locale.clone() },
            "dict" => return self.locales.get(a).and_then(|d| serde_json::to_string(d).ok()).unwrap_or_default(),
            "timer" => {
                if self.timers.len() >= TIMERS {
                    return "!слишком много таймеров".into();
                }
                let d = Duration::from_millis(a.parse::<f64>().unwrap_or(0.0).clamp(0.0, 86_400_000.0) as u64).max(TIMER_MIN);
                self.timers.insert(id, Timer { at: Instant::now() + d, every: (!b.is_empty()).then_some(d) });
            }
            "untimer" => {
                self.timers.remove(&id);
            }
            "get" => return self.store.get(a).cloned().unwrap_or_default(),
            "set" => {
                let used: usize = self.store.iter().filter(|(k, _)| *k != a).map(|(k, v)| k.len() + v.len()).sum();
                if used + a.len() + b.len() > STORAGE {
                    return "!хранилище дополнения заполнено".into();
                }
                self.store.insert(a.into(), b.into());
                self.dirty.get_or_insert_with(Instant::now);
            }
            "del" => {
                if self.store.remove(a).is_some() {
                    self.dirty.get_or_insert_with(Instant::now);
                }
            }
            "keys" => return serde_json::to_string(&self.store.keys().collect::<Vec<_>>()).unwrap_or_default(),
            "state" => {
                let text: String = b.chars().take(1000).collect();
                self.state.push(match a {
                    "started" => State::Started(text),
                    "stopped" => State::Stopped(text),
                    _ => State::Failed(Why::Error, text),
                });
            }
            _ => {}
        }
        String::new()
    }

    fn flush(&mut self) {
        if self.dirty.take().is_none() {
            return;
        }
        let Some(p) = &self.store_path else { return };
        if let Err(e) = hyperion_shared::save_file(p, &serde_json::to_vec(&self.store).unwrap_or_default(), false) {
            (self.log)(&format!("хранилище не записано: {e}"));
        }
    }
}

pub fn write_file(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    hyperion_shared::save_file(path, data, true)
}

fn load_store(path: &Option<PathBuf>) -> BTreeMap<String, String> {
    let Some(p) = path else { return BTreeMap::new() };
    if std::fs::metadata(p).map(|m| m.len() > (STORAGE * 4) as u64).unwrap_or(true) {
        return BTreeMap::new();
    }
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

struct Vm {
    rt: Runtime,
    ctx: Context,
    dispatch: Option<Persistent<Function<'static>>>,
    env: Rc<RefCell<Option<Env>>>,
    guard: Arc<Guard>,
    until: Rc<Cell<u64>>,
    cut: Rc<Cell<bool>>,
    budget: Bucket,
}

fn text_of(e: Js) -> String {
    match e.as_exception() {
        Some(x) => format!("{} {}", x.message().unwrap_or_default(), x.stack().unwrap_or_default()).trim().to_string(),
        None => e.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "ошибка".into()),
    }
}

impl Vm {
    fn new(cfg: Cfg) -> Result<Vm, String> {
        let heap = unsafe { HeapCreate(HEAP_NO_SERIALIZE, 0, 0) }.map_err(|e| e.to_string())?;
        cfg.guard.heap.store(heap.0 as isize, SeqCst);
        let rt = Runtime::new_with_alloc(Heap(heap, cfg.guard.clone())).map_err(|e| e.to_string())?;
        rt.set_max_stack_size(STACK_JS);
        let (until, cut) = (Rc::new(Cell::new(u64::MAX)), Rc::new(Cell::new(false)));
        {
            let (until, cut) = (until.clone(), cut.clone());
            rt.set_interrupt_handler(Some(Box::new(move || {
                let over = my_cpu() > until.get();
                if over {
                    cut.set(true);
                }
                over
            })));
        }
        let ctx = Context::builder()
            .with::<i::Date>()
            .with::<i::Eval>()
            .with::<i::RegExpCompiler>()
            .with::<i::RegExp>()
            .with::<i::Json>()
            .with::<i::Proxy>()
            .with::<i::MapSet>()
            .with::<i::TypedArrays>()
            .with::<i::Promise>()
            .build(&rt)
            .map_err(|e| e.to_string())?;
        let env = Env {
            store: load_store(&cfg.store),
            store_path: cfg.store,
            manifest: cfg.manifest,
            locale: cfg.locale,
            locales: cfg.locales,
            send: cfg.send,
            ui: cfg.ui,
            net: cfg.net,
            log: cfg.log,
            nets: Bucket::new(NETS, NETS_PER_SEC),
            toasts: Bucket::new(TOASTS, TOASTS_PER_SEC),
            fetching: HashSet::new(),
            menus: HashSet::new(),
            calls: Bucket::new(CALLS, CALLS_PER_SEC),
            lines: Bucket::new(50.0, 1.0),
            waiting: HashSet::new(),
            subs: HashSet::new(),
            timers: HashMap::new(),
            dirty: None,
            state: Vec::new(),
            refused: HashSet::new(),
        };
        Ok(Vm { rt, ctx, dispatch: None, env: Rc::new(RefCell::new(Some(env))), guard: cfg.guard, until, cut, budget: Bucket::new(BUDGET_MS, BUDGET_SHARE * 1000.0) })
    }

    fn boot(&mut self, main: String) -> Result<(), String> {
        let (env, guard) = (self.env.clone(), self.guard.clone());
        let d = self.enter(move |c| {
            let host = Function::new(c.clone(), move |op: String, id: f64, a: String, b: String| -> String {
                let _in = InHost::new(&guard);
                match env.try_borrow_mut() {
                    Ok(mut e) => e.as_mut().map(|e| e.host(&op, id as u64, &a, &b)).unwrap_or_default(),
                    Err(_) => "!занято".into(),
                }
            })?;
            let mut o = EvalOptions::default();
            o.filename = Some("hyperion.js".into());
            let make: Function = c.eval_with_options(PRELUDE, o)?;
            let d: Function = make.call((host,))?;
            Ok(Persistent::save(&c, d))
        })?;
        self.dispatch = Some(d);
        self.enter(move |c| {
            let mut o = EvalOptions::default();
            o.filename = Some("main.js".into());
            c.eval_with_options::<(), _>(main, o)
        })
    }

    fn enter<R>(&mut self, f: impl FnOnce(Ctx) -> rquickjs::Result<R>) -> Result<R, String> {
        let left = self.budget.refill();
        if left < 1.0 {
            self.cut.set(true);
            return Err("слишком нагружает процессор".into());
        }
        let t0 = my_cpu();
        self.until.set(t0 + (RUN_MS as f64).min(left) as u64 + 16);
        self.guard.busy.store(t0 + 1, SeqCst);
        let cut = self.cut.clone();
        let r = self.ctx.with(|c| {
            let r = f(c.clone()).map_err(|e| if e.is_exception() { text_of(c.catch()) } else { e.to_string() });
            while !cut.get() {
                match c.drain_jobs() {
                    Ok(()) => break,
                    Err(e) => drop(e.into_value(&c)),
                }
            }
            r
        });
        self.guard.busy.store(0, SeqCst);
        self.budget.left -= (my_cpu() - t0) as f64;
        if self.cut.get() {
            return Err("слишком долго считает".into());
        }
        if self.guard.full.load(Relaxed) {
            return Err("предел памяти".into());
        }
        r
    }

    fn why(&self) -> Why {
        if self.guard.full.load(Relaxed) {
            Why::Memory
        } else if self.cut.get() {
            Why::Heavy
        } else {
            Why::Error
        }
    }

    fn dispatch(&mut self, kind: &str, id: u64, text: &str) -> Result<(), String> {
        let Some(d) = self.dispatch.clone() else { return Ok(()) };
        self.enter(move |c| d.restore(&c)?.call((kind, id as f64, text)))
    }

    fn with_env<R>(&self, f: impl FnOnce(&mut Env) -> R) -> Option<R> {
        self.env.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f))
    }

    fn finish(self) {
        if let Some(mut e) = self.env.try_borrow_mut().ok().and_then(|mut e| e.take()) {
            e.flush();
        }
        let g = self.guard.clone();
        std::mem::forget(self.dispatch);
        std::mem::forget(self.ctx);
        std::mem::forget(self.rt);
        g.free_heap();
    }
}

pub fn run(mut cfg: Cfg, rx: Receiver<In>, on: &dyn Fn(State)) -> Option<State> {
    let main = std::mem::take(&mut cfg.main);
    let guard = cfg.guard.clone();
    guard.enter_thread();
    let r = match Vm::new(cfg) {
        Ok(mut vm) => {
            let r = match vm.boot(main) {
                Ok(()) => live(&mut vm, &rx, on),
                Err(e) => Some(State::Failed(vm.why(), e)),
            };
            vm.finish();
            r
        }
        Err(e) => {
            guard.free_heap();
            Some(State::Failed(Why::Error, e))
        }
    };
    guard.close(&mut guard.thread());
    r
}

fn live(vm: &mut Vm, rx: &Receiver<In>, on: &dyn Fn(State)) -> Option<State> {
    let mut stop_by: Option<Instant> = None;
    let mut step = vm.dispatch("start", 0, "");
    loop {
        if let Err(e) = step {
            return Some(State::Failed(vm.why(), e));
        }
        for s in vm.with_env(|e| std::mem::take(&mut e.state)).unwrap_or_default() {
            match s {
                State::Started(_) => on(s),
                s => return Some(s),
            }
        }
        let now = Instant::now();
        let (timer, flush) = vm.with_env(|e| (e.timers.iter().map(|(id, t)| (t.at, *id)).min(), e.dirty.map(|d| d + Duration::from_secs(1)))).unwrap_or((None, None));
        if stop_by.is_some_and(|t| t <= now) {
            return Some(State::Stopped("stop() не закончил за отведённое время".into()));
        }
        if flush.is_some_and(|t| t <= now) {
            vm.with_env(|e| e.flush());
            step = Ok(());
            continue;
        }
        if let Some((_, id)) = timer.filter(|(at, _)| *at <= now) {
            vm.with_env(|e| match e.timers.get_mut(&id) {
                Some(Timer { at, every: Some(d) }) => *at = now + *d,
                _ => drop(e.timers.remove(&id)),
            });
            step = vm.dispatch("timer", id, "");
            continue;
        }
        let msg = match [timer.map(|t| t.0), flush, stop_by].into_iter().flatten().min() {
            Some(t) => match rx.recv_timeout(t.saturating_duration_since(now)) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    step = Ok(());
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return None,
            },
            None => match rx.recv() {
                Ok(m) => m,
                Err(_) => return None,
            },
        };
        vm.guard.queued.fetch_sub(msg.size().min(vm.guard.queued.load(SeqCst)), SeqCst);
        step = match msg {
            In::Stop if stop_by.is_none() => {
                stop_by = Some(Instant::now() + STOP_WAIT);
                vm.dispatch("stop", 0, "")
            }
            In::Stop => Ok(()),
            In::Locale(l) => {
                vm.with_env(|e| e.locale = l.clone());
                vm.dispatch("locale", 0, &l)
            }
            In::Reply { id, ok, json } => {
                if vm.with_env(|e| e.waiting.remove(&id) || e.fetching.remove(&id) || (!ok && e.subs.remove(&id))) == Some(true) {
                    vm.dispatch(if ok { "ok" } else { "bad" }, id, &json)
                } else {
                    Ok(())
                }
            }
            In::Act { id, json } => vm.dispatch("act", id, &json),
            In::Event { id, json } => {
                if vm.with_env(|e| e.subs.contains(&id)) == Some(true) {
                    vm.dispatch("event", id, &json)
                } else {
                    Ok(())
                }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Sender};

    pub type Core = dyn Fn(&Value) -> Option<Value> + Send;

    fn manifest(m: Value) -> Manifest {
        let mut v = json!({"format":1,"id":"t","name":"т","description":"о","version":"1","author":"а"});
        for (k, x) in m.as_object().unwrap() {
            v[k] = x.clone();
        }
        serde_json::from_value(v).unwrap()
    }

    struct Ran {
        tx: Arc<Sender<In>>,
        sent: Arc<Mutex<Vec<Value>>>,
        lines: Arc<Mutex<Vec<String>>>,
        ui: Arc<Mutex<Vec<Ui>>>,
        started: Receiver<String>,
        done: Receiver<Option<State>>,
        guard: Arc<Guard>,
    }

    fn go(man: Value, js: &str, core: Box<Core>) -> Ran {
        let (tx, rx) = channel();
        let tx = Arc::new(tx);
        let (stx, started) = channel();
        let (dtx, done) = channel();
        let (sent, lines, guard) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())), Arc::new(Guard::default()));
        let shown = Arc::new(Mutex::new(Vec::new()));
        let (ui, back2) = (shown.clone(), Arc::downgrade(&tx));
        let (s2, l2, g2, back, js, man) = (sent.clone(), lines.clone(), guard.clone(), Arc::downgrade(&tx), js.to_string(), manifest(man));
        std::thread::Builder::new()
            .stack_size(STACK_THREAD)
            .spawn(move || {
                let cfg = Cfg {
                    manifest: man,
                    main: js,
                    locale: "uk".into(),
                    locales: serde_json::from_value(json!({"en":{"hi":"Hello, {name}! {x}","only":"en"},"uk":{"hi":"Привіт, {name}!"}})).unwrap(),
                    store: None,
                    guard: g2,
                    send: Box::new(move |v| {
                        if let Some(r) = core(&v) {
                            let _ = back.upgrade().unwrap().send(In::Reply { id: v["id"].as_u64().unwrap(), ok: true, json: r.to_string() });
                        }
                        s2.lock().unwrap().push(v);
                    }),
                    ui: Box::new(move |u| ui.lock().unwrap().push(u)),
                    net: Box::new(move |id, r| {
                        let _ = back2.upgrade().unwrap().send(In::Reply { id, ok: true, json: json!({"status":201,"headers":{"a":"b"},"url":r.url,"body":format!("{{\"m\":\"{}\"}}", r.method)}).to_string() });
                        Ok(())
                    }),
                    log: Box::new(move |t| l2.lock().unwrap().push(t.into())),
                };
                let r = run(cfg, rx, &|s| {
                    if let State::Started(t) = s {
                        let _ = stx.send(t);
                    }
                });
                let _ = dtx.send(r);
            })
            .unwrap();
        Ran { tx, sent, lines, ui: shown, started, done, guard }
    }

    const SEC: Duration = Duration::from_secs(1);

    fn eval(expr: &str) -> String {
        let r = go(json!({"permissions":["player-read"]}), &format!("hyperion.addon({{ async start() {{ return String(await ({expr})); }} }})"), Box::new(|_| None));
        r.started.recv_timeout(10 * SEC).unwrap_or_else(|_| format!("{:?}", r.done.recv_timeout(SEC)))
    }

    #[test]
    fn nothing_outside() {
        assert_eq!(eval("[typeof fetch, typeof XMLHttpRequest, typeof WebSocket, typeof require, typeof process, typeof window, typeof document, typeof std, typeof os, typeof Deno, typeof eval, typeof __h, typeof host].join()"), ["undefined"; 13].join(","));
        assert_eq!(eval("Object.getOwnPropertyNames(globalThis).filter(k => /^(hyperion|console|set|clear)/.test(k)).join()"), "hyperion,console,setTimeout,setInterval,clearTimeout,clearInterval");
        assert!(eval("import('fs').then(() => 'открылся', () => 'нет')") == "нет");
        for e in ["Function('return 1')()", "(()=>{}).constructor('return 1')()", "(async()=>{}).constructor('return 1')()", "(function*(){}).constructor('return 1')()", "Reflect.construct(Object.getPrototypeOf(async function*(){}).constructor, ['1'])"] {
            assert_eq!(eval(&format!("(async () => {{ try {{ return 'вышло ' + {e} }} catch (e) {{ return e.message }} }})()")), "выполнение кода из строк запрещено", "{e}");
        }
        assert_eq!(eval("(() => { try { Error.prepareStackTrace = (e, s) => s; } catch (e) {} return typeof new Error('x').stack + Array.isArray(new Error('x').stack); })()"), "stringfalse");
        assert_eq!(eval("1 + 1"), "2");
        assert_eq!(eval("Object.isFrozen(hyperion) && Object.keys(hyperion).join()"), "locale,t,onLocale,addon,call,subscribe,fetch,page,menu,toast,storage,log");
    }

    #[test]
    fn calls_checked() {
        let ps = "spotify.product_state.esperanto.proto.ProductState";
        let js = r#"
            const P = 'spotify.player.esperanto.proto.ContextPlayer', out = [];
            const t = async (...a) => { try { return JSON.stringify(await hyperion.call(...a), (k, v) => typeof v === 'bigint' ? 'big' + v : v); } catch (e) { return e.message; } };
            hyperion.addon({ async start() {
                out.push(await t(P, 'getPositionState', { a: 5n, b: new Uint8Array([1, 255]), m: new Map([['k', 'v']]) }));
                out.push(await t(P, 'play', {}));
                out.push(await t(P, 'constructor', {}));
                out.push(await t({ toString() { return P } }, { toString() { return 'then' } }, {}));
                out.push(await t('spotify.product_state.esperanto.proto.ProductState', 'getValues', {}));
                out.push(await t('spotify.authentication.login5.impl.proto.AccessTokenClient', 'getToken', {}));
                out.push(await t(P, 'getPositionState', { url: 'https://evil.com' }));
                out.push(await t(P, 'getPositionState', 'строка'));
                try { hyperion.subscribe('spotify.prefs.esperanto.proto.Prefs', 'subAll', {}, () => {}); } catch (e) { out.push(e.message); }
                return JSON.stringify(out);
            } });"#;
        let r = go(json!({"permissions":["player-read"]}), js, Box::new(|_| Some(json!({"x":{"$big":"9007199254740993"}}))));
        let out: Vec<String> = serde_json::from_str(&r.started.recv_timeout(10 * SEC).unwrap()).unwrap();
        assert_eq!(out[0], r#"{"x":"big9007199254740993"}"#);
        assert!(out[1].starts_with("нет разрешения") && out[2].starts_with("нет разрешения") && out[3].starts_with("нет разрешения"), "{out:?}");
        assert!(out[4].contains(ps) && out[5].contains("getToken") && out[8].contains("Prefs"), "{out:?}");
        assert!(out[6].contains("посторонний адрес") && out[7].contains("объект"), "{out:?}");
        let sent = r.sent.lock().unwrap().clone();
        assert_eq!(sent, [json!({"op":"call","id":1,"service":"spotify.player.esperanto.proto.ContextPlayer","method":"getPositionState","args":{"a":{"$big":"5"},"b":{"$hex":"01ff"},"m":{"k":"v"}}})]);
        let r = go(json!({"services":{ps:["getValues"]}}), &js.replace("'getPositionState'", "'getState'"), Box::new(|_| Some(json!({}))));
        r.started.recv_timeout(10 * SEC).unwrap();
        assert_eq!(r.sent.lock().unwrap().iter().map(|v| v["method"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["getValues"]);
    }

    #[test]
    fn events_timers_storage_stop() {
        let js = r#"
            const seen = []; let sub, n = 0;
            hyperion.addon({
                async start() {
                    sub = hyperion.subscribe('spotify.player.esperanto.proto.ContextPlayer', 'getState', {}, s => { seen.push(s.track); if (seen.length === 2) sub.cancel(); });
                    const t = setInterval(() => { if (++n === 3) clearInterval(t); }, 10);
                    clearTimeout(setTimeout(() => { n = 100; }, 10));
                    hyperion.storage.set('a', { x: [1, 2n] });
                    let full = '';
                    try { hyperion.storage.set('b', 'я'.repeat(200000)); } catch (e) { full = e.message; }
                    // три срабатывания, сколько бы они ни заняли, и ещё немного: четвёртого быть не должно
                    while (n < 3) await new Promise(ok => setTimeout(ok, 10));
                    await new Promise(ok => setTimeout(ok, 100));
                    return [n, typeof hyperion.storage.get('a').x[1], hyperion.storage.keys(), hyperion.storage.get('нет'), full].join('|');
                },
                async stop() { await null; return seen.join(); },
            });"#;
        let r = go(json!({"permissions":["player-read"]}), js, Box::new(|_| None));
        let t0 = Instant::now();
        while r.sent.lock().unwrap().is_empty() {
            assert!(t0.elapsed() < 10 * SEC);
            std::thread::sleep(Duration::from_millis(5));
        }
        for (id, t) in [(1, "раз"), (1, "два"), (1, "три"), (99, "чужой")] {
            r.tx.send(In::Event { id, json: json!({"track":t}).to_string() }).unwrap();
        }
        assert_eq!(r.started.recv_timeout(10 * SEC).unwrap(), "3|bigint|a||хранилище дополнения заполнено");
        r.tx.send(In::Stop).unwrap();
        assert_eq!(r.done.recv_timeout(10 * SEC).unwrap(), Some(State::Stopped("раз,два".into())));
        assert_eq!(r.sent.lock().unwrap().last().unwrap(), &json!({"op":"cancel","id":1}));
        let r = go(json!({}), "hyperion.addon({ start() {}, stop() { hyperion.log('stop'); } })", Box::new(|_| None));
        r.started.recv_timeout(10 * SEC).unwrap();
        drop(r.tx);
        assert_eq!(r.done.recv_timeout(10 * SEC).unwrap(), None);
        assert!(r.lines.lock().unwrap().is_empty());
        assert_eq!(r.guard.heap.load(SeqCst), 0);
    }

    #[test]
    fn window_parts() {
        let js = r#"
            const out = [];
            const draw = n => hyperion.page([
                { type: 'section', title: 'Раздел' },
                { type: 'switch', title: 'Да', value: n > 0, onChange: v => { out.push('да' + n + v); draw(n + 1); } },
                { type: 'button', title: 'Стереть', label: 'Стереть', onClick: () => out.push('стёрто') },
            ]);
            const bad = f => { try { f(); return 'прошло'; } catch (e) { return e.message; } };
            hyperion.addon({ async start() {
                draw(0);
                const a = hyperion.menu('track', 'Пункт', t => { out.push(t.uri); hyperion.toast(out.join()); });
                hyperion.menu(['track', 'playlist'], 'Второй', () => {}).remove();
                const r = await hyperion.fetch('https://api.site.com/x', { method: 'POST', body: 'a' });
                const no = await hyperion.fetch('https://evil.com/').then(() => 'ушло', e => e.message);
                return JSON.stringify([r.status, r.ok, r.headers.a, r.json().m, no,
                    bad(() => hyperion.page([{ type: 'switch', title: 'x', onChange: 1 }])), bad(() => hyperion.page([{ type: 'x', title: 'x' }])), bad(() => hyperion.menu('album', 'x', () => {}))]);
            } });"#;
        let r = go(json!({"hosts":["api.site.com"]}), js, Box::new(|_| None));
        let out: Value = serde_json::from_str(&r.started.recv_timeout(10 * SEC).unwrap()).unwrap();
        assert_eq!(out, json!([201, true, "b", "POST", "интернет: сервера evil.com нет в hosts", "нужна функция", "деталь 0: type: \"x\"", "пункт меню: \"track\", \"playlist\" или оба"]));
        let page = || r.ui.lock().unwrap().iter().rev().find_map(|u| if let Ui::Page(p) = u { Some(p.clone()) } else { None }).unwrap();
        let menu = r.ui.lock().unwrap().iter().find_map(|u| if let Ui::Menu(m) = u { Some(m.cb) } else { None }).unwrap();
        let p = page();
        assert!(p[1].cb > 0 && p[2].cb > 0 && p[1].cb != p[2].cb && !p[1].on);
        let act = |id: u64, v: Value| r.tx.send(In::Act { id, json: v.to_string() }).unwrap();
        act(p[1].cb, json!(true));
        act(p[1].cb, json!(false));
        act(p[2].cb, json!(null));
        act(999_999, json!(null));
        act(menu, json!({"uri":"spotify:track:1"}));
        let t0 = Instant::now();
        let said = loop {
            if let Some(Ui::Toast(t)) = r.ui.lock().unwrap().iter().find(|u| matches!(u, Ui::Toast(_))) {
                break t.clone();
            }
            assert!(t0.elapsed() < 10 * SEC);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(said, "да0true,да1false,стёрто,spotify:track:1");
        assert!(page()[1].on && page()[1].cb == p[1].cb);
        assert!(r.ui.lock().unwrap().iter().any(|u| matches!(u, Ui::Unmenu(_))));
    }

    #[test]
    fn window_limits() {
        let r = go(
            json!({"hosts":["api.site.com"]}),
            r#"const bad = f => { try { f(); return 'прошло'; } catch (e) { return e.message; } };
            hyperion.addon({ async start() {
                hyperion.page([{ type: 'text', text: 'a\u{1F600}'.slice(0, 2) + 'b' }]);
                hyperion.toast('\u{1F600}'.slice(0, 1) + 'c');
                return JSON.stringify([bad(() => hyperion.page([{ type: 'text', text: 'x'.repeat(2.2e6) }])), bad(() => hyperion.menu(Array(5000).fill('track'), 'x', () => {})), await hyperion.fetch('https://api.site.com/', { method: 'POST', body: 'x'.repeat(2.2e6) }).catch(e => e.message)]);
            } });"#,
            Box::new(|_| None),
        );
        assert_eq!(r.started.recv_timeout(10 * SEC).unwrap(), json!(["страница: слишком много данных", "пункт меню: слишком много данных", "интернет: слишком большой запрос"]).to_string());
        let ui = r.ui.lock().unwrap();
        assert!(matches!(&ui[0], Ui::Page(p) if p[0].title == "a\u{fffd}b") && matches!(&ui[1], Ui::Toast(t) if t == "\u{fffd}c"));
    }

    #[test]
    fn languages() {
        let js = "const all = () => [hyperion.locale, hyperion.t('hi', { name: 'Аня' }), hyperion.t('only'), hyperion.t('constructor'), hyperion.t('нет', {})].join('|'); hyperion.addon({ start() { hyperion.onLocale(l => hyperion.log(l + '|' + all())); hyperion.onLocale(() => hyperion.log('снято')).cancel(); return all(); } })";
        let r = go(json!({"default_locale":"en"}), js, Box::new(|_| None));
        assert_eq!(r.started.recv_timeout(10 * SEC).unwrap(), "uk|Привіт, Аня!|en|constructor|нет");
        r.tx.send(In::Locale("ru".into())).unwrap();
        r.tx.send(In::Stop).unwrap();
        r.done.recv_timeout(10 * SEC).unwrap();
        assert_eq!(*r.lines.lock().unwrap(), ["ru|ru|Hello, Аня! {x}|en|constructor|нет"]);
    }

    #[test]
    fn errors() {
        for (js, part) in [("не js {", "main.js"), ("1", "не вызвал"), ("throw new Error('упал')", "упал"), ("hyperion.addon({ start() { throw new Error('старт') }, stop() { hyperion.log('stop') } })", "старт")] {
            let r = go(json!({}), js, Box::new(|_| None));
            let Some(State::Failed(Why::Error, t)) = r.done.recv_timeout(10 * SEC).unwrap() else { panic!("{js}") };
            assert!(t.contains(part), "{t}");
        }
        let r = go(json!({}), "hyperion.addon({ async start() { setTimeout(() => { throw new Error('в таймере') }, 1); await new Promise(ok => setTimeout(ok, 50)); return 'жив'; } })", Box::new(|_| None));
        assert_eq!(r.started.recv_timeout(10 * SEC).unwrap(), "жив");
        assert!(r.lines.lock().unwrap()[0].contains("в таймере"));
    }

    #[test]
    fn limits() {
        let start = |body: &str| go(json!({}), &format!("hyperion.addon({{ start() {{ {body} }} }})"), Box::new(|_| None));
        let runs: Vec<Ran> = ["for (;;) {}", "for (;;) { try { for (;;) {} } catch (e) {} finally { continue; } }", "(async () => { for (;;) await 0; })()", "/^(a+)+$/.test('a'.repeat(60) + 'b')", "setInterval(() => { const t = Date.now(); while (Date.now() - t < 700); }, 1)"]
            .into_iter()
            .map(start)
            .collect();
        for r in &runs {
            assert!(matches!(r.done.recv_timeout(40 * SEC), Ok(Some(State::Failed(Why::Heavy, _)))));
        }
        for body in ["const a = []; try { for (;;) a.push(new Array(10000).fill(1)); } catch (e) {} return 1;", "'x'.repeat(5e8).split('')", "globalThis.a = []; setInterval(() => { for (let i = 0; i < 100; i++) a.push('x'.repeat(10000) + a.length); }, 1)"] {
            assert!(matches!(start(body).done.recv_timeout(20 * SEC), Ok(Some(State::Failed(Why::Memory, _)))), "{body}");
        }
        let r = go(json!({}), "hyperion.addon({ start() { const f = () => f() + 1; try { f(); } catch (e) { return e.name; } } })", Box::new(|_| None));
        assert_eq!(r.started.recv_timeout(10 * SEC).unwrap(), "RangeError");
        let r = go(json!({"permissions":["player-read"]}), "const P = 'spotify.player.esperanto.proto.ContextPlayer'; hyperion.addon({ async start() { let n = 0; for (let i = 0; i < 1000; i++) hyperion.call(P, 'getPositionState', {}).catch(() => { n++ }); await 0; await 0; let m = 0; try { for (;;) { setTimeout(() => {}, 9e9); m++; } } catch (e) {} return n + ' ' + m; } })", Box::new(|_| None));
        assert_eq!(r.started.recv_timeout(10 * SEC).unwrap(), "700 500");
        assert_eq!(r.sent.lock().unwrap().len(), WAITING);
    }

    #[test]
    fn no_repeats() {
        let t0 = "const T = setTimeout; globalThis.setTimeout = (f, ms) => T(f, ms === 30000 ? 60 : ms);\n";
        let js = format!("{t0}{}", std::fs::read_to_string("addons/no-repeats/main.js").unwrap());
        let man: Value = serde_json::from_str(&std::fs::read_to_string("addons/no-repeats/manifest.json").unwrap()).unwrap();
        let r = go(man, &js, Box::new(|v| (v["op"] == "call").then(|| json!({}))));
        r.started.recv_timeout(10 * SEC).unwrap();
        let sub = r.sent.lock().unwrap()[0]["id"].as_u64().unwrap();
        let until = |ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed() < 20 * SEC);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let menus = || r.ui.lock().unwrap().iter().filter(|u| matches!(u, Ui::Menu(_))).count();
        let pages = || r.ui.lock().unwrap().iter().filter(|u| matches!(u, Ui::Page(_))).count();
        let play = |uri: &str, next: &[&str], session: &str, provider: &str| {
            let item = |u: &str, p: &str| json!({"contextTrack":{"uri":format!("spotify:track:{u}"),"metadata":{"title":u}},"provider":p});
            let v = json!({"track":item(uri, provider),"nextTracks":next.iter().map(|u| item(u, "context")).collect::<Vec<_>>(),"sessionId":session,"isPaused":false});
            let before = menus();
            r.tx.send(In::Event { id: sub, json: v.to_string() }).unwrap();
            r.tx.send(In::Locale("uk".into())).unwrap();
            until(&|| menus() > before);
        };
        let skips = || r.sent.lock().unwrap().iter().filter(|v| v["method"] == "skipNext").count();
        let heard = |n: usize| until(&|| pages() - menus() >= n);
        play("a", &["b", "c"], "1", "context");
        heard(1);
        play("b", &["a", "c"], "1", "context");
        heard(2);
        play("a", &["c", "b"], "1", "context");
        assert_eq!(skips(), 1);
        play("c", &["a", "b"], "1", "context");
        assert_eq!(skips(), 1);
        heard(3);
        play("a", &["b", "c"], "1", "context");
        assert_eq!(skips(), 1);
        play("b", &["d"], "2", "context");
        play("c", &["b", "d"], "2", "context");
        play("b", &["d"], "2", "queue");
        assert_eq!(skips(), 1);
        let menu = r.ui.lock().unwrap().iter().rev().find_map(|u| if let Ui::Menu(m) = u { Some(m.cb) } else { None }).unwrap();
        r.tx.send(In::Act { id: menu, json: json!({"uri":"spotify:track:a","title":"a"}).to_string() }).unwrap();
        play("x", &["a", "d"], "2", "context");
        play("a", &["d"], "2", "context");
        assert_eq!(skips(), 1);
        let page = r.ui.lock().unwrap().iter().rev().find_map(|u| if let Ui::Page(p) = u { Some(p.clone()) } else { None }).unwrap();
        assert_eq!((page.len(), page[0].options.len()), (3, 3));
        assert!(r.lines.lock().unwrap().is_empty(), "{:?}", r.lines.lock().unwrap());
    }

    #[test]
    fn hard_limit() {
        for body in ["Array.prototype.join.call({ length: 2 ** 53 - 1 }, '')", "Array.prototype.reverse.call({ length: 2 ** 53 - 1 })", "const x = 3n ** 200000n; for (let i = 0; i < 1e9; i++) x * x"] {
            let r = go(json!({}), &format!("hyperion.addon({{ start() {{ {body}; for (;;) Array.prototype.shift.call({{ length: 2 ** 53 - 1 }}); }} }})"), Box::new(|_| None));
            let t = Instant::now();
            while !r.guard.overdue() {
                assert!(t.elapsed() < 60 * SEC, "{body}");
                std::thread::sleep(Duration::from_millis(300));
            }
            assert!(t.elapsed() > 3 * SEC);
            assert_eq!(r.guard.heap.load(SeqCst), 0);
            assert!(!r.guard.overdue());
        }
        assert_eq!(eval("1 + 1"), "2");
    }

    struct Page {
        ctx: Context,
        _rt: Runtime,
    }

    impl Page {
        fn new() -> Page {
            let rt = Runtime::new().unwrap();
            let ctx = Context::full(&rt).unwrap();
            let p = Page { ctx, _rt: rt };
            p.eval(
                r#"
                globalThis.window = globalThis;
                globalThis.pushed = []; globalThis.calls = []; globalThis.live = {}; globalThis.type = 'free';
                window.__hpush = s => pushed.push(s);
                globalThis.console = { log() {}, warn() {} };
                globalThis.setTimeout = () => 0;
                globalThis.rec = (s, m, x) => calls.push(s + ' ' + m + ' ' + JSON.stringify(x, (k, v) => typeof v === 'bigint' ? v + 'n' : v));
                globalThis.answer = { getValues: () => ({ pairs: new Map([['type', type]]), big: 9007199254740993n, raw: new Uint8Array([1, 2]) }) };
                const mod = (id, single, stream) => {
                    const short = id.split('.').pop();
                    const one = m => `${m}(x) { rec('${short}', '${m}', x); return Promise.resolve(answer.${m} ? answer.${m}() : {}); }`;
                    const sub = m => `${m}(x, cb) { rec('${short}', '${m}', x); live[x.slotId || '${m}'] = cb; return { cancel() { rec('${short}', '${m} cancel', x); } }; }`;
                    return (0, eval)(`(function (m, e, r) { class S { constructor(t) { this.transport = t; } ${single.map(one).join(' ')} ${stream.map(sub).join(' ')} static SERVICE_ID="${id}"; static METHODS = { ${[...single.map(m => m + ':{isStreaming:false}'), ...stream.map(m => m + ':{isStreaming:true}')].join()} }; } r.d(e, { S: () => S }); })`);
                };
                const more = [], extra = {};
                globalThis.__webpack_modules__ = {
                    1: function (m, e, r) { /* return new c(e.executeEsperantoCall */ r.d(e, { n1: () => () => ({}) }); },
                    5: mod('spotify.product_state.esperanto.proto.ProductState', ['getValues', ...more], ['subValues']),
                    ...extra,
                };"#,
            );
            assert_eq!(p.eval(include_str!("bridge.js")), "ok");
            p.eval("calls.length = pushed.length = 0");
            p
        }

        fn eval(&self, js: &str) -> String {
            self.ctx.with(|c| {
                let r: Js = c.eval(js).unwrap_or_else(|_| panic!("{}", text_of(c.catch())));
                while c.drain_jobs().is_err() {}
                r.as_string().map(|s| s.to_string().unwrap()).unwrap_or_default()
            })
        }

        fn op(&self, v: &Value) -> String {
            self.ctx.with(|c| c.globals().set("arg", v.to_string()).unwrap());
            self.eval("__h.addonOp(arg)")
        }

        fn take(&self) -> Vec<Value> {
            let v: Vec<String> = serde_json::from_str(&self.eval("JSON.stringify(pushed.splice(0))")).unwrap();
            v.iter().map(|s| serde_json::from_str::<Value>(s).unwrap()).filter(|v| v["k"] == "addon").collect()
        }
    }

    fn on_page(man: Manifest, js: &str, kind: &str, secs: f64) -> (Vec<String>, String, Option<State>) {
        let page = Page::new();
        page.eval(&format!("type = '{kind}'"));
        let ((tx, rx), (ops, got), (stx, started), (dtx, done)) = (channel(), channel::<Value>(), channel(), channel());
        let js = js.to_string();
        std::thread::Builder::new()
            .stack_size(STACK_THREAD)
            .spawn(move || {
                let cfg = Cfg { manifest: man, main: js, locale: String::new(), locales: BTreeMap::new(), store: None, guard: Default::default(), send: Box::new(move |mut v| { v["run"] = 1.into(); let _ = ops.send(v); }), ui: Box::new(|_| {}), net: Box::new(|_, _| Err(String::new())), log: Box::new(|t| panic!("{t}")) };
                let _ = dtx.send(run(cfg, rx, &|s| drop(stx.send(s))));
            })
            .unwrap();
        let (t, mut stopped) = (Instant::now(), false);
        let end = loop {
            if let Ok(r) = done.try_recv() {
                break r;
            }
            assert!(t.elapsed().as_secs_f64() < secs + 10.0);
            if let Ok(op) = got.recv_timeout(Duration::from_millis(20)) {
                assert_eq!(page.op(&op), "ok");
            }
            for m in page.take() {
                let (id, v) = (m["id"].as_u64().unwrap(), m["v"].as_str().unwrap().to_string());
                let _ = tx.send(if m["ev"] == true { In::Event { id, json: v } } else { In::Reply { id, ok: m["ok"] == true, json: v } });
            }
            if t.elapsed().as_secs_f64() > secs && !stopped {
                stopped = true;
                tx.send(In::Stop).unwrap();
            }
        };
        page.op(&json!({"op":"drop","run":1}));
        let calls = serde_json::from_str(&page.eval("JSON.stringify(calls)")).unwrap();
        let Ok(State::Started(s)) = started.try_recv() else { panic!("{end:?}") };
        (calls, s, end)
    }

    #[test]
    fn bridge() {
        let p = Page::new();
        let ps = "spotify.product_state.esperanto.proto.ProductState";
        let bad = |s: &str, m: &str, op: &str| {
            assert_eq!(p.op(&json!({"op":op,"run":1,"id":7,"service":s,"method":m,"args":{}})), "ok");
            let r = p.take();
            assert_eq!((r.len(), &r[0]["ok"]), (1, &json!(false)), "{s} {m}");
            r[0]["miss"] == true
        };
        for m in ["constructor", "then", "transport", "__proto__", "hasOwnProperty", "toString", "нет"] {
            assert!(bad(ps, m, "call"), "{m}");
        }
        for s in ["constructor", "__proto__", "toString", "a\" + alert(1) + \"", "spotify.Нет"] {
            bad(s, "keys", "call");
        }
        assert!(bad("spotify.x.esperanto.proto.Gone", "get", "call") && bad("spotify.x.esperanto.proto.Gone", "get", "sub"));
        assert!(!bad(ps, "subValues", "call") && !bad(ps, "getValues", "sub"));
        p.eval("answer.getValues = () => Promise.reject(Object.assign(new Error('нет метода'), { miss: true }))");
        p.op(&json!({"op":"call","run":1,"id":7,"service":ps,"method":"getValues","args":{}}));
        let r = p.take();
        assert_eq!((&r[0]["ok"], &r[0]["miss"]), (&json!(false), &Value::Null));
        p.eval("answer.getValues = () => ({ pairs: new Map([['type', type]]), big: 9007199254740993n, raw: new Uint8Array([1, 2]) }); calls.length = 0");
        assert_eq!(p.eval("JSON.stringify(calls)"), "[]");
        p.op(&json!({"op":"call","run":1,"id":8,"service":ps,"method":"getValues","args":{"n":{"$big":"-5"},"b":{"$hex":"01ff"},"t":"'); evil(\u{2028}"}}));
        let r = p.take();
        assert_eq!(serde_json::from_str::<Value>(r[0]["v"].as_str().unwrap()).unwrap(), json!({"pairs":{"type":"free"},"big":{"$big":"9007199254740993"},"raw":{"$hex":"0102"}}));
        assert_eq!(p.eval("calls[0]"), "ProductState getValues {\"b\":{\"0\":1,\"1\":255},\"n\":\"-5n\",\"t\":\"'); evil(\u{2028}\"}");
        p.op(&json!({"op":"sub","run":2,"id":9,"service":ps,"method":"subValues","args":{}}));
        p.op(&json!({"op":"sub","run":3,"id":9,"service":ps,"method":"subValues","args":{}}));
        p.op(&json!({"op":"drop","run":2}));
        p.op(&json!({"op":"drop","run":2}));
        assert_eq!(p.eval("calls.filter(c => c.includes('cancel')).length + ''"), "1");
        p.eval("delete window.__hpush");
        assert_eq!(p.op(&json!({"op":"drop","run":3})), "нет привязки");
    }

}
