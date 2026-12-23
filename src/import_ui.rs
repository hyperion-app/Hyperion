// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use super::{set_page, with, Page, St};
use crate::i18n::trn;
use crate::import::{self, Found, Out, QrOut, Req, Src};
use crate::tr;
use crate::{Imp, ImpRow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub struct ImpSt {
    tx: Sender<Req>,
    rows: Rc<VecModel<ImpRow>>,
    src: Vec<Src>,
    found: Vec<Option<Found>>,
    name: String,
    qr: bool,
    playlist: String,
    add: Vec<String>,
    added: usize,
    failed: usize,
    auto: bool,
    saved: Option<Instant>,
}

const SAVE_EVERY: Duration = Duration::from_secs(25);

const QR_SIDE: f32 = 192.0;

impl ImpSt {
    pub fn new(tx: Sender<Req>) -> ImpSt {
        ImpSt {
            tx,
            rows: Rc::new(VecModel::default()),
            src: Vec::new(),
            found: Vec::new(),
            name: String::new(),
            qr: false,
            playlist: String::new(),
            add: Vec::new(),
            added: 0,
            failed: 0,
            auto: false,
            saved: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Saved {
    pub service: String,
    pub name: String,
    pub phase: String,
    pub rows: Vec<SavedRow>,
    #[serde(default)]
    pub playlist: String,
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub added: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub auto: bool,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedRow {
    pub src: Src,
    pub state: i32,
    pub checked: bool,
    #[serde(default)]
    pub found: Option<Found>,
}

impl Saved {
    pub fn search_todo(&self) -> Vec<usize> {
        self.rows.iter().enumerate().filter(|(_, r)| r.state == 0 && r.checked).map(|(i, _)| i).collect()
    }

    pub fn search_counts(&self) -> (usize, usize) {
        let done = self.rows.iter().filter(|r| r.state != 0).count();
        let total = self.rows.iter().filter(|r| r.state != 0 || r.checked).count();
        (done, total)
    }

    pub fn add_uris(&self) -> Vec<String> {
        let all: Vec<String> = self.rows.iter().filter(|r| r.checked && (r.state == 1 || r.state == 2)).filter_map(|r| r.found.as_ref().map(|f| f.uri.clone())).collect();
        import::unique(&all)
    }

    fn phase_shown(&self) -> &'static str {
        if self.phase == "add" {
            "paused-add"
        } else if self.search_todo().is_empty() {
            "matched"
        } else {
            "paused"
        }
    }

    pub fn paused_text(&self) -> String {
        if self.phase == "add" {
            tr!("Перенос не закончен: в плейлист «{}» добавлено {} из {}.", self.name, self.added, self.add.len())
        } else {
            let (done, total) = self.search_counts();
            let found = self.rows.iter().filter(|r| r.found.is_some()).count();
            tr!("Перенос не закончен: проверено {} из {}, нашлось {}.", done, total, found)
        }
    }
}

fn state_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("import-state.json"))
}

pub fn load_from(p: &Path) -> Option<Saved> {
    let b = std::fs::read(p).ok()?;
    match serde_json::from_slice::<Saved>(&b) {
        Ok(s) if !s.rows.is_empty() && matches!(s.phase.as_str(), "match" | "matched" | "add") => Some(s),
        _ => {
            crate::log("перенос: сохранённое состояние не читается, удалено");
            let _ = std::fs::remove_file(p);
            None
        }
    }
}

pub fn write_to(p: &Path, data: Option<&str>, sync: bool) {
    match data {
        Some(d) => {
            if let Err(e) = hyperion_shared::save_file(p, d.as_bytes(), sync) {
                crate::log(&format!("перенос: не записан: {e}"));
            }
        }
        None => {
            let _ = std::fs::remove_file(p);
        }
    }
}

static PENDING: Mutex<Option<Option<String>>> = Mutex::new(None);
static WRITING: Mutex<Option<Instant>> = Mutex::new(None);
static WAKE: OnceLock<Mutex<Sender<()>>> = OnceLock::new();

fn write_pending(now: bool) {
    let mut synced = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let next = PENDING.lock().ok().and_then(|mut p| p.take());
    if let (Some(d), Some(p)) = (next, state_path()) {
        let sync = d.is_some() && (now || synced.is_none_or(|t| t.elapsed() >= SAVE_EVERY));
        write_to(&p, d.as_deref(), sync);
        if sync {
            *synced = Some(Instant::now());
        }
    }
}

fn queue(data: Option<String>) {
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(data);
    }
    let wake = WAKE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                write_pending(false);
            }
        });
        Mutex::new(tx)
    });
    if let Ok(w) = wake.lock() {
        let _ = w.send(());
    }
}

fn snapshot(st: &St, im: &Imp) -> Option<Saved> {
    if im.get_step() != "list" {
        return None;
    }
    let phase = match im.get_phase().as_str() {
        "match" | "paused" => "match".to_string(),
        "matched" => "matched".to_string(),
        "add" | "paused-add" => "add".to_string(),
        _ => return None,
    };
    let rows = st
        .imp
        .rows
        .iter()
        .enumerate()
        .map(|(i, r)| SavedRow { src: st.imp.src.get(i).cloned().unwrap_or_default(), state: r.state, checked: r.checked, found: st.imp.found.get(i).cloned().flatten() })
        .collect();
    Some(Saved {
        service: im.get_service().to_string(),
        name: st.imp.name.clone(),
        phase,
        rows,
        playlist: st.imp.playlist.clone(),
        add: st.imp.add.clone(),
        added: st.imp.added,
        failed: st.imp.failed,
        auto: st.imp.auto,
    })
}

fn save(st: &mut St, im: &Imp) {
    st.imp.saved = Some(Instant::now());
    match snapshot(st, im) {
        Some(s) => queue(serde_json::to_string(&s).ok()),
        None => queue(None),
    }
}

fn after_search(st: &mut St, im: &Imp) {
    im.set_busy(false);
    im.set_phase("matched".into());
    if let Some(s) = snapshot(st, im) {
        im.set_phase(s.phase_shown().into());
    }
    im.set_checked(checked(st));
}

fn forget() {
    queue(None);
}

pub fn flush(for_update: bool) {
    let snap = super::try_with(|st| {
        let u = st.ui.upgrade()?;
        let im = u.global::<Imp>();
        let mut s = snapshot(st, &im)?;
        let running = matches!(im.get_phase().as_str(), "match" | "add");
        s.auto = (for_update && running) || (s.auto && !running);
        Some(s)
    })
    .flatten();
    if let Some(s) = snap {
        if let Ok(mut p) = PENDING.lock() {
            *p = Some(serde_json::to_string(&s).ok());
        }
    }
    write_pending(true);
}

pub fn running(im: &Imp) -> bool {
    im.get_step() == "list" && matches!(im.get_phase().as_str(), "match" | "add")
}

pub fn wire(ui: &crate::AppWindow) {
    let im = ui.global::<Imp>();
    with(|st| im.set_rows(ModelRc::from(st.imp.rows.clone())));
    im.set_progress(-1.0);
    if let Some(s) = state_path().and_then(|p| load_from(&p)) {
        with(|st| restore(st, &im, s));
    }
    im.on_open(|| with(|st| set_page(st, Page::Import)));
    let w = ui.as_weak();
    im.on_pick(move |svc: SharedString| {
        let Some(u) = w.upgrade() else { return };
        let im = u.global::<Imp>();
        im.set_service(svc.clone());
        im.set_error("".into());
        if svc == "vk" {
            start_qr(&im);
        } else {
            im.set_step("link".into());
        }
    });
    let w = ui.as_weak();
    im.on_qr_new(move || {
        let Some(u) = w.upgrade() else { return };
        start_qr(&u.global::<Imp>());
    });
    let w = ui.as_weak();
    im.on_use_pass(move || {
        let Some(u) = w.upgrade() else { return };
        let im = u.global::<Imp>();
        stop_qr();
        with(|st| st.imp.qr = false);
        im.set_error("".into());
        im.set_step("vk".into());
    });
    let w = ui.as_weak();
    im.on_submit(move || {
        let Some(u) = w.upgrade() else { return };
        let im = u.global::<Imp>();
        let step = im.get_step().to_string();
        let req = match step.as_str() {
            "link" if !im.get_link().trim().is_empty() => Req::Link(im.get_link().trim().to_string()),
            "vk" if !im.get_login().trim().is_empty() && !im.get_pass().is_empty() => Req::VkLogin { login: im.get_login().to_string(), pass: im.get_pass().to_string() },
            "vk-code" if !im.get_code().trim().is_empty() => Req::VkCode(im.get_code().to_string()),
            "vk-captcha" if !im.get_code().trim().is_empty() => Req::VkCaptcha(im.get_code().to_string()),
            "vk-page" => Req::VkAgain,
            "vk-qr" if im.get_qr_state() == "code" => {
                let code: String = im.get_code().chars().filter(char::is_ascii_digit).collect();
                if code.is_empty() {
                    return;
                }
                if let Ok(mut c) = import::QR_CODE.lock() {
                    *c = Some(code);
                }
                im.set_code("".into());
                im.set_error("".into());
                im.set_qr_state("check".into());
                return;
            }
            _ => return,
        };
        if step == "vk" {
            im.set_pass("".into());
        }
        im.set_code("".into());
        im.set_error("".into());
        im.set_step("load".into());
        with(|st| drop(st.imp.tx.send(req)));
    });
    let w = ui.as_weak();
    im.on_open_page(move || {
        let Some(u) = w.upgrade() else { return };
        let url = u.global::<Imp>().get_page_url().to_string();
        if crate::import::is_vk_page(&url) {
            open_in_browser(&url);
        }
    });
    im.on_toggle(|i: i32| with(|st| toggle(st, i as usize)));
    im.on_add(|| with(add));
    im.on_resume(|| with(resume));
    im.on_stop(|| import::STOP.store(true, Ordering::Relaxed));
    let w = ui.as_weak();
    im.on_restart(move || {
        let Some(u) = w.upgrade() else { return };
        let im = u.global::<Imp>();
        if im.get_busy() {
            return;
        }
        with(|st| {
            st.imp.rows.set_vec(Vec::new());
            st.imp.src.clear();
            st.imp.found.clear();
            st.imp.playlist.clear();
            st.imp.add.clear();
            st.imp.added = 0;
            st.imp.failed = 0;
            st.imp.auto = false;
            let _ = st.imp.tx.send(Req::VkForget);
            st.imp.qr = false;
        });
        if let Ok(mut s) = import::SKIP.lock() {
            s.clear();
        }
        forget();
        stop_qr();
        im.set_qr_state("".into());
        im.set_qr(Default::default());
        im.set_page_url("".into());
        im.set_step("pick".into());
        im.set_phase("".into());
        im.set_error("".into());
        im.set_link("".into());
        im.set_code("".into());
        im.set_status("".into());
        im.set_done_uri("".into());
        im.set_checked(0);
        im.set_progress(-1.0);
        im.set_menu("".into());
    });
}

pub fn core_ready(st: &mut St) {
    if st.imp.auto {
        crate::log("перенос: продолжаю после обновления");
        resume(st);
    }
}

fn restore(st: &mut St, im: &Imp, s: Saved) {
    let rows: Vec<ImpRow> = s.rows.iter().map(row_of).collect();
    if let Ok(mut k) = import::SKIP.lock() {
        *k = s.rows.iter().map(|r| r.state == 0 && !r.checked).collect();
    }
    st.imp.src = s.rows.iter().map(|r| r.src.clone()).collect();
    st.imp.found = s.rows.iter().map(|r| r.found.clone()).collect();
    st.imp.rows.set_vec(rows);
    st.imp.name = s.name.clone();
    st.imp.playlist = s.playlist.clone();
    st.imp.add = s.add.clone();
    st.imp.added = s.added;
    st.imp.failed = s.failed;
    let phase = s.phase_shown();
    st.imp.auto = s.auto && phase != "matched";
    im.set_service(s.service.as_str().into());
    im.set_step("list".into());
    im.set_busy(false);
    im.set_checked(checked(st));
    im.set_phase(phase.into());
    im.set_done_uri(s.playlist.as_str().into());
    crate::log(&format!("перенос: восстановлен ({}, {} треков{})", s.phase, s.rows.len(), if st.imp.auto { ", продолжится сам" } else { "" }));
    refresh(st, im);
}

fn row_of(r: &SavedRow) -> ImpRow {
    let mut row = ImpRow { src_title: r.src.title.as_str().into(), src_artists: r.src.artists.join(", ").into(), state: r.state, checked: r.checked, ..Default::default() };
    if let Some(f) = &r.found {
        row.title = f.title.as_str().into();
        row.artists = f.artists.as_str().into();
        row.uri = f.uri.as_str().into();
        row.why = f.why.as_str().into();
    }
    row
}

fn resume(st: &mut St) {
    let Some(u) = st.ui.upgrade() else { return };
    let im = u.global::<Imp>();
    let phase = im.get_phase();
    if phase != "paused" && phase != "paused-add" {
        return;
    }
    let Some(s) = snapshot(st, &im) else { return };
    st.imp.auto = false;
    if phase == "paused-add" {
        im.set_phase("add".into());
        im.set_busy(true);
        let _ = st.imp.tx.send(Req::Add {
            uris: s.add.clone(),
            name: s.name.clone(),
            playlist: s.playlist.clone(),
            added: s.added,
            failed: s.failed,
        });
    } else {
        im.set_phase("match".into());
        im.set_busy(true);
        let _ = st.imp.tx.send(Req::Search { list: st.imp.src.clone(), todo: s.search_todo(), name: s.name.clone() });
    }
    refresh(st, &im);
    save(st, &im);
}

fn refresh(st: &St, im: &Imp) {
    let phase = im.get_phase().to_string();
    let (done, total) = counts(st);
    let n = st.imp.add.len();
    let add_frac = if n == 0 { 0.0 } else { (st.imp.added + st.imp.failed) as f32 / n as f32 };
    let search_frac = if total == 0 { 0.0 } else { done as f32 / total as f32 };
    match phase.as_str() {
        "match" => {
            im.set_status(tr!("Ищу треки в Spotify: {} из {}.{}", done, total, left(total - done)).into());
            im.set_progress(search_frac);
            im.set_menu(tr!("Перенос музыки: {} из {}", done, total).into());
        }
        "add" => {
            im.set_status(tr!("Добавляю треки в плейлист «{}»: {} из {}", st.imp.name, st.imp.added + st.imp.failed, n).into());
            im.set_progress(add_frac);
            im.set_menu(tr!("Перенос музыки: {} из {}", st.imp.added + st.imp.failed, n).into());
        }
        "paused" | "paused-add" => {
            if let Some(s) = snapshot(st, im) {
                im.set_status(s.paused_text().into());
            }
            im.set_progress(if phase == "paused-add" { add_frac } else { search_frac });
            im.set_menu(tr!("Перенос музыки не закончен").into());
        }
        p => {
            if p == "matched" {
                im.set_status(matched_text(st).into());
            }
            im.set_progress(-1.0);
            im.set_menu("".into());
        }
    }
}

fn start_qr(im: &Imp) {
    im.set_error("".into());
    im.set_code("".into());
    im.set_qr(Default::default());
    im.set_qr_state("new".into());
    im.set_step("vk-qr".into());
    with(|st| {
        st.imp.qr = true;
        let _ = st.imp.tx.send(Req::VkQr);
    });
}

fn stop_qr() {
    import::QR_GEN.fetch_add(1, Ordering::SeqCst);
}

pub fn open_in_browser(url: &str) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn checked(st: &St) -> i32 {
    let uris: std::collections::HashSet<SharedString> = st.imp.rows.iter().filter(|r| r.checked && (r.state == 1 || r.state == 2)).map(|r| r.uri).collect();
    uris.len() as i32
}

fn counts(st: &St) -> (usize, usize) {
    let done = st.imp.rows.iter().filter(|r| r.state != 0).count();
    let total = st.imp.rows.iter().filter(|r| r.state != 0 || r.checked).count();
    (done, total)
}

fn toggle(st: &mut St, i: usize) {
    let Some(mut r) = st.imp.rows.row_data(i) else { return };
    let Some(u) = st.ui.upgrade() else { return };
    let im = u.global::<Imp>();
    let phase = im.get_phase();
    let ok = match r.state {
        1 | 2 => matches!(phase.as_str(), "match" | "paused" | "matched"),
        0 => matches!(phase.as_str(), "match" | "paused"),
        _ => false,
    };
    if !ok {
        return;
    }
    r.checked = !r.checked;
    if r.state == 0 {
        if let Ok(mut k) = import::SKIP.lock() {
            if k.len() <= i {
                k.resize(i + 1, false);
            }
            k[i] = !r.checked;
        }
    }
    st.imp.rows.set_row_data(i, r);
    im.set_checked(checked(st));
    refresh(st, &im);
    save(st, &im);
}

fn add(st: &mut St) {
    let Some(u) = st.ui.upgrade() else { return };
    let im = u.global::<Imp>();
    if im.get_phase() != "matched" && im.get_phase() != "paused" {
        return;
    }
    let uris = snapshot(st, &im).map(|s| s.add_uris()).unwrap_or_default();
    if uris.is_empty() {
        return;
    }
    st.imp.auto = false;
    st.imp.add = uris.clone();
    st.imp.playlist.clear();
    st.imp.added = 0;
    st.imp.failed = 0;
    im.set_phase("add".into());
    im.set_busy(true);
    im.set_done_uri("".into());
    refresh(st, &im);
    im.set_status(tr!("Создаю плейлист…").into());
    save(st, &im);
    let _ = st.imp.tx.send(Req::Add { uris, name: st.imp.name.clone(), playlist: String::new(), added: 0, failed: 0 });
}

fn left(n: usize) -> String {
    let min = (n * 2).div_ceil(60);
    if n == 0 {
        String::new()
    } else if min <= 1 {
        tr!(" Осталось меньше минуты.")
    } else {
        tr!(" Осталось около {} мин.", min)
    }
}

fn matched_text(st: &St) -> String {
    let searched = st.imp.rows.iter().filter(|r| r.state != 0).count();
    let found = st.imp.found.iter().filter(|f| f.is_some()).count();
    let doubt = st.imp.rows.iter().filter(|r| r.state == 2 && !r.checked).count();
    let mut s = tr!("Нашлось {} из {}.", found, searched);
    if doubt > 0 {
        let what = trn(doubt as u64, "Не отмечен {} похожий", "Не отмечены {} похожих", "Не отмечены {} похожих");
        s.push_str(&tr!(" {}: отметьте подходящие.", what));
    }
    s
}

pub fn on_import(o: Out) {
    with(|st| {
        let Some(u) = st.ui.upgrade() else { return };
        let im = u.global::<Imp>();
        match o {
            Out::Error(msg) => {
                im.set_busy(false);
                im.set_error(msg.into());
                if im.get_service() == "vk" && st.imp.qr {
                    im.set_qr_state("error".into());
                    im.set_step("vk-qr".into());
                } else {
                    im.set_step(if im.get_service() == "vk" { "vk".into() } else { "link".into() });
                }
            }
            Out::VkQr(o) => {
                if im.get_step() != "vk-qr" {
                    return;
                }
                match o {
                    QrOut::Code(url) => {
                        let side = (QR_SIDE * st.scale).round() as u32;
                        let Some(img) = crate::qr::render(&url, side) else {
                            crate::log("импорт VK: вход по QR: ссылка не помещается в QR-код");
                            im.set_error(tr!("Не получилось показать код. Войдите по паролю.").into());
                            im.set_qr_state("error".into());
                            return;
                        };
                        im.set_qr_px(img.w as i32);
                        im.set_qr(super::to_image(img));
                        im.set_error("".into());
                        im.set_qr_state("wait".into());
                    }
                    QrOut::Scanned => im.set_qr_state("scanned".into()),
                    QrOut::NeedCode => {
                        im.set_code("".into());
                        im.set_qr_state("code".into());
                    }
                    QrOut::BadCode => {
                        im.set_error(tr!("Код не подошёл. Проверьте его и введите снова.").into());
                        im.set_qr_state("code".into());
                    }
                    QrOut::CodeLost => {
                        im.set_error(tr!("Не получилось отправить код. Введите его ещё раз.").into());
                        im.set_qr_state("code".into());
                    }
                    QrOut::Confirmed => {
                        im.set_error("".into());
                        im.set_step("load".into());
                    }
                    QrOut::Expired => im.set_qr_state("expired".into()),
                    QrOut::Error(msg) => {
                        im.set_error(msg.into());
                        im.set_qr_state("error".into());
                    }
                }
            }
            Out::VkCode(hint) => {
                im.set_hint(hint.into());
                im.set_step("vk-code".into());
            }
            Out::VkCaptcha(pic) => {
                im.set_captcha(pic.map(super::to_image).unwrap_or_default());
                im.set_step("vk-captcha".into());
            }
            Out::VkPage(url) => {
                im.set_page_url(url.into());
                im.set_step("vk-page".into());
            }
            Out::List { name, list } => {
                let rows: Vec<ImpRow> = list
                    .iter()
                    .map(|t| ImpRow { src_title: t.title.as_str().into(), src_artists: t.artists.join(", ").into(), checked: true, ..Default::default() })
                    .collect();
                st.imp.found = vec![None; list.len()];
                st.imp.src = list;
                st.imp.name = name;
                st.imp.playlist.clear();
                st.imp.add.clear();
                st.imp.added = 0;
                st.imp.failed = 0;
                st.imp.auto = false;
                st.imp.rows.set_vec(rows);
                im.set_checked(0);
                im.set_phase("match".into());
                im.set_busy(true);
                im.set_step("list".into());
                refresh(st, &im);
                save(st, &im);
            }
            Out::Match(i, f) => {
                if let Some(mut r) = st.imp.rows.row_data(i) {
                    let wanted = r.checked;
                    match &f {
                        Some(f) => {
                            r.title = f.title.as_str().into();
                            r.artists = f.artists.as_str().into();
                            r.uri = f.uri.as_str().into();
                            r.why = f.why.as_str().into();
                            r.state = if f.sure { 1 } else { 2 };
                            r.checked = f.sure && wanted;
                        }
                        None => {
                            r.state = 3;
                            r.checked = false;
                        }
                    }
                    st.imp.rows.set_row_data(i, r);
                }
                if let Some(x) = st.imp.found.get_mut(i) {
                    *x = f;
                }
                im.set_checked(checked(st));
                refresh(st, &im);
                if st.imp.saved.is_none_or(|t| t.elapsed() >= SAVE_EVERY) {
                    save(st, &im);
                }
            }
            Out::MatchDone => {
                after_search(st, &im);
                refresh(st, &im);
                save(st, &im);
            }
            Out::Created { name, uri } => {
                st.imp.name = name;
                st.imp.playlist = uri;
                refresh(st, &im);
                save(st, &im);
                let _ = st.data.send(crate::data::Req::Library(st.lib_filter.clone()));
            }
            Out::Added { added, failed } => {
                st.imp.added = added;
                st.imp.failed = failed;
                refresh(st, &im);
                save(st, &im);
            }
            Out::AddDone { added, failed, paused, name, uri } => {
                im.set_busy(false);
                if uri.is_empty() {
                    st.imp.add.clear();
                    after_search(st, &im);
                    refresh(st, &im);
                    im.set_status(tr!("Не удалось создать плейлист. Попробуйте ещё раз.").into());
                    save(st, &im);
                    return;
                }
                if paused {
                    st.imp.added = added;
                    st.imp.failed = failed;
                    im.set_phase("paused-add".into());
                    im.set_done_uri(uri.as_str().into());
                    refresh(st, &im);
                    save(st, &im);
                    let _ = st.data.send(crate::data::Req::Library(st.lib_filter.clone()));
                    return;
                }
                forget();
                if uri == "?" {
                    im.set_phase("done".into());
                    im.set_status(tr!("Плейлист «{}» создан, но треки в него добавить не получилось.", name).into());
                    refresh(st, &im);
                    let _ = st.data.send(crate::data::Req::Library(st.lib_filter.clone()));
                    return;
                }
                im.set_phase("done".into());
                im.set_done_uri(uri.as_str().into());
                let n = trn(added as u64, "{} трек", "{} трека", "{} треков");
                let mut s = tr!("Готово: {} в закрытом плейлисте «{}».", n, name);
                if failed > 0 {
                    s.push_str(&tr!(" Не удалось добавить: {}.", failed));
                }
                im.set_status(s.into());
                refresh(st, &im);
                let _ = st.data.send(crate::data::Req::Library(st.lib_filter.clone()));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, state: i32, checked: bool, uri: &str) -> SavedRow {
        SavedRow {
            src: Src { title: title.into(), artists: vec!["Кто-то".into()], ms: 180_000 },
            state,
            checked,
            found: (state == 1 || state == 2).then(|| Found { uri: uri.into(), title: title.into(), artists: "Кто-то".into(), sure: state == 1, why: String::new() }),
        }
    }

    fn sample() -> Saved {
        Saved {
            service: "vk".into(),
            name: "Моя музыка (VK Музыка)".into(),
            phase: "match".into(),
            rows: vec![
                row("a", 1, true, "spotify:track:a"),
                row("b", 2, false, "spotify:track:b"),
                row("c", 3, false, ""),
                row("d", 0, true, ""),
                row("e", 0, false, ""),
                row("f", 0, true, ""),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn resume_searches_only_rest() {
        let s = sample();
        assert_eq!(s.search_todo(), vec![3, 5]);
        assert_eq!(s.search_counts(), (3, 5));
        assert_eq!(s.paused_text(), "Перенос не закончен: проверено 3 из 5, нашлось 2.");
    }

    #[test]
    fn add_takes_checked_found_in_order() {
        let mut s = sample();
        assert_eq!(s.add_uris(), vec!["spotify:track:a".to_string()]);
        s.rows[1].checked = true;
        assert_eq!(s.add_uris(), vec!["spotify:track:a".to_string(), "spotify:track:b".to_string()]);
        s.rows.push(row("a (Live)", 1, true, "spotify:track:a"));
        assert_eq!(s.add_uris().len(), 2);
        s.phase = "add".into();
        s.add = s.add_uris();
        s.added = 1;
        assert_eq!(s.paused_text(), "Перенос не закончен: в плейлист «Моя музыка (VK Музыка)» добавлено 1 из 2.");
    }

    #[test]
    fn stopped_search_continues() {
        let mut s = sample();
        assert_eq!(s.phase_shown(), "paused");
        s.phase = "matched".into();
        assert_eq!(s.phase_shown(), "paused");
        for r in &mut s.rows {
            r.checked &= r.state != 0;
        }
        assert_eq!(s.phase_shown(), "matched");
        s.phase = "add".into();
        assert_eq!(s.phase_shown(), "paused-add");
    }

    #[test]
    fn saved_survives_restart() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("imp246").join("state-test");
        let p = dir.join("import-state.json");
        let _ = std::fs::remove_file(&p);
        let mut s = sample();
        s.playlist = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into();
        s.auto = true;
        write_to(&p, Some(&serde_json::to_string(&s).unwrap()), true);
        let back = load_from(&p).expect("прочитано");
        assert_eq!(back, s);
        write_to(&p, None, false);
        assert!(!p.exists());
        assert!(load_from(&p).is_none());
        std::fs::write(&p, b"{oops").unwrap();
        assert!(load_from(&p).is_none());
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_fields_default() {
        let j = r#"{"service":"yandex","name":"x","phase":"matched","rows":[{"src":{"title":"t","artists":["a"],"ms":1},"state":1,"checked":true,"found":{"uri":"spotify:track:x","title":"t","artists":"a","sure":true}}]}"#;
        let s: Saved = serde_json::from_str(j).unwrap();
        assert_eq!(s.rows[0].found.as_ref().unwrap().why, "");
        assert!(!s.auto);
        assert!(s.add.is_empty());
    }
}
