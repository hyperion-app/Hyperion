// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use super::{set_page, show_toast, to_image, with, Page};
use crate::addon_page::{Item, Kind};
use crate::addon_vm::Why;
use crate::i18n::trn;
use crate::addons::{Bad, Offer, Other, Trust};
use crate::{addon_host, addons, addons_catalog, addons_updates, frame, images, sys, tr};
use crate::{Addon, AddonAct, AddonGroup, AddonItem, AddonPerm, Store};
use hyperion_shared::addon::{self as pkg, Manifest, Package, Perm};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

enum Ask {
    Add { offer: Offer, old: Option<addons::Addon> },
    Allow(Arc<Package>),
    Remove(addons::Addon),
    Dev,
}

thread_local! {
    static ASK: RefCell<Option<Ask>> = const { RefCell::new(None) };
    static UI: RefCell<Option<slint::Weak<crate::AppWindow>>> = const { RefCell::new(None) };
    static ICONS: RefCell<HashMap<(String, u32), Image>> = RefCell::new(HashMap::new());
    static CPU: RefCell<HashMap<String, (u64, Instant, u64)>> = RefCell::new(HashMap::new());
    static BUSY: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static DROPS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static HOVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OPEN: RefCell<String> = const { RefCell::new(String::new()) };
    static TYPED: RefCell<Option<(String, u64, serde_json::Value)>> = const { RefCell::new(None) };
    static TYPED_TIMER: slint::Timer = slint::Timer::default();
}

pub fn poke() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static WAIT: AtomicBool = AtomicBool::new(false);
    if WAIT.swap(true, Ordering::SeqCst) {
        return;
    }
    let r = slint::invoke_from_event_loop(|| {
        slint::Timer::single_shot(Duration::from_millis(200), || {
            WAIT.store(false, Ordering::SeqCst);
            if let Some(u) = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) {
                sync(&u.global::<Store>());
            }
        });
    });
    if r.is_err() {
        WAIT.store(false, Ordering::SeqCst);
    }
}

pub fn say(text: String) {
    let _ = slint::invoke_from_event_loop(move || toast(&text));
}

fn to_item(i: &Item) -> AddonItem {
    AddonItem {
        kind: match i.kind {
            Kind::Section | Kind::Text => "text",
            Kind::Switch => "switch",
            Kind::Select => "select",
            Kind::Input => "input",
            Kind::Button => "button",
        }
        .into(),
        cb: i.cb.to_string().into(),
        title: i.title.as_str().into(),
        hint: i.hint.as_str().into(),
        value: i.value.as_str().into(),
        placeholder: i.placeholder.as_str().into(),
        on: i.on,
        options: ModelRc::new(VecModel::from(i.options.iter().map(|o| SharedString::from(o.1.as_str())).collect::<Vec<_>>())),
        index: i.index,
        off: i.off,
    }
}

fn groups(items: &[Item]) -> Vec<(String, Vec<AddonItem>)> {
    let mut out: Vec<(String, Vec<AddonItem>)> = Vec::new();
    for i in items {
        if i.kind == Kind::Section {
            out.push((i.title.clone(), Vec::new()));
        } else {
            if out.is_empty() {
                out.push((String::new(), Vec::new()));
            }
            out.last_mut().unwrap().1.push(to_item(i));
        }
    }
    out.retain(|g| !g.1.is_empty());
    out
}

fn same_item(a: &AddonItem, b: &AddonItem) -> bool {
    a.options.iter().eq(b.options.iter()) && AddonItem { options: b.options.clone(), ..a.clone() } == *b
}

fn show_groups(s: &Store, v: Vec<(String, Vec<AddonItem>)>) {
    let old = s.get_ap_groups();
    let fit = old.row_count() == v.len() && old.iter().zip(&v).all(|(g, (t, n))| g.title == t.as_str() && g.items.row_count() == n.len() && g.items.iter().zip(n).all(|(a, b)| a.kind == b.kind));
    if fit {
        for (g, (_, n)) in old.iter().zip(&v) {
            for (i, b) in n.iter().enumerate() {
                if g.items.row_data(i).is_some_and(|a| !same_item(&a, b)) {
                    g.items.set_row_data(i, b.clone());
                }
            }
        }
        return;
    }
    if old.row_count() == v.len() && old.iter().zip(&v).all(|(g, (t, _))| g.title == t.as_str()) {
        let same = |a: &AddonItem, b: &AddonItem| a.kind == b.kind && a.title == b.title;
        for (g, (_, n)) in old.iter().zip(&v) {
            let Some(m) = g.items.as_any().downcast_ref::<VecModel<AddonItem>>() else { continue };
            let o: Vec<AddonItem> = m.iter().collect();
            let head = o.iter().zip(n).take_while(|(a, b)| same(a, b)).count();
            let tail = o[head..].iter().rev().zip(n[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
            for _ in head..o.len() - tail {
                m.remove(head);
            }
            for (i, b) in n[head..n.len() - tail].iter().enumerate() {
                m.insert(head + i, b.clone());
            }
            for (i, b) in n.iter().enumerate() {
                if m.row_data(i).is_some_and(|a| !same_item(&a, b)) {
                    m.set_row_data(i, b.clone());
                }
            }
        }
        return;
    }
    let v: Vec<AddonGroup> = v.into_iter().map(|(t, n)| AddonGroup { title: t.into(), items: ModelRc::new(VecModel::from(n)) }).collect();
    s.set_ap_groups(ModelRc::new(VecModel::from(v)));
}

fn sync(s: &Store) {
    let all = addon_host::menus();
    let list = |track: bool| -> Vec<AddonAct> {
        let mine = all.iter().filter(|(_, _, m)| if track { m.track } else { m.playlist });
        mine.take(MENU_MAX).map(|(id, by, m)| AddonAct { id: format!("{id} {}", m.cb).into(), text: m.label.as_str().into(), by: by.as_str().into() }).collect()
    };
    for (old, new, set) in [(s.get_addon_track_acts(), list(true), true), (s.get_addon_list_acts(), list(false), false)] {
        if !old.iter().eq(new.iter().cloned()) {
            let m = ModelRc::new(VecModel::from(new));
            if set {
                s.set_addon_track_acts(m);
            } else {
                s.set_addon_list_acts(m);
            }
        }
    }
    if s.get_page() == "addon" {
        let id = OPEN.with(|o| o.borrow().clone());
        let page = addon_host::page(&id);
        s.set_ap_on(!page.is_empty());
        s.set_ap_fields(page.iter().any(|i| i.kind == Kind::Input));
        show_groups(s, groups(&page));
    }
}

const MENU_MAX: usize = 6;

pub fn open_page(s: &Store, id: &str) {
    OPEN.with(|o| *o.borrow_mut() = id.to_string());
    let a = addons::find(id);
    s.set_ap(a.as_ref().and_then(|a| a.pack.as_ref()).map(|p| pack_ui(p, false, true)).unwrap_or_default());
    s.set_ap_groups(ModelRc::default());
    sync(s);
}

fn flush_typed() {
    TYPED_TIMER.with(|t| t.stop());
    if let Some((id, cb, v)) = TYPED.with(|t| t.borrow_mut().take()) {
        addon_host::act(&id, cb, &v);
    }
}

fn change(s: &Store, cb: &str, on: bool, index: i32, value: &str) {
    let id = OPEN.with(|o| o.borrow().clone());
    let Ok(cb) = cb.parse::<u64>() else { return };
    let typed = TYPED.with(|t| t.borrow().as_ref().is_some_and(|(i, c, _)| *i == id && *c == cb));
    if !typed {
        flush_typed();
    }
    let input = addon_host::page(&id).iter().any(|i| i.cb == cb && i.kind == Kind::Input);
    if let Some(v) = addon_host::change(&id, cb, on, index, value) {
        if input {
            TYPED.with(|t| *t.borrow_mut() = Some((id, cb, v)));
            TYPED_TIMER.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(400), flush_typed));
        } else {
            addon_host::act(&id, cb, &v);
        }
    }
    sync(s);
}

fn set_dev(s: &Store, on: bool) {
    sys::set_addons_dev(on);
    crate::log(&format!("дополнения: режим разработчика {}", if on { "включён" } else { "выключен" }));
    s.set_addon_dev(on);
}

fn icon(sha: &str, big: bool, png: impl FnOnce() -> Option<Vec<u8>>) -> Image {
    let scale = UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()).map(|u| u.window().scale_factor())).unwrap_or(1.0).max(1.0);
    let (side, r) = if big { (88.0, 10.0) } else { (48.0, 8.0) };
    let px = (side * scale).round() as u32;
    let key = (sha.to_string(), px);
    if let Some(i) = ICONS.with(|m| m.borrow().get(&key).cloned()) {
        return i;
    }
    let img = png().and_then(|b| images::png_rgba(&b)).map(|i| to_image(images::round(images::fit_square(i, px), r * scale))).unwrap_or_default();
    ICONS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 200 {
            m.clear();
        }
        m.insert(key, img.clone());
    });
    img
}

fn to_ui(m: &Manifest, icon: Image, catalog: bool) -> Addon {
    let (name, desc) = m.text(addons::lang());
    let desc = desc.split_whitespace().collect::<Vec<_>>().join(" ");
    Addon { id: m.id.as_str().into(), name: name.into(), desc: desc.into(), version: m.version.as_str().into(), author: m.author.as_str().into(), icon, catalog, ..Addon::default() }
}

fn pack_ui(p: &Package, catalog: bool, big: bool) -> Addon {
    to_ui(&p.manifest, icon(&p.sha256, big, || p.icon.clone()), catalog || p.signed)
}

fn usage(id: &str) -> String {
    let Some((run, mem, cpu)) = addon_host::usage(id) else { return String::new() };
    let now = Instant::now();
    let was = CPU.with(|c| c.borrow_mut().insert(id.to_string(), (run, now, cpu)));
    let mb = format!("{:.1}", mem as f64 / 1024.0 / 1024.0).replace('.', ",");
    match was.filter(|(r, at, _)| *r == run && now.duration_since(*at) > Duration::from_millis(500)) {
        Some((_, at, before)) => {
            let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
            let p = (cpu.saturating_sub(before)) as f64 / 10.0 / now.duration_since(at).as_secs_f64() / cores;
            tr!("Память {} МБ, процессор {}%", mb, percent(p))
        }
        None => tr!("Память {} МБ", mb),
    }
}

fn percent(p: f64) -> String {
    if p < 0.05 {
        "0".into()
    } else if p < 9.95 {
        format!("{p:.1}").replace('.', ",")
    } else {
        format!("{p:.0}")
    }
}

fn row(a: &addons::Addon, on: bool) -> Addon {
    let state = match a.trust {
        Trust::Changed => "changed",
        Trust::New => "new",
        Trust::Broken => "broken",
        Trust::Revoked => "revoked",
        Trust::Ok { .. } => match addon_host::failed(&a.id) {
            Some(Why::Error) => "failed",
            Some(Why::Heavy) => "heavy",
            Some(Why::Memory) => "memory",
            Some(Why::Spotify) => "spotify",
            None => "",
        },
    };
    let mut u = match &a.pack {
        Some(p) => pack_ui(p, a.trust == Trust::Ok { catalog: true }, false),
        None => Addon { id: a.id.as_str().into(), name: a.name.as_str().into(), ..Addon::default() },
    };
    u.on = on;
    u.page = !addon_host::page(&a.id).is_empty();
    u.usage = usage(&a.id).into();
    u.state = state.into();
    if addons_updates::source(a).is_some() {
        u.update = addons_updates::found(a).map(|r| r.version).unwrap_or_default().into();
    } else if let (Some(e), Some(p)) = (addons_catalog::entry(&a.id).filter(fits), &a.pack) {
        if hyperion_shared::newer(&e.version, &p.manifest.version) {
            u.update = e.version.as_str().into();
        }
    }
    u.busy = BUSY.with(|b| b.borrow().contains(&a.id));
    u
}

fn fits(e: &pkg::Entry) -> bool {
    e.min_hyperion.is_empty() || !hyperion_shared::newer(&e.min_hyperion, addons::VERSION)
}

pub fn show(s: &Store) {
    let on = sys::addons_on();
    let have = addons::list();
    for a in &have {
        if !matches!(a.trust, Trust::Ok { .. }) && addon_host::running(&a.id) {
            addon_host::set(&a.id, false);
        }
    }
    let v: Vec<Addon> = have.iter().map(|a| row(a, on.contains(&a.id))).collect();
    let all: Vec<Addon> = addons_catalog::current()
        .iter()
        .flat_map(|ix| ix.addons.iter())
        .filter(|e| fits(e))
        .map(|e| Addon {
            busy: BUSY.with(|b| b.borrow().contains(&e.id)),
            have: have.iter().any(|a| a.id == e.id),
            count: addons_catalog::count(&e.id).map(|n| trn(n, "{} скачивание", "{} скачивания", "{} скачиваний")).unwrap_or_default().into(),
            ..to_ui(&e.manifest(), icon(&e.sha256, false, || e.icon_png()), true)
        })
        .collect();
    let q = s.get_addon_query().trim().to_lowercase();
    let shop: Vec<Addon> = all.iter().filter(|a| q.is_empty() || [&a.name, &a.desc, &a.author].iter().any(|t| t.to_lowercase().contains(&q))).cloned().collect();
    let state = match (all.is_empty(), addons_catalog::absent()) {
        (false, _) => "none",
        (_, addons_catalog::Absent::Loading) => "load",
        (_, addons_catalog::Absent::Failed) => "net",
        (_, addons_catalog::Absent::Empty) => "empty",
    };
    s.set_addon_shop_state(state.into());
    let fit = |old: ModelRc<Addon>, v: &[Addon]| {
        let ok = old.row_count() == v.len() && old.iter().zip(v).all(|(a, b)| a.id == b.id);
        if ok {
            for (i, b) in v.iter().enumerate() {
                if old.row_data(i).as_ref() != Some(b) {
                    old.set_row_data(i, b.clone());
                }
            }
        }
        ok
    };
    if !fit(s.get_addons(), &v) {
        s.set_addons(ModelRc::new(VecModel::from(v)));
    }
    if !fit(s.get_addon_catalog(), &shop) {
        s.set_addon_catalog(ModelRc::new(VecModel::from(shop)));
    }
}

pub fn opened(s: &Store) {
    show(s);
    let Some(w) = UI.with(|u| u.borrow().clone()) else { return };
    let again = move || {
        let _ = w.upgrade_in_event_loop(|u| show(&u.global::<Store>()));
    };
    addons_catalog::refresh(again.clone());
    addons_updates::refresh(again);
}

fn toast(msg: &str) {
    with(|st| show_toast(st, msg));
}

fn why(e: &Bad) -> String {
    let author = |s: String| format!("{s} {}", tr!("Сообщите об этом автору."));
    match e {
        Bad::Read => tr!("Файл не открывается. Возможно, его удалили или он занят другой программой."),
        Bad::NotPackage(_) => tr!("Файл повреждён, или это не дополнение Hyperion. Попробуйте скачать его ещё раз."),
        Bad::TooBig => tr!("Файл слишком большой для дополнения."),
        Bad::Missing("name") => author(tr!("В дополнении не указано название.")),
        Bad::Missing("description") => author(tr!("В дополнении нет описания.")),
        Bad::Missing("version") => author(tr!("В дополнении не указана версия.")),
        Bad::Missing("author") => author(tr!("В дополнении не указан автор.")),
        Bad::Missing(_) => author(tr!("В дополнении нет кода.")),
        Bad::Icon(_) => author(tr!("Картинка дополнения не подходит: нужен квадратный PNG.")),
        Bad::Manifest(_) => author(tr!("Дополнение собрано с ошибкой.")),
        Bad::Forbidden(_) => tr!("Дополнение просит доступ, который дополнениям запрещён: ко входу в аккаунт, интернету или файлам. Лучше удалите этот файл."),
        Bad::NeedNewer(v) => tr!("Дополнению нужен Hyperion версии {} или новее, а у вас {}. Обновите Hyperion и попробуйте снова.", v, addons::VERSION),
        Bad::Signature => tr!("Подпись автора не подходит к этому файлу: похоже, его изменили. Скачайте дополнение у автора ещё раз."),
    }
}

fn perms(m: &Manifest, old: Option<&Manifest>, net: bool) -> (Vec<AddonPerm>, i32) {
    let mut v: Vec<AddonPerm> = Vec::new();
    let mut add = |kind: &str, text: String, sub: String, more: &Manifest| v.push(AddonPerm { kind: kind.into(), text: text.into(), sub: sub.into(), fresh: old.is_some_and(|o| more.wants_more(o)) });
    if !m.services.is_empty() {
        let names: Vec<String> = m.services.keys().map(|k| pkg::short_service(k)).collect();
        let only = Manifest { services: m.services.clone(), ..Manifest::default() };
        add("special", tr!("Менять внутреннюю работу Spotify"), tr!("Это может повлиять на ваш аккаунт. Службы: {}", names.join(", ")), &only);
    }
    for p in m.shown_perms() {
        let (kind, text) = match p {
            Perm::PlayerRead => ("player", tr!("Видеть, что играет, очередь и громкость")),
            Perm::Player => ("player", tr!("Видеть, что играет, и управлять музыкой, очередью и громкостью")),
            Perm::LibraryRead => ("library", tr!("Видеть вашу медиатеку и плейлисты")),
            Perm::Library => ("library", tr!("Видеть и менять вашу медиатеку и плейлисты")),
            Perm::History => ("history", tr!("Видеть, что вы недавно слушали")),
        };
        add(kind, text, String::new(), &Manifest { permissions: vec![p], ..Manifest::default() });
    }
    if !m.hosts.is_empty() {
        let only = Manifest { hosts: m.hosts.clone(), ..Manifest::default() };
        let sub = if net { String::new() } else { tr!("Сейчас закрыто: интернет есть только у дополнений из каталога.") };
        add("net", tr!("Выходить в интернет: {}", m.hosts.join(", ")), sub, &only);
    }
    v.sort_by_key(|p| !p.fresh);
    let fresh = v.iter().filter(|p| p.fresh).count() as i32;
    (v, fresh)
}

fn leak(m: &Manifest, net: bool, saw: (Vec<Perm>, bool)) -> String {
    let hosts = m.hosts.join(", ");
    let all = [saw.0, m.permissions.clone()].concat();
    if !net || m.hosts.is_empty() {
        String::new()
    } else if saw.1 || !m.services.is_empty() || all.iter().any(|p| matches!(p, Perm::LibraryRead | Perm::Library)) {
        tr!("Дополнение видит вашу медиатеку и выходит в интернет. Список вашей музыки может уйти на {}.", hosts)
    } else if !all.is_empty() {
        tr!("Дополнение видит, что вы слушаете, и выходит в интернет. Эти сведения могут уйти на {}.", hosts)
    } else {
        tr!("Треки, на которых вы нажмёте пункт этого дополнения, и текст с его страницы могут уйти на {}.", hosts)
    }
}

fn ask(s: &Store, kind: &str, p: &Package, catalog: bool, old: Option<&Manifest>, note: String) {
    let net = catalog || p.signed || sys::addons_dev();
    let (v, fresh) = perms(&p.manifest, old, net);
    s.set_addon_net(!p.manifest.hosts.is_empty());
    s.set_addon_leak(leak(&p.manifest, net, addons::seen_before(&p.manifest.id)).into());
    s.set_addon_new(pack_ui(p, catalog, true));
    let about = p.manifest.text(addons::lang()).1;
    s.set_addon_about(about.into());
    s.set_addon_long(about.chars().count() > 300 || about.lines().count() > 5);
    s.set_addon_was(old.map(|o| o.version.as_str()).unwrap_or_default().into());
    s.set_addon_perms(ModelRc::new(VecModel::from(v)));
    s.set_addon_fresh(fresh);
    s.set_addon_note(note.into());
    s.set_addon_warn(
        match addons::other_author(p) {
            None => String::new(),
            Some(Other::Key) => tr!("Автор другой: это дополнение подписал не тот, кто сделал прежнее. Соглашайтесь, только если доверяете новому автору."),
            Some(Other::Unsigned) => tr!("Автор может быть другим: прежнее дополнение было подписано, а это нет. Соглашайтесь, только если доверяете источнику."),
        }
        .into(),
    );
    s.set_addon_ask(kind.into());
}

fn ask_bad(s: &Store, file: &str, reason: String) {
    ASK.with(|a| *a.borrow_mut() = None);
    s.set_addon_new(Addon { desc: file.into(), ..Addon::default() });
    s.set_addon_note(reason.into());
    s.set_addon_ask("bad".into());
}

fn in_catalog(p: &Package) -> bool {
    addons_catalog::load();
    addons_catalog::entry(&p.manifest.id).is_some_and(|e| e.sha256 == p.sha256)
}

pub fn ask_file(s: &Store, path: &Path) {
    match addons::inspect(path) {
        Ok(o) if addons::revoked(&o.pack) => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ask_bad(s, &name, tr!("Это дополнение оказалось вредным и убрано из каталога. Удалите этот файл."));
        }
        Ok(mut o) => {
            o.catalog = in_catalog(&o.pack);
            ask_add(s, o);
        }
        Err(e) => {
            crate::log(&format!("дополнение из файла {}: {e}", path.display()));
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ask_bad(s, &name, if addons::is_package(path) { why(&e) } else { tr!("Это не дополнение. Подходят только файлы .hyperion.") });
        }
    }
}

fn ask_add(s: &Store, o: Offer) {
    let old = addons::find(&o.pack.manifest.id);
    let note = match &old {
        None => tr!("Дополнение добавится выключенным."),
        Some(a) if sys::addons_on().contains(&a.id) => tr!("Дополнение останется включённым."),
        Some(_) => tr!("Дополнение останется выключенным."),
    };
    let was = old.as_ref().and_then(|a| a.pack.clone());
    ask(s, if old.is_some() { "replace" } else { "add" }, &o.pack, o.catalog, was.as_ref().map(|p| &p.manifest), note);
    ASK.with(|a| *a.borrow_mut() = Some(Ask::Add { offer: o, old }));
}

fn put(o: &Offer, old: Option<&addons::Addon>) {
    let id = &o.pack.manifest.id;
    let name = o.pack.manifest.text(addons::lang()).0.to_string();
    match addons::save(o, old.map(|a| a.path.as_path())) {
        Ok(path) => {
            crate::log(&format!("дополнение {id}: {} {}", if old.is_some() { "заменено" } else { "добавлено" }, path.display()));
            if old.is_none() {
                sys::set_addon_on(id, false);
            }
            addon_host::set(id, sys::addons_on().contains(id));
            toast(&if old.is_some() { tr!("Дополнение «{}» заменено", name) } else { tr!("Дополнение «{}» добавлено", name) });
        }
        Err(e) => {
            crate::log(&format!("дополнение {id}: не записано: {e}"));
            toast(&tr!("Не удалось добавить дополнение"));
        }
    }
}

fn confirm(s: &Store) {
    s.set_addon_ask("".into());
    let Some(ask) = ASK.with(|a| a.borrow_mut().take()) else { return };
    s.set_addon_new(Addon::default());
    match ask {
        Ask::Dev => set_dev(s, true),
        Ask::Add { offer, old } => put(&offer, old.as_ref()),
        Ask::Allow(p) => {
            let id = &p.manifest.id;
            if addons::find(id).is_some_and(|a| a.trust == Trust::New) {
                sys::set_addon_on(id, false);
            }
            match addons::allow(&p, in_catalog(&p)) {
                Ok(()) => addon_host::set(id, sys::addons_on().contains(id)),
                Err(e) => {
                    crate::log(&format!("дополнение {id}: разрешение не записано: {e}"));
                    toast(&tr!("Не удалось добавить дополнение"));
                }
            }
        }
        Ask::Remove(a) => {
            addon_host::forget(&a.id);
            addons_updates::forget(&a.id);
            match addons::remove(&a) {
                Ok(()) => {
                    sys::set_addon_on(&a.id, false);
                    crate::log(&format!("дополнение {}: удалено {}", a.id, a.path.display()));
                    toast(&tr!("Дополнение «{}» удалено", shown_name(&a)));
                }
                Err(e) => {
                    crate::log(&format!("дополнение {}: не удалено: {e}", a.id));
                    toast(&tr!("Не удалось удалить дополнение"));
                }
            }
        }
    }
    show(s);
}

fn shown_name(a: &addons::Addon) -> String {
    a.pack.as_ref().map(|p| p.manifest.text(addons::lang()).0.to_string()).unwrap_or_else(|| a.name.clone())
}

fn install(s: &Store, id: &str) {
    let mine = addons::find(id).filter(|a| addons_updates::found(a).is_some()).and_then(|a| addons_updates::source(&a).cloned());
    let entry = if mine.is_none() { addons_catalog::entry(id) } else { None };
    if (mine.is_none() && entry.is_none()) || !BUSY.with(|b| b.borrow_mut().insert(id.to_string())) {
        return;
    }
    show(s);
    let Some(w) = UI.with(|u| u.borrow().clone()) else { return };
    let id = id.to_string();
    std::thread::spawn(move || {
        let r = match (&mine, &entry) {
            (Some(m), _) => addons_updates::download(m),
            (_, Some(e)) => addons_catalog::download(e).map_err(|x| x.to_string()),
            _ => return,
        };
        let _ = w.upgrade_in_event_loop(move |u| {
            let s = u.global::<Store>();
            BUSY.with(|b| b.borrow_mut().remove(&id));
            let old = addons::find(&id);
            let r = r.and_then(|o| if mine.is_some() && !still(old.as_ref(), &o) { Err("дополнение за это время сменилось".into()) } else { Ok(o) });
            match r {
                Ok(o) => {
                    let quiet = old.as_ref().is_some_and(|a| matches!(a.trust, Trust::Ok { .. }) && a.pack.as_ref().is_some_and(|p| same_kind(&o.pack.manifest, &p.manifest, addons::verified(p)))) && addons::other_author(&o.pack).is_none();
                    if quiet {
                        put(&o, old.as_ref());
                    } else if s.get_page() == "addons" && s.get_addon_ask() == "" {
                        ask_add(&s, o);
                    }
                }
                Err(x) => {
                    crate::log(&format!("дополнение {id} не скачано: {x}"));
                    toast(&tr!("Не удалось скачать дополнение"));
                }
            }
            show(&s);
        });
    });
}

fn same_kind(new: &Manifest, old: &Manifest, verified: bool) -> bool {
    let names = |m: &Manifest| (m.name.clone(), m.author.clone(), m.translations.iter().map(|(l, t)| (l.clone(), t.name.clone())).filter(|x| !x.1.is_empty()).collect::<Vec<_>>());
    !new.wants_more(old) && names(new) == names(old) && (new.hosts.is_empty() || verified)
}

fn still(old: Option<&addons::Addon>, o: &Offer) -> bool {
    old.and_then(addons_updates::source).is_some_and(|m| m.author_key == o.pack.manifest.author_key && hyperion_shared::newer(&o.pack.manifest.version, &m.version))
}

fn dropped(s: &Store) {
    let files = DROPS.with(|d| std::mem::take(&mut *d.borrow_mut()));
    if files.is_empty() || s.get_page() != "addons" || s.get_addon_ask() != "" {
        return;
    }
    match files.iter().find(|p| addons::is_package(p)) {
        Some(p) => ask_file(s, p),
        None => ask_file(s, &files[0]),
    }
}

pub fn wire(ui: &crate::AppWindow) {
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    let s = ui.global::<Store>();
    s.set_addon_dev(sys::addons_dev());
    s.on_open_addons_page(|| with(|st| set_page(st, Page::Addons)));
    s.on_open_addons(addons::open_dir);
    s.on_open_addon_page(|id: SharedString| with(|st| set_page(st, Page::Addon(id.to_string()))));
    {
        let w = ui.as_weak();
        s.on_addon_change(move |cb: SharedString, on: bool, index: i32, value: SharedString| {
            if let Some(u) = w.upgrade() {
                change(&u.global::<Store>(), &cb, on, index, &value);
            }
        });
    }
    s.on_addon_menu(|id: SharedString, uri: SharedString, title: SharedString, artists: SharedString| {
        if let Some((id, cb)) = id.split_once(' ').and_then(|(i, c)| Some((i, c.parse::<u64>().ok()?))) {
            addon_host::act(id, cb, &serde_json::json!({ "uri": uri.as_str(), "title": title.as_str(), "artists": artists.as_str() }));
        }
    });
    {
        let w = ui.as_weak();
        s.on_addon_find(move || {
            if let Some(u) = w.upgrade() {
                show(&u.global::<Store>());
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_set_addon_dev(move |on: bool| {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            if on {
                s.set_addon_new(Addon::default());
                s.set_addon_note(tr!("Дополнения из файлов смогут выходить в интернет и отправлять туда всё, что им разрешено видеть, например список вашей музыки. Включайте, только если пишете дополнения сами или доверяете автору.").into());
                s.set_addon_ask("dev".into());
                ASK.with(|x| *x.borrow_mut() = Some(Ask::Dev));
            } else {
                set_dev(&s, false);
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_set_addon(move |id: SharedString, on: bool| {
            sys::set_addon_on(&id, on);
            addon_host::set(&id, on);
            if let Some(u) = w.upgrade() {
                show(&u.global::<Store>());
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_addon_install(move |id: SharedString| {
            if let Some(u) = w.upgrade() {
                install(&u.global::<Store>(), &id);
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_addon_allow(move |id: SharedString| {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            let Some((a, p)) = addons::find(&id).and_then(|a| a.pack.clone().map(|p| (a, p))) else {
                show(&s);
                return;
            };
            let on = a.trust == Trust::Changed && sys::addons_on().contains(&a.id);
            ask(&s, "allow", &p, in_catalog(&p), None, if on { tr!("Дополнение сразу включится.") } else { tr!("Включить его можно будет переключателем.") });
            ASK.with(|x| *x.borrow_mut() = Some(Ask::Allow(p)));
        });
    }
    s.on_addon_reveal(|id: SharedString| {
        if let Some(a) = addons::find(&id) {
            addons::reveal(&a.path);
        }
    });
    {
        let w = ui.as_weak();
        s.on_addon_remove(move |id: SharedString| {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            let Some(a) = addons::find(&id) else {
                show(&s);
                return;
            };
            let mut u = a.pack.as_ref().map(|p| pack_ui(p, false, true)).unwrap_or_default();
            u.name = shown_name(&a).into();
            s.set_addon_new(u);
            s.set_addon_note(tr!("Файл дополнения и всё, что оно сохранило, удалятся с этого компьютера.").into());
            s.set_addon_ask("remove".into());
            ASK.with(|x| *x.borrow_mut() = Some(Ask::Remove(a)));
        });
    }
    {
        let w = ui.as_weak();
        s.on_addon_confirm(move || {
            if let Some(u) = w.upgrade() {
                confirm(&u.global::<Store>());
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_addon_add(move || {
            use std::sync::atomic::{AtomicBool, Ordering};
            static OPEN: AtomicBool = AtomicBool::new(false);
            if OPEN.swap(true, Ordering::SeqCst) {
                return;
            }
            let owner = frame::main_hwnd().0 as isize;
            let (kinds, title) = (tr!("Дополнения Hyperion"), tr!("Добавить дополнение"));
            let w = w.clone();
            std::thread::spawn(move || {
                let path = crate::edit::open_file(owner, &kinds, "*.hyperion", &title);
                OPEN.store(false, Ordering::SeqCst);
                let Some(path) = path else { return };
                let _ = w.upgrade_in_event_loop(move |u| ask_file(&u.global::<Store>(), Path::new(&path)));
            });
        });
    }
    {
        use slint::winit_030::winit::event::WindowEvent;
        use slint::winit_030::{EventResult, WinitWindowAccessor};
        let w = ui.as_weak();
        ui.window().on_winit_window_event(move |_, ev| {
            let Some(u) = w.upgrade() else { return EventResult::Propagate };
            let s = u.global::<Store>();
            match ev {
                WindowEvent::HoveredFile(p) => {
                    let ok = addons::is_package(p);
                    if !HOVER.with(|h| h.replace(true)) {
                        s.set_addon_drag_ok(ok);
                    } else if ok {
                        s.set_addon_drag_ok(true);
                    }
                    s.set_addon_drag(s.get_page() == "addons" && s.get_addon_ask() == "");
                }
                WindowEvent::HoveredFileCancelled => {
                    HOVER.with(|h| h.set(false));
                    s.set_addon_drag(false);
                }
                WindowEvent::DroppedFile(p) => {
                    HOVER.with(|h| h.set(false));
                    s.set_addon_drag(false);
                    let first = DROPS.with(|d| {
                        let mut d = d.borrow_mut();
                        d.push(p.clone());
                        d.len() == 1
                    });
                    if first {
                        let w = w.clone();
                        slint::Timer::single_shot(Duration::from_millis(30), move || {
                            if let Some(u) = w.upgrade() {
                                dropped(&u.global::<Store>());
                            }
                        });
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn installed(b: &[u8], trust: Trust) -> addons::Addon {
        addons::Addon { id: "sample".into(), name: String::new(), path: PathBuf::new(), trust, pack: Some(Arc::new(pkg::parse(b, None).unwrap())) }
    }

    #[test]
    fn page_grouped() {
        let p = crate::addon_page::page(&json!([{"type":"text","text":"а"},{"type":"section","title":"Пусто"},{"type":"section","title":"Б"},{"type":"select","title":"в","options":["1","2"],"value":"2","cb":5}]).to_string()).unwrap();
        let g = groups(&p);
        assert_eq!(g.iter().map(|g| (g.0.as_str(), g.1.len())).collect::<Vec<_>>(), [("", 1), ("Б", 1)]);
        assert_eq!((g[1].1[0].cb.as_str(), g[1].1[0].index), ("5", 1));
        assert!(same_item(&to_item(&p[3]), &to_item(&p[3])) && !same_item(&to_item(&p[3]), &to_item(&Item { index: 0, ..p[3].clone() })));
    }

    #[test]
    fn leaks() {
        let m = |p: Vec<Perm>| Manifest { hosts: vec!["a.com".into()], permissions: p, ..Manifest::default() };
        let no = || (vec![], false);
        assert!(leak(&m(vec![Perm::Library]), false, no()).is_empty() && leak(&Manifest { permissions: vec![Perm::Library], ..Manifest::default() }, true, no()).is_empty());
        let lib = leak(&m(vec![Perm::LibraryRead]), true, no());
        assert!(lib.contains("a.com") && leak(&m(vec![Perm::PlayerRead]), true, no()) != lib && leak(&m(vec![]), true, no()).contains("a.com"));
        assert!(leak(&m(vec![]), true, (vec![Perm::LibraryRead], false)) == lib && leak(&m(vec![]), true, (vec![], true)) == lib);
    }

    #[test]
    fn swapped_meanwhile() {
        let v = |ver: &str, key: u8| addons::sample_keyed(json!({"version":ver,"updates":"https://github.com/a/b"}), "1", key);
        let b = v("2.0", 3);
        let o = Offer { pack: Arc::new(pkg::parse(&b, None).unwrap()), bytes: b, catalog: false };
        let ok = Trust::Ok { catalog: false };
        assert!(still(Some(&installed(&v("1.0", 3), ok)), &o));
        assert!(!still(None, &o));
        for a in [installed(&v("1.0", 4), ok), installed(&v("2.0", 3), ok), installed(&v("1.0", 3), Trust::Changed), installed(&v("1.0", 3), Trust::Ok { catalog: true })] {
            assert!(!still(Some(&a), &o));
        }
    }

    #[test]
    fn quiet_updates() {
        let m = |name: &str, hosts: &[&str]| Manifest { name: name.into(), hosts: hosts.iter().map(|h| h.to_string()).collect(), ..Manifest::default() };
        assert!(same_kind(&m("a", &[]), &m("a", &[]), false) && same_kind(&m("a", &["x.com"]), &m("a", &["x.com"]), true));
        assert!(!same_kind(&m("a", &["x.com"]), &m("a", &["x.com"]), false) && !same_kind(&m("b", &[]), &m("a", &[]), true) && !same_kind(&m("a", &["x.com"]), &m("a", &[]), true));
    }

    #[test]
    fn percents() {
        assert_eq!([0.0, 0.04, 0.3, 9.94, 12.4].map(super::percent), ["0", "0", "0,3", "9,9", "12"]);
    }
}
