// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod addon_host;
mod addon_net;
mod addon_page;
mod addon_vm;
mod addons;
mod addons_catalog;
mod addons_ui;
mod addons_updates;
mod api;
mod awake;
mod canvas;
mod cdp;
mod cli;
mod data;
mod edit;
mod engine;
mod fonts;
mod frame;
mod i18n;
mod icons;
mod http;
mod import;
mod import_ui;
mod images;
mod logo;
mod logo_anim;
mod logo_intro;
mod pip;
#[cfg(feature = "prof")]
mod prof;
mod qr;
mod recent;
mod showdev;
mod smtc;
mod stall;
mod sys;
mod thumbbar;
mod update;
mod vis;
mod vis_scene;
mod vis_ui;
mod volume;
mod watch;

slint::include_modules!();

use data::{CardD, Out, Req, RowD, ShelfD};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

const SHOW_PORT: u16 = hyperion_shared::SHOW_PORT;

const PX_LIB: u32 = 48;
const PX_ROW: u32 = 40;
const PX_BY: u32 = 24;
const PX_CARD: u32 = 172;
const PX_TILE: u32 = 60;
const PX_HEAD: u32 = 192;
const PX_PLAYER: u32 = 52;
const PX_QUEUE: u32 = 48;
const SPOT_EXTRA: u32 = 24;
const PX_SPOT_HEAD: u32 = 48;
const PX_SAVE: u32 = 40;
const PX_BANNER_W: u32 = 316;
const PX_BANNER_H: u32 = 178;
const PX_NEXT: u32 = 48;
const PX_NP: u32 = 316;
const PX_BIG: u32 = 300;

pub fn log(msg: &str) {
    if cfg!(test) {
        return;
    }
    let Some(la) = std::env::var_os("LOCALAPPDATA") else { return };
    let dir = std::path::PathBuf::from(la).join("Hyperion");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("hyperion.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) && std::fs::rename(&path, dir.join("hyperion.old.log")).is_err() {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{:.1} {msg}", smtc::unix_now());
    }
}

#[derive(Clone, PartialEq)]
enum Page {
    Home,
    Search,
    Detail(String),
    Section(usize),
    Settings,
    Import,
    Addons,
    Addon(String),
}

struct St {
    ui: slint::Weak<AppWindow>,
    scale: f32,
    library: Rc<VecModel<Card>>,
    tiles: Rc<VecModel<Card>>,
    home: Rc<VecModel<Shelf>>,
    home_data: Vec<ShelfD>,
    home_items: Vec<Rc<VecModel<Card>>>,
    section: Rc<VecModel<Card>>,
    s_tracks: Rc<VecModel<Row>>,
    s_shelves: Rc<VecModel<Shelf>>,
    s_items: Vec<Rc<VecModel<Card>>>,
    s_found: Vec<recent::Item>,
    recent: Vec<recent::Item>,
    recent_m: Rc<VecModel<Card>>,
    d_tracks: Rc<VecModel<Row>>,
    d_shelves: Rc<VecModel<Shelf>>,
    d_items: Vec<Rc<VecModel<Card>>>,
    queue: Rc<VecModel<Row>>,
    p_big_key: String,
    meta_wanted: Vec<String>,
    meta_asked: HashSet<String>,
    meta_timer: Rc<slint::Timer>,
    card_px: u32,
    card_timer: Rc<slint::Timer>,
    last_search: Option<(String, std::time::Instant)>,
    library_data: Vec<CardD>,
    my_playlists: Rc<VecModel<Card>>,
    my_lists: Vec<CardD>,
    save_items: Rc<VecModel<SaveItem>>,
    save_in: HashMap<String, HashSet<String>>,
    save_track: String,
    save_list: bool,
    d_banner_src: String,
    d_banner_wh: (u32, u32),
    d_banner_key: String,
    banner_timer: Rc<slint::Timer>,
    banners: HashMap<String, String>,
    devices: Rc<VecModel<Device>>,
    save_local: HashMap<String, bool>,
    gone: HashMap<String, Vec<Gone>>,
    liked: HashMap<String, bool>,
    lib_offline: HashMap<String, bool>,
    d_data: Vec<RowD>,
    d_view: Vec<usize>,
    future: Vec<Page>,
    avatar_key: String,
    p_vis_key: String,
    p_np_key: String,
    np_px: u32,
    np_timer: Rc<slint::Timer>,
    ad_muted: bool,
    p_vis_src: String,
    stale_uri: String,
    stale_tries: u8,
    vol_local: Option<Instant>,
    core_liked: Option<(String, bool)>,
    core_vol: bool,
    core_ctx: Option<String>,
    other_tries: u32,
    vis_thumb: Option<Image>,
    banner_key: String,
    next_key: String,
    next_title: String,
    next_src: String,
    next_uri: String,
    next_links: Vec<(String, String)>,
    next_album: String,
    next_artist: String,
    vis_px: u32,
    vis_side: u32,
    halo_key: (u32, u32, u32, u32),
    skipped: bool,
    bg_key: String,
    disc_key: String,
    bg_size: (u32, u32),
    vis_on: bool,
    canvas: CanvasSt,
    vis_timer: Rc<slint::Timer>,
    toast_timer: Rc<slint::Timer>,
    fresh_timer: Rc<slint::Timer>,
    imgs: HashMap<String, Image>,
    pending: HashSet<String>,
    img_tx: images::Queue,
    imgs_order: std::collections::VecDeque<String>,
    imgs_bytes: usize,
    colors: HashMap<String, ([u8; 3], Option<[u8; 3]>)>,
    data: data::DataTx,
    smtc: Sender<smtc::Cmd>,
    eng: Sender<engine::EngReq>,
    page: Page,
    history: Vec<Page>,
    d_uri: String,
    d_key: String,
    d_ctx: String,
    d_uris: Vec<String>,
    p_key: String,
    p_redo: bool,
    now: Option<smtc::Now>,
    stuck: Option<(Option<f64>, String)>,
    lib_filter: String,
    ready_once: bool,
    home_loaded: bool,
    home_at: Option<Instant>,
    home_retry: slint::Timer,
    home_fails: u32,
    lib_fails: Option<(u32, Instant)>,
    img_failed: HashMap<String, u32>,
    img_retry: slint::Timer,
    imp: import_ui::ImpSt,
    ed: edit::EdSt,
    recs: Vec<RowD>,
    recs_m: Rc<VecModel<Row>>,
    recs_for: String,
    recs_seen: Vec<String>,
    recs_busy: bool,
    recs_asked: bool,
    recs_added_at: Option<(usize, std::time::Instant)>,
}

struct CanvasSt {
    tx: Sender<canvas::Cmd>,
    urls: HashMap<String, (String, bool)>,
    asked: String,
    key: String,
    gen: u64,
    shown: u64,
    front_b: bool,
    pip: bool,
    paused: bool,
    timer: Rc<slint::Timer>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> R {
    ST.with(|s| f(s.borrow_mut().as_mut().expect("состояние")))
}

fn try_with<R>(f: impl FnOnce(&mut St) -> R) -> Option<R> {
    ST.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn to_image(r: images::Rgba) -> Image {
    if r.px.chunks_exact(4).all(|p| p[3] == 255) {
        let mut b = SharedPixelBuffer::<slint::Rgb8Pixel>::new(r.w, r.h);
        for (d, p) in b.make_mut_bytes().chunks_exact_mut(3).zip(r.px.chunks_exact(4)) {
            d.copy_from_slice(&p[..3]);
        }
        return Image::from_rgb8(b);
    }
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&r.px, r.w, r.h))
}

fn img_for(st: &St, src: &str, px: u32) -> (String, Option<Image>) {
    if src.is_empty() {
        return (String::new(), None);
    }
    let key = format!("{px}|{src}");
    let img = st.imgs.get(&key).cloned();
    (key, img)
}

fn want(st: &mut St, key: &str) {
    if key.is_empty() || st.imgs.contains_key(key) || !st.pending.insert(key.to_string()) {
        return;
    }
    let Some((size, src)) = key.split_once('|') else { return };
    let (size, ambient) = match (size.strip_suffix('b'), size.strip_suffix('d')) {
        (Some(s), _) => (s, 1u8),
        (_, Some(s)) => (s, 2u8),
        _ => (size, 0u8),
    };
    let (size, circle) = match size.strip_suffix('o') {
        Some(s) => (s, true),
        None => (size, false),
    };
    let (w, h) = size.split_once('x').unwrap_or((size, "0"));
    let ph = |v: &str| (v.parse::<f32>().unwrap_or(0.0) * st.scale).round() as u32;
    let px = if w.is_empty() { 64 } else { ph(w).max(1) };
    st.img_tx.send(images::Job { key: key.to_string(), src: src.to_string(), px, h: ph(h), circle, ambient, gen: images::GEN.load(Ordering::Relaxed) });
}

fn card(st: &St, c: &CardD, px: u32) -> Card {
    let (key, img) = img_for(st, &c.img, px);
    Card {
        uri: c.uri.as_str().into(),
        title: c.title.as_str().into(),
        subtitle: c.subtitle.as_str().into(),
        has_image: img.is_some(),
        image: img.unwrap_or_default(),
        round: c.round,
        key: key.into(),
        pinned: c.pinned,
        offline: c.offline,
        links: name_links(&c.links),
        kind: card_kind(c).into(),
        own: c.own || st.ed.own.contains(&c.uri),
        liked: if c.uri.starts_with("spotify:track:") { liked_of(st, &c.uri) } else { -1 },
    }
}

fn card_kind(c: &CardD) -> &str {
    if c.links.is_empty() {
        return "";
    }
    let names = c.links.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
    c.subtitle.strip_suffix(names.as_str()).and_then(|p| p.strip_suffix(", ")).unwrap_or("")
}

#[cfg(test)]
mod card_kind_tests {
    use super::*;

    fn cd(sub: &str, names: &[&str]) -> CardD {
        CardD { subtitle: sub.into(), links: names.iter().map(|n| (n.to_string(), format!("spotify:artist:{n}"))).collect(), ..Default::default() }
    }

    #[test]
    fn kind_before_artists() {
        assert_eq!(card_kind(&cd("Сингл, Pouya", &["Pouya"])), "Сингл");
        assert_eq!(card_kind(&cd("Альбом, Downfvll, Kordhell", &["Downfvll", "Kordhell"])), "Альбом");
    }

    #[test]
    fn no_kind() {
        assert_eq!(card_kind(&cd("Downfvll", &["Downfvll"])), "");
        assert_eq!(card_kind(&cd("Сингл", &[])), "");
        assert_eq!(card_kind(&cd("Сингл, Другой", &["Pouya"])), "");
    }
}

fn row(st: &St, r: &RowD, n: usize, px: u32) -> Row {
    let (key, img) = img_for(st, &r.img, px);
    let (by_key, by_img) = img_for(st, &r.by_img, PX_BY);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let camelot_color = (!r.camelot.is_empty()).then(|| hex_color(&r.camelot_color)).flatten();
    Row {
        uri: r.uri.as_str().into(),
        n: n as i32,
        title: r.title.as_str().into(),
        artists: r.artists.as_str().into(),
        album: r.album.as_str().into(),
        duration: r.duration.as_str().into(),
        has_image: img.is_some(),
        image: img.unwrap_or_default(),
        key: key.into(),
        album_uri: r.album_uri.as_str().into(),
        artist_uri: r.artist_uri.as_str().into(),
        links: name_links(&r.links),
        liked: liked_of(st, &r.uri),
        added: data::added_text(r.added, now).into(),
        by: r.by.as_str().into(),
        by_uri: r.by_uri.as_str().into(),
        by_has: by_img.is_some(),
        by_image: by_img.unwrap_or_default(),
        by_key: by_key.into(),
        plays: r.plays.as_str().into(),
        bpm: if r.bpm > 0 { r.bpm.to_string().into() } else { Default::default() },
        camelot: if camelot_color.is_some() { r.camelot.as_str().into() } else { Default::default() },
        camelot_color: camelot_color.unwrap_or_default(),
    }
}

fn hex_color(c: &str) -> Option<slint::Color> {
    let h = c.strip_prefix('#').filter(|h| h.len() == 6)?;
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn camelot_rank(c: &str) -> (u32, char) {
    let n = c.trim_end_matches(['A', 'B']).parse().unwrap_or(0);
    (n, c.chars().last().unwrap_or(' '))
}

fn liked_of(st: &St, uri: &str) -> i32 {
    match st.liked.get(uri) {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    }
}

fn patch_liked(st: &St, uri: Option<&str>) {
    for m in [&st.s_tracks, &st.d_tracks] {
        for i in 0..m.row_count() {
            let Some(mut r) = m.row_data(i) else { continue };
            if uri.is_some_and(|u| r.uri.as_str() != u) {
                continue;
            }
            let v = liked_of(st, r.uri.as_str());
            if r.liked != v {
                r.liked = v;
                m.set_row_data(i, r);
            }
        }
    }
    let cards = [&st.recent_m, &st.tiles, &st.section].into_iter().cloned().chain(st.home_items.iter().cloned()).chain(st.s_items.iter().cloned()).chain(st.d_items.iter().cloned());
    for m in cards {
        for i in 0..m.row_count() {
            let Some(mut c) = m.row_data(i) else { continue };
            if !c.uri.starts_with("spotify:track:") || uri.is_some_and(|u| c.uri.as_str() != u) {
                continue;
            }
            let v = liked_of(st, c.uri.as_str());
            if c.liked != v {
                c.liked = v;
                m.set_row_data(i, c);
            }
        }
    }
}

fn name_links(v: &[(String, String)]) -> ModelRc<NameLink> {
    let mut pre = String::new();
    let mut out = Vec::with_capacity(v.len());
    for (n, u) in v {
        out.push(NameLink { name: n.as_str().into(), uri: u.as_str().into(), pre: pre.as_str().into() });
        pre.push_str(n);
        pre.push_str(", ");
    }
    ModelRc::new(VecModel::from(out))
}

fn shelves(st: &St, v: &[ShelfD], limit: usize) -> (Vec<Shelf>, Vec<Rc<VecModel<Card>>>) {
    let mut out = Vec::new();
    let mut models = Vec::new();
    for (i, s) in v.iter().enumerate() {
        let cards: Vec<Card> = if s.spot {
            s.items.iter().take(1).map(|c| card(st, c, st.card_px + SPOT_EXTRA)).chain(s.head.iter().map(|h| card(st, h, PX_SPOT_HEAD))).collect()
        } else {
            s.items.iter().take(limit).map(|c| card(st, c, st.card_px)).collect()
        };
        let m = Rc::new(VecModel::from(cards));
        let beside = i > 0 && v[i - 1].spot && !s.spot;
        out.push(Shelf {
            title: s.title.as_str().into(),
            items: ModelRc::from(m.clone()),
            idx: i as i32,
            spot: s.spot,
            has_head: s.spot && s.head.is_some(),
            over: s.over.as_str().into(),
            beside,
        });
        models.push(m);
    }
    (out, models)
}

fn card_px_for(content_w: f32) -> u32 {
    let inner = (content_w - 24.0).max(200.0);
    let nominal = (PX_CARD + 24) as f32;
    let cols = (inner / nominal).round().max(2.0);
    ((inner / cols).floor() - 24.0).clamp(120.0, 240.0) as u32
}

fn set_card_px(st: &mut St, px: u32) {
    if st.card_px == px {
        return;
    }
    let old = format!("{}|", st.card_px);
    let old_spot = format!("{}|", st.card_px + SPOT_EXTRA);
    st.card_px = px;
    if let Some(u) = st.ui.upgrade() {
        u.global::<Store>().set_card_px(px as f32);
    }
    let (on_home, on_search, on_detail, on_section) =
        (matches!(st.page, Page::Home), matches!(st.page, Page::Search), matches!(st.page, Page::Detail(_)), matches!(st.page, Page::Section(_)));
    let models: Vec<(Rc<VecModel<Card>>, bool)> = std::iter::once((st.section.clone(), on_section))
        .chain(st.home_items.iter().map(|m| (m.clone(), on_home)))
        .chain(st.s_items.iter().map(|m| (m.clone(), on_search)))
        .chain(std::iter::once((st.recent_m.clone(), on_search)))
        .chain(st.d_items.iter().map(|m| (m.clone(), on_detail)))
        .collect();
    for (m, shown) in models {
        for i in 0..m.row_count() {
            let Some(mut c) = m.row_data(i) else { continue };
            let (src, n) = match (c.key.as_str().strip_prefix(old.as_str()), c.key.as_str().strip_prefix(old_spot.as_str())) {
                (Some(s), _) => (s, px),
                (_, Some(s)) => (s, px + SPOT_EXTRA),
                _ => continue,
            };
            let key = format!("{n}|{src}");
            if let Some(img) = st.imgs.get(&key).cloned() {
                c.has_image = true;
                c.image = img;
            } else if !shown {
                c.has_image = false;
                c.image = Image::default();
            }
            c.key = key.into();
            m.set_row_data(i, c);
        }
    }
}

fn recent_note(st: &mut St, uri: &str) {
    if st.page != Page::Search {
        return;
    }
    let typed = st.ui.upgrade().is_some_and(|u| !u.global::<Store>().get_query().trim().is_empty());
    if !typed {
        return;
    }
    let Some(it) = st.s_found.iter().find(|x| x.uri == uri).cloned() else { return };
    recent::note(&mut st.recent, it);
    recent::save(&st.recent);
    recent_show(st);
}

fn recent_show(st: &St) {
    let cards: Vec<Card> = st.recent.iter().map(|it| card(st, &it.card(), st.card_px)).collect();
    st.recent_m.set_vec(cards);
}

fn patch_cards(m: &VecModel<Card>, key: &str, img: &Image) {
    for i in 0..m.row_count() {
        if let Some(mut c) = m.row_data(i) {
            if c.key == key {
                c.image = img.clone();
                c.has_image = true;
                m.set_row_data(i, c);
            }
        }
    }
}

fn patch_rows(m: &VecModel<Row>, key: &str, img: &Image) {
    for i in 0..m.row_count() {
        patch_row(m, i, key, img);
    }
}

fn patch_row(m: &VecModel<Row>, i: usize, key: &str, img: &Image) {
    let Some(mut r) = m.row_data(i) else { return };
    if r.key == key {
        r.image = img.clone();
        r.has_image = true;
    } else if r.by_key == key {
        r.by_image = img.clone();
        r.by_has = true;
    } else {
        return;
    }
    m.set_row_data(i, r);
}

fn keep_images(old: Row, new: &mut Row) {
    if !new.has_image && old.has_image && old.key == new.key {
        new.image = old.image;
        new.has_image = true;
    }
    if !new.by_has && old.by_has && old.by_key == new.by_key {
        new.by_image = old.by_image;
        new.by_has = true;
    }
}

fn put_row(m: &VecModel<Row>, i: usize, mut r: Row) {
    if (!r.has_image && !r.key.is_empty()) || (!r.by_has && !r.by_key.is_empty()) {
        if let Some(old) = m.row_data(i) {
            keep_images(old, &mut r);
        }
    }
    m.set_row_data(i, r);
}

#[cfg(test)]
mod row_tests {
    use super::*;

    #[test]
    fn rows_of_page() {
        let d: Vec<RowD> = ["a", "b", "a", "c"].iter().map(|u| RowD { uri: u.to_string(), ..Default::default() }).collect();
        assert_eq!(view_rows(&d, &[3, 2, 0], |r| r.uri == "a"), [1, 2]);
        assert!(view_rows(&d, &[9], |_| true).is_empty());
    }

    #[test]
    fn image_stays() {
        let img = || Image::from_rgb8(SharedPixelBuffer::<slint::Rgb8Pixel>::new(4, 4));
        let old = || Row { key: "40|x".into(), has_image: true, image: img(), ..Default::default() };
        let m = VecModel::from(vec![old(), old()]);
        put_row(&m, 0, Row { key: "40|x".into(), title: "новое".into(), ..Default::default() });
        put_row(&m, 1, Row { key: "40|y".into(), ..Default::default() });
        let (a, b) = (m.row_data(0).unwrap(), m.row_data(1).unwrap());
        assert!(a.has_image && a.title == "новое" && !b.has_image);
        patch_row(&m, 1, "40|y", &img());
        assert!(m.row_data(1).unwrap().has_image);
    }
}

fn view_rows(data: &[RowD], view: &[usize], ok: impl Fn(&RowD) -> bool) -> Vec<usize> {
    view.iter().enumerate().filter(|(_, &k)| data.get(k).is_some_and(&ok)).map(|(i, _)| i).collect()
}

const IMGS_BUDGET: usize = 36 << 20;

fn img_bytes(i: &Image) -> usize {
    let s = i.size();
    let bpp = if i.to_rgb8().is_some() { 3 } else { 4 };
    s.width as usize * s.height as usize * bpp
}

fn img_later(st: &mut St, key: &str) {
    const TRIES: u32 = 4;
    if st.img_failed.len() > 1000 {
        st.img_failed.clear();
    }
    let n = st.img_failed.entry(key.to_string()).or_insert(0);
    *n += 1;
    let n = *n;
    if n > TRIES || st.img_retry.running() {
        return;
    }
    st.img_retry.start(slint::TimerMode::SingleShot, Duration::from_secs(15 << n), || {
        with(|st| {
            let keys: Vec<String> = st.img_failed.iter().filter(|(_, n)| **n <= TRIES).map(|(k, _)| k.clone()).collect();
            for k in keys {
                want(st, &k);
            }
        })
    });
}

fn image_arrived(d: images::Done) {
    with(|st| {
        st.pending.remove(&d.key);
        if d.gen != images::GEN.load(Ordering::Relaxed) {
            want(st, &d.key);
            return;
        }
        let (wait, load) = (d.t[0] / 1000, (d.t[1] + d.t[2] + d.t[3]) / 1000);
        if d.img.is_none() {
            log(&format!("картинка не получена ({}): {}", if d.net { "сеть" } else { "диск" }, d.key));
            if st.bg_key == d.key {
                st.bg_key.clear();
            }
            if st.disc_key == d.key {
                st.disc_key.clear();
            }
            pip::failed(&d.key);
            if d.net {
                img_later(st, &d.key);
            }
        } else if wait + load > 2000 {
            log(&format!("картинка {} мс в очереди, {} мс загрузка ({}): {}", wait, load, if d.net { "сеть" } else { "диск" }, d.key));
        }
        let Some(r) = d.img else { return };
        st.img_failed.remove(&d.key);
        let image = to_image(r);
        let add = img_bytes(&image);
        while st.imgs.len() >= 600 || (st.imgs_bytes + add > IMGS_BUDGET && !st.imgs.is_empty()) {
            match st.imgs_order.pop_front() {
                Some(k) => {
                    if let Some(old) = st.imgs.remove(&k) {
                        st.imgs_bytes = st.imgs_bytes.saturating_sub(img_bytes(&old));
                    }
                    st.colors.remove(&k);
                }
                None => {
                    st.imgs.clear();
                    st.imgs_bytes = 0;
                    st.colors.clear();
                    break;
                }
            }
        }
        match st.imgs.insert(d.key.clone(), image.clone()) {
            None => {
                st.imgs_order.push_back(d.key.clone());
                st.imgs_bytes += add;
            }
            Some(old) => st.imgs_bytes = (st.imgs_bytes + add).saturating_sub(img_bytes(&old)),
        }
        st.colors.insert(d.key.clone(), (d.avg, d.accent));
        let key = d.key.as_str();
        for m in [&st.library, &st.tiles, &st.section] {
            patch_cards(m, key, &image);
        }
        for i in 0..st.save_items.row_count() {
            if let Some(mut it) = st.save_items.row_data(i) {
                if it.key.as_str() == key && !it.has_image {
                    it.image = image.clone();
                    it.has_image = true;
                    st.save_items.set_row_data(i, it);
                }
            }
        }
        for m in st.home_items.iter().chain(st.s_items.iter()).chain(st.d_items.iter()).chain(std::iter::once(&st.recent_m)) {
            patch_cards(m, key, &image);
        }
        for m in [&st.s_tracks, &st.queue, &st.recs_m] {
            patch_rows(m, key, &image);
        }
        if let Some((_, src)) = key.split_once('|').filter(|(n, _)| [PX_ROW, PX_BY].iter().any(|p| n.parse() == Ok(*p))) {
            for i in view_rows(&st.d_data, &st.d_view, |r| r.img == src || r.by_img == src) {
                patch_row(&st.d_tracks, i, key, &image);
            }
        }
        if let Some(u) = st.ui.upgrade() {
            let s = u.global::<Store>();
            if st.d_key == key {
                s.set_d_image(image.clone());
                s.set_d_has_image(true);
                if st.d_banner_src.is_empty() || !s.get_d_banner_ready() {
                    s.set_d_color(header_color(d.avg));
                }
            }
            if st.p_key == key && (st.p_redo || !s.get_p_has_cover()) {
                s.set_p_cover(image.clone());
                s.set_p_has_cover(true);
            }
            if st.p_big_key == key && (st.p_redo || !s.get_p_has_big()) {
                s.set_p_big(image.clone());
                s.set_p_has_big(true);
                cover_color(&u, Some((d.avg, d.accent)));
                sync_vis(st);
                vis_halo(st);
            }
            if st.d_banner_key == key {
                s.set_d_banner(image.clone());
                s.set_d_has_banner(true);
                s.set_d_banner_ready(true);
                s.set_d_color(header_color(d.avg));
            }
            if st.banner_key == key {
                let v = u.global::<VisStore>();
                v.set_a_banner(image.clone());
                v.set_a_has_banner(true);
            }
            if st.p_np_key == key {
                let v = u.global::<VisStore>();
                v.set_np_cover(image.clone());
                v.set_np_has_cover(true);
            }
            if st.next_key == key {
                let v = u.global::<VisStore>();
                v.set_next_cover(image.clone());
                v.set_next_has_cover(true);
            }
            if st.avatar_key == key {
                s.set_me_avatar(image.clone());
                s.set_me_has_avatar(true);
            }
            if st.bg_key == key {
                if let Some(u) = st.ui.upgrade() {
                    bg_put(&u.global::<VisStore>(), image.clone());
                }
            }
            if st.disc_key == key {
                if let Some(u) = st.ui.upgrade() {
                    disc_put(&u.global::<VisStore>(), image.clone());
                }
            }
            if st.p_vis_key == key || st.p_big_key == key {
                sync_vis(st);
                vis_halo(st);
            }
            pip::arrived(key, &image);
        }
    });
}

fn vis_accent_of(c: Option<[u8; 3]>) -> (Color, Color) {
    let Some(avg) = c else { return (Color::from_rgb_u8(0x35, 0xb6, 0xff), Color::from_rgb_u8(0x8d, 0xf0, 0xff)) };
    let [r, g, b] = avg.map(|c| c as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    if mx <= 0.0 || d / mx < 0.18 {
        return (Color::from_rgb_u8(0xd9, 0xde, 0xe4), Color::from_rgb_u8(0xff, 0xff, 0xff));
    }
    let h = if mx == r { ((g - b) / d).rem_euclid(6.0) } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } * 60.0;
    let hsv = |h: f32, s: f32, v: f32| {
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let (r, g, b) = match (h / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Color::from_rgb_u8(((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
    };
    (hsv(h, 0.78, 1.0), hsv(h, 0.38, 1.0))
}

fn cover_color(u: &AppWindow, c: Option<([u8; 3], Option<[u8; 3]>)>) {
    thread_local! {
        static LAST: std::cell::Cell<Option<([u8; 3], Option<[u8; 3]>)>> = const { std::cell::Cell::new(None) };
    }
    if c.is_some() {
        LAST.set(c);
    }
    let s = u.global::<Store>();
    match LAST.get().filter(|_| u.global::<Theme>().get_follow()) {
        Some((avg, accent)) => {
            s.set_p_color(header_color(avg));
            s.set_win_tint(win_tint(avg));
            theme_to(u, None, Some(header_color(avg)));
            set_vis_accent(u, accent.or(Some(avg)));
        }
        None => {
            let tone = Color::from_rgb_u8(0x1d, 0x3a, 0x52);
            s.set_p_color(tone);
            s.set_win_tint(Color::from_rgb_u8(0x07, 0x09, 0x0d));
            theme_to(u, None, Some(tone));
            set_vis_accent(u, None);
        }
    }
}

fn set_vis_accent(u: &AppWindow, c: Option<[u8; 3]>) {
    let (a, b) = vis_accent_of(c);
    let v = u.global::<VisStore>();
    v.set_accent(a);
    v.set_accent2(b);
    theme_to(u, Some((a, b)), None);
    let l = u.global::<LogoStore>();
    l.set_a1(a);
    l.set_a2(b);
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    if logo::set_wave((rgb(a), rgb(b))) {
        logo::update_window(u.window());
        logo::update_tray();
    }
}

fn theme_to(u: &AppWindow, acc: Option<(Color, Color)>, tone: Option<Color>) {
    thread_local! {
        static TW: (slint::Timer, std::cell::RefCell<Option<(std::time::Instant, [Color; 3], [Color; 3])>>) = (slint::Timer::default(), std::cell::RefCell::new(None));
    }
    let t = u.global::<Theme>();
    let from = [t.get_track1(), t.get_track2(), t.get_tone()];
    let to = [acc.map(|x| x.0).unwrap_or(from[0]), acc.map(|x| x.1).unwrap_or(from[1]), tone.unwrap_or(from[2])];
    TW.with(|(timer, st)| {
        let to = match st.borrow().as_ref() {
            Some((_, _, old)) => [acc.map(|x| x.0).unwrap_or(old[0]), acc.map(|x| x.1).unwrap_or(old[1]), tone.unwrap_or(old[2])],
            None => to,
        };
        *st.borrow_mut() = Some((std::time::Instant::now(), from, to));
        let w = u.as_weak();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(u) = w.upgrade() else { return };
            TW.with(|(timer, st)| {
                let Some((t0, a, b)) = *st.borrow() else { return };
                let k: f32 = (t0.elapsed().as_secs_f32() / 0.45).min(1.0);
                let k = 1.0 - (1.0 - k).powi(3);
                let mix = |x: Color, y: Color| {
                    let l = |p: u8, q: u8| (p as f32 + (q as f32 - p as f32) * k).round() as u8;
                    Color::from_rgb_u8(l(x.red(), y.red()), l(x.green(), y.green()), l(x.blue(), y.blue()))
                };
                let th = u.global::<Theme>();
                th.set_track1(mix(a[0], b[0]));
                th.set_track2(mix(a[1], b[1]));
                th.set_tone(mix(a[2], b[2]));
                if k >= 1.0 {
                    timer.stop();
                    *st.borrow_mut() = None;
                }
            });
        });
    });
}

fn header_color(avg: [u8; 3]) -> Color {
    let [r, g, b] = avg.map(|c| c as f32);
    let mean = (r + g + b) / 3.0;
    let sat = |c: f32| (mean + (c - mean) * 1.25).clamp(0.0, 255.0);
    let (r, g, b) = (sat(r), sat(g), sat(b));
    let l = r.max(g).max(b).max(1.0);
    let k = (120.0 / l).min(1.0);
    let brand = [29.0f32, 58.0, 82.0];
    let mix = |c: f32, i: usize| (c * k * 0.66 + brand[i] * 0.34) as u8;
    Color::from_rgb_u8(mix(r, 0), mix(g, 1), mix(b, 2))
}

fn lang_index(code: &str) -> Option<usize> {
    if code == "ru" {
        Some(0)
    } else {
        i18n::index_of(code).filter(|&i| i > 0)
    }
}

fn relang(st: &mut St) {
    TRAY_ITEMS.with(|t| {
        let t = t.borrow();
        for (item, text) in t.iter().zip([tr!("Открыть Hyperion"), tr!("Открыть обычный Spotify"), tr!("Выход")]) {
            item.set_text(text);
        }
    });
    pip_menu(pip::is_open());
    thumbbar::refresh(frame::main_hwnd());
    if let Some(u) = st.ui.upgrade() {
        let s = u.global::<Store>();
        s.set_greeting(greeting().into());
        update_memory(&s);
        let q = s.get_query().trim().to_string();
        if !q.is_empty() {
            let _ = st.data.send(Req::Search(q));
        }
    }
    let _ = st.data.send(Req::Relang);
    let _ = st.data.send(Req::Library(st.lib_filter.clone()));
    if st.lib_filter != "playlist" {
        let _ = st.data.send(Req::Library("playlist".into()));
    }
    if st.home_loaded {
        let _ = st.data.send(Req::Home);
    }
    let _ = st.data.send(Req::Profile);
    st.d_uri.clear();
    if let Page::Detail(uri) = st.page.clone() {
        show_page(st, Page::Detail(uri));
    }
}

fn set_page(st: &mut St, p: Page) {
    if st.page != p {
        st.history.push(st.page.clone());
        if st.history.len() > 50 {
            st.history.remove(0);
        }
        st.future.clear();
    }
    show_page(st, p);
}

fn rebuild_library(st: &St) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    let q = s.get_lib_query().to_lowercase();
    let sort = s.get_lib_sort().to_string();
    let mut items: Vec<&CardD> = st
        .library_data
        .iter()
        .filter(|c| q.is_empty() || c.title.to_lowercase().contains(&q) || c.subtitle.to_lowercase().contains(&q))
        .collect();
    let liked = |c: &CardD| c.uri == data::LIKED;
    items.sort_by(|a, b| {
        (liked(b), b.pinned).cmp(&(liked(a), a.pinned)).then_with(|| match sort.as_str() {
            "added" => b.added.cmp(&a.added),
            "alpha" => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            "owner" => a.owner.to_lowercase().cmp(&b.owner.to_lowercase()).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())),
            _ => a.rank.cmp(&b.rank),
        })
    });
    let cards: Vec<Card> = items.into_iter().map(|c| card(st, c, PX_LIB)).collect();
    let old: Vec<Card> = (0..st.library.row_count()).filter_map(|i| st.library.row_data(i)).collect();
    if old.len() != cards.len() || old.iter().zip(&cards).any(|(a, b)| a.uri != b.uri) {
        st.library.set_vec(cards);
        return;
    }
    for (i, (a, mut c)) in old.into_iter().zip(cards).enumerate() {
        if !c.has_image && a.has_image && a.key == c.key {
            c.image = a.image;
            c.has_image = true;
        }
        st.library.set_row_data(i, c);
    }
}

fn same_cards(a: &[CardD], b: &[CardD]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| *x == CardD { played: x.played, ..y.clone() })
}

#[cfg(test)]
mod same_cards_tests {
    use super::*;

    #[test]
    fn played_does_not_count() {
        let c = |uri: &str, title: &str, played: i64| CardD { uri: uri.into(), title: title.into(), played, ..Default::default() };
        let a = [c("1", "a", 5), c("2", "b", 6)];
        assert!(same_cards(&a, &[c("1", "a", 7), c("2", "b", 6)]));
        assert!(!same_cards(&a, &[c("2", "b", 6), c("1", "a", 5)]));
        assert!(!same_cards(&a, &[c("1", "a", 5), c("2", "новое", 6)]));
        assert!(!same_cards(&a, &a[..1]));
    }
}

fn rebuild_detail(st: &mut St) {
    rebuild_detail_in(st, false);
}

fn rebuild_detail_in(st: &mut St, keep: bool) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    let q = s.get_d_query().to_lowercase();
    let sort = s.get_d_sort().to_string();
    let mut view: Vec<usize> = (0..st.d_data.len())
        .filter(|&i| {
            let r = &st.d_data[i];
            q.is_empty() || r.title.to_lowercase().contains(&q) || r.artists.to_lowercase().contains(&q) || r.album.to_lowercase().contains(&q)
        })
        .collect();
    let secs = |d: &str| d.split_once(':').map(|(m, s)| m.parse::<u32>().unwrap_or(0) * 60 + s.parse::<u32>().unwrap_or(0)).unwrap_or(0);
    match sort.as_str() {
        "title" => view.sort_by_key(|&i| st.d_data[i].title.to_lowercase()),
        "artist" => view.sort_by_key(|&i| st.d_data[i].artists.to_lowercase()),
        "album" => view.sort_by_key(|&i| st.d_data[i].album.to_lowercase()),
        "duration" => view.sort_by_key(|&i| secs(&st.d_data[i].duration)),
        "added" => view.sort_by_key(|&i| st.d_data[i].added),
        "by" => view.sort_by_key(|&i| st.d_data[i].by.to_lowercase()),
        "plays" => view.sort_by_key(|&i| st.d_data[i].plays.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap_or(0)),
        "bpm" => view.sort_by_key(|&i| st.d_data[i].bpm),
        "key" => view.sort_by_key(|&i| camelot_rank(&st.d_data[i].camelot)),
        _ => {}
    }
    if sort != "custom" && s.get_d_rev() {
        view.reverse();
    }
    let rows: Vec<Row> = view.iter().map(|&i| row(st, &st.d_data[i], i + 1, PX_ROW)).collect();
    st.d_view = view;
    if st.d_tracks.row_count() == rows.len() || (keep && rows.len() < st.d_tracks.row_count()) {
        let n = rows.len();
        for (i, r) in rows.into_iter().enumerate() {
            put_row(&st.d_tracks, i, r);
        }
        while st.d_tracks.row_count() > n {
            st.d_tracks.remove(st.d_tracks.row_count() - 1);
        }
    } else {
        st.d_tracks.set_vec(rows);
    }
}

fn drop_rows(st: &mut St, gone: impl Fn(&RowD) -> bool) {
    let before = st.d_data.len();
    st.d_data.retain(|r| !gone(r));
    if st.d_data.len() != before {
        st.d_uris = st.d_data.iter().map(|t| t.uri.clone()).collect();
        rebuild_detail_in(st, true);
    }
}

const RECS_SHOWN: usize = 10;

fn recs_reset(st: &mut St) {
    st.recs.clear();
    st.recs_for.clear();
    st.recs_seen.clear();
    st.recs_busy = false;
    st.recs_asked = false;
    st.recs_m.set_vec(Vec::new());
}

fn recs_want(st: &mut St, d: &data::DetailD) {
    if !d.own || !d.uri.starts_with("spotify:playlist:") || d.tracks.is_empty() || st.recs_for == d.uri {
        return;
    }
    recs_reset(st);
    st.recs_for = d.uri.clone();
    recs_fill(st);
}

fn recs_fill(st: &mut St) {
    if st.recs_for.is_empty() || st.recs_busy || st.recs.len() >= RECS_SHOWN * 2 {
        return;
    }
    let count = (RECS_SHOWN * 2).min(RECS_SHOWN * 3 - st.recs.len());
    let first = !st.recs_asked;
    st.recs_asked = true;
    st.recs_busy = true;
    let skip = if first { Vec::new() } else { st.recs_seen.clone() };
    let _ = st.data.send(Req::Recs { playlist: st.recs_for.clone(), skip, count, first });
}

fn recs_show(st: &St) {
    let rows: Vec<Row> = st.recs.iter().take(RECS_SHOWN).enumerate().map(|(i, r)| row(st, r, i + 1, PX_ROW)).collect();
    if st.recs_m.row_count() == rows.len() {
        for (i, r) in rows.into_iter().enumerate() {
            put_row(&st.recs_m, i, r);
        }
    } else {
        st.recs_m.set_vec(rows);
    }
}

fn recs_arrived(st: &mut St, playlist: &str, rows: Vec<RowD>, asked: usize) {
    if playlist != st.recs_for {
        return;
    }
    st.recs_busy = false;
    let rows: Vec<RowD> = rows.into_iter().filter(|r| !st.recs.iter().any(|x| x.uri == r.uri) && !st.d_uris.contains(&r.uri)).collect();
    if rows.len() < asked && !st.recs_seen.is_empty() {
        st.recs_seen.clear();
    } else {
        st.recs_seen.extend(rows.iter().map(|r| r.uri.clone()));
    }
    let more = !rows.is_empty();
    st.recs.extend(rows);
    recs_show(st);
    if more {
        recs_fill(st);
    }
}

fn push_row(st: &mut St, r: RowD) {
    let n = st.d_data.len();
    st.d_data.push(r.clone());
    st.d_uris.push(r.uri.clone());
    let plain = st.ui.upgrade().is_some_and(|u| {
        let s = u.global::<Store>();
        s.get_d_sort() == "custom" && s.get_d_query().is_empty()
    });
    if plain && st.d_view.len() == n {
        st.d_view.push(n);
        st.d_tracks.push(row(st, &r, n + 1, PX_ROW));
    } else {
        rebuild_detail(st);
    }
}

fn rec_add(st: &mut St, i: usize) {
    if i >= st.recs.len().min(RECS_SHOWN) || st.recs_for.is_empty() {
        return;
    }
    if st.recs_added_at.is_some_and(|(j, t)| j == i && t.elapsed() < Duration::from_millis(500)) {
        return;
    }
    st.recs_added_at = Some((i, std::time::Instant::now()));
    let mut r = st.recs.remove(i);
    r.added = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let playlist = st.recs_for.clone();
    if let Some(v) = st.gone.get_mut(&playlist) {
        v.retain(|g| g.track != r.uri);
        if v.is_empty() {
            st.gone.remove(&playlist);
        }
    }
    st.save_in.entry(r.uri.clone()).or_default().insert(playlist.clone());
    if st.d_uri == playlist {
        push_row(st, r.clone());
    }
    let _ = st.data.send(Req::RecAdd { playlist, row: r });
    recs_show(st);
    recs_fill(st);
}

fn rec_added(st: &mut St, playlist: &str, r: RowD, ok: bool) {
    let open = st.d_uri == playlist;
    if ok {
        if open && !st.d_data.iter().any(|t| t.uri == r.uri) {
            push_row(st, r);
        }
        return;
    }
    if let Some(l) = st.save_in.get_mut(&r.uri) {
        l.remove(playlist);
    }
    if open {
        if let Some(i) = st.d_data.iter().rposition(|t| t.uri == r.uri) {
            st.d_data.remove(i);
            st.d_uris = st.d_data.iter().map(|t| t.uri.clone()).collect();
            rebuild_detail_in(st, true);
        }
    }
    if st.recs_for == playlist && !st.recs.iter().any(|t| t.uri == r.uri) {
        st.recs.insert(0, r);
        recs_show(st);
    }
}

struct Gone {
    track: String,
    keep: usize,
    pos: Option<usize>,
    done: bool,
    at: std::time::Instant,
}

const GONE_TTL: Duration = Duration::from_secs(600);

fn apply_gone(tracks: &mut Vec<RowD>, gone: &mut Vec<Gone>) {
    gone.retain_mut(|g| {
        if g.at.elapsed() > GONE_TTL {
            return false;
        }
        let at: Vec<usize> = tracks.iter().enumerate().filter(|(_, t)| t.uri == g.track).map(|(i, _)| i).collect();
        if at.len() <= g.keep {
            return !g.done;
        }
        let extra = at.len() - g.keep;
        let mut drop: Vec<usize> = g.pos.filter(|p| at.contains(p)).into_iter().collect();
        for &i in at.iter().rev() {
            if drop.len() >= extra {
                break;
            }
            if !drop.contains(&i) {
                drop.push(i);
            }
        }
        drop.sort_unstable();
        for i in drop.into_iter().rev() {
            tracks.remove(i);
        }
        true
    });
}

fn gone_note(st: &mut St, playlist: &str, track: &str, keep: usize, pos: Option<usize>) {
    st.gone.entry(playlist.to_string()).or_default().push(Gone { track: track.to_string(), keep, pos, done: false, at: std::time::Instant::now() });
}

fn gone_answer(st: &mut St, playlist: &str, track: &str, ok: bool) {
    let Some(v) = st.gone.get_mut(playlist) else { return };
    if let Some(i) = v.iter().position(|g| !g.done && g.track == track) {
        if ok {
            v[i].done = true;
            v[i].at = std::time::Instant::now();
        } else {
            v.remove(i);
        }
    }
    if v.is_empty() {
        st.gone.remove(playlist);
    }
}

#[cfg(test)]
mod gone_tests {
    use super::*;

    fn rows(v: &[&str]) -> Vec<RowD> {
        v.iter().map(|u| RowD { uri: u.to_string(), ..Default::default() }).collect()
    }
    fn uris(v: &[RowD]) -> Vec<&str> {
        v.iter().map(|r| r.uri.as_str()).collect()
    }
    fn g(track: &str, keep: usize, pos: Option<usize>, done: bool) -> Gone {
        Gone { track: track.into(), keep, pos, done, at: std::time::Instant::now() }
    }

    #[test]
    fn late_page_does_not_bring_row_back() {
        let mut gone = vec![g("x", 0, Some(1), false)];
        let mut t = rows(&["a", "x", "b"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["a", "b"]);
        assert_eq!(gone.len(), 1);
        let mut t = rows(&["a", "b"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(gone.len(), 1);
        gone[0].done = true;
        let mut t = rows(&["a", "x", "b"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["a", "b"]);
        assert_eq!(gone.len(), 1);
        let mut t = rows(&["a", "b"]);
        apply_gone(&mut t, &mut gone);
        assert!(gone.is_empty());
        let mut t = rows(&["a", "x", "b"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["a", "x", "b"]);
    }

    #[test]
    fn one_of_duplicates() {
        let mut gone = vec![g("x", 2, Some(2), true)];
        let mut t = rows(&["x", "a", "x", "b", "x"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["x", "a", "b", "x"]);
        assert_eq!(gone.len(), 1);
        let mut t = rows(&["x", "a", "b", "x"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["x", "a", "b", "x"]);
        assert!(gone.is_empty());
        let mut gone = vec![g("x", 0, None, false)];
        let mut t = rows(&["x", "a", "x"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["a"]);
    }

    #[test]
    fn expires() {
        let mut gone = vec![g("x", 0, None, true)];
        gone[0].at = std::time::Instant::now() - GONE_TTL - Duration::from_secs(1);
        let mut t = rows(&["x"]);
        apply_gone(&mut t, &mut gone);
        assert_eq!(uris(&t), ["x"]);
        assert!(gone.is_empty());
    }
}

fn known_card(st: &St, uri: &str) -> Option<Card> {
    let models = [&st.library, &st.tiles, &st.section].into_iter().cloned().chain(st.home_items.iter().cloned()).chain(st.s_items.iter().cloned()).chain(st.d_items.iter().cloned());
    for m in models {
        for i in 0..m.row_count() {
            if let Some(c) = m.row_data(i) {
                if c.uri == uri {
                    return Some(c);
                }
            }
        }
    }
    None
}

fn banner_set(st: &mut St, s: &Store, src: &str) {
    if src == st.d_banner_src {
        return;
    }
    st.d_banner_src = src.to_string();
    s.set_d_banner_on(!src.is_empty());
    s.set_d_banner_ready(false);
    st.banners.insert(st.d_uri.clone(), src.to_string());
    banner_load(st, s);
}

fn banner_load(st: &mut St, s: &Store) {
    let (w, h) = st.d_banner_wh;
    let key = if st.d_banner_src.is_empty() || w == 0 || h == 0 { String::new() } else { format!("{w}x{h}|{}", st.d_banner_src) };
    if key == st.d_banner_key {
        return;
    }
    let old = std::mem::replace(&mut st.d_banner_key, key.clone());
    img_drop(st, &old);
    match st.imgs.get(&key).cloned() {
        Some(i) => {
            s.set_d_banner(i);
            s.set_d_has_banner(true);
            s.set_d_banner_ready(true);
            if let Some(&(avg, _)) = st.colors.get(&key) {
                s.set_d_color(header_color(avg));
            }
        }
        None => want(st, &key),
    }
}

fn devices_show(st: &mut St, s: &Store, list: Vec<data::DeviceD>) {
    let cur = list.iter().position(|d| d.active).or_else(|| list.iter().position(|d| d.me));
    let mut v: Vec<Device> = Vec::new();
    let dev = |d: &data::DeviceD| Device { id: d.id.as_str().into(), name: d.name.as_str().into(), kind: d.kind.as_str().into(), active: d.active, me: d.me };
    if let Some(i) = cur {
        v.push(dev(&list[i]));
    }
    v.extend(list.iter().enumerate().filter(|(i, _)| Some(*i) != cur).map(|(_, d)| dev(d)));
    st.devices.set_vec(v);
    s.set_devices_known(!list.is_empty());
    let remote = list.iter().find(|d| d.active && !d.me).map(|d| d.name.clone()).unwrap_or_default();
    s.set_p_remote(remote.into());
}

fn set_head_image(st: &mut St, s: &Store, src: &str) {
    let (key, img) = img_for(st, src, PX_HEAD);
    if key == st.d_key {
        return;
    }
    st.d_key = key.clone();
    s.set_d_key(key.as_str().into());
    s.set_d_has_image(img.is_some());
    if let Some(i) = img {
        s.set_d_image(i);
        if let Some(&(avg, _)) = st.colors.get(&key) {
            s.set_d_color(header_color(avg));
        }
    } else if !key.is_empty() {
        want(st, &key);
    }
}

fn save_rebuild(st: &mut St) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    let q = s.get_save_query().to_lowercase();
    let track = st.save_track.clone();
    let liked = if track == s.get_p_uri().as_str() && s.get_p_like_known() { s.get_p_liked() } else { st.liked.get(&track).copied().unwrap_or(false) };
    let mut items = Vec::new();
    let list = st.save_list;
    if !list && (q.is_empty() || tr!("Любимые треки").to_lowercase().contains(q.as_str())) {
        items.push(SaveItem { uri: data::LIKED.into(), title: tr!("Любимые треки").into(), sub: tr!("Плейлист").into(), checked: liked, ..Default::default() });
    }
    let mine: Vec<Card> = (0..st.my_playlists.row_count()).filter_map(|i| st.my_playlists.row_data(i)).collect();
    let empty = HashSet::new();
    let has = st.save_in.get(&track).unwrap_or(&empty).clone();
    for c in mine {
        if !q.is_empty() && !c.title.to_lowercase().contains(q.as_str()) {
            continue;
        }
        if list && c.uri.as_str() == st.d_uri {
            continue;
        }
        let src = c.key.split_once('|').map(|(_, src)| src.to_string()).unwrap_or_default();
        let (key, img) = img_for(st, &src, PX_SAVE);
        items.push(SaveItem {
            checked: !list && has.contains(c.uri.as_str()),
            uri: c.uri.clone(),
            title: c.title.clone(),
            sub: tr!("Плейлист").into(),
            has_image: img.is_some(),
            image: img.unwrap_or_default(),
            key: key.into(),
        });
    }
    st.save_items.set_vec(items);
}

fn ed_open(st: &mut St, uri: String, pick: bool) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    if st.d_uri == uri && s.get_page() == "detail" && !s.get_loading() && !s.get_d_partial() {
        ed_show(st, &s, pick);
        return;
    }
    st.ed.wait = Some((uri.clone(), pick));
    if st.d_uri != uri || s.get_page() != "detail" {
        set_page(st, Page::Detail(uri));
    }
}

fn ed_show(st: &mut St, s: &Store, pick: bool) {
    st.ed.uri = st.d_uri.clone();
    st.ed.name0 = s.get_d_title().to_string();
    st.ed.desc0 = s.get_d_desc().to_string();
    st.ed.path.clear();
    s.set_ed_name(st.ed.name0.as_str().into());
    s.set_ed_desc(st.ed.desc0.as_str().into());
    s.set_ed_name0(st.ed.name0.as_str().into());
    s.set_ed_desc0(st.ed.desc0.as_str().into());
    s.set_ed_has_image(false);
    s.set_ed_image(Image::default());
    s.set_ed_msg("".into());
    s.set_ed_bad(0);
    s.set_ed_warned(false);
    s.set_ed_busy(false);
    s.set_ed_open(true);
    if pick {
        ed_pick(st);
    }
}

fn ed_pick(st: &mut St) {
    let owner = frame::main_hwnd().0 as isize;
    let px = (PX_HEAD as f32 * st.scale).round() as u32;
    edit::pick(owner, px, move |path, r| {
        let _ = slint::invoke_from_event_loop(move || {
            with(|st| {
                let Some(u) = st.ui.upgrade() else { return };
                let s = u.global::<Store>();
                if !s.get_ed_open() {
                    return;
                }
                match r {
                    Ok(img) => {
                        st.ed.path = path;
                        s.set_ed_image(to_image(img));
                        s.set_ed_has_image(true);
                        s.set_ed_msg("".into());
                        s.set_ed_bad(0);
                    }
                    Err(e) => {
                        s.set_ed_msg(e.as_str().into());
                        s.set_ed_bad(3);
                    }
                }
            })
        });
    });
}

fn ed_save(st: &mut St) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    if s.get_ed_busy() {
        return;
    }
    let name = match edit::clean_name(&s.get_ed_name()) {
        Ok(n) => n,
        Err(e) => {
            s.set_ed_msg(e.as_str().into());
            s.set_ed_bad(1);
            return;
        }
    };
    let desc = match edit::clean_desc(&s.get_ed_desc()) {
        Ok(d) => d,
        Err(e) => {
            s.set_ed_msg(e.as_str().into());
            s.set_ed_bad(2);
            return;
        }
    };
    let name = (name != st.ed.name0.trim()).then_some(name);
    let desc = (desc != st.ed.desc0.trim()).then_some(desc);
    let image = (!st.ed.path.is_empty()).then(|| st.ed.path.clone());
    if name.is_none() && desc.is_none() && image.is_none() {
        s.set_ed_open(false);
        return;
    }
    s.set_ed_msg("".into());
    s.set_ed_bad(0);
    s.set_ed_busy(true);
    let _ = st.data.send(Req::EditDetails { uri: st.ed.uri.clone(), name, desc, image });
}

fn ed_saved(st: &mut St, s: &Store, uri: String, name: Option<String>, desc: Option<String>, image: Option<String>, err: String) {
    let here = s.get_ed_open() && st.ed.uri == uri;
    if !err.is_empty() {
        if here {
            s.set_ed_busy(false);
            s.set_ed_msg(err.as_str().into());
            s.set_ed_bad(4);
        } else {
            show_toast(st, &err);
        }
        return;
    }
    if here {
        s.set_ed_busy(false);
        s.set_ed_open(false);
    }
    let img = image.map(|p| format!("file:{p}"));
    if let Some(i) = &img {
        st.ed.local.insert(uri.clone(), i.clone());
    }
    if st.d_uri == uri {
        if let Some(n) = &name {
            s.set_d_title(n.as_str().into());
        }
        if let Some(d) = &desc {
            s.set_d_desc(d.as_str().into());
        }
        if let Some(i) = &img {
            set_head_image(st, s, i);
        }
    }
    for c in st.library_data.iter_mut().filter(|c| c.uri == uri) {
        if let Some(n) = &name {
            c.title = n.clone();
        }
        if let Some(i) = &img {
            c.img = i.clone();
        }
    }
    rebuild_library(st);
    if let Some(n) = &name {
        for i in 0..st.my_playlists.row_count() {
            if let Some(mut c) = st.my_playlists.row_data(i) {
                if c.uri.as_str() == uri {
                    c.title = n.as_str().into();
                    st.my_playlists.set_row_data(i, c);
                }
            }
        }
    }
    show_toast(st, &tr!("Сохранено"));
    let _ = st.data.send(Req::Library(st.lib_filter.clone()));
}

fn saved_any(st: &St, track: &str) -> bool {
    st.save_in.get(track).is_some_and(|l| !l.is_empty())
}

fn save_back(st: &mut St, s: &Store, playlist: &str, track: &str, on: bool) {
    let set = st.save_in.entry(track.to_string()).or_default();
    if on {
        set.insert(playlist.to_string());
    } else {
        set.remove(playlist);
    }
    if st.save_track == track {
        st.save_local.insert(playlist.to_string(), on);
        save_rebuild(st);
    }
    if s.get_p_uri().as_str() == track {
        s.set_p_saved(saved_any(st, track));
    }
}

fn save_mark_liked(st: &St, uri: &str, on: bool) {
    if st.save_track != uri {
        return;
    }
    for i in 0..st.save_items.row_count() {
        if let Some(mut it) = st.save_items.row_data(i) {
            if it.uri.as_str() == data::LIKED && it.checked != on {
                it.checked = on;
                st.save_items.set_row_data(i, it);
            }
        }
    }
}

fn show_toast(st: &St, msg: &str) {
    let Some(u) = st.ui.upgrade() else { return };
    u.global::<Store>().set_toast(msg.into());
    let w = st.ui.clone();
    st.toast_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(2800), move || {
        if let Some(u) = w.upgrade() {
            let left = with(|st| st.stuck.as_ref().map(|k| k.1.clone()).unwrap_or_default());
            u.global::<Store>().set_toast(left.into());
        }
    });
}

fn win_tint(avg: [u8; 3]) -> Color {
    let base = [7f32, 9.0, 13.0];
    let c = header_color(avg);
    let mix = |b: f32, x: u8| (b * 0.9 + x as f32 * 0.1) as u8;
    Color::from_rgb_u8(mix(base[0], c.red()), mix(base[1], c.green()), mix(base[2], c.blue()))
}

fn show_page(st: &mut St, p: Page) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    st.page = p.clone();
    s.set_can_back(!st.history.is_empty());
    match p {
        Page::Import => s.set_page("import".into()),
        Page::Addon(id) => {
            s.set_page("addon".into());
            addons_ui::open_page(&s, &id);
        }
        Page::Addons => {
            s.set_page("addons".into());
            addons_ui::opened(&s);
        }
        Page::Settings => {
            s.set_page("settings".into());
            s.set_autostart(sys::autostart());
            {
                let w = st.ui.clone();
                std::thread::spawn(move || {
                    let mb = sys::cache_mb();
                    let _ = w.upgrade_in_event_loop(move |u| u.global::<Store>().set_cache_size(tr!("{} МБ", format!("{mb:.0}")).into()));
                });
            }
            update_memory(&s);
            let _ = st.data.send(Req::Profile);
            let _ = st.data.send(Req::Settings);
        }
        Page::Home => {
            s.set_page("home".into());
            home_fresh(st);
        }
        Page::Search => s.set_page("search".into()),
        Page::Section(i) => {
            let Some(sh) = st.home_data.get(i).cloned() else { return };
            s.set_section_title(sh.title.as_str().into());
            let cards: Vec<Card> = sh.items.iter().map(|c| card(st, c, st.card_px)).collect();
            st.section.set_vec(cards);
            s.set_page("section".into());
        }
        Page::Detail(uri) => {
            s.set_page("detail".into());
            if st.d_uri != uri {
                st.d_uri = uri.clone();
                st.d_key.clear();
                st.d_ctx.clear();
                st.d_uris.clear();
                st.d_data.clear();
                st.d_view.clear();
                s.set_d_query("".into());
                s.set_d_sort("custom".into());
                s.set_d_rev(false);
                st.d_tracks.set_vec(Vec::new());
                st.d_shelves.set_vec(Vec::new());
                st.d_items.clear();
                recs_reset(st);
                s.set_d_uri(uri.as_str().into());
                s.set_d_key("".into());
                s.set_d_title("".into());
                s.set_d_sub("".into());
                s.set_d_head_links(ModelRc::default());
                s.set_d_own(false);
                s.set_d_follow_can(false);
                s.set_d_save_can(false);
                s.set_d_states(false);
                s.set_d_is_playlist(uri == data::LIKED || uri.starts_with("spotify:playlist:"));
                s.set_d_offline(st.lib_offline.get(&uri).copied().unwrap_or(false));
                s.set_d_desc("".into());
                s.set_d_kind("".into());
                s.set_d_has_image(false);
                st.d_banner_src.clear();
                st.d_banner_key.clear();
                s.set_d_banner_on(false);
                s.set_d_has_banner(false);
                s.set_d_banner_ready(false);
                s.set_d_ignored_known(false);
                s.set_d_ignored(false);
                s.set_d_color(Color::from_rgb_u8(0x1d, 0x3a, 0x52));
                s.set_d_artist(uri.starts_with("spotify:artist:") || uri.starts_with("spotify:user:"));
                s.set_d_partial(false);
                s.set_loading(true);
                if let Some(b) = st.banners.get(&uri).cloned() {
                    banner_set(st, &s, &b);
                }
                if let Some(c) = known_card(st, &uri) {
                    s.set_d_title(c.title.clone());
                    s.set_d_sub(c.subtitle.clone());
                    s.set_d_round(c.round);
                    if let Some((_, src)) = c.key.split_once('|') {
                        set_head_image(st, &s, src);
                    }
                }
                s.set_d_mix_can(false);
                s.set_d_mix(false);
                let album = uri.starts_with("spotify:album:");
                s.set_d_col_album(!album);
                s.set_d_cover(!album);
                s.set_d_col_added(false);
                s.set_d_col_by(false);
                s.set_d_col_plays(false);
                s.set_d_col_mix(false);
                let _ = st.data.send(Req::Open(uri));
            }
        }
    }
}

fn update_memory(s: &Store) {
    let (sp, me) = sys::memory();
    s.set_mem_spotify(tr!("{} МБ", format!("{sp:.0}")).into());
    s.set_mem_hyperion(tr!("{} МБ", format!("{me:.0}")).into());
    s.set_mem_total(tr!("{} МБ", format!("{:.0}", sp + me)).into());
}

fn set_vis_mode(v: &VisStore, m: &str) {
    v.set_prev_mode(v.get_mode());
    v.set_mode(m.into());
}

fn mini_takes_slot(u: &AppWindow) {
    if u.global::<VisStore>().get_mode() == "mini" {
        u.global::<Store>().set_queue_open(false);
        u.global::<Store>().set_devices_open(false);
    }
}

fn fold_stage(w: &slint::Weak<AppWindow>) {
    let Some(u) = w.upgrade() else { return };
    let v = u.global::<VisStore>();
    if matches!(v.get_mode().as_str(), "window" | "full") {
        v.invoke_set_mode("mini".into());
    }
}

fn vis_enable(st: &mut St, on: bool) {
    let on = on || pip::is_open();
    st.vis_on = on;
    vis_bg(st);
    let w = st.ui.clone();
    if on {
        if let Some(u) = st.ui.upgrade() {
            let uri = u.global::<Store>().get_p_uri().to_string();
            if !uri.is_empty() {
                let _ = st.data.send(Req::NowArtist(uri));
                let _ = st.data.send(Req::Queue);
                st.skipped = false;
            }
        }
        if let Some(hz) = frame::refresh_hz() {
            vis::set_refresh(hz);
            log(&format!("визуализатор: монитор {hz} Гц"));
        }
        if let Some(u) = st.ui.upgrade() {
            vis_ui::apply(&u, vis::rest());
        }
    }
    vis::set(on, move || {
        Box::new(move |f: vis::VisFrame| {
            let _ = w.upgrade_in_event_loop(move |u| vis_ui::apply(&u, f));
        })
    });
}

fn sync_vis(st: &St) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    let v = u.global::<VisStore>();
    v.set_title(s.get_p_title());
    v.set_artist(s.get_p_artist());
    v.set_tint(s.get_p_color());
    match st.imgs.get(&st.p_vis_key).or(st.vis_thumb.as_ref()) {
        Some(i) => {
            v.set_cover(i.clone());
            v.set_has_cover(true);
        }
        None => v.set_has_cover(false),
    }
    match st.imgs.get(&st.p_np_key) {
        Some(i) => {
            v.set_np_cover(i.clone());
            v.set_np_has_cover(true);
        }
        None => v.set_np_has_cover(false),
    }
}

fn vis_halo(st: &mut St) {
    vis_bg(st);
    pip::refresh(st);
    if away(st) {
        st.skipped = true;
        return;
    }
    let Some(u) = st.ui.upgrade() else { return };
    let v = u.global::<VisStore>();
    if st.vis_side == 0 {
        return;
    }
    let (tint, accent) = (v.get_tint(), v.get_accent());
    let n = (st.vis_side as f32 * st.scale).round() as u32;
    let key = (n, tint.as_argb_encoded(), accent.as_argb_encoded(), 1);
    if key == st.halo_key {
        return;
    }
    st.halo_key = key;
    v.set_halo(halo_image(n, tint, accent));
}

fn halo_image(n: u32, tint: Color, accent: Color) -> Image {
    let rgb = |c: Color| [c.red() as f32 / 255.0, c.green() as f32 / 255.0, c.blue() as f32 / 255.0];
    let bright = |c: [f32; 3], f: f32| {
        let m = c[0].max(c[1]).max(c[2]).max(1e-6);
        let k = (1.0 + f).min(1.0 / m);
        [c[0] * k, c[1] * k, c[2] * k]
    };
    let (t, a) = (rgb(tint), rgb(accent));
    let stops = [(0.0f32, bright(t, 0.9), 0.60f32), (0.30, bright(t, 0.5), 0.40), (0.46, a, 0.21), (0.68, a, 0.0)];
    let r = n as f32 * std::f32::consts::FRAC_1_SQRT_2;
    let c = n as f32 / 2.0;
    let mut px = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let d = ((x as f32 + 0.5 - c).hypot(y as f32 + 0.5 - c)) / r;
            if d >= 0.68 {
                continue;
            }
            let i = stops.iter().rposition(|s| s.0 <= d).unwrap_or(0).min(stops.len() - 2);
            let (p0, c0, a0) = stops[i];
            let (p1, c1, a1) = stops[i + 1];
            let f = ((d - p0) / (p1 - p0)).clamp(0.0, 1.0);
            let al = a0 + (a1 - a0) * f;
            let o = ((y * n + x) * 4) as usize;
            for k in 0..3 {
                let pm = c0[k] * a0 + (c1[k] * a1 - c0[k] * a0) * f;
                px[o + k] = ((pm / al.max(1e-6)).clamp(0.0, 1.0) * 255.0) as u8;
            }
            px[o + 3] = (al * 255.0) as u8;
        }
    }
    to_image(images::Rgba { w: n, h: n, px })
}

fn vis_bg(st: &mut St) {
    canvas_sync(st);
    let Some(u) = st.ui.upgrade() else { return };
    let v = u.global::<VisStore>();
    let (w, h) = st.bg_size;
    if v.get_mode().is_empty() || w == 0 || h == 0 || st.p_vis_src.is_empty() {
        if !st.bg_key.is_empty() {
            thread_local! {
                static BG_DROP: slint::Timer = slint::Timer::default();
            }
            let ui = st.ui.clone();
            BG_DROP.with(|t| {
                t.start(slint::TimerMode::SingleShot, Duration::from_millis(600), move || {
                    let Some(u) = ui.upgrade() else { return };
                    let v = u.global::<VisStore>();
                    if !v.get_mode().is_empty() {
                        return;
                    }
                    with(|st| {
                        st.bg_key.clear();
                        st.disc_key.clear();
                    });
                    v.set_bg_a(Image::default());
                    v.set_bg_b(Image::default());
                    v.set_disc_a(Image::default());
                    v.set_disc_b(Image::default());
                })
            });
        }
        return;
    }
    if away(st) {
        st.skipped = true;
        return;
    }
    let key = format!("{w}x{h}b|{}", st.p_vis_src);
    if key == st.bg_key && (v.get_mode() != "mini" || !st.disc_key.is_empty()) {
        return;
    }
    st.bg_key = key.clone();
    if v.get_mode() != "mini" {
        match st.imgs.get(&key).cloned() {
            Some(img) => bg_put(&v, img),
            None => want(st, &key),
        }
        return;
    }
    let side = disc_side(w, h);
    let disc = format!("{side}d|{}", st.p_vis_src);
    st.disc_key = disc.clone();
    match st.imgs.get(&key).cloned() {
        Some(img) => bg_put(&v, img),
        None => want(st, &key),
    }
    match st.imgs.get(&disc).cloned() {
        Some(img) => disc_put(&v, img),
        None => want(st, &disc),
    }
}

fn canvas_sync(st: &mut St) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    let v = u.global::<VisStore>();
    let (w, h) = st.bg_size;
    let uri = s.get_p_uri().to_string();
    if canvas_waits(&uri) {
        canvas_stop(st);
        return;
    }
    let pip = pip::canvas_size();
    let mode = v.get_mode();
    let stage = pip.is_none() && (mode == "window" || mode == "full");
    let main_on = st.vis_on && (mode == "mini" || stage) && w > 0 && h > 0;
    let on = s.get_canvas_on() && (pip.is_some() || main_on) && !st.p_vis_src.is_empty() && uri.starts_with("spotify:track:");
    if !on {
        canvas_stop(st);
        return;
    }
    if pip.is_none() && (w as f32 > frame::SIDE_W + 1.0) != stage {
        return;
    }
    let Some((url, random)) = st.canvas.urls.get(&uri).cloned() else {
        if st.canvas.asked != uri {
            st.canvas.asked = uri.clone();
            let _ = st.data.send(Req::Canvas(uri));
        }
        canvas_stop(st);
        return;
    };
    if url.is_empty() {
        canvas_stop(st);
        return;
    }
    let paused = !s.get_p_playing();
    if pip.is_some() != st.canvas.pip {
        canvas_store(st, |v| {
            v.set_canvas_a_on(false);
            v.set_canvas_b_on(false);
        });
        st.canvas.pip = pip.is_some();
        st.canvas.key.clear();
        canvas_release_soon(st);
    }
    let (pw, ph, radius) = match pip {
        Some((pw, ph)) => (pw, ph, 0.0),
        None => ((w as f32 * st.scale).round() as u32, (h as f32 * st.scale).round() as u32, if stage { 0.0 } else { 10.0 * st.scale }),
    };
    let key = format!("{url}|{pw}x{ph}{}", if stage { "s" } else { "" });
    if key != st.canvas.key {
        if st.canvas.key.starts_with(&format!("{url}|")) {
            canvas_store(st, |v| {
                v.set_canvas_a_on(false);
                v.set_canvas_b_on(false);
            });
        }
        st.canvas.key = key;
        st.canvas.gen += 1;
        st.canvas.paused = paused;
        let want = canvas::Want { gen: st.canvas.gen, url, w: pw, h: ph, radius, random, paused, stage, scale: st.scale };
        let _ = st.canvas.tx.send(canvas::Cmd::Play(want));
    } else if paused != st.canvas.paused {
        st.canvas.paused = paused;
        let _ = st.canvas.tx.send(canvas::Cmd::Pause(paused));
    }
}

fn canvas_stop(st: &mut St) {
    if st.canvas.key.is_empty() {
        return;
    }
    st.canvas.key.clear();
    st.canvas.gen += 1;
    let _ = st.canvas.tx.send(canvas::Cmd::Stop);
    canvas_store(st, |v| {
        v.set_canvas_a_on(false);
        v.set_canvas_b_on(false);
    });
    canvas_release_soon(st);
}

fn canvas_store(st: &St, f: impl FnOnce(&VisStore)) {
    if st.canvas.pip {
        pip::each(|m| f(&m.global::<VisStore>()));
    } else if let Some(u) = st.ui.upgrade() {
        f(&u.global::<VisStore>());
    }
}

fn canvas_release_soon(st: &St) {
    st.canvas.timer.start(slint::TimerMode::SingleShot, Duration::from_millis(1000), || {
        let release = |v: &VisStore| {
            if !v.get_canvas_a_on() {
                v.set_canvas_a(Image::default());
                v.set_canvas_a_bg(Image::default());
            }
            if !v.get_canvas_b_on() {
                v.set_canvas_b(Image::default());
                v.set_canvas_b_bg(Image::default());
            }
        };
        with(|st| {
            let Some(u) = st.ui.upgrade() else { return };
            release(&u.global::<VisStore>());
        });
        pip::each(|m| release(&m.global::<VisStore>()));
    });
}

fn canvas_frame(f: canvas::Frame) {
    with(|st| {
        if f.gen == st.canvas.gen {
            let img = Image::from_rgba8(f.px);
            let bg = f.bg.map(Image::from_rgba8);
            let sc = st.scale.max(0.5);
            let place = f.place.map(|(x, y, w, h)| CanvasBox { x: x as f32 / sc, y: y as f32 / sc, w: w as f32 / sc, h: h as f32 / sc }).unwrap_or_default();
            let fresh = st.canvas.shown != f.gen;
            if fresh {
                st.canvas.shown = f.gen;
                st.canvas.front_b = !st.canvas.front_b;
            }
            let b = st.canvas.front_b;
            canvas_store(st, |v| {
                if fresh {
                    v.set_canvas_a_on(!b);
                    v.set_canvas_b_on(b);
                }
                if b {
                    v.set_canvas_b(img);
                    v.set_canvas_b_box(place);
                    if fresh || bg.is_some() {
                        v.set_canvas_b_bg(bg.unwrap_or_default());
                    }
                } else {
                    v.set_canvas_a(img);
                    v.set_canvas_a_box(place);
                    if fresh || bg.is_some() {
                        v.set_canvas_a_bg(bg.unwrap_or_default());
                    }
                }
            });
            if fresh {
                canvas_release_soon(st);
            }
        }
        canvas::BUSY.store(false, Ordering::Release);
    });
}

thread_local! {
    static CANVAS_LATER: RefCell<(String, Option<Instant>, u64)> = const { RefCell::new((String::new(), None, 0)) };
    static CANVAS_AGAIN: slint::Timer = slint::Timer::default();
}

fn canvas_later(uri: &str) {
    let pause = CANVAS_LATER.with(|l| {
        let mut l = l.borrow_mut();
        let pause = if l.0 == uri { (l.2 * 2).min(600) } else { 10 };
        *l = (uri.to_string(), Some(Instant::now() + Duration::from_secs(pause)), pause);
        pause
    });
    CANVAS_AGAIN.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(pause * 1000 + 100), || with(canvas_sync)));
}

fn canvas_waits(uri: &str) -> bool {
    CANVAS_LATER.with(|l| {
        let l = l.borrow();
        l.0 == uri && l.1.is_some_and(|t| t > Instant::now())
    })
}

fn canvas_failed(gen: u64, why: canvas::Fail) {
    with(|st| {
        if gen != st.canvas.gen {
            return;
        }
        let uri = st.ui.upgrade().map(|u| u.global::<Store>().get_p_uri().to_string()).unwrap_or_default();
        if why == canvas::Fail::Net {
            canvas_later(&uri);
        } else {
            st.canvas.urls.insert(uri, (String::new(), false));
        }
        canvas_stop(st);
    });
}

fn disc_side(w: u32, h: u32) -> u32 {
    (w as f32 * 1.5).max(h as f32).round() as u32
}

fn disc_put(v: &VisStore, img: Image) {
    if v.get_disc_front() {
        v.set_disc_a(img);
        v.set_disc_front(false);
    } else {
        v.set_disc_b(img);
        v.set_disc_front(true);
    }
}

fn bg_put(v: &VisStore, img: Image) {
    if v.get_bg_front() {
        v.set_bg_a(img);
        v.set_bg_front(false);
    } else {
        v.set_bg_b(img);
        v.set_bg_front(true);
    }
}

fn vis_cover(st: &mut St) {
    if st.p_vis_src.is_empty() {
        return;
    }
    if away(st) {
        st.skipped = true;
        return;
    }
    vis_bg(st);
    let key = format!("{}o|{}", (st.vis_px as f32 * 1.06).round() as u32, st.p_vis_src);
    if key != st.p_vis_key {
        st.p_vis_key = key.clone();
        want(st, &key);
        sync_vis(st);
    }
    pip::refresh(st);
    if !saved_bars() {
        let key = format!("{}|{}", st.np_px, st.p_vis_src);
        if key != st.p_np_key {
            st.p_np_key = key.clone();
            want(st, &key);
            sync_vis(st);
        }
    }
}

fn bars_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("vis-bars"))
}

fn saved_bars() -> bool {
    bars_file().and_then(|f| std::fs::read_to_string(f).ok()).map_or(true, |t| t.trim() != "0")
}

fn save_bars(on: bool) {
    if let Some(f) = bars_file() {
        let _ = std::fs::write(f, if on { "1" } else { "0" });
    }
}

fn vis_open(st: &St) -> bool {
    st.ui.upgrade().map(|u| !u.global::<VisStore>().get_mode().is_empty()).unwrap_or(false)
}

fn artist_wanted(st: &St) -> bool {
    vis_open(st) || st.ui.upgrade().map(|u| u.global::<Store>().get_artist_open()).unwrap_or(false)
}

fn artist_file() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Hyperion").join("artist-panel"))
}

fn saved_artist() -> bool {
    artist_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| s.trim() != "0").unwrap_or(true)
}

fn save_artist(on: bool) {
    if let Some(p) = artist_file() {
        let _ = std::fs::write(p, if on { "1" } else { "0" });
    }
}

fn on_watch(e: watch::Ev) {
    with(|st| {
        let Some(u) = st.ui.upgrade() else { return };
        let s = u.global::<Store>();
        match e {
            watch::Ev::Player { ctx } => {
                let ctx = window_context(&ctx);
                st.core_ctx = Some(ctx.clone());
                if s.get_p_context().as_str() != ctx {
                    log(&format!("играет из {ctx:?}"));
                    s.set_p_context(ctx.into());
                }
            }
            watch::Ev::Volume(v) => {
                st.core_vol = true;
                if st.vol_local.is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
                    return;
                }
                volume::changed(v);
                if (s.get_p_volume() - v).abs() > 0.002 {
                    s.set_p_volume(v);
                }
            }
            watch::Ev::Library => {
                log("медиатека изменилась (ядро)");
                let _ = st.data.send(Req::Library(st.lib_filter.clone()));
                if st.lib_filter != "playlist" {
                    let _ = st.data.send(Req::Library("playlist".into()));
                }
            }
            watch::Ev::Liked { uri, on } => {
                st.core_liked = Some((uri.clone(), on));
                if s.get_p_uri().as_str() == uri {
                    s.set_p_liked(on);
                    s.set_p_like_known(true);
                }
                if st.liked.insert(uri.clone(), on) != Some(on) {
                    patch_liked(st, Some(&uri));
                    save_mark_liked(st, &uri, on);
                }
            }
        }
    });
}

fn window_context(ctx: &str) -> String {
    if ctx.starts_with("spotify:user:") && ctx.ends_with(":collection") {
        data::LIKED.to_string()
    } else {
        ctx.to_string()
    }
}

fn on_out(o: Out) {
    with(|st| {
        let Some(u) = st.ui.upgrade() else { return };
        let s = u.global::<Store>();
        match o {
            Out::Mix { uri, can, on } => {
                if st.d_uri == uri {
                    s.set_d_mix_can(can);
                    s.set_d_mix(on);
                    s.set_d_col_mix(on);
                }
            }
            Out::Attrs { uri, items } => {
                if st.d_uri == uri {
                    data::apply_attrs(&mut st.d_data, &items);
                    rebuild_detail(st);
                }
            }
            Out::Settings(v) => {
                let i = |k: &str, d: i64| v[k].as_i64().unwrap_or(d) as i32;
                let b = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
                s.set_s_quality(i("quality", 0));
                s.set_s_quality_max(match i("max", 0) {
                    2 => 5,
                    1 => 4,
                    _ => 3,
                });
                s.set_s_download(i("download", 3));
                s.set_s_downgrade(b("downgrade", true));
                s.set_s_normalize(b("normalize", true));
                s.set_s_loudness(i("loudness", 1));
                s.set_s_mono(b("mono", false));
                s.set_s_automix(b("automix", true));
                s.set_s_crossfade(b("crossfade", false));
                s.set_s_crossfade_sec(((i("crossfadeMs", 5000) + 500) / 1000).clamp(1, 12));
                s.set_s_gapless(b("gapless", true));
                s.set_s_autoplay(b("autoplay", true));
                s.set_s_explicit(b("explicit", true));
                s.set_s_explicit_locked(b("explicitLocked", false));
                s.set_s_private(b("privateSession", false));
                s.set_s_ready(true);
            }
            Out::Library(f, mut items) => {
                for c in items.iter_mut() {
                    st.lib_offline.insert(c.uri.clone(), c.offline);
                    if c.own {
                        st.ed.own.insert(c.uri.clone());
                    }
                    if let Some(img) = st.ed.local.get(&c.uri) {
                        c.img = img.clone();
                    }
                }
                if f == "playlist" {
                    let mine: Vec<CardD> = items.iter().filter(|c| c.own).cloned().collect();
                    if !same_cards(&mine, &st.my_lists) {
                        st.my_playlists.set_vec(mine.iter().map(|c| card(st, c, PX_LIB)).collect::<Vec<_>>());
                        st.my_lists = mine;
                    }
                }
                if f == st.lib_filter && !same_cards(&items, &st.library_data) {
                    st.library_data = items;
                    rebuild_library(st);
                }
            }
            Out::LibraryAgain(f) => {
                let n = st.lib_fails.filter(|(_, at)| at.elapsed() < Duration::from_secs(600)).map_or(0, |(n, _)| n);
                let pause = (10u64 << n.min(5)).min(300);
                st.lib_fails = Some((n + 1, Instant::now()));
                slint::Timer::single_shot(Duration::from_secs(pause), move || {
                    with(|st| {
                        if f == st.lib_filter || f == "playlist" {
                            let _ = st.data.send(Req::Library(f));
                        }
                    })
                });
            }
            Out::HomeFailed => {
                st.home_loaded = false;
                if st.home.row_count() == 0 {
                    s.set_home_loading(false);
                }
                let pause = (15u64 << st.home_fails.min(5)).min(300);
                st.home_fails += 1;
                st.home_retry.start(slint::TimerMode::SingleShot, Duration::from_secs(pause), || {
                    with(|st| {
                        if st.page == Page::Home {
                            home_fresh(st);
                        }
                    })
                });
            }
            Out::Home(tiles, v) => {
                st.home_at = Some(Instant::now());
                st.home_fails = 0;
                st.home_retry.stop();
                let t: Vec<Card> = tiles.iter().map(|c| card(st, c, PX_TILE)).collect();
                st.tiles.set_vec(t);
                let (sh, models) = shelves(st, &v, 8);
                st.home_items = models;
                st.home_data = v;
                st.home.set_vec(sh);
                s.set_home_loading(false);
            }
            Out::Search(q, rows, sh) => {
                if q == s.get_query().trim() {
                    let r: Vec<Row> = rows.iter().enumerate().map(|(i, x)| row(st, x, i + 1, PX_ROW)).collect();
                    st.s_tracks.set_vec(r);
                    st.s_found = rows.iter().map(recent::from_row).chain(sh.iter().flat_map(|x| x.items.iter().map(recent::from_card))).collect();
                    let (sh, models) = shelves(st, &sh, usize::MAX);
                    st.s_items = models;
                    st.s_shelves.set_vec(sh);
                    s.set_searching(false);
                } else if st.last_search.as_ref().is_some_and(|(l, _)| *l == q) {
                    st.last_search = None;
                }
            }
            Out::Detail(mut d) => {
                if d.own {
                    st.ed.own.insert(d.uri.clone());
                }
                if let Some(img) = st.ed.local.get(&d.uri) {
                    d.img = img.clone();
                }
                if let Some(g) = st.gone.get_mut(&d.uri) {
                    apply_gone(&mut d.tracks, g);
                    if g.is_empty() {
                        st.gone.remove(&d.uri);
                    }
                }
                if d.uri == data::LIKED {
                    if !d.more {
                        st.liked.retain(|_, v| !*v);
                    }
                    for t in &d.tracks {
                        st.liked.insert(t.uri.clone(), true);
                    }
                    patch_liked(st, None);
                }
                if d.uri != st.d_uri {
                    return;
                }
                s.set_d_kind(d.kind.as_str().into());
                s.set_d_title(d.title.as_str().into());
                if !d.partial || !d.sub.is_empty() {
                    s.set_d_sub(d.sub.as_str().into());
                    s.set_d_head_links(name_links(&d.head_links));
                }
                s.set_d_desc(d.desc.as_str().into());
                s.set_d_round(d.round);
                s.set_d_artist(d.artist);
                s.set_d_tracks_title(d.tracks_title.as_str().into());
                s.set_d_partial(d.partial);
                let img = d.img.clone();
                if !img.is_empty() || !d.partial {
                    set_head_image(st, &s, &img);
                }
                banner_set(st, &s, &d.banner);
                s.set_d_ignored_known(d.ignored.is_some());
                s.set_d_ignored(d.ignored.unwrap_or(false));
                st.d_ctx = d.context.clone();
                st.d_uris = d.tracks.iter().map(|t| t.uri.clone()).collect();
                let is_pl = d.uri == data::LIKED || d.uri.starts_with("spotify:playlist:");
                s.set_d_is_playlist(is_pl);
                s.set_d_own(d.own && d.uri != data::LIKED);
                s.set_d_public(d.public);
                s.set_d_published(d.published);
                s.set_d_save_can(d.saved.is_some());
                s.set_d_saved(d.saved.unwrap_or(false));
                s.set_d_follow_can(d.following.is_some());
                s.set_d_following(d.following.unwrap_or(false));
                s.set_d_offline(st.lib_offline.get(&d.uri).copied().unwrap_or(false));
                s.set_d_mix_can(d.mix_can);
                s.set_d_mix(d.mix);
                let album = d.uri.starts_with("spotify:album:") || d.uri.starts_with("spotify:track:");
                s.set_d_col_album(!album);
                s.set_d_cover(!album);
                s.set_d_col_added(is_pl && d.tracks.iter().any(|t| t.added > 0));
                s.set_d_col_by(is_pl && d.collab);
                s.set_d_col_plays((album || d.uri.starts_with("spotify:artist:")) && d.tracks.iter().any(|t| !t.plays.is_empty()));
                s.set_d_col_mix(is_pl && d.mix);
                s.set_d_states(true);
                st.d_data = d.tracks.clone();
                rebuild_detail(st);
                recs_want(st, &d);
                let (sh, models) = shelves(st, &d.shelves, usize::MAX);
                st.d_items = models;
                st.d_shelves.set_vec(sh);
                s.set_loading(false);
                if !d.partial {
                    if let Some((u, pick)) = st.ed.wait.take() {
                        if u == d.uri && d.own {
                            ed_show(st, &s, pick);
                        }
                    }
                }
            }
            Out::Ignored { uri, on } => {
                if uri == st.d_uri {
                    s.set_d_ignored(on);
                    s.set_d_ignored_known(true);
                }
            }
            Out::Devices(list) => devices_show(st, &s, list),
            Out::DetailFailed(uri) => {
                st.ed.wait = None;
                if uri == st.d_uri {
                    s.set_loading(false);
                    s.set_d_title(tr!("Не удалось загрузить").into());
                    st.d_uri.clear();
                }
            }
            Out::Now { ref uri, .. } if stale_now(st, uri) => {}
            Out::Now { ref title, .. } if other_track(st, &s, title) => {}
            Out::Now { uri, title: _, liked, liked_ok, volume, img, album_uri, artist_uri, artists } => {
                let ad = uri.starts_with("spotify:ad:");
                if !uri.is_empty() && !uri.starts_with("spotify:track:") && !uri.starts_with("spotify:episode:") {
                    log(&format!("играет не трек: {uri}"));
                }
                let mute = ad && sys::mute_ads();
                if mute != st.ad_muted {
                    st.ad_muted = mute;
                    sys::mute_spotify(mute);
                }
                s.set_p_ad(ad);
                s.set_p_saved(saved_any(st, &uri));
                s.set_p_uri(uri.into());
                let v = u.global::<VisStore>();
                v.set_album_uri(album_uri.into());
                v.set_artist_uri(artist_uri.into());
                v.set_artist_links(name_links(&artists));
                let now = s.get_p_uri().to_string();
                let (liked, liked_ok) = match st.core_liked.as_ref().filter(|(u, _)| *u == now) {
                    Some((_, b)) => (*b, true),
                    None => (liked, liked_ok),
                };
                s.set_p_liked(liked);
                s.set_p_like_known(true);
                if liked_ok && now.starts_with("spotify:track:") && st.liked.insert(now.clone(), liked) != Some(liked) {
                    patch_liked(st, Some(&now));
                }
                if let Some(v) = volume.filter(|_| !st.core_vol) {
                    s.set_p_volume(v);
                }
                now_images(st, &u, &img);
                if away(st) {
                    st.skipped = true;
                } else {
                    st.skipped = false;
                    let _ = st.data.send(Req::Queue);
                    if artist_wanted(st) {
                        let _ = st.data.send(Req::NowArtist(s.get_p_uri().to_string()));
                    }
                }
            }
            Out::Canvas { track, asked, url, kind } => {
                if track.is_empty() {
                    if st.canvas.asked == asked {
                        st.canvas.asked.clear();
                    }
                    canvas_later(&asked);
                    return;
                }
                if track != asked {
                    let a = asked.clone();
                    slint::Timer::single_shot(Duration::from_secs(3), move || {
                        with(|st| {
                            if st.ui.upgrade().is_some_and(|u| u.global::<Store>().get_p_uri().as_str() != a) {
                                st.canvas.urls.remove(&a);
                            }
                        })
                    });
                }
                let got = if !url.is_empty() && kind.starts_with("VIDEO") { (url, kind == "VIDEO_LOOPING_RANDOM") } else { (String::new(), false) };
                if st.canvas.urls.len() > 500 {
                    st.canvas.urls.clear();
                }
                st.canvas.urls.insert(track, got.clone());
                if !asked.is_empty() {
                    st.canvas.urls.insert(asked, got);
                }
                canvas_sync(st);
            }
            Out::NowArtist(a) => {
                if a.track == s.get_p_uri().as_str() {
                    let v = u.global::<VisStore>();
                    v.set_a_name(a.name.as_str().into());
                    v.set_a_sub(a.sub.as_str().into());
                    v.set_a_bio(a.bio.as_str().into());
                    let odd: Vec<String> = a.bio.chars().filter(|c| *c as u32 > 0x24ff).take(6).map(|c| format!("U+{:04X}", c as u32)).collect();
                    if !odd.is_empty() {
                        log(&format!("об исполнителе {}: редкие знаки в описании {}", a.name, odd.join(" ")));
                    }
                    v.set_a_uri(a.uri.as_str().into());
                    let key = if a.banner.is_empty() { String::new() } else { format!("{PX_BANNER_W}x{PX_BANNER_H}|{}", a.banner) };
                    match st.imgs.get(&key).cloned() {
                        Some(i) => {
                            v.set_a_banner(i);
                            v.set_a_has_banner(true);
                        }
                        None => {
                            v.set_a_has_banner(false);
                            if !key.is_empty() {
                                if away(st) {
                                    st.skipped = true;
                                } else {
                                    want(st, &key);
                                }
                            }
                        }
                    }
                    st.banner_key = key;
                } else if a.track == st.next_uri && !a.banner.is_empty() && !away(st) {
                    want(st, &format!("{PX_BANNER_W}x{PX_BANNER_H}|{}", a.banner));
                }
            }
            Out::Liked { uri, on: b } => {
                log(&format!("лайк {uri}: {b}"));
                if s.get_p_uri().as_str() == uri {
                    s.set_p_liked(b);
                    s.set_p_like_known(true);
                }
                st.liked.insert(uri.clone(), b);
                patch_liked(st, Some(&uri));
                save_mark_liked(st, &uri, b);
            }
            Out::SavedIn { track, liked, lists } => {
                log(&format!("сохранить в {track}: в «Любимых» {liked:?}, плейлистов {:?}", lists.as_ref().map(|l| l.len())));
                let playing = s.get_p_uri().as_str() == track;
                if let Some(b) = liked {
                    if st.liked.insert(track.clone(), b) != Some(b) {
                        patch_liked(st, Some(&track));
                    }
                    if playing {
                        s.set_p_liked(b);
                        s.set_p_like_known(true);
                    }
                }
                if let Some(lists) = lists {
                    let mut set: HashSet<String> = lists.into_iter().collect();
                    if st.save_track == track {
                        for (pl, on) in &st.save_local {
                            if *on {
                                set.insert(pl.clone());
                            } else {
                                set.remove(pl);
                            }
                        }
                    }
                    st.save_in.insert(track.clone(), set);
                }
                if playing {
                    s.set_p_saved(saved_any(st, &track));
                }
                if st.save_track == track {
                    save_rebuild(st);
                }
            }
            Out::RowGone { playlist, track } => gone_answer(st, &playlist, &track, true),
            Out::RowBack { playlist, track } => {
                gone_answer(st, &playlist, &track, false);
                save_back(st, &s, &playlist, &track, true);
                if playlist == st.d_uri {
                    s.set_loading(true);
                    let _ = st.data.send(Req::Open(playlist));
                }
            }
            Out::AddBack { playlist, track } => save_back(st, &s, &playlist, &track, false),
            Out::Playing(ctx) => {
                if st.core_ctx.is_none() {
                    s.set_p_context(ctx.into());
                }
            }
            Out::Recs { playlist, rows, asked } => recs_arrived(st, &playlist, rows, asked),
            Out::RecAdded { playlist, row, ok } => rec_added(st, &playlist, row, ok),
            Out::Queue(rows) => {
                let v = u.global::<VisStore>();
                match rows.get(1) {
                    Some(n) => {
                        v.set_next_title(n.title.as_str().into());
                        v.set_next_artist(n.artists.as_str().into());
                        v.set_has_next(true);
                        let (key, im) = img_for(st, &n.img, PX_NEXT);
                        v.set_next_has_cover(im.is_some());
                        v.set_next_cover(im.unwrap_or_default());
                        let hide = away(st);
                        if !key.is_empty() && !hide {
                            want(st, &key);
                        }
                        st.next_key = key;
                        let src = n.img.clone();
                        if hide {
                            st.skipped = true;
                        } else {
                            prefetch_next(st, &src);
                        }
                        st.next_title = n.title.clone();
                        st.next_src = src;
                        st.next_links = n.links.clone();
                        st.next_album = n.album_uri.clone();
                        st.next_artist = n.artist_uri.clone();
                        if st.next_uri != n.uri && !hide {
                            st.next_uri = n.uri.clone();
                            if artist_wanted(st) && !n.uri.is_empty() {
                                let _ = st.data.send(Req::NowArtist(n.uri.clone()));
                            }
                        }
                    }
                    None => v.set_has_next(false),
                }
                let r: Vec<Row> = rows.iter().enumerate().map(|(i, x)| row(st, x, i + 1, PX_QUEUE)).collect();
                st.queue.set_vec(r);
            }
            Out::Meta { asked, list } => {
                for u in &asked {
                    st.meta_asked.remove(u);
                }
                let by: HashMap<&str, &data::MetaD> = list.iter().map(|m| (m.uri.as_str(), m)).collect();
                let fill = |st: &St, r: &mut Row, px: u32| -> bool {
                    let Some(m) = by.get(r.uri.as_str()).filter(|_| r.key.is_empty()) else { return false };
                    let (key, img) = img_for(st, &m.img, px);
                    r.has_image = img.is_some();
                    r.image = img.unwrap_or_default();
                    r.key = key.into();
                    r.duration = m.duration.as_str().into();
                    if r.album_uri.is_empty() {
                        r.album_uri = m.album_uri.as_str().into();
                    }
                    if r.artist_uri.is_empty() {
                        r.artist_uri = m.artist_uri.as_str().into();
                    }
                    if r.links.row_count() == 0 && !m.links.is_empty() {
                        r.links = name_links(&m.links);
                    }
                    true
                };
                for r in st.d_data.iter_mut().filter(|r| r.img.is_empty()) {
                    let Some(m) = by.get(r.uri.as_str()) else { continue };
                    r.img = m.img.clone();
                    r.duration = m.duration.clone();
                    if r.album_uri.is_empty() {
                        r.album_uri = m.album_uri.clone();
                    }
                    if r.artist_uri.is_empty() {
                        r.artist_uri = m.artist_uri.clone();
                    }
                    if r.links.is_empty() {
                        r.links = m.links.clone();
                    }
                }
                for i in view_rows(&st.d_data, &st.d_view, |r| by.contains_key(r.uri.as_str())) {
                    if let Some(mut r) = st.d_tracks.row_data(i) {
                        if fill(st, &mut r, PX_ROW) {
                            st.d_tracks.set_row_data(i, r);
                        }
                    }
                }
                for i in 0..st.queue.row_count() {
                    if let Some(mut r) = st.queue.row_data(i) {
                        if fill(st, &mut r, PX_QUEUE) {
                            st.queue.set_row_data(i, r);
                        }
                    }
                }
            }
            Out::Profile { name, sub, img, uri } => {
                s.set_me_uri(uri.into());
                let initial: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
                s.set_me_initial(initial.into());
                s.set_me_name(name.into());
                s.set_me_sub(sub.into());
                if !img.is_empty() {
                    let (key, im) = img_for(st, &img, frame::AVA as u32);
                    st.avatar_key = key.clone();
                    match im {
                        Some(i) => {
                            s.set_me_avatar(i);
                            s.set_me_has_avatar(true);
                        }
                        None => want(st, &key),
                    }
                }
            }
            Out::Offline { uri, on } => {
                st.lib_offline.insert(uri.clone(), on);
                for c in st.library_data.iter_mut().filter(|c| c.uri == uri) {
                    c.offline = on;
                }
                rebuild_library(st);
                if uri == st.d_uri {
                    s.set_d_offline(on);
                }
            }
            Out::Edited { uri, name, desc, image, err } => ed_saved(st, &s, uri, name, desc, image, err),
            Out::Public { uri, on } => {
                if uri == st.d_uri {
                    s.set_d_public(on);
                }
            }
            Out::Saved { uri, on } => {
                if uri == st.d_uri {
                    s.set_d_saved(on);
                }
                let _ = st.data.send(Req::Library(st.lib_filter.clone()));
            }
            Out::Published { uri, on } => {
                if uri == st.d_uri {
                    s.set_d_published(on);
                }
            }
            Out::Following { uri, on } => {
                if uri == st.d_uri {
                    s.set_d_following(on);
                }
                if uri.starts_with("spotify:artist:") {
                    let _ = st.data.send(Req::Library(st.lib_filter.clone()));
                }
            }
            Out::Toast(msg) => show_toast(st, &msg),
            Out::Radio(playlist) => set_page(st, Page::Detail(playlist)),
        }
    });
}

fn stale_now(st: &mut St, uri: &str) -> bool {
    if st.stale_uri.is_empty() || uri != st.stale_uri {
        st.stale_uri.clear();
        return false;
    }
    if st.stale_tries >= 2 {
        st.stale_uri.clear();
        return false;
    }
    st.stale_tries += 1;
    log(&format!("смена трека: ядро ещё называет прошлый трек {uri}, спрашиваю снова ({})", st.stale_tries));
    let tx = st.data.clone();
    slint::Timer::single_shot(Duration::from_millis(600), move || {
        let _ = tx.send(Req::TrackChanged);
    });
    true
}

fn other_track(st: &mut St, s: &Store, title: &str) -> bool {
    let now = s.get_p_title().to_string();
    let norm = |t: &str| t.trim().to_lowercase();
    if title.is_empty() || now.is_empty() || norm(title) == norm(&now) {
        st.other_tries = 0;
        return false;
    }
    if st.other_tries >= 2 {
        st.other_tries = 0;
        log(&format!("смена трека: ядро называет «{title}», SMTC «{now}», беру ответ ядра"));
        return false;
    }
    st.other_tries += 1;
    log(&format!("смена трека: ядро ещё называет «{title}», SMTC «{now}», спрашиваю снова"));
    let tx = st.data.clone();
    slint::Timer::single_shot(Duration::from_millis(400), move || {
        let _ = tx.send(Req::TrackChanged);
    });
    true
}

struct Thumb {
    cover: images::Rgba,
    big: images::Rgba,
    disc: images::Rgba,
    avg: [u8; 3],
    accent: Option<[u8; 3]>,
}

static THUMB_PX: [AtomicU32; 3] = [AtomicU32::new(PX_PLAYER), AtomicU32::new(PX_BIG), AtomicU32::new(480)];

fn thumb_sizes(st: &St) {
    for (a, v) in THUMB_PX.iter().zip([PX_PLAYER as f32, PX_BIG as f32, st.vis_px as f32 * 1.06]) {
        a.store((v * st.scale).round().max(16.0) as u32, Ordering::Relaxed);
    }
}

fn thumb_ready(b: &[u8]) -> Option<Thumb> {
    let full = images::decode(b)?;
    let [cover, big, disc] = [0, 1, 2].map(|i| images::fit_square_ref(&full, THUMB_PX[i].load(Ordering::Relaxed)));
    let (avg, accent) = (images::average(&big), images::accent(&big));
    Some(Thumb { cover, big, disc: images::circle(disc), avg, accent })
}

fn on_smtc(up: smtc::Update, thumb: Option<Thumb>) {
    with(|st| {
        let Some(u) = st.ui.upgrade() else { return };
        let s = u.global::<Store>();
        if let Some(n) = &up.now {
            s.set_p_title(n.title.as_str().into());
            s.set_p_artist(n.artist.as_str().into());
            s.set_p_playing(n.playing);
            update::note_playing(n.playing);
            thumbbar::set_playing(frame::main_hwnd(), n.playing);
            s.set_p_shuffle(n.shuffle);
            s.set_p_repeat(n.repeat);
            if n.playing && !up.changed_track && !st.ad_muted && !s.get_p_ad() && !s.get_p_uri().is_empty() && sys::ad_left() {
                sys::mute_spotify(false);
            }
        }
        if up.now.is_some() || st.now.is_none() {
            st.now = up.now.clone();
        }
        if let Some(msg) = &up.stalled {
            show_toast(st, msg);
        }
        if let Some(k) = up.stuck {
            let old = std::mem::replace(&mut st.stuck, k);
            match (&st.stuck, old) {
                (Some((_, msg)), _) if !st.toast_timer.running() => s.set_toast(msg.as_str().into()),
                (None, Some((_, was))) if s.get_toast().as_str() == was => s.set_toast("".into()),
                _ => {}
            }
            tick_position(st);
        }
        if up.changed_track {
            s.set_p_has_cover(false);
            s.set_p_has_big(false);
            st.vis_thumb = None;
            s.set_p_like_known(false);
            let v = u.global::<VisStore>();
            v.set_album_uri("".into());
            v.set_artist_uri("".into());
            v.set_artist_links(ModelRc::default());
            st.p_key.clear();
            st.p_big_key.clear();
            st.p_redo = false;
            s.set_p_fresh(true);
            let w = st.ui.clone();
            st.fresh_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(60), move || {
                if let Some(u) = w.upgrade() {
                    u.global::<Store>().set_p_fresh(false);
                }
            });
        }
        if let Some(t) = thumb {
            cover_color(&u, Some((t.avg, t.accent)));
            sync_vis(st);
            vis_halo(st);
            s.set_p_big(to_image(t.big));
            s.set_p_has_big(true);
            if vis_open(st) {
                st.vis_thumb = Some(to_image(t.disc));
            }
            s.set_p_cover(to_image(t.cover));
            s.set_p_has_cover(true);
        }
        if up.changed_track && st.ready_once {
            st.stale_uri = s.get_p_uri().to_string();
            st.stale_tries = 0;
            let _ = st.data.send(Req::TrackChanged);
            if !away(st) {
                let _ = st.data.send(Req::Devices);
            }
        }
        if up.changed_track {
            dev_frames(st);
            if let Some(c) = &st.core_ctx {
                s.set_p_context(c.as_str().into());
            }
            st.core_liked = None;
            st.p_vis_key.clear();
            st.p_np_key.clear();
            st.p_vis_src.clear();
            if let Some(n) = &up.now {
                if !st.next_src.is_empty() && n.title == st.next_title {
                    let src = st.next_src.clone();
                    now_images(st, &u, &src);
                }
                if !st.next_links.is_empty() && n.title == st.next_title {
                    let v = u.global::<VisStore>();
                    v.set_artist_links(name_links(&st.next_links));
                    v.set_album_uri(st.next_album.as_str().into());
                    v.set_artist_uri(st.next_artist.as_str().into());
                }
            }
        }
        sync_vis(st);
        canvas_sync(st);
        tick_position(st);
    });
}

fn dev_frames(st: &St) {
    let Some(dir) = std::env::var_os("HYPERION_DEV_FRAMES") else { return };
    let w = st.ui.clone();
    let t0 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let n = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let timer = std::rc::Rc::new(slint::Timer::default());
    let tm = timer.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(80), move || {
        let i = n.get();
        n.set(i + 1);
        if i >= 24 {
            tm.stop();
            return;
        }
        let Some(u) = w.upgrade() else { return };
        let Ok(buf) = u.window().take_snapshot() else { return };
        let (bw, bh) = (buf.width(), buf.height());
        let x0 = bw.saturating_sub(bw * 30 / 100);
        let cw = bw - x0;
        let mut px = Vec::with_capacity((cw * bh * 4) as usize);
        for y in 0..bh {
            for x in x0..bw {
                let p = buf.as_slice()[(y * bw + x) as usize];
                px.extend_from_slice(&[p.r, p.g, p.b, 255]);
            }
        }
        let path = std::path::Path::new(&dir).join(format!("f-{t0}-{i:02}.png"));
        if let Ok(f) = std::fs::File::create(path) {
            let mut e = png::Encoder::new(std::io::BufWriter::new(f), cw, bh);
            e.set_color(png::ColorType::Rgba);
            if let Ok(mut wr) = e.write_header() {
                let _ = wr.write_image_data(&px);
            }
        }
    });
    std::mem::forget(timer);
}

fn tick_position(st: &St) {
    let Some(u) = st.ui.upgrade() else { return };
    let s = u.global::<Store>();
    match &st.now {
        Some(n) if n.dur > 0.0 => {
            let p = st.stuck.as_ref().and_then(|k| k.0).unwrap_or_else(|| smtc::predict(n)).min(n.dur);
            s.set_p_frac((p / n.dur) as f32);
            s.set_p_pos(data::mmss((p * 1000.0) as u64).into());
            s.set_p_dur(data::mmss((n.dur * 1000.0) as u64).into());
        }
        _ => {
            s.set_p_frac(0.0);
            s.set_p_pos("".into());
            s.set_p_dur("".into());
        }
    }
}

fn small_icons(u: &AppWindow, scale: f32) {
    let px = (13.0 * scale.max(1.0)).round() as u32;
    let c = [0xff, 0xff, 0xff];
    let s = u.global::<Store>();
    s.set_icon_pin(to_image(icons::render(icons::Kind::Pin, px, c)));
    s.set_icon_down(to_image(icons::render(icons::Kind::Downloaded, px, c)));
}

fn rescale(st: &mut St, u: &AppWindow, scale: f32) {
    st.scale = scale;
    images::GEN.fetch_add(1, Ordering::Relaxed);
    if let Some(i) = st.imgs.get(&st.p_vis_key) {
        st.vis_thumb = Some(i.clone());
    }
    st.imgs.clear();
    st.imgs_order.clear();
    st.imgs_bytes = 0;
    st.colors.clear();
    small_icons(u, scale);
    thumb_sizes(st);
    if !st.p_vis_src.is_empty() {
        st.p_key = format!("{PX_PLAYER}|{}", st.p_vis_src);
        st.p_big_key = format!("{PX_BIG}|{}", st.p_vis_src);
        st.p_redo = true;
    }
    let mut keys: Vec<String> = [
        &st.p_vis_key,
        &st.p_np_key,
        &st.p_key,
        &st.p_big_key,
        &st.d_key,
        &st.d_banner_key,
        &st.avatar_key,
        &st.banner_key,
        &st.next_key,
        &st.bg_key,
        &st.disc_key,
    ]
    .into_iter()
    .cloned()
    .collect();
    for m in [&st.d_tracks, &st.s_tracks, &st.queue, &st.recs_m] {
        for r in (0..m.row_count()).filter_map(|i| m.row_data(i)) {
            if r.has_image {
                keys.push(r.key.into());
            }
            if r.by_has {
                keys.push(r.by_key.into());
            }
        }
    }
    let cards = [&st.library, &st.tiles, &st.section, &st.recent_m].into_iter().chain(&st.home_items).chain(&st.s_items).chain(&st.d_items);
    for m in cards {
        keys.extend((0..m.row_count()).filter_map(|i| m.row_data(i)).filter(|c| c.has_image).map(|c| c.key.to_string()));
    }
    for i in 0..st.save_items.row_count() {
        if let Some(mut it) = st.save_items.row_data(i).filter(|it| it.has_image) {
            keys.push(it.key.to_string());
            it.has_image = false;
            st.save_items.set_row_data(i, it);
        }
    }
    for k in keys {
        want(st, &k);
    }
    vis_halo(st);
}

fn greeting() -> String {
    let h = unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wHour };
    match h {
        5..=11 => tr!("Доброе утро"),
        12..=17 => tr!("Добрый день"),
        18..=22 => tr!("Добрый вечер"),
        _ => tr!("Доброй ночи"),
    }
}

fn show(w: &slint::Weak<AppWindow>) {
    show_with(w, true);
}

thread_local! {
    static SMOOTH: slint::Timer = slint::Timer::default();
}

fn smooth_sync() {
    let on = vis::unseen() && pip::is_open();
    SMOOTH.with(|t| {
        if on == t.running() {
            return;
        }
        if on {
            t.start(slint::TimerMode::Repeated, Duration::from_millis(33), || {
                with(|st| {
                    if st.now.as_ref().is_some_and(|n| n.playing) {
                        tick_position(st);
                    }
                })
            });
        } else {
            t.stop();
        }
    });
}

fn view_changed() {
    let Some(u) = try_with(|st| st.ui.upgrade()).flatten() else { return };
    seen(u.window().is_visible() && !u.window().is_minimized());
    logo_anim::poll(&u);
    smooth_sync();
}

fn seen(on: bool) {
    if vis::set_unseen(!on) && on {
        let _ = try_with(|st| st.canvas.tx.send(canvas::Cmd::Pause(st.canvas.paused)));
    }
}

fn show_with(w: &slint::Weak<AppWindow>, intro: bool) {
    if let Some(u) = w.upgrade() {
        if intro && (!u.window().is_visible() || u.window().is_minimized()) {
            logo_anim::intro(logo_anim::Why::Window);
        }
        let _ = u.show();
        u.window().set_minimized(false);
        frame::install_soon(w);
        with(|st| {
            if vis_open(st) {
                vis_enable(st, true);
            }
        });
    }
}

fn now_images(st: &mut St, u: &AppWindow, img: &str) {
    if img.is_empty() {
        return;
    }
    let s = u.global::<Store>();
    if !s.get_p_has_cover() {
        let (key, im) = img_for(st, img, PX_PLAYER);
        st.p_key = key.clone();
        match im {
            Some(i) => {
                s.set_p_cover(i);
                s.set_p_has_cover(true);
            }
            None => want(st, &key),
        }
    }
    if st.p_vis_src != img {
        log(&format!("диск: обложка {img}"));
    }
    st.p_vis_src = img.to_string();
    vis_cover(st);
    if !s.get_p_has_big() {
        let (key, im) = img_for(st, img, PX_BIG);
        st.p_big_key = key.clone();
        match im {
            Some(i) => {
                s.set_p_big(i);
                s.set_p_has_big(true);
                if let Some(&(avg, accent)) = st.colors.get(&key) {
                    cover_color(u, Some((avg, accent)));
                    sync_vis(st);
                    vis_halo(st);
                }
            }
            None => want(st, &key),
        }
    }
}

fn prefetch_next(st: &mut St, src: &str) {
    if src.is_empty() {
        return;
    }
    let mut keys = vec![format!("{PX_PLAYER}|{src}"), format!("{PX_BIG}|{src}")];
    if !saved_bars() {
        keys.push(format!("{}|{src}", st.np_px));
    }
    if st.vis_px > 0 {
        keys.push(format!("{}o|{}", (st.vis_px as f32 * 1.06).round() as u32, src));
    }
    let (w, h) = st.bg_size;
    if vis_open(st) && w > 0 && h > 0 {
        keys.push(format!("{w}x{h}b|{src}"));
        keys.push(format!("{}d|{src}", disc_side(w, h)));
    }
    for k in keys {
        want(st, &k);
    }
}

fn drawer_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("vis-drawer"))
}

fn save_drawer(open: bool) {
    if let Some(f) = drawer_file() {
        let _ = std::fs::write(f, if open { "1" } else { "0" });
    }
}

fn saved_drawer() -> bool {
    drawer_file().and_then(|f| std::fs::read_to_string(f).ok()).is_none_or(|t| t.trim() == "1")
}

fn set_volume(v: f32) {
    use std::sync::{Condvar, Mutex, OnceLock};
    static SLOT: OnceLock<std::sync::Arc<(Mutex<Option<f32>>, Condvar)>> = OnceLock::new();
    let slot = SLOT.get_or_init(|| {
        let s = std::sync::Arc::new((Mutex::new(None::<f32>), Condvar::new()));
        let t = s.clone();
        std::thread::spawn(move || loop {
            let v = {
                let mut g = t.0.lock().unwrap();
                while g.is_none() {
                    g = t.1.wait(g).unwrap();
                }
                g.take().unwrap()
            };
            let _ = cli::run(&["volume", &format!("{:.2}", v.clamp(0.0, 1.0))]);
        });
        s
    });
    *slot.0.lock().unwrap() = Some(v);
    slot.1.notify_one();
}

fn trim_hidden(st: &mut St) {
    let n = st.imgs.len();
    let mb = st.imgs_bytes >> 20;
    st.imgs.clear();
    st.imgs_order.clear();
    st.imgs_bytes = 0;
    st.colors.clear();
    canvas_stop(st);
    st.bg_key.clear();
    st.disc_key.clear();
    st.p_vis_key.clear();
    st.p_np_key.clear();
    st.halo_key = (0, 0, 0, 0);
    st.d_banner_key.clear();
    if let Some(u) = st.ui.upgrade() {
        u.global::<Store>().set_d_banner(Image::default());
        u.global::<Store>().set_d_has_banner(false);
        let v = u.global::<VisStore>();
        v.set_bg_a(Image::default());
        v.set_bg_b(Image::default());
        v.set_disc_a(Image::default());
        v.set_disc_b(Image::default());
        v.set_halo(Image::default());
        v.set_cover(Image::default());
        v.set_has_cover(false);
        v.set_np_cover(Image::default());
        v.set_np_has_cover(false);
    }
    let _ = slint::Timer::single_shot(Duration::from_millis(500), || unsafe {
        let _ = windows::Win32::System::ProcessStatus::EmptyWorkingSet(windows::Win32::System::Threading::GetCurrentProcess());
    });
    log(&format!("окно спрятано: картинки из памяти убраны ({n} в кэше, {mb} МБ)"));
}

fn away(st: &St) -> bool {
    !pip::is_open() && st.ui.upgrade().is_some_and(|u| !u.window().is_visible() || u.window().is_minimized())
}

const HOME_OLD: Duration = Duration::from_secs(3600);

fn home_fresh(st: &mut St) {
    let old = st.home_at.is_some_and(|t| t.elapsed() > HOME_OLD);
    if !st.ready_once || (st.home_loaded && !old) {
        return;
    }
    st.home_loaded = true;
    st.home_at = None;
    if st.home.row_count() == 0 {
        if let Some(u) = st.ui.upgrade() {
            u.global::<Store>().set_home_loading(true);
        }
    }
    let _ = st.data.send(Req::Home);
}

fn relogged(st: &mut St) {
    log("вход выполнен заново: данные аккаунта обновляются");
    st.liked.clear();
    st.ed.own.clear();
    st.lib_offline.clear();
    st.d_uri.clear();
    st.history.clear();
    st.future.clear();
    st.home_loaded = false;
    st.home_at = None;
    let _ = st.data.send(Req::Relogin);
    let _ = st.data.send(Req::Library(st.lib_filter.clone()));
    if st.lib_filter != "playlist" {
        let _ = st.data.send(Req::Library("playlist".into()));
    }
    let _ = st.data.send(Req::TrackChanged);
    let _ = st.data.send(Req::Devices);
    let _ = st.data.send(Req::Profile);
    show_page(st, Page::Home);
}

fn back(st: &mut St, trimmed: bool) {
    if trimmed && vis_open(st) && !st.vis_on {
        vis_enable(st, true);
    }
    if st.skipped {
        st.skipped = false;
        let uri = st.ui.upgrade().map(|u| u.global::<Store>().get_p_uri().to_string()).unwrap_or_default();
        if !uri.is_empty() {
            let _ = st.data.send(Req::Queue);
            if artist_wanted(st) {
                let _ = st.data.send(Req::NowArtist(uri));
            }
        }
    }
    vis_cover(st);
    vis_halo(st);
    if trimmed && !st.d_banner_src.is_empty() {
        if let Some(u) = st.ui.upgrade() {
            banner_load(st, &u.global::<Store>());
        }
    }
    if st.ready_once {
        let _ = st.data.send(Req::Devices);
    }
    if st.page == Page::Home {
        home_fresh(st);
    }
}

fn pip_menu_open() -> String {
    tr!("Мини-плеер поверх окон")
}

thread_local! {
    static PIP_ITEM: RefCell<Option<MenuItem>> = const { RefCell::new(None) };
    static TRAY_ITEMS: RefCell<Vec<MenuItem>> = const { RefCell::new(Vec::new()) };
    static PIP_PREV: RefCell<String> = const { RefCell::new(String::new()) };
    static TRAY_ON: RefCell<Option<Box<dyn Fn(Option<tray_icon::menu::MenuId>)>>> = const { RefCell::new(None) };
}

fn pip_menu(open: bool) {
    PIP_ITEM.with(|p| {
        if let Some(i) = p.borrow().as_ref() {
            i.set_text(if open { tr!("Закрыть мини-плеер") } else { pip_menu_open() });
        }
    });
}

fn pip_open(u: &AppWindow) {
    pip::open(u);
    if !pip::is_open() {
        return;
    }
    let v = u.global::<VisStore>();
    v.set_pip(true);
    let prev = v.get_mode().to_string();
    PIP_PREV.with(|p| *p.borrow_mut() = prev.clone());
    if !prev.is_empty() {
        set_vis_mode(&v, "");
    }
    pip_menu(true);
    with(|st| {
        vis_enable(st, true);
        pip::refresh(st);
    });
    slint::Timer::single_shot(Duration::ZERO, view_changed);
}

fn img_drop(st: &mut St, k: &str) {
    let main_keys = [&st.p_vis_key, &st.p_np_key, &st.bg_key, &st.disc_key, &st.p_key, &st.p_big_key, &st.banner_key, &st.next_key];
    if k.is_empty() || main_keys.iter().any(|m| m.as_str() == k) {
        return;
    }
    if let Some(old) = st.imgs.remove(k) {
        st.imgs_bytes = st.imgs_bytes.saturating_sub(img_bytes(&old));
        st.imgs_order.retain(|x| x != k);
    }
    st.colors.remove(k);
}

fn pip_close(restore: bool) {
    let keys = pip::keys();
    pip::close();
    pip_menu(false);
    slint::Timer::single_shot(Duration::ZERO, view_changed);
    let Some((w, eng)) = ST.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(|st| (st.ui.clone(), st.eng.clone())))) else { return };
    let Some(u) = w.upgrade() else { return };
    let v = u.global::<VisStore>();
    v.set_pip(false);
    let shown = u.window().is_visible() && !u.window().is_minimized();
    let prev = PIP_PREV.with(|p| std::mem::take(&mut *p.borrow_mut()));
    if !restore && !prev.is_empty() && v.get_mode().is_empty() {
        set_vis_mode(&v, if prev == "full" { "window" } else { prev.as_str() });
        if prev == "mini" {
            mini_takes_slot(&u);
        }
    }
    with(|st| {
        for k in &keys {
            img_drop(st, k);
        }
        vis_enable(st, vis_open(st) && shown);
    });
    if restore {
        set_vis_mode(&v, "mini");
        mini_takes_slot(&u);
        save_drawer(true);
        open_hyperion(&w, &eng);
        with(|st| {
            if u.window().is_visible() && !u.window().is_minimized() {
                vis_enable(st, true);
            }
        });
    }
}

fn hide_main(u: &AppWindow) {
    with(|st| {
        if vis_open(st) {
            vis_enable(st, false);
        }
    });
    let _ = u.hide();
}

fn open_hyperion(w: &slint::Weak<AppWindow>, eng: &std::sync::mpsc::Sender<engine::EngReq>) {
    if engine::OFFICIAL.load(Ordering::Relaxed) {
        let _ = eng.send(engine::EngReq::ToHyperion);
    } else {
        show(w);
        let h = frame::main_hwnd();
        if !h.0.is_null() {
            frame::bring_forward(h);
        }
    }
}

fn ask_addon(w: &slint::Weak<AppWindow>, path: Option<std::path::PathBuf>) {
    if let (Some(u), Some(p)) = (w.upgrade(), path) {
        log(&format!("дополнение: открыт файл {}", p.display()));
        addons_ui::ask_file(&u.global::<Store>(), &p);
    }
}

fn addon_arg() -> Option<std::path::PathBuf> {
    let p = std::path::PathBuf::from(std::env::args_os().nth(1)?);
    (addons::is_package(&p)).then(|| std::path::absolute(&p).unwrap_or(p))
}

static LEAVING: AtomicBool = AtomicBool::new(false);
static AGAIN: std::sync::Mutex<Option<(TcpListener, Option<std::path::PathBuf>)>> = std::sync::Mutex::new(None);

fn start_again(addon: Option<std::path::PathBuf>) {
    use std::os::windows::process::CommandExt;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let Ok(exe) = std::env::current_exe() else { return };
    let run = |flags: u32| std::process::Command::new(&exe).args(&addon).creation_flags(flags).spawn();
    match run(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| run(0)) {
        Ok(_) => log("Hyperion открыли во время выхода: запущен заново"),
        Err(e) => log(&format!("повторный запуск: {e}")),
    }
}

fn port_busy(e: &std::io::Error) {
    log(&format!("порт {SHOW_PORT} занят другой программой ({e})"));
    if std::env::args().any(|a| a == "--hidden") {
        return;
    }
    i18n::set(sys::lang().as_deref().and_then(lang_index).unwrap_or_else(i18n::system));
    let text = tr!("Порт {}, который нужен Hyperion, занят другой программой. Перезагрузите компьютер и откройте Hyperion снова.", SHOW_PORT);
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Hyperion"), MB_OK | MB_ICONWARNING);
    }
}

fn main() {
    let addon = addon_arg();
    let bind = || TcpListener::bind(("127.0.0.1", SHOW_PORT));
    let first = bind().or_else(|e| if sys::other_copy() { Err(e) } else { bind() });
    if let Err(e) = &first {
        if !sys::other_copy() {
            port_busy(e);
            std::process::exit(hyperion_shared::EXIT_ALREADY_RUNNING);
        }
    }
    let Ok(listener) = first else {
        if let Ok(mut c) = TcpStream::connect_timeout(&([127, 0, 0, 1], SHOW_PORT).into(), Duration::from_secs(1)) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
            }
            if let Some(p) = &addon {
                let _ = std::io::Write::write_all(&mut c, format!("{} {}\n", hyperion_shared::ADDON_CMD, p.display()).as_bytes());
            }
        }
        std::process::exit(hyperion_shared::EXIT_ALREADY_RUNNING);
    };
    log(&format!("старт {}", env!("CARGO_PKG_VERSION")));
    sys::ad_first();
    if update::at_start() {
        drop(listener);
        log("выход: ставится обновление");
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("без имени").to_string();
        log(&format!("ПАДЕНИЕ в потоке «{thread}»: {what} ({at})"));
    }));
    frame::remember_foreground();
    sys::dark_menus();
    sys::fix_autostart();
    sys::fix_app_name();
    sys::migrate_settings();
    let renderer = if std::env::var("HYPERION_DEV_RENDERER").as_deref() == Ok("software") { "software" } else { "femtovg" };
    if let Err(e) = slint::BackendSelector::new().backend_name("winit".into()).renderer_name(renderer.into()).select() {
        log(&format!("OpenGL недоступен ({e}), рисует процессор"));
    }
    sys::spawn_measure(log);
    #[cfg(feature = "prof")]
    prof::spawn();

    let ui = AppWindow::new().expect("окно");
    i18n::select(sys::lang().as_deref().and_then(lang_index).unwrap_or_else(i18n::system));
    log(&format!("язык окна: {}", i18n::LANGS[i18n::current()].1));
    if fonts::add_fallbacks() == 0 {
        log("запасные шрифты Segoe UI Symbol и Cambria Math не найдены");
    }
    let store = ui.global::<Store>();
    store.set_logo(to_image(logo::render((64.0 * ui.window().scale_factor().max(1.0)).round() as u32, true, logo::BRAND)));
    logo_anim::init(&ui);
    logo_anim::intro(logo_anim::Why::Start);
    small_icons(&ui, ui.window().scale_factor());
    if let Ok(d) = std::env::var("HYPERION_VIS_DBG") {
        let v = ui.global::<VisStore>();
        let has = |k: &str| d.split(',').any(|x| x == k);
        v.set_no_halo(has("halo"));
        v.set_no_glow(has("glow"));
        v.set_no_wave(has("wave"));
        v.set_no_parts(has("parts"));
        v.set_no_pulse(has("pulse"));
    }
    store.set_greeting(greeting().into());
    store.set_status(tr!("Запускаю Spotify в лёгком режиме…").into());

    let weak = ui.as_weak();

    let img_tx = {
        let w = weak.clone();
        images::spawn(Box::new(move |d| {
            let _ = w.upgrade_in_event_loop(move |_| image_arrived(d));
        }))
    };
    let eng = {
        let w = weak.clone();
        engine::spawn(Box::new(move |text, ready| {
            let _ = w.upgrade_in_event_loop(move |u| {
                let s = u.global::<Store>();
                s.set_status(text.into());
                s.set_ask_login(!ready && engine::ASK_LOGIN.load(Ordering::Relaxed));
                s.set_ready(ready);
                if !ready {
                    logo_anim::intro(logo_anim::Why::Start);
                }
                if ready {
                    let relogin = engine::RELOGIN.swap(false, Ordering::Relaxed);
                    with(|st| {
                        if st.ready_once && relogin {
                            relogged(st);
                        }
                        if !st.ready_once {
                            st.ready_once = true;
                            let _ = st.data.send(Req::Library(st.lib_filter.clone()));
                            let _ = st.data.send(Req::TrackChanged);
                            let _ = st.data.send(Req::Devices);
                            let _ = st.data.send(Req::Profile);
                            import_ui::core_ready(st);
                            if st.page == Page::Home {
                                home_fresh(st);
                            }
                            if std::env::var_os("HYPERION_DEV_SWAP").is_some() {
                                let eng = st.eng.clone();
                                let w = u.as_weak();
                                std::thread::spawn(move || {
                                    std::thread::sleep(Duration::from_secs(4));
                                    let e2 = eng.clone();
                                    let _ = w.upgrade_in_event_loop(move |_| drop(e2.send(engine::EngReq::ShowOfficial(frame::placement()))));
                                    let stay = std::env::var("HYPERION_DEV_SWAP_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(14);
                                    std::thread::sleep(Duration::from_secs(stay));
                                    if std::env::var("HYPERION_DEV_SWAP").as_deref() == Ok("close") {
                                        engine::dev_close_official();
                                        return;
                                    }
                                    let (tx, _rx) = std::sync::mpsc::channel();
                                    let _ = eng.send(engine::EngReq::Eval("window.__hyperionGo=1".into(), tx, std::time::Instant::now() + Duration::from_secs(5)));
                                });
                            }
                            pip::dev::start(&u);
                            showdev::start(&u);
                            #[cfg(feature = "prof")]
                            prof::start(&u);
                            if let Ok(m) = std::env::var("HYPERION_DEV_VIS") {
                                set_vis_mode(&u.global::<VisStore>(), &m);
                                vis_enable(st, true);
                            } else if saved_drawer() && u.global::<VisStore>().get_mode().is_empty() {
                                u.global::<VisStore>().set_mode("mini".into());
                                if u.window().is_visible() && !u.window().is_minimized() {
                                    vis_enable(st, true);
                                }
                            }
                        }
                    });
                }
            });
        }),
        {
            let w = weak.clone();
            Box::new(move |ev| match ev {
                engine::ModeEv::Official => {
                    let _ = w.upgrade_in_event_loop(|u| hide_main(&u));
                }
                engine::ModeEv::Hyperion(place) => {
                    let _ = w.upgrade_in_event_loop(move |u| {
                        if let Some(p) = place {
                            if !u.window().is_visible() {
                                frame::place_hidden(p);
                            }
                        }
                        show_with(&u.as_weak(), false);
                        frame::after_show(place);
                        log(&format!("окно Hyperion: место {:?}", frame::placement()));
                    });
                }
            })
        })
    };
    let data_tx = {
        let w = weak.clone();
        data::spawn(
            eng.clone(),
            std::sync::Arc::new(move |o| {
                let _ = w.upgrade_in_event_loop(move |_| on_out(o));
            }),
        )
    };
    {
        let w = weak.clone();
        watch::spawn(Box::new(move |e| {
            let _ = w.upgrade_in_event_loop(move |_| on_watch(e));
        }));
    }
    let canvas_tx = {
        let (w, w2) = (weak.clone(), weak.clone());
        canvas::spawn(
            Box::new(move |f| {
                if w.upgrade_in_event_loop(move |_| canvas_frame(f)).is_err() {
                    canvas::BUSY.store(false, Ordering::Release);
                }
            }),
            Box::new(move |gen, why| drop(w2.upgrade_in_event_loop(move |_| canvas_failed(gen, why)))),
            Box::new(|| !vis::hidden()),
        )
    };
    let smtc_tx = {
        let w = weak.clone();
        smtc::spawn(Box::new(move |mut up| {
            let thumb = up.thumb.take().and_then(|b| {
                let title = up.now.as_ref().map(|n| n.title.clone()).unwrap_or_default();
                log(&format!("SMTC обложка: {} байт, «{title}»", b.len()));
                if let Some(dir) = std::env::var_os("HYPERION_DEV_DUMP") {
                    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                    let _ = std::fs::write(std::path::Path::new(&dir).join(format!("smtc-{n}.img")), &b);
                }
                thumb_ready(&b)
            });
            let _ = w.upgrade_in_event_loop(move |_| on_smtc(up, thumb));
        }))
    };

    let import_tx = {
        let w = weak.clone();
        import::spawn(
            eng.clone(),
            Box::new(move |o| {
                let _ = w.upgrade_in_event_loop(move |_| import_ui::on_import(o));
            }),
        )
    };

    let st = St {
        ui: weak.clone(),
        scale: ui.window().scale_factor().max(1.0),
        library: Rc::new(VecModel::default()),
        tiles: Rc::new(VecModel::default()),
        home: Rc::new(VecModel::default()),
        home_data: Vec::new(),
        home_items: Vec::new(),
        section: Rc::new(VecModel::default()),
        s_tracks: Rc::new(VecModel::default()),
        s_shelves: Rc::new(VecModel::default()),
        s_items: Vec::new(),
        s_found: Vec::new(),
        recent: recent::load(),
        recent_m: Rc::new(VecModel::default()),
        d_tracks: Rc::new(VecModel::default()),
        d_shelves: Rc::new(VecModel::default()),
        d_items: Vec::new(),
        queue: Rc::new(VecModel::default()),
        p_big_key: String::new(),
        meta_wanted: Vec::new(),
        meta_asked: HashSet::new(),
        meta_timer: Rc::new(slint::Timer::default()),
        card_px: PX_CARD,
        card_timer: Rc::new(slint::Timer::default()),
        last_search: None,
        library_data: Vec::new(),
        my_playlists: Rc::new(VecModel::default()),
        my_lists: Vec::new(),
        save_items: Rc::new(VecModel::default()),
        save_in: HashMap::new(),
        save_track: String::new(),
        save_list: false,
        d_banner_src: String::new(),
        d_banner_wh: (0, 0),
        d_banner_key: String::new(),
        banner_timer: Rc::new(slint::Timer::default()),
        banners: HashMap::new(),
        devices: Rc::new(VecModel::default()),
        save_local: HashMap::new(),
        gone: HashMap::new(),
        liked: data::liked_cached().into_iter().map(|u| (u, true)).collect(),
        lib_offline: HashMap::new(),
        d_data: Vec::new(),
        d_view: Vec::new(),
        future: Vec::new(),
        avatar_key: String::new(),
        p_vis_key: String::new(),
        p_np_key: String::new(),
        np_px: PX_NP,
        np_timer: Rc::new(slint::Timer::default()),
        ad_muted: sys::ad_left(),
        p_vis_src: String::new(),
        stale_uri: String::new(),
        stale_tries: 0,
        vol_local: None,
        core_liked: None,
        core_vol: false,
        core_ctx: None,
        other_tries: 0,
        vis_thumb: None,
        banner_key: String::new(),
        next_key: String::new(),
        next_title: String::new(),
        next_src: String::new(),
        next_uri: String::new(),
        next_links: Vec::new(),
        next_album: String::new(),
        next_artist: String::new(),
        vis_px: 480,
        vis_side: 0,
        halo_key: (0, 0, 0, 0),
        skipped: false,
        bg_key: String::new(),
        disc_key: String::new(),
        bg_size: (0, 0),
        vis_on: false,
        canvas: CanvasSt {
            tx: canvas_tx,
            urls: HashMap::new(),
            asked: String::new(),
            key: String::new(),
            gen: 0,
            shown: 0,
            front_b: false,
            pip: false,
            paused: false,
            timer: Rc::new(slint::Timer::default()),
        },
        vis_timer: Rc::new(slint::Timer::default()),
        toast_timer: Rc::new(slint::Timer::default()),
        fresh_timer: Rc::new(slint::Timer::default()),
        imgs: HashMap::new(),
        pending: HashSet::new(),
        img_tx,
        imgs_order: std::collections::VecDeque::new(),
        imgs_bytes: 0,
        colors: HashMap::new(),
        data: data_tx,
        smtc: smtc_tx,
        eng: eng.clone(),
        page: Page::Home,
        history: Vec::new(),
        d_uri: String::new(),
        d_key: String::new(),
        d_ctx: String::new(),
        d_uris: Vec::new(),
        p_key: String::new(),
        p_redo: false,
        now: None,
        stuck: None,
        lib_filter: "playlist".into(),
        ready_once: false,
        home_loaded: false,
        home_at: None,
        home_retry: slint::Timer::default(),
        home_fails: 0,
        lib_fails: None,
        img_failed: HashMap::new(),
        img_retry: slint::Timer::default(),
        imp: import_ui::ImpSt::new(import_tx),
        ed: edit::EdSt::default(),
        recs: Vec::new(),
        recs_m: Rc::new(VecModel::default()),
        recs_for: String::new(),
        recs_seen: Vec::new(),
        recs_busy: false,
        recs_asked: false,
        recs_added_at: None,
    };
    store.set_library(ModelRc::from(st.library.clone()));
    store.set_home_tiles(ModelRc::from(st.tiles.clone()));
    store.set_home(ModelRc::from(st.home.clone()));
    store.set_section_items(ModelRc::from(st.section.clone()));
    store.set_search_tracks(ModelRc::from(st.s_tracks.clone()));
    store.set_search_shelves(ModelRc::from(st.s_shelves.clone()));
    store.set_recent(ModelRc::from(st.recent_m.clone()));
    recent_show(&st);
    store.set_d_tracks(ModelRc::from(st.d_tracks.clone()));
    store.set_d_shelves(ModelRc::from(st.d_shelves.clone()));
    store.set_d_recs(ModelRc::from(st.recs_m.clone()));
    store.set_queue(ModelRc::from(st.queue.clone()));
    store.set_my_playlists(ModelRc::from(st.my_playlists.clone()));
    store.set_save_items(ModelRc::from(st.save_items.clone()));
    store.set_devices(ModelRc::from(st.devices.clone()));
    store.set_version(env!("CARGO_PKG_VERSION").into());
    store.set_ver_dev(!update::enabled());
    thumb_sizes(&st);
    ST.with(|s| *s.borrow_mut() = Some(st));

    wire(&ui);
    frame::wire(&ui);
    let upd = {
        let w = weak.clone();
        let eng2 = eng.clone();
        update::spawn(Box::new(move |v| {
            let w2 = w.clone();
            let eng2 = eng2.clone();
            let _ = w.upgrade_in_event_loop(move |u| {
                let s = u.global::<Store>();
                s.set_upd_on(v.on);
                s.set_upd_hint(v.hint.as_str().into());
                s.set_upd_button(v.button.as_str().into());
                s.set_upd_notes(v.notes.as_str().into());
                s.set_upd_auto(v.auto);
                let ready = v.arrow();
                s.set_upd_ready(ready);
                s.set_upd_progress(v.progress);
                s.set_upd_busy(v.busy);
                s.set_upd_failed(v.failed);
                s.set_upd_tip(v.tip.as_str().into());
                s.set_upd_new(v.newer.as_str().into());
                frame::set_update_shown(ready);
                if v.install {
                    if let Err(e) = apply_update(&w2, &eng2, false) {
                        log(&format!("обновление: {e}"));
                        with(|st| show_toast(st, &tr!("Не удалось начать обновление: {}", e)));
                    }
                }
                if !v.toast.is_empty() {
                    with(|st| show_toast(st, &v.toast));
                }
            });
        }))
    };
    {
        let (w, eng, upd) = (weak.clone(), eng.clone(), upd.clone());
        store.on_open_project(|| import_ui::open_in_browser(hyperion_shared::PROJECT_URL));
        store.on_open_more_addons(|| import_ui::open_in_browser(hyperion_shared::ADDONS_TOPIC_URL));
        store.on_upd_click(move || {
            let Some(u) = w.upgrade() else { return };
            if u.global::<Store>().get_upd_ready() {
                if !u.global::<Store>().get_upd_busy() && import_ui::running(&u.global::<Imp>()) {
                    u.global::<Imp>().set_upd_ask(true);
                    return;
                }
                if !u.global::<Store>().get_upd_busy() {
                    let _ = upd.send(update::Cmd::Install);
                }
                let _ = (&eng,);
            } else {
                let _ = upd.send(update::Cmd::CheckNow);
            }
        });
    }
    {
        let (w, upd) = (weak.clone(), upd.clone());
        ui.global::<Imp>().on_upd_go(move || {
            if let Some(u) = w.upgrade() {
                u.global::<Imp>().set_upd_ask(false);
                if !u.global::<Store>().get_upd_busy() {
                    let _ = upd.send(update::Cmd::Install);
                }
            }
        });
    }
    {
        let upd = upd.clone();
        store.on_upd_set_auto(move |on| {
            let _ = upd.send(update::Cmd::SetAuto(on));
        });
    }
    let upd_timer = slint::Timer::default();
    {
        let (w, eng) = (weak.clone(), eng.clone());
        upd_timer.start(slint::TimerMode::Repeated, Duration::from_secs(30), move || {
            let shown = engine::OFFICIAL.load(Ordering::Relaxed) || w.upgrade().is_some_and(|u| u.window().is_visible());
            if update::idle_due(shown) {
                if let Err(e) = apply_update(&w, &eng, true) {
                    log(&format!("обновление в простое: {e}"));
                    update::applying();
                }
            }
        });
    }
    if std::env::var_os("HYPERION_MEASURE").is_some() || showdev::on() || std::env::var_os("HYPERION_DEV_PROF").is_some() {
        let _ = ui.window().set_rendering_notifier(|state, _| {
            if matches!(state, slint::RenderingState::AfterRendering) {
                sys::FRAMES.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    let pos_timer = slint::Timer::default();
    {
        let w = weak.clone();
        let mut n = 0u32;
        let mut hidden = 0u32;
        let mut trimmed = false;
        let mut occluded = false;
        let mut monitor = 0isize;
        pos_timer.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
            let Some(u) = w.upgrade() else { return };
            let scale = u.window().scale_factor().max(1.0);
            n = n.wrapping_add(1);
            let shown = u.window().is_visible() && !u.window().is_minimized();
            let was = hidden;
            hidden = if shown { 0 } else { hidden.saturating_add(1) };
            let occ = shown && frame::occluded();
            seen(shown && !occ);
            awake::poll(shown && !occ, u.global::<Store>().get_p_playing());
            if occ != occluded {
                occluded = occ;
                log(if occ {
                    "окно закрыто другими окнами: кадры не считаются"
                } else if shown {
                    "окно снова видно: кадры считаются"
                } else {
                    "окно закрывали другие, теперь спрятано или свёрнуто"
                });
            }
            smooth_sync();
            if hidden >= showdev::trim_ticks() && !trimmed && !pip::is_open() {
                trimmed = true;
                with(trim_hidden);
            } else if !shown && trimmed && !pip::is_open() && with(|st| st.imgs_bytes) >= 8 << 20 {
                with(trim_hidden);
            } else if shown && (was > 0 || with(|st| st.skipped)) {
                with(|st| back(st, trimmed));
                trimmed = false;
            }
            #[cfg(feature = "prof")]
            let auto_trim = !prof::sound_mode();
            #[cfg(not(feature = "prof"))]
            let auto_trim = true;
            if auto_trim && !shown && !engine::OFFICIAL.load(Ordering::Relaxed) {
                if hidden == showdev::trim_ticks() {
                    sys::trim_spotify(log, true);
                } else if hidden > showdev::trim_ticks() && hidden % 120 == 0 {
                    sys::trim_spotify(log, false);
                }
            }
            with(|st| {
                if (st.scale - scale).abs() > 0.01 {
                    rescale(st, &u, scale);
                }
                frame::unstick();
                logo::update_window(u.window());
                logo_anim::poll(&u);
                tick_position(st);
                if st.vis_on {
                    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
                    let m = unsafe { MonitorFromWindow(frame::main_hwnd(), MONITOR_DEFAULTTONEAREST) }.0 as isize;
                    if m != monitor || n % 20 == 0 {
                        monitor = m;
                        if let Some(hz) = frame::refresh_hz() {
                            vis::set_refresh(hz);
                        }
                    }
                }
                if st.page == Page::Settings && n % 4 == 0 {
                    update_memory(&u.global::<Store>());
                }
                if shown && !occluded && st.page == Page::Addons && n % 4 == 0 {
                    addons_ui::show(&u.global::<Store>());
                }
            })
        });
    }

    {
        let w = weak.clone();
        let eng = eng.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { continue };
                let _ = c.set_read_timeout(Some(Duration::from_millis(400)));
                let mut line = Vec::new();
                let _ = std::io::BufRead::read_until(&mut std::io::BufReader::new(std::io::Read::take(&c, 64 * 1024)), b'\n', &mut line);
                let cmd = String::from_utf8_lossy(&line).trim().to_string();
                let w = w.clone();
                let eng = eng.clone();
                if cmd == "quit" || cmd == "quit-keep" {
                    let _ = slint::invoke_from_event_loop(move || {
                        let shown = engine::OFFICIAL.load(Ordering::Relaxed) || w.upgrade().is_some_and(|u| u.window().is_visible() && !u.window().is_minimized());
                        let _ = c.write_all(if shown { b"ok visible\n" } else { b"ok hidden\n" });
                        drop(c);
                        log(&format!("выход по просьбе установщика ({cmd})"));
                        quit_app(&w, &eng, cmd == "quit-keep");
                    });
                } else {
                    let addon = cmd.strip_prefix(hyperion_shared::ADDON_CMD).map(|p| std::path::PathBuf::from(p.trim_start()));
                    if LEAVING.load(Ordering::Relaxed) {
                        *AGAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some((listener, addon));
                        return;
                    }
                    let _ = slint::invoke_from_event_loop(move || {
                        open_hyperion(&w, &eng);
                        ask_addon(&w, addon);
                    });
                }
            }
        });
    }

    let menu = Menu::new();
    let open = MenuItem::new(tr!("Открыть Hyperion"), true, None);
    let official = MenuItem::new(tr!("Открыть обычный Spotify"), true, None);
    let mini = MenuItem::new(pip_menu_open(), true, None);
    let quit = MenuItem::new(tr!("Выход"), true, None);
    let _ = menu.append_items(&[&open, &official, &mini, &PredefinedMenuItem::separator(), &quit]);
    let tray_icon = logo::tray_image();
    let mut tb = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("Hyperion");
    if let Some(i) = tray_icon {
        tb = tb.with_icon(i);
    }
    let _tray = tb.build().expect("трей");
    logo::set_tray(_tray.clone());
    let (open_id, official_id, quit_id, mini_id) = (open.id().clone(), official.id().clone(), quit.id().clone(), mini.id().clone());
    PIP_ITEM.with(|p| *p.borrow_mut() = Some(mini));
    TRAY_ITEMS.with(|t| *t.borrow_mut() = vec![open.clone(), official.clone(), quit.clone()]);

    ui.window().on_close_requested(|| {
        with(|st| {
            if vis_open(st) {
                vis_enable(st, false);
            }
        });
        slint::CloseRequestResponse::HideWindow
    });

    {
        let w = weak.clone();
        thumbbar::on_click(move |id| {
            if let Some(u) = w.upgrade() {
                let s = u.global::<Store>();
                match id {
                    thumbbar::PREV => s.invoke_prev(),
                    thumbbar::TOGGLE => s.invoke_toggle(),
                    thumbbar::NEXT => s.invoke_next(),
                    _ => {}
                }
            }
        });
    }

    {
        let w = weak.clone();
        let eng = eng.clone();
        let on: Box<dyn Fn(Option<tray_icon::menu::MenuId>)> = Box::new(move |id| {
            let Some(id) = id else {
                open_hyperion(&w, &eng);
                return;
            };
            if id == open_id {
                open_hyperion(&w, &eng);
            } else if id == official_id {
                let _ = eng.send(engine::EngReq::ShowOfficial(frame::placement()));
            } else if id == mini_id {
                if pip::is_open() {
                    pip_close(false);
                } else if let Some(u) = w.upgrade() {
                    pip_open(&u);
                }
            } else if id == quit_id {
                LEAVING.store(true, Ordering::Relaxed);
                quit_app(&w, &eng, false);
            }
        });
        TRAY_ON.with(|t| *t.borrow_mut() = Some(on));
        let tray_on = |id: Option<tray_icon::menu::MenuId>| {
            let _ = slint::invoke_from_event_loop(move || {
                TRAY_ON.with(|t| {
                    if let Some(f) = t.borrow().as_ref() {
                        f(id);
                    }
                })
            });
        };
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                tray_on(None);
            }
        }));
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| tray_on(Some(ev.id))));
    }

    if let Some(p) = update::place_arg().or_else(frame::saved_place) {
        frame::place_hidden(p);
    }
    if !std::env::args().any(|a| a == "--hidden") {
        show(&weak);
    }
    ask_addon(&weak, addon);
    update::mark_started();
    let _ = slint::run_event_loop_until_quit();
    log("выход");
    let again = AGAIN.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((listener, addon)) = again {
        drop(listener);
        start_again(addon);
    }
}

fn quit_app(w: &slint::Weak<AppWindow>, eng: &std::sync::mpsc::Sender<engine::EngReq>, keep_spotify: bool) {
    update::mark_exit();
    if sys::AD_MUTED.load(Ordering::Relaxed) {
        sys::mute_spotify(false);
        std::thread::sleep(Duration::from_millis(300));
    }
    pip::close();
    import_ui::flush(keep_spotify);
    volume::flush();
    frame::save_place();
    if let Some(u) = w.upgrade() {
        let _ = u.hide();
    }
    if keep_spotify {
        engine::QUIT.store(true, Ordering::Relaxed);
        let _ = slint::quit_event_loop();
        return;
    }
    let eng = eng.clone();
    std::thread::spawn(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = eng.send(engine::EngReq::Quit(tx));
        engine::QUIT.store(true, Ordering::Relaxed);
        if rx.recv_timeout(Duration::from_secs(5)).is_err() {
            engine::kill_spotify();
        }
        let _ = slint::invoke_from_event_loop(|| {
            let _ = slint::quit_event_loop();
        });
    });
}

fn apply_update(w: &slint::Weak<AppWindow>, eng: &std::sync::mpsc::Sender<engine::EngReq>, hidden: bool) -> Result<(), String> {
    let place = if hidden { None } else { frame::placement() };
    let adopt = !hidden;
    update::start_apply(&update::How { hidden, adopt, place })?;
    update::applying();
    quit_app(w, eng, true);
    Ok(())
}

fn wire(ui: &AppWindow) {
    let s = ui.global::<Store>();
    s.on_want(|key: SharedString| with(|st| want(st, key.as_str())));

    s.on_content_width(|w: f32| {
        thread_local! {
            static LAST_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
        }
        let jump = LAST_W.with(|l| (l.replace(w) - w).abs() >= 200.0);
        with(|st| {
            let px = card_px_for(w);
            if px == st.card_px {
                st.card_timer.stop();
                return;
            }
            if jump {
                st.card_timer.stop();
                set_card_px(st, px);
                return;
            }
            st.card_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(250), move || with(|st| set_card_px(st, px)));
        })
    });
    s.on_want_meta(|uri: SharedString| {
        with(|st| {
            if !uri.starts_with("spotify:track:") || !st.meta_asked.insert(uri.to_string()) {
                return;
            }
            st.meta_wanted.push(uri.to_string());
            if !st.meta_timer.running() {
                st.meta_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(40), || {
                    with(|st| {
                        let list = std::mem::take(&mut st.meta_wanted);
                        if !list.is_empty() {
                            let _ = st.data.send(Req::Meta(list));
                        }
                    })
                });
            }
        })
    });
    s.on_go_home(|| with(|st| set_page(st, Page::Home)));
    s.on_go_search(|| with(|st| set_page(st, Page::Search)));
    s.on_back(|| {
        with(|st| {
            if let Some(p) = st.history.pop() {
                st.future.push(st.page.clone());
                show_page(st, p);
            }
        })
    });
    s.on_forward(|| {
        with(|st| {
            if let Some(p) = st.future.pop() {
                st.history.push(st.page.clone());
                show_page(st, p);
            }
        })
    });
    s.on_set_lib_sort(|k: SharedString| {
        with(|st| {
            if let Some(u) = st.ui.upgrade() {
                u.global::<Store>().set_lib_sort(k);
            }
            rebuild_library(st);
        })
    });
    s.on_lib_query_changed(|_q: SharedString| with(|st| rebuild_library(st)));
    s.on_set_d_sort(|k: SharedString| {
        with(|st| {
            if let Some(u) = st.ui.upgrade() {
                u.global::<Store>().set_d_sort(k);
            }
            rebuild_detail(st);
        })
    });
    s.on_d_query_changed(|_q: SharedString| with(|st| rebuild_detail(st)));
    s.on_row_action(|action: SharedString, uri: SharedString, extra: SharedString| {
        with(|st| {
            if action.as_str() == "removerow" {
                let Some(pos) = extra.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) else { return };
                if st.d_data.get(pos).is_none_or(|r| r.uri != uri.as_str()) {
                    return;
                }
                let playlist = st.d_uri.clone();
                st.d_data.remove(pos);
                st.d_uris = st.d_data.iter().map(|t| t.uri.clone()).collect();
                rebuild_detail_in(st, true);
                let keep = st.d_data.iter().filter(|r| r.uri == uri.as_str()).count();
                gone_note(st, &playlist, uri.as_str(), keep, Some(pos));
                if !st.d_data.iter().any(|r| r.uri == uri.as_str()) {
                    if let Some(l) = st.save_in.get_mut(uri.as_str()) {
                        l.remove(&playlist);
                    }
                }
                let _ = st.data.send(Req::RemoveRow { playlist, track: uri.to_string(), pos });
                return;
            }
            let req = match action.as_str() {
                "offline-on" => Req::Offline { uri: uri.to_string(), on: true },
                "offline-off" => Req::Offline { uri: uri.to_string(), on: false },
                "radio" => Req::Radio(uri.to_string()),
                a => Req::RowAction { action: a.to_string(), uri: uri.to_string(), extra: extra.to_string() },
            };
            let _ = st.data.send(req);
        })
    });
    s.on_copy_link(|uri: SharedString| {
        with(|st| {
            let mut parts = uri.split(':');
            let link = match (parts.next(), parts.next(), parts.next()) {
                (Some("spotify"), Some(kind), Some(id)) => format!("https://open.spotify.com/{kind}/{id}"),
                _ => uri.to_string(),
            };
            let ok = sys::copy_text(&link);
            show_toast(st, &if ok { tr!("Ссылка скопирована") } else { tr!("Не удалось скопировать") });
        })
    });
    {
        let w = ui.as_weak();
        s.on_toggle_offline(move || {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            let on = !s.get_d_offline();
            with(|st| {
                let _ = st.data.send(Req::Offline { uri: st.d_uri.clone(), on });
            });
        });
    }
    let w = ui.as_weak();
    s.on_open(move |uri: SharedString| {
        fold_stage(&w);
        with(|st| {
            recent_note(st, &uri);
            set_page(st, Page::Detail(uri.to_string()))
        })
    });
    s.on_recent_remove(|uri: SharedString| {
        with(|st| {
            st.recent.retain(|x| x.uri != uri.as_str());
            recent::save(&st.recent);
            recent_show(st);
        })
    });
    s.on_recent_clear(|| {
        with(|st| {
            st.recent.clear();
            recent::save(&st.recent);
            recent_show(st);
        })
    });
    s.on_edit_details(|uri: SharedString, pick: bool| with(|st| ed_open(st, uri.to_string(), pick)));
    s.on_ed_pick(|| with(ed_pick));
    s.on_ed_save(|| with(ed_save));
    {
        let w = ui.as_weak();
        s.on_toggle_public(move || {
            let Some(u) = w.upgrade() else { return };
            let on = !u.global::<Store>().get_d_public();
            with(|st| drop(st.data.send(Req::SetPublic { uri: st.d_uri.clone(), on })));
        });
        let w = ui.as_weak();
        s.on_toggle_saved(move || {
            let Some(u) = w.upgrade() else { return };
            let on = !u.global::<Store>().get_d_saved();
            with(|st| drop(st.data.send(Req::Save { uri: st.d_uri.clone(), on })));
        });
        let w = ui.as_weak();
        s.on_toggle_published(move || {
            let Some(u) = w.upgrade() else { return };
            let on = !u.global::<Store>().get_d_published();
            with(|st| drop(st.data.send(Req::SetPublished { uri: st.d_uri.clone(), on })));
        });
        let w = ui.as_weak();
        s.on_toggle_follow(move || {
            let Some(u) = w.upgrade() else { return };
            let on = !u.global::<Store>().get_d_following();
            with(|st| drop(st.data.send(Req::Follow { uri: st.d_uri.clone(), on })));
        });
    }
    s.on_toggle_mix(|on: bool| with(|st| drop(st.data.send(Req::SetMix { uri: st.d_uri.clone(), on }))));
    {
        let w = ui.as_weak();
        s.on_play_shuffled(move |uri: SharedString| {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_p_context(uri.clone());
            }
            with(|st| {
                recent_note(st, &uri);
                let _ = st.data.send(Req::PlayShuffled(uri.to_string()));
            })
        });
    }
    {
        let w = ui.as_weak();
        s.on_queue_all(move || {
            let open = w.upgrade().is_some_and(|u| u.global::<Store>().get_queue_open());
            with(|st| {
                let _ = st.data.send(Req::QueueAll(st.d_uris.clone()));
                if open {
                    let _ = st.data.send(Req::Queue);
                }
            })
        });
        let w = ui.as_weak();
        s.on_toggle_ignored(move || {
            let Some(u) = w.upgrade() else { return };
            let on = !u.global::<Store>().get_d_ignored();
            with(|st| drop(st.data.send(Req::IgnoreRecs { uri: st.d_uri.clone(), on })));
        });
        let w = ui.as_weak();
        s.on_d_banner_size(move |w0: f32, h0: f32| {
            let wh = (w0.round().max(0.0) as u32, h0.round().max(0.0) as u32);
            let ui = w.clone();
            with(|st| {
                if wh == st.d_banner_wh {
                    st.banner_timer.stop();
                    return;
                }
                let jump = st.d_banner_wh.0 == 0 || (wh.0 as i64 - st.d_banner_wh.0 as i64).abs() >= 200 || st.d_banner_src.is_empty();
                if jump {
                    st.banner_timer.stop();
                    st.d_banner_wh = wh;
                    if let Some(u) = ui.upgrade() {
                        banner_load(st, &u.global::<Store>());
                    }
                    return;
                }
                st.banner_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(250), move || {
                    with(|st| {
                        st.d_banner_wh = wh;
                        if let Some(u) = ui.upgrade() {
                            banner_load(st, &u.global::<Store>());
                        }
                    })
                });
            })
        });
    }
    {
        let w = ui.as_weak();
        s.on_toggle_devices(move || {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            let open = !s.get_devices_open();
            let v = u.global::<VisStore>();
            let mini = open && v.get_mode() == "mini";
            if mini {
                set_vis_mode(&v, "");
            }
            if open {
                s.set_queue_open(false);
            }
            s.set_devices_open(open);
            if mini {
                with(|st| vis_enable(st, false));
            }
            if open {
                with(|st| drop(st.data.send(Req::Devices)));
            }
        });
    }
    s.on_devices_want(|| {
        with(|st| {
            if !away(st) {
                let _ = st.data.send(Req::Devices);
            }
        })
    });
    s.on_transfer(|id: SharedString| with(|st| drop(st.data.send(Req::Transfer(id.to_string())))));
    s.on_open_section(|i: i32| with(|st| set_page(st, Page::Section(i.max(0) as usize))));
    {
        let w = ui.as_weak();
        s.on_open_vis(move || {
            let Some(u) = w.upgrade() else { return };
            let v = u.global::<VisStore>();
            let open = v.get_mode().is_empty();
            set_vis_mode(&v, if open { "mini" } else { "" });
            mini_takes_slot(&u);
            save_drawer(open);
            with(|st| vis_enable(st, open));
        });
    }
    {
        let v = ui.global::<VisStore>();
        let w = ui.as_weak();
        v.on_set_mode(move |m: SharedString| {
            if m == "mini" {
                save_drawer(true);
            }
            if let Some(u) = w.upgrade() {
                set_vis_mode(&u.global::<VisStore>(), &m);
                mini_takes_slot(&u);
            }
            with(|st| vis_enable(st, true));
        });
        let w2 = ui.as_weak();
        v.on_open(move |uri: SharedString| {
            fold_stage(&w2);
            with(|st| set_page(st, Page::Detail(uri.to_string())))
        });
        v.set_bars(saved_bars());
        let w = ui.as_weak();
        v.on_toggle_pip(move || {
            if pip::is_open() {
                let _ = slint::Timer::single_shot(Duration::ZERO, || pip_close(false));
            } else if let Some(u) = w.upgrade() {
                pip_open(&u);
            }
        });
        let w = ui.as_weak();
        v.on_ctl_idle(move || {
            let Some(u) = w.upgrade() else { return };
            let h = frame::main_hwnd();
            if h.0.is_null() {
                return;
            }
            let mut p = windows::Win32::Foundation::POINT::default();
            unsafe {
                if windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p).is_err() {
                    return;
                }
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut p);
            }
            let scale = u.window().scale_factor();
            u.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(p.x as f32 / scale, p.y as f32 / scale) });
        });
        let w = ui.as_weak();
        v.on_toggle_bars(move || {
            let on = !saved_bars();
            save_bars(on);
            if let Some(u) = w.upgrade() {
                u.global::<VisStore>().set_bars(on);
            }
            with(|st| {
                st.p_np_key.clear();
                vis_cover(st);
            });
        });
        v.on_np_size(|px: f32| {
            let px = px.round().max(16.0) as u32;
            with(|st| {
                if px == st.np_px {
                    st.np_timer.stop();
                    return;
                }
                let old = st.np_px;
                let wait = if px > old + old / 8 { 0 } else if px + px / 8 < old { 420 } else { 150 };
                st.np_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(wait), move || {
                    with(|st| {
                        st.np_px = px;
                        let key = format!("{px}|{}", st.p_vis_src);
                        if saved_bars() || st.p_vis_src.is_empty() || key == st.p_np_key {
                            return;
                        }
                        st.p_np_key = key.clone();
                        match st.imgs.get(&key).cloned() {
                            Some(img) => {
                                if let Some(u) = st.ui.upgrade() {
                                    let v = u.global::<VisStore>();
                                    v.set_np_cover(img);
                                    v.set_np_has_cover(true);
                                }
                            }
                            None => want(st, &key),
                        }
                    })
                });
            });
        });
        v.on_bg_size(|w: f32, h: f32| {
            thread_local! {
                static BG_TIMER: slint::Timer = slint::Timer::default();
            }
            let size = (w.round().max(0.0) as u32, h.round().max(0.0) as u32);
            BG_TIMER.with(|t| {
                let wait = if size.0 > size.1 { 520 } else { 250 };
                t.start(slint::TimerMode::SingleShot, Duration::from_millis(wait), move || {
                    with(|st| {
                        st.bg_size = size;
                        vis_bg(st);
                    })
                })
            });
        });
        v.on_cover_size(|d: f32, side: f32| {
            let px = d.round().max(16.0) as u32;
            let side = side.round().max(16.0) as u32;
            with(|st| {
                if px == st.vis_px && side == st.vis_side {
                    return;
                }
                let wait = if px > st.vis_px + st.vis_px / 8 { 0 } else if px + px / 8 < st.vis_px { 420 } else { 150 };
                st.vis_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(wait), move || {
                    with(|st| {
                        st.vis_px = px;
                        st.vis_side = side;
                        thumb_sizes(st);
                        vis_cover(st);
                        vis_halo(st);
                    })
                });
            })
        });
        let w = ui.as_weak();
        v.on_close(move || {
            save_drawer(false);
            if let Some(u) = w.upgrade() {
                set_vis_mode(&u.global::<VisStore>(), "");
            }
            with(|st| vis_enable(st, false));
        });
    }
    s.on_open_settings(|| with(|st| set_page(st, Page::Settings)));
    import_ui::wire(&ui);
    s.on_set_setting(|key: SharedString, value: i32| with(|st| drop(st.data.send(Req::SetSetting { key: key.to_string(), value }))));
    s.set_canvas_on(sys::canvas_on());
    s.set_lang(sys::lang().as_deref().and_then(lang_index).map(|i| i as i32 + 1).unwrap_or(0));
    ui.global::<Theme>().set_follow(sys::theme_follow());
    s.set_mute_ads(sys::mute_ads());
    {
        let w = ui.as_weak();
        s.on_set_mute_ads(move |on: bool| {
            sys::set_mute_ads(on);
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_mute_ads(on);
            }
            if !on && with(|st| std::mem::take(&mut st.ad_muted)) {
                sys::mute_spotify(false);
            }
        });
    }
    sys::AD_MUTED.store(sys::ad_left(), Ordering::Relaxed);
    addons_ui::wire(&ui);
    {
        let w = ui.as_weak();
        s.on_set_theme_follow(move |on: bool| {
            sys::set_theme_follow(on);
            if let Some(u) = w.upgrade() {
                u.global::<Theme>().set_follow(on);
                cover_color(&u, None);
                with(|st| {
                    sync_vis(st);
                    vis_halo(st);
                });
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_set_lang(move |v: i32| {
            let i = if v <= 0 { None } else { Some((v - 1) as usize) };
            sys::set_lang(i.map(|i| if i == 0 { "ru" } else { i18n::LANGS[i].0 }));
            i18n::select(i.unwrap_or_else(i18n::system));
            log(&format!("язык окна: {}", i18n::LANGS[i18n::current()].1));
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_lang(v.max(0));
            }
            with(relang);
            addon_host::locale_changed();
        });
    }
    {
        let w = ui.as_weak();
        s.on_set_canvas(move |on: bool| {
            sys::set_canvas_on(on);
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_canvas_on(on);
            }
            with(canvas_sync);
        });
    }
    {
        let w = ui.as_weak();
        s.on_set_autostart(move |on: bool| {
            sys::set_autostart(on);
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_autostart(sys::autostart());
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_clear_cache(move || {
            let w = w.clone();
            std::thread::spawn(move || {
                sys::clear_cache();
                let mb = sys::cache_mb();
                let _ = w.upgrade_in_event_loop(move |u| u.global::<Store>().set_cache_size(tr!("{} МБ", format!("{mb:.0}")).into()));
            });
        });
    }
    {
        let w = ui.as_weak();
        s.on_search(move |q: SharedString| {
            let q = q.trim().to_string();
            if q.is_empty() {
                return;
            }
            let dup = with(|st| {
                let d = st.last_search.as_ref().is_some_and(|(lq, at)| *lq == q && at.elapsed() < Duration::from_secs(5));
                st.last_search = Some((q.clone(), std::time::Instant::now()));
                d
            });
            if dup {
                return;
            }
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_searching(true);
            }
            with(|st| {
                let _ = st.data.send(Req::Search(q));
            });
        });
    }
    {
        let w = ui.as_weak();
        s.on_play(move |uri: SharedString| {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_p_context(uri.clone());
            }
            with(|st| {
                recent_note(st, &uri);
                let _ = st.data.send(Req::Play(uri.to_string()));
            });
        });
    }
    s.on_play_row(|i: i32| {
        with(|st| {
            let Some(&index) = st.d_view.get(i.max(0) as usize) else { return };
            let _ = st.data.send(Req::PlayRow { ctx: st.d_ctx.clone(), uris: st.d_uris.clone(), index });
        })
    });
    s.on_rec_add(|i: i32| with(|st| rec_add(st, i.max(0) as usize)));
    s.on_rec_play(|i: i32| {
        with(|st| {
            let i = i.max(0) as usize;
            let uris: Vec<String> = st.recs.iter().take(RECS_SHOWN).map(|r| r.uri.clone()).collect();
            if i >= uris.len() {
                return;
            }
            let _ = st.data.send(Req::PlayRecs { playlist: st.recs_for.clone(), uris, index: i });
        })
    });
    s.on_rec_refresh(|| {
        with(|st| {
            let n = st.recs.len().min(RECS_SHOWN);
            st.recs.drain(..n);
            recs_show(st);
            recs_fill(st);
        })
    });
    {
        let w = ui.as_weak();
        s.on_toggle(move || {
            if let Some(u) = w.upgrade() {
                let s = u.global::<Store>();
                s.set_p_playing(!s.get_p_playing());
                thumbbar::set_playing(frame::main_hwnd(), s.get_p_playing());
            }
            with(|st| {
                let _ = st.smtc.send(smtc::Cmd::Toggle);
            });
        });
    }
    s.on_next(|| {
        with(|st| {
            let _ = st.smtc.send(smtc::Cmd::Next);
        })
    });
    s.on_prev(|| {
        with(|st| {
            let _ = st.smtc.send(smtc::Cmd::Prev);
        })
    });
    s.on_seek(|frac: f32| {
        with(|st| {
            if let Some(n) = st.now.as_mut() {
                if n.dur > 0.0 {
                    let pos = n.dur * frac.clamp(0.0, 1.0) as f64;
                    n.pos = pos;
                    n.at = smtc::unix_now();
                    if let Some(k) = st.stuck.as_mut().filter(|k| k.0.is_some()) {
                        k.0 = Some(pos);
                    }
                    smtc::TURN.fetch_add(1, Ordering::Relaxed);
                    let _ = st.data.send(Req::Seek(pos * 1000.0));
                }
            }
            tick_position(st);
        })
    });
    {
        let w = ui.as_weak();
        s.on_volume(move |v: f32| {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_p_volume(v);
            }
            with(|st| {
                st.vol_local = Some(Instant::now());
            });
            volume::changed(v);
            set_volume(v);
        });
    }
    {
        let w = ui.as_weak();
        s.on_shuffle(move || {
            let on = w.upgrade().map(|u| !u.global::<Store>().get_p_shuffle()).unwrap_or(true);
            with(|st| {
                let _ = st.smtc.send(smtc::Cmd::Shuffle(on));
            });
        });
    }
    {
        let w = ui.as_weak();
        s.on_repeat(move || {
            let next = w.upgrade().map(|u| (u.global::<Store>().get_p_repeat() + 1) % 3).unwrap_or(1);
            with(|st| {
                let _ = st.smtc.send(smtc::Cmd::Repeat(next));
            });
        });
    }
    {
        let w = ui.as_weak();
        s.on_like(move || {
            let uri = w.upgrade().map(|u| u.global::<Store>().get_p_uri().to_string()).unwrap_or_default();
            if !uri.is_empty() {
                with(|st| {
                    let _ = st.data.send(Req::Like(uri));
                });
            }
        });
    }
    s.on_official(|| with(|st| drop(st.eng.send(engine::EngReq::ShowOfficial(frame::placement())))));
    {
        let w = ui.as_weak();
        s.on_save_open(move |track: SharedString| {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_save_query("".into());
                u.global::<Store>().set_save_list(false);
            }
            with(|st| {
                st.save_list = false;
                st.save_track = track.to_string();
                st.save_local.clear();
                save_rebuild(st);
                let _ = st.data.send(Req::SavedIn(track.to_string()));
            });
        });
        s.on_save_filter(|_q: SharedString| with(save_rebuild));
        let w = ui.as_weak();
        s.on_save_open_list(move || {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_save_query("".into());
                u.global::<Store>().set_save_list(true);
            }
            with(|st| {
                st.save_list = true;
                st.save_track.clear();
                save_rebuild(st);
            });
        });
        let w = ui.as_weak();
        s.on_save_toggle(move |uri: SharedString| {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            with(|st| {
                if st.save_list {
                    let title = (0..st.save_items.row_count()).filter_map(|i| st.save_items.row_data(i)).find(|it| it.uri == uri).map(|it| it.title.to_string()).unwrap_or_default();
                    let _ = st.data.send(Req::AddAll { to: uri.to_string(), title, uris: st.d_uris.clone() });
                    return;
                }
                let track = st.save_track.clone();
                if track.is_empty() {
                    return;
                }
                let playing = track == s.get_p_uri().as_str();
                if uri.as_str() == data::LIKED {
                    let on = (0..st.save_items.row_count()).filter_map(|i| st.save_items.row_data(i)).any(|it| it.uri.as_str() == data::LIKED && it.checked);
                    let _ = st.data.send(Req::RowAction { action: if on { "unlike" } else { "like" }.into(), uri: track, extra: String::new() });
                    return;
                }
                let list = uri.to_string();
                let set = st.save_in.entry(track.clone()).or_default();
                let was = set.remove(&list);
                if !was {
                    set.insert(list.clone());
                }
                st.save_local.insert(list.clone(), !was);
                if was {
                    let _ = st.data.send(Req::RowAction { action: "removefrom".into(), uri: track.clone(), extra: list.clone() });
                    gone_note(st, &list, &track, 0, None);
                    if st.d_uri == list {
                        drop_rows(st, |r| r.uri == track);
                    }
                } else {
                    if let Some(v) = st.gone.get_mut(&list) {
                        v.retain(|g| g.track != track);
                        if v.is_empty() {
                            st.gone.remove(&list);
                        }
                    }
                    let _ = st.data.send(Req::RowAction { action: "addto".into(), uri: track.clone(), extra: list });
                }
                if playing {
                    s.set_p_saved(saved_any(st, &track));
                }
                save_rebuild(st);
            })
        });
    }
    s.set_artist_open(saved_artist());
    {
        let w = ui.as_weak();
        s.on_toggle_artist(move || {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            let on = !s.get_artist_open();
            s.set_artist_open(on);
            save_artist(on);
            let uri = s.get_p_uri().to_string();
            if on && !uri.is_empty() {
                with(|st| drop(st.data.send(Req::NowArtist(uri))));
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_toggle_queue(move || {
            let Some(u) = w.upgrade() else { return };
            let s = u.global::<Store>();
            let open = !s.get_queue_open();
            let v = u.global::<VisStore>();
            let mini = open && v.get_mode() == "mini";
            if mini {
                set_vis_mode(&v, "");
            }
            if open {
                s.set_devices_open(false);
            }
            s.set_queue_open(open);
            if mini {
                with(|st| vis_enable(st, false));
            }
            if open {
                with(|st| {
                    let _ = st.data.send(Req::Queue);
                });
            }
        });
    }
    {
        let w = ui.as_weak();
        s.on_set_filter(move |f: SharedString| {
            if let Some(u) = w.upgrade() {
                u.global::<Store>().set_lib_filter(f.clone());
            }
            with(|st| {
                if st.lib_filter != f.as_str() {
                    st.lib_filter = f.to_string();
                    st.library_data.clear();
                    st.library.set_vec(Vec::new());
                    let _ = st.data.send(Req::Library(f.to_string()));
                }
            });
        });
    }
}
