// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::api::Api;
use crate::cli;
use crate::engine::EngReq;
use serde_json::{json, Value};
use crate::i18n::{trn, trn_with};
use crate::tr;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const LIKED: &str = "hyperion:liked";
const YOUR_LIBRARY: &str = "spotify.your_library_esperanto.proto.YourLibraryService";
const COLLECTION: &str = "spotify.collection_esperanto.proto.CollectionService";

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CardD {
    pub uri: String,
    pub title: String,
    pub subtitle: String,
    pub img: String,
    pub round: bool,
    pub pinned: bool,
    pub offline: bool,
    pub added: i64,
    pub played: i64,
    pub owner: String,
    pub own: bool,
    #[serde(default)]
    pub rank: i64,
    #[serde(default)]
    pub links: Vec<(String, String)>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RowD {
    pub uri: String,
    pub title: String,
    pub artists: String,
    pub album: String,
    pub duration: String,
    pub img: String,
    pub album_uri: String,
    pub artist_uri: String,
    #[serde(default)]
    pub links: Vec<(String, String)>,
    #[serde(default)]
    pub added: i64,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub by_uri: String,
    #[serde(default)]
    pub by_img: String,
    #[serde(default)]
    pub plays: String,
    #[serde(default)]
    pub bpm: u32,
    #[serde(default)]
    pub camelot: String,
    #[serde(default)]
    pub camelot_color: String,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ShelfD {
    pub title: String,
    pub items: Vec<CardD>,
    #[serde(default)]
    pub spot: bool,
    #[serde(default)]
    pub over: String,
    #[serde(default)]
    pub head: Option<CardD>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DetailD {
    pub uri: String,
    pub kind: String,
    #[serde(default)]
    pub head_links: Vec<(String, String)>,
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub published: bool,
    #[serde(default)]
    pub following: Option<bool>,
    #[serde(default)]
    pub saved: Option<bool>,
    #[serde(default)]
    pub mix_can: bool,
    #[serde(default)]
    pub mix: bool,
    #[serde(default)]
    pub collab: bool,
    #[serde(default)]
    pub banner: String,
    #[serde(default)]
    pub ignored: Option<bool>,
    pub title: String,
    pub sub: String,
    pub desc: String,
    pub img: String,
    pub round: bool,
    pub artist: bool,
    pub tracks_title: String,
    pub tracks: Vec<RowD>,
    pub shelves: Vec<ShelfD>,
    pub context: String,
    pub partial: bool,
    #[serde(default)]
    pub more: bool,
}

pub enum Req {
    Library(String),
    Home,
    Search(String),
    Open(String),
    Play(String),
    PlayRow { ctx: String, uris: Vec<String>, index: usize },
    Seek(f64),
    Like(String),
    TrackChanged,
    Queue,
    Profile,
    Relang,
    Relogin,
    Meta(Vec<String>),
    Offline { uri: String, on: bool },
    SetPublic { uri: String, on: bool },
    EditDetails { uri: String, name: Option<String>, desc: Option<String>, image: Option<String> },
    Follow { uri: String, on: bool },
    SetPublished { uri: String, on: bool },
    Save { uri: String, on: bool },
    SetMix { uri: String, on: bool },
    Settings,
    SetSetting { key: String, value: i32 },
    RowAction { action: String, uri: String, extra: String },
    RemoveRow { playlist: String, track: String, pos: usize },
    SavedIn(String),
    NowArtist(String),
    Canvas(String),
    Radio(String),
    Recs { playlist: String, skip: Vec<String>, count: usize, first: bool },
    RecAdd { playlist: String, row: RowD },
    PlayRecs { playlist: String, uris: Vec<String>, index: usize },
    PlayShuffled(String),
    QueueAll(Vec<String>),
    IgnoreRecs { uri: String, on: bool },
    AddAll { to: String, title: String, uris: Vec<String> },
    Devices,
    Transfer(String),
}

#[derive(Clone, Default)]
pub struct DeviceD {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
    pub me: bool,
}

#[derive(Clone, Default)]
pub struct ArtistD {
    pub track: String,
    pub uri: String,
    pub name: String,
    pub sub: String,
    pub bio: String,
    pub banner: String,
}

#[derive(Clone, Default)]
pub struct MetaD {
    pub uri: String,
    pub img: String,
    pub duration: String,
    pub album_uri: String,
    pub artist_uri: String,
    pub links: Vec<(String, String)>,
}

pub enum Out {
    Library(String, Vec<CardD>),
    LibraryAgain(String),
    Home(Vec<CardD>, Vec<ShelfD>),
    HomeFailed,
    Search(String, Vec<RowD>, Vec<ShelfD>),
    Detail(DetailD),
    DetailFailed(String),
    Now { uri: String, title: String, liked: bool, liked_ok: bool, volume: Option<f32>, img: String, album_uri: String, artist_uri: String, artists: Vec<(String, String)> },
    Liked { uri: String, on: bool },
    SavedIn { track: String, liked: Option<bool>, lists: Option<Vec<String>> },
    RowGone { playlist: String, track: String },
    RowBack { playlist: String, track: String },
    AddBack { playlist: String, track: String },
    Playing(String),
    Queue(Vec<RowD>),
    Profile { name: String, sub: String, img: String, uri: String },
    Meta { asked: Vec<String>, list: Vec<MetaD> },
    Offline { uri: String, on: bool },
    Public { uri: String, on: bool },
    Edited { uri: String, name: Option<String>, desc: Option<String>, image: Option<String>, err: String },
    Following { uri: String, on: bool },
    Published { uri: String, on: bool },
    Saved { uri: String, on: bool },
    Toast(String),
    NowArtist(ArtistD),
    Canvas { track: String, asked: String, url: String, kind: String },
    Settings(Value),
    Mix { uri: String, can: bool, on: bool },
    Attrs { uri: String, items: Vec<(String, Option<AudioAttrs>)> },
    Radio(String),
    Recs { playlist: String, rows: Vec<RowD>, asked: usize },
    RecAdded { playlist: String, row: RowD, ok: bool },
    Ignored { uri: String, on: bool },
    Devices(Vec<DeviceD>),
}

#[derive(Clone)]
pub struct DataTx {
    main: mpsc::Sender<Req>,
    now: mpsc::Sender<Req>,
    play: mpsc::Sender<Req>,
}

impl DataTx {
    pub fn send(&self, r: Req) -> Result<(), mpsc::SendError<Req>> {
        match r {
            Req::TrackChanged => self.now.send(r),
            Req::Play(_) | Req::PlayRow { .. } | Req::PlayRecs { .. } | Req::PlayShuffled(_) | Req::Seek(_) => self.play.send(r),
            Req::Relogin => {
                let _ = self.now.send(Req::Relogin);
                let _ = self.play.send(Req::Relogin);
                self.main.send(r)
            }
            r => self.main.send(r),
        }
    }
}

fn worker(eng: mpsc::Sender<EngReq>, out: std::sync::Arc<dyn Fn(Out) + Send + Sync>) -> Worker {
    Worker { api: Api::new(eng), out, user: None, meta: HashMap::new(), pages: HashMap::new(), last_play: None, profile: None, artists: HashMap::new(), quiet_early: false, mix_hint: false, radio: HashMap::new(), radio_logged: false, recs: HashMap::new(), recs_logged: false }
}

pub fn spawn(eng: mpsc::Sender<EngReq>, out: std::sync::Arc<dyn Fn(Out) + Send + Sync>) -> DataTx {
    let (now_tx, now_rx) = mpsc::channel::<Req>();
    {
        let mut w = worker(eng.clone(), out.clone());
        std::thread::spawn(move || {
            while let Ok(r) = now_rx.recv() {
                let mut last = r;
                while let Ok(r) = now_rx.try_recv() {
                    if matches!(last, Req::Relogin) {
                        w.handle(last);
                    }
                    last = r;
                }
                w.handle(last);
            }
        });
    }
    let (play_tx, play_rx) = mpsc::channel::<Req>();
    {
        let mut w = worker(eng.clone(), out.clone());
        std::thread::spawn(move || {
            while let Ok(r) = play_rx.recv() {
                w.handle(r);
            }
        });
    }
    let (tx, rx) = mpsc::channel::<Req>();
    std::thread::spawn(move || {
        let mut w = worker(eng, out);
        while let Ok(first) = rx.recv() {
            let mut batch = vec![first];
            while let Ok(r) = rx.try_recv() {
                batch.push(r);
            }
            let last_search = batch.iter().rposition(|r| matches!(r, Req::Search(_)));
            let last_open = batch.iter().rposition(|r| matches!(r, Req::Open(_)));
            let mut open = None;
            let mut track = None;
            let mut rest = Vec::new();
            for (i, r) in batch.into_iter().enumerate() {
                match r {
                    Req::Search(_) if Some(i) != last_search => {}
                    Req::Open(_) if Some(i) == last_open => open = Some(r),
                    Req::Open(_) => {}
                    Req::TrackChanged => track = Some(Req::TrackChanged),
                    r => rest.push(r),
                }
            }
            for r in open.into_iter().chain(track).chain(rest) {
                w.handle(r);
            }
        }
    });
    DataTx { main: tx, now: now_tx, play: play_tx }
}

struct Worker {
    api: Api,
    out: std::sync::Arc<dyn Fn(Out) + Send + Sync>,
    user: Option<String>,
    meta: HashMap<String, Value>,
    pages: HashMap<String, (Instant, DetailD)>,
    last_play: Option<(String, Instant)>,
    profile: Option<(String, String, String)>,
    artists: HashMap<String, ArtistD>,
    quiet_early: bool,
    mix_hint: bool,
    radio: HashMap<String, String>,
    radio_logged: bool,
    recs: HashMap<String, (Instant, Vec<RowD>)>,
    recs_logged: bool,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn names(v: &Value) -> String {
    let arr = if v["items"].is_array() { &v["items"] } else { v };
    arr.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    if x.is_string() {
                        s(x)
                    } else if x["profile"]["name"].is_string() {
                        s(&x["profile"]["name"])
                    } else {
                        s(&x["name"])
                    }
                })
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn links(v: &Value) -> Vec<(String, String)> {
    let arr = if v["items"].is_array() { &v["items"] } else { v };
    arr.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    let name = if x.is_string() { s(x) } else if x["profile"]["name"].is_string() { s(&x["profile"]["name"]) } else { s(&x["name"]) };
                    (name, s(&x["uri"]))
                })
                .filter(|x| !x.0.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn owner_link(o: &Value) -> Vec<(String, String)> {
    let (n, u) = (s(&o["name"]), s(&o["uri"]));
    if n.is_empty() || u.is_empty() {
        Vec::new()
    } else {
        vec![(n, u)]
    }
}

fn first_uri(v: &Value) -> String {
    let arr = if v["items"].is_array() { &v["items"] } else { v };
    arr.as_array().and_then(|a| a.first()).map(|x| s(&x["uri"])).unwrap_or_default()
}

fn pick_big(sources: &Value) -> String {
    let Some(a) = sources.as_array() else { return String::new() };
    a.iter().max_by_key(|x| x["width"].as_i64().unwrap_or(0)).map(|x| s(&x["url"])).unwrap_or_default()
}

fn pick(sources: &Value) -> String {
    let Some(a) = sources.as_array() else { return String::new() };
    let mut best: Option<(i64, String)> = None;
    for x in a {
        let url = s(&x["url"]);
        if url.is_empty() {
            continue;
        }
        let w = x["width"].as_i64().unwrap_or(300);
        let d = (w - 300).abs();
        if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, url));
        }
    }
    best.map(|b| b.1).unwrap_or_default()
}

pub fn mmss(ms: u64) -> String {
    let t = ms / 1000;
    format!("{}:{:02}", t / 60, t % 60)
}

fn kind_of(t: &str) -> String {
    match t {
        "SINGLE" => tr!("Сингл"),
        "EP" => "EP".to_string(),
        "COMPILATION" => tr!("Сборник"),
        _ => tr!("Альбом"),
    }
}

impl Worker {
    fn emit(&self, o: Out) {
        (self.out)(o);
    }

    fn radio(&mut self, track: &str) -> Result<String, String> {
        if !is_track_uri(track) {
            return Err("не трек Spotify".into());
        }
        if let Some(p) = self.radio.get(track) {
            return Ok(p.clone());
        }
        let t0 = Instant::now();
        let v = self.api.spclient(&format!("/inspiredby-mix/v2/seed_to_playlist/{track}?response-format=json"))?;
        let text = v.to_string();
        if !self.radio_logged {
            self.radio_logged = true;
            crate::log(&format!("радио по треку: первый ответ за запуск, {} мс: {}", t0.elapsed().as_millis(), crate::http::head(&text, 400)));
        }
        let p = radio_parse(&v).ok_or_else(|| format!("в ответе нет плейлиста: {}", crate::http::head(&text, 300)))?;
        self.radio.insert(track.to_string(), p.clone());
        Ok(p)
    }

    fn recs(&mut self, playlist: &str, skip: &[String], count: usize, first: bool) -> Result<Vec<RowD>, String> {
        if first {
            if let Some((at, rows)) = self.recs.get(playlist) {
                if at.elapsed() < Duration::from_secs(300) {
                    return Ok(rows.clone());
                }
            }
        }
        let ids: Vec<&str> = skip.iter().filter_map(|u| u.strip_prefix("spotify:track:")).collect();
        let body = json!({ "playlistURI": playlist, "trackSkipIDs": ids, "numResults": count });
        let t0 = Instant::now();
        let v = self.api.spclient_post("/playlistextender/extendp/", &body)?;
        let rows = recs_parse(&v);
        if !self.recs_logged {
            self.recs_logged = true;
            crate::log(&format!("рекомендации: первый ответ за запуск, {} мс, треков {} из {count}", t0.elapsed().as_millis(), rows.len()));
        }
        if first {
            self.recs.insert(playlist.to_string(), (Instant::now(), rows.clone()));
        }
        Ok(rows)
    }

    fn remember_page(&mut self, uri: &str, d: &DetailD) {
        self.pages.insert(uri.to_string(), (Instant::now(), d.clone()));
        if self.pages.len() > 40 {
            let oldest = self.pages.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.pages.remove(&k);
            }
        }
        save_page(uri, d);
    }

    fn patch_page(&mut self, uri: &str, f: impl Fn(&mut DetailD)) {
        if let Some((_, d)) = self.pages.get_mut(uri) {
            f(d);
        }
        if let Some(mut d) = load_page(uri) {
            f(&mut d);
            save_page(uri, &d);
        }
    }

    fn liked_changed(&mut self, uri: &str, on: bool) {
        self.pages.remove(LIKED);
        if !on {
            if let Some(mut d) = load_page(LIKED) {
                d.tracks.retain(|t| t.uri != uri);
                save_page(LIKED, &d);
            }
        }
    }

    fn mix_info(&mut self, uri: &str) -> Option<(bool, bool)> {
        let js = format!("__h.mixInfo({})", serde_json::to_string(uri).unwrap_or_default());
        match self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
            Ok(Some(v)) => Some((v["can"] == true, v["on"] == true)),
            Ok(None) => None,
            Err(e) => {
                crate::log(&format!("микс: {e}"));
                None
            }
        }
    }

    fn attrs_after_mix(&mut self, uri: &str) {
        let n = self.pages.get(uri).map(|(_, d)| d.tracks.len()).filter(|&n| n > 0).unwrap_or(2000);
        let js = format!("__h.audioAttrs({},{n})", serde_json::to_string(uri).unwrap_or_default());
        match self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
            Ok(Some(v)) => {
                let items: Vec<(String, Option<AudioAttrs>)> = v["items"].as_array().into_iter().flatten().map(|x| (s(&x[0]), audio_attrs(x[1].as_str().unwrap_or("")))).collect();
                if items.is_empty() {
                    return;
                }
                self.patch_page(uri, |d| apply_attrs(&mut d.tracks, &items));
                self.emit(Out::Attrs { uri: uri.to_string(), items });
            }
            Ok(None) => {}
            Err(e) => crate::log(&format!("BPM и тональность {uri}: {e}")),
        }
    }

    fn list_info(&mut self, uri: &str, n: usize, mix: bool) -> Option<ListInfo> {
        let hint = mix && self.mix_hint;
        let js = format!("__h.listInfo({},{n},{mix},{hint})", serde_json::to_string(uri).unwrap_or_default());
        match self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
            Ok(Some(v)) => Some(list_info_parse(&v)),
            Ok(None) => None,
            Err(e) => {
                crate::log(&format!("даты добавления {uri}: {e}"));
                None
            }
        }
    }

    fn handle(&mut self, r: Req) {
        match r {
            Req::Library(f) => {
                let (items, core) = self.library(&f);
                self.emit(Out::Library(f.clone(), items));
                if !core {
                    self.emit(Out::LibraryAgain(f));
                }
            }
            Req::Home => {
                match self.home() {
                    Some((tiles, shelves)) => self.emit(Out::Home(tiles, shelves)),
                    None => self.emit(Out::HomeFailed),
                }
            }
            Req::Relogin => {
                let was = self.user.take();
                self.api.forget();
                self.profile = None;
                self.pages.clear();
                self.recs.clear();
                self.radio.clear();
                if was.is_some_and(|w| w != self.user()) {
                    crate::log("вошли другим аккаунтом, сохранённые страницы удалены");
                    if let Some(d) = page_file("").as_deref().and_then(|f| f.parent()) {
                        let _ = std::fs::remove_dir_all(d);
                    }
                }
            }
            Req::Search(q) => {
                let (rows, shelves) = self.search(&q);
                self.emit(Out::Search(q, rows, shelves));
            }
            Req::Open(uri) => {
                if let Some((at, d)) = self.pages.get(&uri) {
                    if at.elapsed() < Duration::from_secs(600) {
                        let d = d.clone();
                        let was = (d.mix_can, d.mix);
                        self.emit(Out::Detail(d));
                        if uri.starts_with("spotify:playlist:") {
                            if let Some((can, on)) = self.mix_info(&uri) {
                                if (can, on) != was {
                                    self.patch_page(&uri, |d| (d.mix_can, d.mix) = (can, on));
                                    self.emit(Out::Mix { uri: uri.clone(), can, on });
                                    if on {
                                        self.attrs_after_mix(&uri);
                                    }
                                }
                            }
                        }
                        return;
                    }
                }
                let disk = load_page(&uri);
                if let Some(d) = &disk {
                    self.emit(Out::Detail(d.clone()));
                }
                let t0 = Instant::now();
                self.quiet_early = disk.is_some();
                self.mix_hint = disk.as_ref().is_some_and(|d| d.mix) || self.pages.get(&uri).is_some_and(|(_, d)| d.mix);
                let r = self.open(&uri);
                self.quiet_early = false;
                self.mix_hint = false;
                crate::log(&format!("страница {uri}: {} мс{}", t0.elapsed().as_millis(), if disk.is_some() { " (показана с диска)" } else { "" }));
                match r {
                    Ok(d) => {
                        self.remember_page(&uri, &d);
                        let same = disk.as_ref().is_some_and(|c| serde_json::to_string(c).ok() == serde_json::to_string(&d).ok());
                        if !same {
                            self.emit(Out::Detail(d));
                        }
                    }
                    Err(e) => {
                        crate::log(&format!("open {uri}: {e}"));
                        if disk.is_none() {
                            self.emit(Out::DetailFailed(uri));
                        }
                    }
                }
            }

            Req::Play(uri) => {
                if self.twice(&uri) {
                    return;
                }
                let r = if uri == LIKED {
                    let c = self.liked_context();
                    self.api.play(&c, None)
                } else if uri.starts_with("spotify:track:") {
                    cli::run(&["play", &uri]).map(|_| ())
                } else {
                    self.api.play(&uri, None).or_else(|e| {
                        if e.starts_with("play:") {
                            crate::log(&format!("play {uri} через ядро: {e}; через CLI"));
                            cli::run(&["play", &uri]).map(|_| ())
                        } else {
                            Err(e)
                        }
                    })
                };
                match r {
                    Ok(()) => self.emit(Out::Playing(uri)),
                    Err(e) => crate::log(&format!("play {uri}: {e}")),
                }
            }
            Req::PlayRow { ctx, uris, index } => {
                let Some(track) = uris.get(index).cloned() else { return };
                if self.twice(&track) {
                    return;
                }
                let r = if ctx.is_empty() {
                    cli::run(&["play", &track]).map(|_| ())
                } else {
                    let c = if ctx == LIKED { self.liked_context() } else { ctx.clone() };
                    self.api.play(&c, Some(&track))
                };
                if let Err(e) = r {
                    crate::log(&format!("play row: {e}"));
                    if e.starts_with("play:") {
                        let _ = cli::run(&["play", &track]);
                    }
                }
                self.emit(Out::Playing(ctx));
            }
            Req::Seek(ms) => {
                let _ = cli::run(&["seek", &format!("{}", ms.max(0.0) as u64)]);
            }
            Req::Like(uri) => {
                let Some(liked) = self.liked_state(&uri) else {
                    crate::log(&format!("лайк {uri}: ядро не ответило"));
                    return;
                };
                let r = self.set_liked(&uri, !liked);
                crate::log(&format!("лайк {uri}: был {liked}, ответ {:?}", r.as_ref().map(|_| "ok")));
                match r {
                    Ok(_) => {
                        self.liked_changed(&uri, !liked);
                        self.emit(Out::Liked { uri, on: !liked });
                    }
                    Err(e) => crate::log(&format!("like: {e}")),
                }
            }
            Req::TrackChanged => {
                let t0 = Instant::now();
                let np = cli::run(&["now-playing"]).unwrap_or(Value::Null);
                let t_np = t0.elapsed().as_millis();
                let uri = s(&np["currently_playing"]["uri"]);
                let known = if uri.is_empty() { None } else { self.liked_state(&uri) };
                let (liked, liked_ok) = (known.unwrap_or(false), known.is_some());
                let volume = self.volume();
                let e = if uri.is_empty() { None } else { self.lookup(&[uri.clone()], true).get(&uri).cloned() };
                let e = e.unwrap_or(Value::Null);
                let img = s(&e["image_url"]);
                let title = s(&np["currently_playing"]["name"]);
                let title = if title.is_empty() { s(&e["name"]) } else { title };
                let album_uri = s(&e["parent"]["uri"]);
                let artist_uri = first_uri(&e["contributors"]);
                let artists = links(&e["contributors"]);
                crate::log(&format!("смена трека: ответ ядра за {} мс (now-playing {t_np})", t0.elapsed().as_millis()));
                self.emit(Out::Now { uri, title, liked, liked_ok, volume, img, album_uri, artist_uri, artists });
            }
            Req::Queue => {
                let rows = self.queue();
                self.emit(Out::Queue(rows));
            }
            Req::Canvas(asked) => {
                let v = self.api.eval("__h.canvas()".into()).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()));
                let (track, url, kind) = match v {
                    Ok(Some(v)) => (s(&v["uri"]), s(&v["url"]), s(&v["type"])),
                    Ok(None) => Default::default(),
                    Err(e) => {
                        crate::log(&format!("canvas: {e}"));
                        Default::default()
                    }
                };
                self.emit(Out::Canvas { track, asked, url, kind });
            }
            Req::Radio(track) => match self.radio(&track) {
                Ok(playlist) => self.emit(Out::Radio(playlist)),
                Err(e) => {
                    crate::log(&format!("радио по треку {track}: {e}"));
                    self.emit(Out::Toast(tr!("Не удалось открыть радио по треку")));
                }
            },
            Req::Recs { playlist, skip, count, first } => {
                let rows = self.recs(&playlist, &skip, count, first).unwrap_or_else(|e| {
                    crate::log(&format!("рекомендации {playlist}: {e}"));
                    Vec::new()
                });
                self.emit(Out::Recs { playlist, rows, asked: count });
            }
            Req::RecAdd { playlist, row } => match cli::run(&["playlist", "add", &playlist, &row.uri]) {
                Ok(_) => {
                    self.recs.remove(&playlist);
                    self.patch_page(&playlist, |d| d.tracks.push(row.clone()));
                    self.emit(Out::RecAdded { playlist, row, ok: true });
                    self.emit(Out::Toast(tr!("Добавлено в плейлист")));
                }
                Err(e) => {
                    crate::log(&format!("рекомендация {} в {playlist}: {e}", row.uri));
                    self.pages.remove(&playlist);
                    self.emit(Out::RecAdded { playlist, row, ok: false });
                    self.emit(Out::Toast(tr!("Не удалось добавить в плейлист")));
                }
            },
            Req::PlayRecs { playlist, uris, index } => {
                let Some(track) = uris.get(index).cloned() else { return };
                if self.twice(&track) {
                    return;
                }
                let ctx = playlist.replacen("spotify:", "spotify:internal:recs:", 1);
                match self.api.play_pages(&ctx, &uris, index, "playlist_recommendations") {
                    Ok(()) => self.emit(Out::Playing(ctx)),
                    Err(e) => {
                        crate::log(&format!("играть рекомендацию {track}: {e}"));
                        if e.starts_with("play:") {
                            let _ = cli::run(&["play", &track]);
                        }
                    }
                }
            }
            Req::NowArtist(track) => {
                if let Some(mut a) = self.now_artist(&track) {
                    a.track = track;
                    self.emit(Out::NowArtist(a));
                }
            }
            Req::Meta(uris) => {
                let meta = self.lookup(&uris, true);
                let list = uris
                    .iter()
                    .filter_map(|u| {
                        let e = meta.get(u)?;
                        Some(MetaD { uri: u.clone(), img: s(&e["image_url"]), duration: duration_of(e), album_uri: s(&e["parent"]["uri"]), artist_uri: first_uri(&e["contributors"]), links: links(&e["contributors"]) })
                    })
                    .collect();
                self.emit(Out::Meta { asked: uris, list });
            }
            Req::SetPublic { uri, on } => match cli::run(&["playlist", "update", &uri, if on { "--public" } else { "--private" }]) {
                Ok(_) => {
                    self.patch_page(&uri, |d| d.public = on);
                    self.pages.remove(&uri);
                    self.emit(Out::Public { uri: uri.clone(), on });
                    if !on && self.set_published(&uri, false).is_ok() {
                        self.patch_page(&uri, |d| d.published = false);
                        self.emit(Out::Published { uri: uri.clone(), on: false });
                    }
                    self.emit(Out::Toast(if on { tr!("Плейлист открыт для всех") } else { tr!("Плейлист закрыт, его видите только вы") }));
                }
                Err(e) => {
                    crate::log(&format!("доступ {uri}: {e}"));
                    self.emit(Out::Toast(tr!("Не удалось изменить доступ")));
                }
            },
            Req::EditDetails { uri, name, desc, image } => {
                let args = crate::edit::update_args(&uri, name.as_deref(), desc.as_deref(), image.as_deref());
                let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
                match cli::run(&args) {
                    Ok(_) => {
                        crate::log(&format!("сведения {uri}: сохранены (название {}, описание {}, обложка {})", name.is_some(), desc.is_some(), image.is_some()));
                        self.patch_page(&uri, |d| {
                            if let Some(n) = &name {
                                d.title = n.clone();
                            }
                            if let Some(t) = &desc {
                                d.desc = t.clone();
                            }
                            if let Some(p) = &image {
                                d.img = format!("file:{p}");
                            }
                        });
                        self.emit(Out::Edited { uri, name, desc, image, err: String::new() });
                    }
                    Err(e) => {
                        crate::log(&format!("сведения {uri}: {e}"));
                        let err = if e.contains("нет ответа") {
                            tr!("Spotify не ответил, попробуйте ещё раз")
                        } else if image.is_some() && e.contains("cover image") {
                            tr!("Не удалось открыть картинку, выберите её снова")
                        } else {
                            tr!("Не удалось сохранить, попробуйте ещё раз")
                        };
                        self.emit(Out::Edited { uri, name, desc, image, err });
                    }
                }
            }
            Req::Follow { uri, on } => {
                let name = uri.rsplit(':').next().unwrap_or("").to_string();
                let op = if on { "followUsers" } else { "unfollowUsers" };
                let res = if uri.starts_with("spotify:artist:") {
                    cli::run(&["library", if on { "add" } else { "remove" }, &uri])
                } else {
                    self.api.query(op, json!({ "usernames": [name] }))
                };
                match res {
                    Ok(_) => {
                        self.patch_page(&uri, |d| d.following = Some(on));
                        self.pages.remove(&uri);
                        self.emit(Out::Following { uri, on });
                        self.emit(Out::Toast(if on { tr!("Вы подписались") } else { tr!("Вы отписались") }));
                    }
                    Err(e) => {
                        crate::log(&format!("подписка {uri}: {e}"));
                        self.emit(Out::Toast(if on { tr!("Не удалось подписаться") } else { tr!("Не удалось отписаться") }));
                    }
                }
            }
            Req::Save { uri, on } => match {
                let target = self.pages.get(&uri).map(|(_, d)| d.context.clone()).filter(|c| uri.starts_with("spotify:track:") && c.starts_with("spotify:album:")).unwrap_or_else(|| uri.clone());
                cli::run(&["library", if on { "add" } else { "remove" }, &target])
            } {
                Ok(_) => {
                    self.patch_page(&uri, |d| d.saved = d.saved.map(|_| on));
                    self.emit(Out::Saved { uri, on });
                    self.emit(Out::Toast(if on { tr!("Добавлено в медиатеку") } else { tr!("Убрано из медиатеки") }));
                }
                Err(e) => {
                    crate::log(&format!("медиатека {uri}: {e}"));
                    self.emit(Out::Toast(if on { tr!("Не удалось добавить в медиатеку") } else { tr!("Не удалось убрать из медиатеки") }));
                }
            },
            Req::SetPublished { uri, on } => match self.set_published(&uri, on) {
                Ok(()) => {
                    self.patch_page(&uri, |d| d.published = on);
                    self.pages.remove(&uri);
                    self.emit(Out::Published { uri, on });
                    self.emit(Out::Toast(if on { tr!("Плейлист показан в профиле") } else { tr!("Плейлист убран из профиля") }));
                }
                Err(e) => {
                    crate::log(&format!("профиль {uri}: {e}"));
                    self.emit(Out::Toast(tr!("Не удалось изменить профиль")));
                }
            },
            Req::Offline { uri, on } => {
                let js = format!(
                    "__h.call('spotify.playlist_esperanto.proto.PlaylistService','setOfflineState',{{uri:{},action:{}}})",
                    serde_json::to_string(&uri).unwrap_or_default(),
                    if on { 1 } else { 2 }
                );
                match self.api.eval(js) {
                    Ok(_) => {
                        self.emit(Out::Offline { uri: uri.clone(), on });
                        self.emit(Out::Toast(if on { tr!("Скачиваю для офлайна") } else { tr!("Убрано из загрузок") }));
                    }
                    Err(e) => {
                        crate::log(&format!("offline {uri}: {e}"));
                        self.emit(Out::Toast(if on { tr!("Не удалось скачать для офлайна") } else { tr!("Не удалось убрать из загрузок") }));
                    }
                }
            }
            Req::RowAction { action, uri, extra } => {
                let (r, msg, fail) = match action.as_str() {
                    "queue" => (cli::run(&["queue", "add", &uri]), tr!("Добавлено в очередь"), tr!("Не удалось добавить в очередь")),
                    "like" => (self.set_liked(&uri, true), tr!("Добавлено в «Любимые треки»"), tr!("Не удалось сохранить в «Любимые треки»")),
                    "unlike" => (self.set_liked(&uri, false), tr!("Удалено из «Любимых треков»"), tr!("Не удалось удалить из «Любимых треков»")),
                    "addto" => (cli::run(&["playlist", "add", &extra, &uri]), tr!("Добавлено в плейлист"), tr!("Не удалось добавить в плейлист")),
                    "removefrom" => (
                        cli::playlist_all(&extra).and_then(|p| {
                            let pos: Vec<String> = p["tracks"].as_array().into_iter().flatten().enumerate().filter(|(_, t)| s(&t["uri"]) == uri).map(|(i, _)| i.to_string()).collect();
                            if pos.is_empty() {
                                return if p["more"] == true { Err("трека нет в полученной части списка".into()) } else { Ok(Value::Null) };
                            }
                            cli::run(&["playlist", "remove", &extra, "--positions", &pos.join(",")])
                        }),
                        tr!("Убрано из плейлиста"),
                        tr!("Не удалось убрать из плейлиста"),
                    ),
                    "save" => (cli::run(&["library", "add", &uri]), tr!("Добавлено в медиатеку"), tr!("Не удалось добавить в медиатеку")),
                    "unsave" => (cli::run(&["library", "remove", &uri]), tr!("Убрано из медиатеки"), tr!("Не удалось убрать из медиатеки")),
                    _ => (Err("неизвестное действие".into()), String::new(), tr!("Не удалось")),
                };
                match r {
                    Ok(_) => {
                        if action == "like" || action == "unlike" {
                            let on = action == "like";
                            self.liked_changed(&uri, on);
                            self.emit(Out::Liked { uri: uri.clone(), on });
                        }
                        if action == "addto" {
                            self.pages.remove(&extra);
                        }
                        if action == "addto" || action == "removefrom" {
                            self.recs.remove(&extra);
                        }
                        if action == "removefrom" {
                            self.patch_page(&extra, |d| d.tracks.retain(|t| t.uri != uri));
                            self.emit(Out::RowGone { playlist: extra.clone(), track: uri.clone() });
                        }
                        if action == "save" || action == "unsave" {
                            let on = action == "save";
                            self.patch_page(&uri, |d| d.saved = d.saved.map(|_| on));
                            self.emit(Out::Saved { uri: uri.clone(), on });
                        }
                        self.emit(Out::Toast(msg));
                    }
                    Err(e) => {
                        crate::log(&format!("{action} {uri}: {e}"));
                        self.emit(Out::Toast(fail));
                        if action == "removefrom" {
                            self.pages.remove(&extra);
                            self.emit(Out::RowBack { playlist: extra, track: uri });
                        } else if action == "addto" {
                            self.emit(Out::AddBack { playlist: extra, track: uri });
                        }
                    }
                }
            }
            Req::PlayShuffled(uri) => {
                let c = if uri == LIKED { self.liked_context() } else { uri.clone() };
                match self.api.play_opt(&c, None, true) {
                    Ok(()) => self.emit(Out::Playing(uri)),
                    Err(e) => {
                        crate::log(&format!("перемешать {uri}: {e}"));
                        self.emit(Out::Toast(tr!("Не удалось включить")));
                    }
                }
            }
            Req::QueueAll(uris) => {
                let list: Vec<String> = uris.into_iter().filter(|u| u.starts_with("spotify:track:") || u.starts_with("spotify:episode:")).collect();
                let js = format!("__h.queueAdd({})", serde_json::to_string(&list).unwrap_or_default());
                let n = if list.is_empty() {
                    0
                } else {
                    match self.api.eval(js) {
                        Ok(_) => list.len(),
                        Err(e) => {
                            crate::log(&format!("в очередь {} треков: {e}", list.len()));
                            0
                        }
                    }
                };
                self.emit(Out::Toast(if n == 0 { tr!("Не удалось добавить в очередь") } else { trn(n as u64, "В очередь добавлен {} трек", "В очередь добавлено {} трека", "В очередь добавлено {} треков") }));
            }
            Req::IgnoreRecs { uri, on } => {
                let js = format!("__h.ignoreRecs({},{on})", serde_json::to_string(&uri).unwrap_or_default());
                match self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
                    Ok(v) => {
                        let now = v.and_then(|v| v["ignored"].as_bool()).unwrap_or(on);
                        self.patch_page(&uri, |d| d.ignored = Some(now));
                        self.emit(Out::Ignored { uri: uri.clone(), on: now });
                        self.emit(Out::Toast(if now { tr!("Плейлист меньше влияет на рекомендации") } else { tr!("Плейлист снова влияет на рекомендации") }));
                    }
                    Err(e) => {
                        crate::log(&format!("музыкальные предпочтения {uri}: {e}"));
                        self.emit(Out::Toast(tr!("Не удалось изменить музыкальные предпочтения")));
                    }
                }
            }
            Req::AddAll { to, title, uris } => {
                let have: HashSet<String> = match cli::playlist_all(&to) {
                    Ok(p) => p["tracks"].as_array().into_iter().flatten().map(|t| s(&t["uri"])).collect(),
                    Err(e) => {
                        crate::log(&format!("добавить в {to}: список не получен ({e})"));
                        self.emit(Out::Toast(tr!("Не удалось добавить в плейлист")));
                        return;
                    }
                };
                let mut seen = HashSet::new();
                let new: Vec<String> = uris
                    .into_iter()
                    .filter(|u| u.starts_with("spotify:track:") || u.starts_with("spotify:episode:"))
                    .filter(|u| !have.contains(u) && seen.insert(u.clone()))
                    .collect();
                if new.is_empty() {
                    self.emit(Out::Toast(tr!("Все эти треки уже есть в «{}»", title)));
                    return;
                }
                let mut n = 0usize;
                for chunk in new.chunks(100) {
                    let mut args = vec!["playlist", "add", to.as_str()];
                    args.extend(chunk.iter().map(|u| u.as_str()));
                    match cli::run(&args) {
                        Ok(_) => n += chunk.len(),
                        Err(e) => {
                            crate::log(&format!("добавить {} треков в {to}: {e}", chunk.len()));
                            break;
                        }
                    }
                }
                if n > 0 {
                    self.pages.remove(&to);
                    self.recs.remove(&to);
                }
                self.emit(Out::Toast(if n == 0 { tr!("Не удалось добавить в плейлист") } else { tr!("Добавлено в «{}»", title) }));
            }
            Req::Devices => self.devices(),
            Req::Transfer(id) => {
                if let Err(e) = cli::run(&["devices", "transfer", &id]) {
                    crate::log(&format!("перевести на устройство {id}: {e}"));
                    self.emit(Out::Toast(tr!("Не удалось переключить устройство")));
                }
                std::thread::sleep(Duration::from_millis(600));
                self.devices();
            }
            Req::RemoveRow { playlist, track, pos } => match self.remove_row(&playlist, &track, pos) {
                Ok(at) => {
                    self.recs.remove(&playlist);
                    self.patch_page(&playlist, |d| {
                        if d.tracks.get(at).is_some_and(|t| t.uri == track) {
                            d.tracks.remove(at);
                        } else if let Some(i) = d.tracks.iter().position(|t| t.uri == track) {
                            d.tracks.remove(i);
                        }
                    });
                    self.emit(Out::RowGone { playlist, track });
                    self.emit(Out::Toast(tr!("Удалено из плейлиста")));
                }
                Err(e) => {
                    crate::log(&format!("удалить строку {pos} {track} из {playlist}: {e}"));
                    self.emit(Out::Toast(tr!("Не удалось удалить из плейлиста")));
                    self.pages.remove(&playlist);
                    self.emit(Out::RowBack { playlist, track });
                }
            },
            Req::SavedIn(track) => {
                if let Some((liked, lists)) = self.saved_in(&track) {
                    let liked = liked.or_else(|| self.liked_state(&track));
                    self.emit(Out::SavedIn { track, liked, lists });
                }
            }
            Req::SetMix { uri, on: want } => {
                let js = format!("__h.setMix({},{want})", serde_json::to_string(&uri).unwrap_or_default());
                match self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
                    Ok(Some(v)) => {
                        let (uri, can, on) = (s(&v["uri"]), v["can"] == true, v["on"] == true);
                        self.emit(Out::Toast(if on == want { if on { tr!("Микс включён: переходы между треками") } else { tr!("Микс выключен") } } else { tr!("Не удалось изменить микс") }));
                        self.patch_page(&uri, |d| (d.mix_can, d.mix) = (can, on));
                        self.emit(Out::Mix { uri: uri.clone(), can, on });
                        if on {
                            self.attrs_after_mix(&uri);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        crate::log(&format!("микс: {e}"));
                        self.emit(Out::Toast(tr!("Не удалось изменить микс")));
                    }
                }
            }
            Req::Settings | Req::SetSetting { .. } => {
                let js = match &r {
                    Req::SetSetting { key, value } => format!("__h.setSetting({},{value})", serde_json::to_string(key).unwrap_or_default()),
                    _ => "__h.settings()".to_string(),
                };
                match self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
                    Ok(Some(v)) => self.emit(Out::Settings(v)),
                    Ok(None) => crate::log("настройки: пустой ответ"),
                    Err(e) => {
                        crate::log(&format!("настройки: {e}"));
                        if matches!(r, Req::SetSetting { .. }) {
                            self.emit(Out::Toast(tr!("Не удалось изменить настройку")));
                            if let Ok(Some(v)) = self.api.eval("__h.settings()".into()).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok())) {
                                self.emit(Out::Settings(v));
                            }
                        }
                    }
                }
            }
            Req::Relang => {
                self.pages.clear();
                self.artists.clear();
            }
            Req::Profile => {
                if let Some((name, sub, img)) = &self.profile {
                    let (name, sub, img) = (name.clone(), sub.clone(), img.clone());
                    let user = self.user();
                    let uri = if user.is_empty() { String::new() } else { format!("spotify:user:{user}") };
                    self.emit(Out::Profile { name, sub, img, uri });
                    return;
                }
                let me = cli::run(&["me"]).unwrap_or(Value::Null);
                let name = s(&me["display_name"]);
                let product = match s(&me["product"]).as_str() {
                    "premium" => "Premium",
                    "free" => "Free",
                    other => {
                        if other.is_empty() {
                            ""
                        } else {
                            "Spotify"
                        }
                    }
                };
                let sub = product.to_string();
                let user = s(&me["username"]);
                let mut known = !user.is_empty();
                let img = if user.is_empty() {
                    String::new()
                } else {
                    self.api
                        .spclient(&format!("/user-profile-view/v3/profile/{user}?playlist_limit=0&artist_limit=0&episode_limit=0"))
                        .map(|p| s(&p["image_url"]))
                        .unwrap_or_else(|e| {
                            crate::log(&format!("профиль: {e}"));
                            known = false;
                            String::new()
                        })
                };
                if !name.is_empty() && known {
                    self.profile = Some((name.clone(), sub.clone(), img.clone()));
                }
                if !user.is_empty() && self.user.is_none() {
                    self.user = Some(user.clone());
                }
                let uri = if user.is_empty() { String::new() } else { format!("spotify:user:{user}") };
                self.emit(Out::Profile { name, sub, img, uri });
            }
        }
    }

    fn twice(&mut self, uri: &str) -> bool {
        if let Some((u, at)) = &self.last_play {
            if u == uri && at.elapsed() < Duration::from_millis(1200) {
                return true;
            }
        }
        self.last_play = Some((uri.to_string(), Instant::now()));
        false
    }

    fn volume(&mut self) -> Option<f32> {
        let js = "__h.call('spotify.playback_esperanto.proto.PlaybackService','getVolume',{})".to_string();
        let core = self.api.eval(js).ok().and_then(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()));
        if let Some(v) = core.as_ref().and_then(|c| c["volume"].as_f64()).filter(|v| (0.0..=1.0).contains(v)) {
            return Some(v as f32);
        }
        crate::log(&format!("громкость: ядро не ответило ({core:?}), спрашиваю CLI"));
        cli::run(&["devices", "list"]).ok().and_then(|d| {
            let id = s(&d["active_device_id"]);
            d["devices"].as_array()?.iter().find(|x| s(&x["device_id"]) == id).and_then(|x| x["volume"].as_f64()).map(|v| (v / 100.0) as f32)
        })
    }
    fn devices(&mut self) {
        let list = match cli::run(&["devices", "list"]) {
            Ok(d) => devices_parse(&d),
            Err(e) => {
                crate::log(&format!("устройства: {e}"));
                Vec::new()
            }
        };
        self.emit(Out::Devices(list));
    }

    fn set_liked(&self, uri: &str, on: bool) -> Result<Value, String> {
        let how = if on { "add" } else { "remove" };
        if uri.starts_with("spotify:track:") {
            let js = format!("__h.call('{COLLECTION}','{how}',{{uri:[{}]}})", serde_json::to_string(uri).unwrap_or_default());
            let r = self.api.eval(js).map(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()).unwrap_or(Value::Null));
            match r {
                Ok(v) if v["status"]["code"] == 200 => return Ok(v),
                r => crate::log(&format!("лайк {uri}: служба коллекции: {}", format!("{r:?}").chars().take(200).collect::<String>())),
            }
        }
        cli::run(&["library", how, uri])
    }

    fn is_liked(&self, uri: &str) -> bool {
        self.liked_state(uri).unwrap_or(false)
    }

    fn liked_state(&self, uri: &str) -> Option<bool> {
        if uri.starts_with("spotify:track:") {
            let u = serde_json::to_string(uri).ok()?;
            let v = self.api.eval(format!("Promise.race([__h.call('{COLLECTION}','contains',{{uri:[{u}]}}),new Promise(r=>setTimeout(()=>r('{{}}'),{SAVED_IN_WAIT_MS}))])")).ok()?;
            return serde_json::from_str::<Value>(v.as_str()?).ok()?["found"][0].as_bool();
        }
        let v = cli::run(&["library", "contains", uri]).ok()?;
        v["contains"][uri].as_bool()
    }

    fn user(&mut self) -> String {
        if self.user.is_none() {
            self.user = cli::run(&["me"]).ok().map(|v| s(&v["username"])).filter(|u| !u.is_empty());
        }
        self.user.clone().unwrap_or_default()
    }

    fn liked_context(&mut self) -> String {
        format!("spotify:user:{}:collection", self.user())
    }

    fn lookup(&mut self, uris: &[String], duration: bool) -> HashMap<String, Value> {
        let need: Vec<String> = uris
            .iter()
            .filter(|u| !u.is_empty())
            .filter(|u| match self.meta.get(*u) {
                None => true,
                Some(e) => duration && !e["metadata"].as_array().is_some_and(|m| m.iter().any(|x| x["field"] == "duration")),
            })
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        for group in need.chunks(40 * 3) {
            let results: Vec<Vec<Value>> = std::thread::scope(|sc| {
                let handles: Vec<_> = group
                    .chunks(40)
                    .map(|chunk| {
                        sc.spawn(move || {
                            let mut args = vec!["lookup"];
                            args.extend(chunk.iter().map(String::as_str));
                            if duration {
                                args.extend(["--fields", "duration"]);
                            }
                            match cli::run(&args) {
                                Ok(l) => l["entities"].as_array().cloned().unwrap_or_default(),
                                Err(e) => {
                                    crate::log(&format!("lookup: {e}"));
                                    Vec::new()
                                }
                            }
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
            });
            for e in results.into_iter().flatten() {
                self.meta.insert(s(&e["uri"]), e);
            }
        }
        uris.iter().filter_map(|u| self.meta.get(u).map(|e| (u.clone(), e.clone()))).collect()
    }

    fn library(&mut self, filter: &str) -> (Vec<CardD>, bool) {
        let r = self.api.eval(format!(
            "__h.call('{YOUR_LIBRARY}','all',{{header:{{length:2000, separatePinnedItems:true, totalCount:true, sortOrder:{{sortOrder:6}}}}}})"
        ));
        let v: Value = match r.ok().and_then(|v| v.as_str().map(str::to_string)).and_then(|t| serde_json::from_str(&t).ok()) {
            Some(v) => v,
            None => {
                crate::log("медиатека ядра не ответила, беру из CLI");
                return (self.library_cli(filter), false);
            }
        };
        let mut out = Vec::new();
        if filter == "playlist" {
            out.push(CardD { uri: LIKED.into(), title: tr!("Любимые треки"), subtitle: tr!("Плейлист"), pinned: true, ..Default::default() });
        }
        let pinned = v["pinnedEntity"].as_array().cloned().unwrap_or_default();
        let rest = v["entity"].as_array().cloned().unwrap_or_default();
        for e in pinned.iter().chain(rest.iter()) {
            let info = &e["entityInfo"];
            let uri = s(&info["uri"]);
            let kind = uri.split(':').nth(1).unwrap_or("").to_string();
            let kind = kind.as_str();
            let want = match filter {
                "playlist" => kind == "playlist" || kind == "folder",
                "album" => kind == "album",
                "artist" => kind == "artist",
                _ => true,
            };
            if !want || uri.ends_with(":collection") {
                continue;
            }
            let subtitle = match kind {
                "playlist" => {
                    let who = s(&e["playlist"]["creatorName"]);
                    if who.is_empty() {
                        tr!("Плейлист")
                    } else {
                        tr!("Плейлист, {}", who)
                    }
                }
                "folder" => tr!("Папка"),
                "album" => {
                    let a = s(&e["album"]["artistName"]);
                    if a.is_empty() {
                        tr!("Альбом")
                    } else {
                        tr!("Альбом, {}", a)
                    }
                }
                _ => tr!("Исполнитель"),
            };
            let owner = match kind {
                "playlist" => s(&e["playlist"]["creatorName"]),
                "album" => s(&e["album"]["artistName"]),
                _ => s(&info["name"]),
            };
            let rank = out.len() as i64;
            out.push(CardD {
                uri,
                title: s(&info["name"]),
                subtitle,
                img: s(&info["imageUri"]),
                round: kind == "artist",
                rank,
                pinned: info["pinned"] == true,
                offline: matches!(info["offlineAvailability"].as_i64(), Some(2..=4)),
                added: info["addTime"].as_i64().unwrap_or(0),
                played: info["lastPlayed"].as_i64().unwrap_or(0),
                owner,
                own: e["playlist"]["ownedBySelf"] == true,
                links: Vec::new(),
            });
        }
        (out, true)
    }

    fn library_cli(&mut self, filter: &str) -> Vec<CardD> {
        let v = match cli::run(&["library", "list", "--type", filter, "--limit", "500"]) {
            Ok(v) => v,
            Err(e) => {
                crate::log(&format!("library: {e}"));
                return Vec::new();
            }
        };
        let items: Vec<(String, String, String)> = v["items"].as_array().map(|a| a.iter().map(|x| (s(&x["uri"]), s(&x["name"]), names(&x["artists"]))).collect()).unwrap_or_default();
        let uris: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
        let meta = self.lookup(&uris, false);
        let mut out = Vec::new();
        if filter == "playlist" {
            out.push(CardD { uri: LIKED.into(), title: tr!("Любимые треки"), subtitle: tr!("Плейлист"), pinned: true, ..Default::default() });
        }
        for (uri, name, artists) in items {
            let e = meta.get(&uri).cloned().unwrap_or(Value::Null);
            let subtitle = match filter {
                "playlist" => tr!("Плейлист"),
                "album" => tr!("Альбом, {}", artists),
                _ => tr!("Исполнитель"),
            };
            out.push(CardD { uri, title: name, subtitle, img: s(&e["image_url"]), round: filter == "artist", ..Default::default() });
        }
        out
    }

    fn home(&mut self) -> Option<(Vec<CardD>, Vec<ShelfD>)> {
        let vars = json!({
            "homeEndUserIntegration": "INTEGRATION_DESKTOP",
            "timeZone": local_tz(),
            "sp_t": "",
            "facet": "",
            "sectionItemsLimit": 20,
            "includeHomeChapterVideoCards": false,
            "includeEpisodeContentRatingsV2": false
        });
        let data = match self.api.query("home", vars) {
            Ok(d) => d,
            Err(e) => {
                crate::log(&format!("home: {e}"));
                return None;
            }
        };
        let mut tiles = Vec::new();
        let mut shelves = Vec::new();
        for sec in data["home"]["sectionContainer"]["sections"]["items"].as_array().into_iter().flatten() {
            let typ = s(&sec["data"]["__typename"]);
            let title = s(&sec["data"]["title"]["transformedLabel"]);
            let mut items = Vec::new();
            for it in sec["sectionItems"]["items"].as_array().into_iter().flatten() {
                if let Some(c) = home_card(&it["content"]["data"], &s(&it["uri"])) {
                    items.push(c);
                }
            }
            if items.is_empty() {
                continue;
            }
            if tiles.is_empty() && (typ == "HomeShortsSectionData" || title.is_empty()) {
                tiles = items.into_iter().take(8).collect();
                continue;
            }
            if typ == "HomeSpotlightSectionData" || items.len() == 1 {
                let data = &sec["data"];
                let he = if data["headerEntity"]["data"].is_object() { &data["headerEntity"]["data"] } else { &data["headerEntity"] };
                let head = (he["profile"]["name"].is_string()).then(|| CardD {
                    uri: s(&he["uri"]),
                    title: s(&he["profile"]["name"]),
                    img: pick(&he["visuals"]["avatarImage"]["sources"]),
                    round: true,
                    ..Default::default()
                });
                let base = s(&data["title"]["translatedBaseText"]);
                let (over, name) = match (base.find("{0}"), &head) {
                    (Some(p), Some(h)) => (base[..p].trim().to_string(), h.title.clone()),
                    _ => (String::new(), title.clone()),
                };
                let mut items = items;
                items.truncate(1);
                let it = &sec["sectionItems"]["items"][0]["content"]["data"];
                if s(&it["__typename"]) == "Album" {
                    let kind = kind_of(&s(&it["albumType"]));
                    let who = names(&it["artists"]);
                    items[0].subtitle = if who.is_empty() { kind.to_string() } else { format!("{kind}, {who}") };
                }
                shelves.push(ShelfD { title: if name.is_empty() { tr!("Для вас") } else { name }, items, spot: true, over, head });
                continue;
            }
            shelves.push(ShelfD { title: if title.is_empty() { tr!("Для вас") } else { title }, items, ..Default::default() });
            if shelves.len() >= 24 {
                break;
            }
        }
        Some((tiles, merge_same(shelves)))
    }

    fn search(&mut self, q: &str) -> (Vec<RowD>, Vec<ShelfD>) {
        match self.search_gql(q) {
            Ok(r) => return r,
            Err(e) => crate::log(&format!("поиск GraphQL: {e}, беру CLI")),
        }
        self.search_cli(q)
    }

    fn search_gql(&mut self, q: &str) -> Result<(Vec<RowD>, Vec<ShelfD>), String> {
        let d = self.api.query(
            "searchDesktop",
            json!({
                "searchTerm": q, "offset": 0, "limit": 10, "numberOfTopResults": 5, "includeAudiobooks": false,
                "includeArtistHasConcertsField": false, "includePreReleases": true, "includeAlbumPreReleases": false,
                "includeAuthors": false, "includeEpisodeContentRatingsV2": false
            }),
        )?;
        let v = &d["searchV2"];
        let items = |x: &Value| x["items"].as_array().cloned().unwrap_or_default();
        let rows: Vec<RowD> = items(&v["tracksV2"])
            .iter()
            .map(|it| {
                let t = if it["item"]["data"].is_object() { &it["item"]["data"] } else { &it["data"] };
                RowD {
                    uri: s(&t["uri"]),
                    title: s(&t["name"]),
                    artists: names(&t["artists"]),
                    links: links(&t["artists"]),
                    album: s(&t["albumOfTrack"]["name"]),
                    album_uri: s(&t["albumOfTrack"]["uri"]),
                    artist_uri: first_uri(&t["artists"]),
                    img: pick(&t["albumOfTrack"]["coverArt"]["sources"]),
                    duration: t["duration"]["totalMilliseconds"].as_u64().map(mmss).unwrap_or_default(),
                    ..Default::default()
                }
            })
            .filter(|r| r.uri.starts_with("spotify:track:"))
            .collect();
        let mut shelves = Vec::new();
        let ar: Vec<CardD> = items(&v["artists"])
            .iter()
            .map(|it| &it["data"])
            .filter(|a| s(&a["uri"]).starts_with("spotify:artist:"))
            .map(|a| CardD { uri: s(&a["uri"]), title: s(&a["profile"]["name"]), subtitle: tr!("Исполнитель"), img: pick(&a["visuals"]["avatarImage"]["sources"]), round: true, ..Default::default() })
            .collect();
        if !ar.is_empty() {
            shelves.push(ShelfD { title: tr!("Исполнители"), items: ar, ..Default::default() });
        }
        let al: Vec<CardD> = items(&v["albumsV2"])
            .iter()
            .map(|it| &it["data"])
            .filter(|a| s(&a["uri"]).starts_with("spotify:album:"))
            .map(|a| CardD { uri: s(&a["uri"]), title: s(&a["name"]), subtitle: names(&a["artists"]), links: links(&a["artists"]), img: pick(&a["coverArt"]["sources"]), ..Default::default() })
            .collect();
        if !al.is_empty() {
            shelves.push(ShelfD { title: tr!("Альбомы"), items: al, ..Default::default() });
        }
        let pl: Vec<CardD> = items(&v["playlists"])
            .iter()
            .map(|it| &it["data"])
            .filter(|p| s(&p["uri"]).starts_with("spotify:playlist:"))
            .map(|p| CardD { uri: s(&p["uri"]), title: s(&p["name"]), subtitle: s(&p["ownerV2"]["data"]["name"]), links: owner_link(&p["ownerV2"]["data"]), img: pick(&p["images"]["items"][0]["sources"]), ..Default::default() })
            .collect();
        if !pl.is_empty() {
            shelves.push(ShelfD { title: tr!("Плейлисты"), items: pl, ..Default::default() });
        }
        let us: Vec<CardD> = items(&v["users"])
            .iter()
            .map(|it| &it["data"])
            .filter(|u| s(&u["uri"]).starts_with("spotify:user:"))
            .map(|u| {
                let name = [&u["displayName"], &u["name"], &u["username"], &u["id"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_default();
                CardD { uri: s(&u["uri"]), title: name, subtitle: tr!("Профиль"), img: pick(&u["avatar"]["sources"]), round: true, ..Default::default() }
            })
            .collect();
        if !us.is_empty() {
            shelves.push(ShelfD { title: tr!("Профили"), items: us, ..Default::default() });
        }
        if rows.is_empty() && shelves.is_empty() && v.is_null() {
            return Err("пустой ответ".into());
        }
        Ok((rows, shelves))
    }

    fn search_cli(&mut self, q: &str) -> (Vec<RowD>, Vec<ShelfD>) {
        let v = match cli::run(&["search", q, "--limit", "10"]) {
            Ok(v) => v,
            Err(e) => {
                crate::log(&format!("search: {e}"));
                return (Vec::new(), Vec::new());
            }
        };
        let rows = v["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| RowD { uri: s(&t["uri"]), title: s(&t["name"]), artists: names(&t["artists"]), links: links(&t["artists"]), img: s(&t["image"]), ..Default::default() })
            .collect();
        let cards = |key: &str, round: bool, sub: &dyn Fn(&Value) -> String| -> Vec<CardD> {
            v[key].as_array().into_iter().flatten().map(|x| CardD { uri: s(&x["uri"]), title: s(&x["name"]), subtitle: sub(x), img: s(&x["image"]), round, ..Default::default() }).collect()
        };
        let mut shelves = Vec::new();
        let ar = cards("artists", true, &|_| tr!("Исполнитель"));
        if !ar.is_empty() {
            shelves.push(ShelfD { title: tr!("Исполнители"), items: ar, ..Default::default() });
        }
        let al = cards("albums", false, &|x| names(&x["artists"]));
        if !al.is_empty() {
            shelves.push(ShelfD { title: tr!("Альбомы"), items: al, ..Default::default() });
        }
        let mut pl = cards("playlists", false, &|x| s(&x["author"]));
        if let Some(rec) = v["top_recommendations"]["playlists"].as_array() {
            for x in rec {
                pl.push(CardD { uri: s(&x["uri"]), title: s(&x["name"]), subtitle: s(&x["author"]), img: s(&x["image"]), ..Default::default() });
            }
        }
        let mut seen = HashSet::new();
        pl.retain(|c| seen.insert(c.uri.clone()));
        if !pl.is_empty() {
            shelves.push(ShelfD { title: tr!("Плейлисты"), items: pl, ..Default::default() });
        }
        (rows, shelves)
    }

    fn queue(&mut self) -> Vec<RowD> {
        let v = match cli::run(&["queue", "list"]) {
            Ok(v) => v,
            Err(e) => {
                crate::log(&format!("queue: {e}"));
                return Vec::new();
            }
        };
        let mut list: Vec<(String, String, String)> = Vec::new();
        let cur = &v["currently_playing"];
        if cur.is_object() {
            list.push((s(&cur["uri"]), s(&cur["name"]), s(&cur["artist"])));
        }
        for t in v["next_tracks"].as_array().into_iter().flatten().take(40) {
            list.push((s(&t["uri"]), s(&t["name"]), s(&t["artist"])));
        }
        let uris: Vec<String> = list.iter().map(|x| x.0.clone()).filter(|u| u.starts_with("spotify:track:")).collect();
        let meta = self.lookup(&uris, true);
        list.into_iter()
            .map(|(uri, title, artists)| {
                let e = meta.get(&uri).cloned().unwrap_or(Value::Null);
                RowD { duration: duration_of(&e), img: s(&e["image_url"]), album: s(&e["parent"]["name"]), album_uri: s(&e["parent"]["uri"]), artist_uri: first_uri(&e["contributors"]), links: links(&e["contributors"]), uri, title, artists, ..Default::default() }
            })
            .collect()
    }

    fn open(&mut self, uri: &str) -> Result<DetailD, String> {
        if uri == LIKED {
            let c = self.liked_context();
            let mut d = self.playlist(&c, LIKED)?;
            d.title = tr!("Любимые треки");
            d.desc.clear();
            return Ok(d);
        }
        match uri.split(':').nth(1).unwrap_or("") {
            "playlist" => self.playlist(uri, uri),
            "album" => self.album(uri),
            "artist" => self.artist(uri),
            "user" => self.user_profile(uri),
            "track" => {
                let m = self.lookup(&[uri.to_string()], true);
                let a = m.get(uri).map(|e| s(&e["parent"]["uri"])).unwrap_or_default();
                if a.is_empty() {
                    return Err("у трека нет альбома".into());
                }
                let mut d = self.album(&a)?;
                d.uri = uri.to_string();
                Ok(d)
            }
            _ => Err("неизвестный тип".into()),
        }
    }

    fn published(&mut self, uri: &str) -> bool {
        let js = format!(
            "__h.call('spotify.playlist_esperanto.proto.PlaylistDataService','get',{{uri:{},query:{{range:{{start:0,length:0}}}},policy:{{playlist:{{published:true}}}}}})",
            serde_json::to_string(uri).unwrap_or_default()
        );
        self.api
            .eval(js)
            .ok()
            .and_then(|v| v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()))
            .map(|v| v["data"]["playlist"]["playlistMetadata"]["published"] == true)
            .unwrap_or(false)
    }

    fn saved_in(&mut self, track: &str) -> Option<(Option<bool>, Option<Vec<String>>)> {
        let u = serde_json::to_string(track).unwrap_or_default();
        let js = format!(
            "Promise.race([__h.call('{YOUR_LIBRARY}','all',{{header:{{length:500,skip:0,textFilter:'',sortOrder:{{sortOrder:5}},filters:{{filter:[2,101]}},curatedItems:{{filter:2,items:[{u}]}},totalCount:true,allPlaylists:true,numLinkTypesInPlaylists:true}},predefinedPlaylistConfigs:{{likedSongs:{{inclusionMode:2,decorateNumLinkTypes:false}},clips:{{inclusionMode:0,decorateNumLinkTypes:false}},kallax:{{inclusionMode:0,decorateNumLinkTypes:false}},allAvailableConfigsProvided:false}}}}),new Promise(r=>setTimeout(()=>r('{SAVED_IN_LATE}'),{SAVED_IN_WAIT_MS}))])"
        );
        let t0 = Instant::now();
        let v = match self.api.eval(js) {
            Ok(v) => v,
            Err(e) => {
                crate::log(&format!("сохранить в: {e}"));
                return None;
            }
        };
        if v.as_str() == Some(SAVED_IN_LATE) {
            crate::log(&format!("сохранить в: ядро не ответило за {SAVED_IN_WAIT_MS} мс, меню по тому, что известно окну"));
            return None;
        }
        let parsed = v.as_str().and_then(|t| serde_json::from_str::<Value>(t).ok());
        if !SAVED_IN_SEEN.swap(true, std::sync::atomic::Ordering::Relaxed) {
            let shape = match &parsed {
                Some(p) => saved_in_shape(p),
                None => format!("не JSON: {}", v.to_string().chars().take(200).collect::<String>()),
            };
            crate::log(&format!("сохранить в: первый ответ за запуск, {} мс: {shape}", t0.elapsed().as_millis()));
        }
        match parsed.as_ref().map(saved_in_parse) {
            Some((None, None)) | None => {
                crate::log(&format!("сохранить в: ответ не разобран: {}", v.to_string().chars().take(200).collect::<String>()));
                None
            }
            Some(r) => Some(r),
        }
    }

    fn remove_row(&mut self, playlist: &str, track: &str, pos: usize) -> Result<usize, String> {
        let p = cli::playlist_all(playlist)?;
        let uris: Vec<String> = p["tracks"].as_array().into_iter().flatten().map(|t| s(&t["uri"])).collect();
        let at = row_to_remove(&uris, track, pos).ok_or_else(|| format!("строки {pos} с этим треком нет, вхождений {}", uris.iter().filter(|u| *u == track).count()))?;
        cli::run(&["playlist", "remove", playlist, "--positions", &at.to_string()])?;
        Ok(at)
    }

    fn set_published(&mut self, uri: &str, on: bool) -> Result<(), String> {
        let js = format!(
            "__h.call('spotify.playlist_esperanto.proto.RootlistModificationService','modify',{{request:{{operation:'set',attributes:{{publishedState:{}}},rows:[{}]}}}})",
            if on { 2 } else { 1 },
            serde_json::to_string(uri).unwrap_or_default()
        );
        let v = self.api.eval(js)?;
        let r: Value = v.as_str().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
        if r["response"]["success"] == true {
            Ok(())
        } else {
            Err(format!("ответ {}", v.as_str().unwrap_or("").chars().take(200).collect::<String>()))
        }
    }

    fn playlist(&mut self, uri: &str, key: &str) -> Result<DetailD, String> {
        let t0 = Instant::now();
        let (p, items) = std::thread::scope(|sc| {
            let api = &self.api;
            let items = uri.starts_with("spotify:playlist:").then(|| sc.spawn(move || playlist_items(api, uri)));
            let p = cli::playlist_all(uri);
            (p, items.map(|h| h.join().unwrap_or_else(|_| Err("поток упал".into()))))
        });
        let p = p?;
        let mut list: Vec<Value> = p["tracks"].as_array().cloned().unwrap_or_default();
        let mut total = p["track_count"].as_u64().unwrap_or(list.len() as u64);
        let core_hung = matches!(items, Some(Err(_))) && t0.elapsed() >= Duration::from_secs(20);
        match items {
            Some(Ok((n, rows))) => {
                if rows.len() != list.len() {
                    crate::log(&format!("плейлист {uri}: строк без рекомендаций {} из {} (CLI), треков {n} (CLI {total})", rows.len(), list.len()));
                }
                (total, list) = (n, rows);
            }
            Some(Err(e)) => crate::log(&format!("плейлист {uri}: список из ядра не получен ({e}), строки из CLI")),
            None => {}
        }
        let t_get = t0.elapsed().as_millis();
        let first: Vec<String> = std::iter::once(uri.to_string()).chain(list.iter().take(39).map(|t| s(&t["uri"]))).collect();
        let own = p["is_owned"] == true;
        let public = p["is_public"] == true;
        let published = own && public && self.published(uri);
        let saved = if own || key == LIKED { None } else { Some(self.is_liked(uri)) };
        let is_pl = uri.starts_with("spotify:playlist:");
        let info = if core_hung { None } else { self.list_info(uri, list.len(), is_pl) };
        let (mix_can, mix) = match &info {
            Some(i) if is_pl && i.mix.is_some() => i.mix.unwrap_or((false, false)),
            _ if is_pl && !core_hung => self.mix_info(uri).unwrap_or((false, false)),
            _ => (false, false),
        };
        let collab = info.as_ref().is_some_and(|i| i.collab());
        let banner = info.as_ref().map(|i| i.banner.clone()).unwrap_or_default();
        let ignored = info.as_ref().and_then(|i| i.ignored);
        if !self.quiet_early && first.iter().any(|u| !self.meta.contains_key(u)) {
            let mut rows: Vec<RowD> = list
                .iter()
                .map(|t| {
                    let u = s(&t["uri"]);
                    let e = self.meta.get(&u).cloned().unwrap_or(Value::Null);
                    RowD { title: s(&t["name"]), artists: names(&t["artists"]), album: s(&t["album"]), duration: duration_of(&e), img: s(&e["image_url"]), album_uri: s(&e["parent"]["uri"]), artist_uri: first_uri(&e["contributors"]), links: links(&e["contributors"]), uri: u, ..Default::default() }
                })
                .collect();
            if let Some(i) = &info {
                i.apply(&mut rows);
            }
            self.emit(Out::Detail(DetailD { uri: key.to_string(), kind: tr!("Плейлист"), title: s(&p["name"]), context: key.to_string(), tracks: rows, partial: true, more: p["more"] == true, own, public, published, saved, mix_can, mix, collab, banner: banner.clone(), ignored, ..Default::default() }));
        }
        let head = self.lookup(&first, true);
        crate::log(&format!("плейлист: список {t_get} мс, шапка и обложки ещё {} мс", t0.elapsed().as_millis() - t_get));
        let h = head.get(uri).cloned().unwrap_or(Value::Null);
        let n = trn(total, "{} трек", "{} трека", "{} треков");
        let mut d = DetailD {
            uri: key.to_string(),
            kind: tr!("Плейлист"),
            title: s(&p["name"]),
            head_links: links(&h["contributors"]),
            own,
            public,
            published,
            saved,
            mix_can,
            mix,
            collab,
            banner,
            ignored,
            sub: n,
            desc: strip_html(&s(&p["description"])),
            img: s(&h["image_url"]),
            context: key.to_string(),
            partial: true,
            more: p["more"] == true,
            ..Default::default()
        };
        let rows = |meta: &HashMap<String, Value>| -> Vec<RowD> {
            list.iter()
                .map(|t| {
                    let u = s(&t["uri"]);
                    let e = meta.get(&u).cloned().unwrap_or(Value::Null);
                    RowD {
                        title: s(&t["name"]),
                        artists: names(&t["artists"]),
                        album: s(&t["album"]),
                        duration: duration_of(&e),
                        img: s(&e["image_url"]),
                        album_uri: s(&e["parent"]["uri"]),
                        artist_uri: first_uri(&e["contributors"]),
                        links: links(&e["contributors"]),
                        uri: u,
                        ..Default::default()
                    }
                })
                .collect()
        };
        let cached: HashMap<String, Value> = list.iter().map(|t| s(&t["uri"])).filter_map(|u| self.meta.get(&u).map(|e| (u, e.clone()))).collect();
        d.tracks = rows(&cached);
        if let Some(i) = &info {
            i.apply(&mut d.tracks);
        }
        d.partial = false;
        Ok(d)
    }

    fn user_profile(&mut self, uri: &str) -> Result<DetailD, String> {
        let id = uri.rsplit(':').next().unwrap_or("");
        let p = self.api.spclient(&format!("/user-profile-view/v3/profile/{id}?playlist_limit=50&artist_limit=10&episode_limit=0"))?;
        let followers = p["followers_count"].as_u64().unwrap_or(0);
        let total = p["total_public_playlists_count"].as_u64().unwrap_or(0);
        let mut sub = Vec::new();
        if total > 0 {
            sub.push(trn(total, "{} открытый плейлист", "{} открытых плейлиста", "{} открытых плейлистов"));
        }
        if followers > 0 {
            sub.push(trn_with(followers, &group(followers), "{} подписчик", "{} подписчика", "{} подписчиков"));
        }
        let pl: Vec<CardD> = p["public_playlists"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| CardD { uri: s(&x["uri"]), title: s(&x["name"]), subtitle: s(&x["owner_name"]), img: s(&x["image_url"]), ..Default::default() })
            .filter(|c| !c.uri.is_empty())
            .collect();
        let mut shelves = Vec::new();
        if !pl.is_empty() {
            shelves.push(ShelfD { title: tr!("Открытые плейлисты"), items: pl, ..Default::default() });
        }
        let name = s(&p["name"]);
        let following = if id == self.user() {
            None
        } else {
            match self.api.query("isFollowingUsers", json!({ "uris": [uri] })) {
                Ok(v) => v["users"].as_array().and_then(|a| a.first()).map(|u| u["following"] == true),
                Err(e) => {
                    crate::log(&format!("подписка {uri}: {e}"));
                    Some(false)
                }
            }
        };
        Ok(DetailD {
            uri: uri.to_string(),
            kind: tr!("Профиль"),
            following,
            title: if name.is_empty() { id.to_string() } else { name },
            sub: sub.join(", "),
            img: s(&p["image_url"]),
            round: true,
            artist: true,
            shelves,
            context: uri.to_string(),
            ..Default::default()
        })
    }

    fn album(&mut self, uri: &str) -> Result<DetailD, String> {
        let d = self.api.query("getAlbum", json!({ "uri": uri, "locale": "", "offset": 0, "limit": 300 }))?;
        let a = &d["albumUnion"];
        let img = pick(&a["coverArt"]["sources"]);
        let album_name = s(&a["name"]);
        let tracks: Vec<RowD> = a["tracksV2"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|it| {
                let t = &it["track"];
                RowD {
                    uri: s(&t["uri"]),
                    title: s(&t["name"]),
                    artists: names(&t["artists"]),
                    album: album_name.clone(),
                    duration: t["duration"]["totalMilliseconds"].as_u64().map(mmss).unwrap_or_default(),
                    img: img.clone(),
                    album_uri: uri.to_string(),
                    artist_uri: first_uri(&t["artists"]),
                    links: links(&t["artists"]),
                    plays: plays_of(&t["playcount"]),
                    ..Default::default()
                }
            })
            .collect();
        let year = s(&a["date"]["isoString"]).chars().take(4).collect::<String>();
        let n = a["tracksV2"]["totalCount"].as_u64().unwrap_or(tracks.len() as u64);
        Ok(DetailD {
            uri: uri.to_string(),
            kind: kind_of(&s(&a["type"])).into(),
            title: album_name,
            head_links: links(&a["artists"]),
            sub: [year, trn(n, "{} трек", "{} трека", "{} треков")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "),
            saved: Some(self.is_liked(uri)),
            img,
            context: uri.to_string(),
            tracks,
            ..Default::default()
        })
    }

    fn now_artist(&mut self, track: &str) -> Option<ArtistD> {
        let m = self.lookup(&[track.to_string()], false);
        let uri = first_uri(&m.get(track)?["contributors"]);
        if uri.is_empty() {
            return None;
        }
        if let Some(a) = self.artists.get(&uri) {
            return Some(a.clone());
        }
        let d = self.api.query("queryArtistOverview", json!({ "uri": uri, "locale": "", "preReleaseV2": false, "includeMusicVideoPreviews": false })).ok()?;
        let a = &d["artistUnion"];
        let listeners = a["stats"]["monthlyListeners"].as_u64().unwrap_or(0);
        let mut banner = pick_big(&a["visuals"]["headerImage"]["sources"]);
        if banner.is_empty() {
            banner = pick_big(&a["visuals"]["avatarImage"]["sources"]);
        }
        let r = ArtistD {
            track: String::new(),
            uri: uri.clone(),
            name: s(&a["profile"]["name"]),
            sub: if listeners > 0 { trn_with(listeners, &group(listeners), "{} слушатель в месяц", "{} слушателя в месяц", "{} слушателей в месяц") } else { String::new() },
            bio: strip_html(&s(&a["profile"]["biography"]["text"])),
            banner,
        };
        self.artists.insert(uri, r.clone());
        Some(r)
    }

    fn artist(&mut self, uri: &str) -> Result<DetailD, String> {
        let d = self.api.query("queryArtistOverview", json!({ "uri": uri, "locale": "", "preReleaseV2": false, "includeMusicVideoPreviews": false }))?;
        let a = &d["artistUnion"];
        let tracks: Vec<RowD> = a["discography"]["topTracks"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|it| {
                let t = &it["track"];
                RowD {
                    uri: s(&t["uri"]),
                    title: s(&t["name"]),
                    artists: names(&t["artists"]),
                    album: String::new(),
                    duration: t["duration"]["totalMilliseconds"].as_u64().map(mmss).unwrap_or_default(),
                    img: pick(&t["albumOfTrack"]["coverArt"]["sources"]),
                    album_uri: s(&t["albumOfTrack"]["uri"]),
                    artist_uri: first_uri(&t["artists"]),
                    links: links(&t["artists"]),
                    plays: plays_of(&t["playcount"]),
                    ..Default::default()
                }
            })
            .collect();
        let release = |x: &Value| -> Option<CardD> {
            let r = if x["releases"]["items"].is_array() { &x["releases"]["items"][0] } else { x };
            let id = s(&r["id"]);
            let uri = if r["uri"].is_string() {
                s(&r["uri"])
            } else if !id.is_empty() {
                format!("spotify:album:{id}")
            } else {
                return None;
            };
            let year = r["date"]["year"].as_i64().map(|y| y.to_string()).unwrap_or_default();
            let t = kind_of(&s(&r["type"]));
            Some(CardD { uri, title: s(&r["name"]), subtitle: if year.is_empty() { t.into() } else { format!("{t}, {year}") }, img: pick(&r["coverArt"]["sources"]), ..Default::default() })
        };
        let mut shelves = Vec::new();
        for (key, title) in [("popularReleasesAlbums", tr!("Популярные релизы")), ("albums", tr!("Альбомы")), ("singles", tr!("Синглы и EP"))] {
            let items: Vec<CardD> = a["discography"][key]["items"].as_array().into_iter().flatten().filter_map(release).take(20).collect();
            if !items.is_empty() {
                shelves.push(ShelfD { title: title.into(), items, ..Default::default() });
            }
        }
        let related: Vec<CardD> = a["relatedContent"]["relatedArtists"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| CardD { uri: s(&x["uri"]), title: s(&x["profile"]["name"]), subtitle: tr!("Исполнитель"), img: pick(&x["visuals"]["avatarImage"]["sources"]), round: true, ..Default::default() })
            .take(20)
            .collect();
        if !related.is_empty() {
            shelves.push(ShelfD { title: tr!("Поклонникам также нравятся"), items: related, ..Default::default() });
        }
        let listeners = a["stats"]["monthlyListeners"].as_u64().unwrap_or(0);
        Ok(DetailD {
            uri: uri.to_string(),
            following: a["saved"].as_bool(),
            kind: if a["profile"]["verified"] == true { tr!("Подтверждённый исполнитель") } else { tr!("Исполнитель") },
            title: s(&a["profile"]["name"]),
            sub: if listeners > 0 { trn_with(listeners, &group(listeners), "{} слушатель в месяц", "{} слушателя в месяц", "{} слушателей в месяц") } else { String::new() },
            img: pick(&a["visuals"]["avatarImage"]["sources"]),
            round: true,
            artist: true,
            tracks_title: tr!("Популярные треки"),
            tracks,
            shelves,
            context: uri.to_string(),
            ..Default::default()
        })
    }
}

fn duration_of(e: &Value) -> String {
    e["metadata"]
        .as_array()
        .and_then(|m| m.iter().find(|x| x["field"] == "duration"))
        .and_then(|x| x["value"].as_str()?.parse::<u64>().ok())
        .map(mmss)
        .unwrap_or_default()
}

fn home_card(d: &Value, fallback_uri: &str) -> Option<CardD> {
    let uri = if d["uri"].is_string() { s(&d["uri"]) } else { fallback_uri.to_string() };
    if uri.is_empty() {
        return None;
    }
    match d["__typename"].as_str()? {
        "Playlist" => {
            let desc = strip_html(&s(&d["description"]));
            let owner = s(&d["ownerV2"]["data"]["name"]);
            let links = if desc.is_empty() { owner_link(&d["ownerV2"]["data"]) } else { Vec::new() };
            Some(CardD { uri, title: s(&d["name"]), subtitle: if desc.is_empty() { owner } else { desc }, links, img: pick(&d["images"]["items"][0]["sources"]), ..Default::default() })
        }
        "Album" => Some(CardD { uri, title: s(&d["name"]), subtitle: names(&d["artists"]), links: links(&d["artists"]), img: pick(&d["coverArt"]["sources"]), ..Default::default() }),
        "Artist" => Some(CardD { uri, title: s(&d["profile"]["name"]), subtitle: tr!("Исполнитель"), img: pick(&d["visuals"]["avatarImage"]["sources"]), round: true, ..Default::default() }),
        _ => None,
    }
}

fn local_tz() -> String {
    let mut tzi = windows::Win32::System::Time::TIME_ZONE_INFORMATION::default();
    let r = unsafe { windows::Win32::System::Time::GetTimeZoneInformation(&mut tzi) };
    let mut bias = tzi.Bias;
    if r == 2 {
        bias += tzi.DaylightBias;
    }
    let hours = -bias / 60;
    if hours == 0 {
        "Etc/GMT".into()
    } else {
        format!("Etc/GMT{}{}", if hours > 0 { "-" } else { "+" }, hours.abs())
    }
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

fn plays_of(v: &Value) -> String {
    let n = v.as_u64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())).unwrap_or(0);
    if n == 0 {
        String::new()
    } else {
        group(n)
    }
}

fn devices_parse(d: &Value) -> Vec<DeviceD> {
    let active = s(&d["active_device_id"]);
    d["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let id = s(&x["device_id"]);
            DeviceD { active: x["is_active"] == true || (!active.is_empty() && id == active), me: x["is_self"] == true, name: s(&x["name"]), kind: s(&x["device_type"]).to_lowercase(), id }
        })
        .filter(|x| !x.id.is_empty())
        .collect()
}

#[derive(Default)]
struct ListInfo {
    items: Vec<(String, i64, String, String, String, Option<AudioAttrs>)>,
    collab: u64,
    dates: bool,
    mix: Option<(bool, bool)>,
    banner: String,
    ignored: Option<bool>,
}

impl ListInfo {
    fn collab(&self) -> bool {
        if self.collab > 0 {
            return self.collab > 1;
        }
        self.items.iter().map(|x| x.2.as_str()).filter(|u| !u.is_empty()).collect::<HashSet<_>>().len() > 1
    }

    fn apply(&self, rows: &mut [RowD]) {
        let at = match_rows(rows, self.items.iter().map(|x| x.0.as_str()));
        for (r, j) in rows.iter_mut().zip(at) {
            let Some(j) = j else { continue };
            let x = &self.items[j];
            r.added = if self.dates { x.1 } else { 0 };
            r.by = x.3.clone();
            r.by_uri = x.2.clone();
            r.by_img = x.4.clone();
            set_attrs(r, x.5.as_ref());
        }
    }
}

fn match_rows<'a>(rows: &[RowD], uris: impl Iterator<Item = &'a str>) -> Vec<Option<usize>> {
    let uris: Vec<&str> = uris.collect();
    let mut rest: HashMap<&str, std::collections::VecDeque<usize>> = HashMap::new();
    for (i, u) in uris.iter().enumerate() {
        rest.entry(*u).or_default().push_back(i);
    }
    let mut used = vec![false; uris.len()];
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            let at = if uris.get(i).is_some_and(|u| *u == r.uri) && !used[i] {
                Some(i)
            } else {
                rest.get_mut(r.uri.as_str()).and_then(|q| {
                    while let Some(j) = q.pop_front() {
                        if !used[j] {
                            return Some(j);
                        }
                    }
                    None
                })
            };
            if let Some(j) = at {
                used[j] = true;
            }
            at
        })
        .collect()
}

fn set_attrs(r: &mut RowD, a: Option<&AudioAttrs>) {
    let Some(a) = a else {
        (r.bpm, r.camelot, r.camelot_color) = (0, String::new(), String::new());
        return;
    };
    r.bpm = if a.bpm.is_finite() && a.bpm > 0.0 { a.bpm.round() as u32 } else { 0 };
    r.camelot = if a.camelot.is_empty() { camelot_of(&a.key, a.minor) } else { a.camelot.clone() };
    r.camelot_color = a.color.clone();
}

pub fn apply_attrs(rows: &mut [RowD], items: &[(String, Option<AudioAttrs>)]) {
    let at = match_rows(rows, items.iter().map(|x| x.0.as_str()));
    for (r, j) in rows.iter_mut().zip(at) {
        if let Some(j) = j {
            set_attrs(r, items[j].1.as_ref());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioAttrs {
    pub bpm: f64,
    pub key: String,
    pub minor: bool,
    pub camelot: String,
    pub color: String,
}

enum Pb<'a> {
    Varint(u64),
    F64(f64),
    Bytes(&'a [u8]),
    Other,
}

fn pb_fields(b: &[u8]) -> Option<Vec<(u64, Pb<'_>)>> {
    fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for sh in (0..64).step_by(7) {
            let x = *b.get(*i)?;
            *i += 1;
            v |= u64::from(x & 0x7f) << sh;
            if x < 0x80 {
                return Some(v);
            }
        }
        None
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let tag = varint(b, &mut i)?;
        let v = match tag & 7 {
            0 => Pb::Varint(varint(b, &mut i)?),
            1 => {
                let x = b.get(i..i.checked_add(8)?)?;
                i += 8;
                Pb::F64(f64::from_le_bytes(x.try_into().ok()?))
            }
            2 => {
                let n = usize::try_from(varint(b, &mut i)?).ok()?;
                let x = b.get(i..i.checked_add(n)?)?;
                i += n;
                Pb::Bytes(x)
            }
            5 => {
                b.get(i..i.checked_add(4)?)?;
                i += 4;
                Pb::Other
            }
            _ => return None,
        };
        out.push((tag >> 3, v));
    }
    Some(out)
}

pub fn audio_attrs(hex: &str) -> Option<AudioAttrs> {
    if hex.is_empty() || hex.len() % 2 != 0 {
        return None;
    }
    let b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| hex.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok())).collect::<Option<_>>()?;
    let text = |x: &[u8]| String::from_utf8_lossy(x).into_owned();
    let mut a = AudioAttrs::default();
    for (f, v) in pb_fields(&b)? {
        match (f, v) {
            (1, Pb::F64(x)) => a.bpm = x,
            (2, Pb::Bytes(k)) => {
                for (f, v) in pb_fields(k)? {
                    match (f, v) {
                        (1, Pb::Bytes(x)) => a.key = text(x),
                        (2, Pb::Varint(m)) => a.minor = m == 1,
                        (3, Pb::Bytes(c)) => {
                            for (f, v) in pb_fields(c)? {
                                match (f, v) {
                                    (1, Pb::Bytes(x)) => a.camelot = text(x),
                                    (2, Pb::Bytes(x)) => a.color = text(x),
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Some(a)
}

pub fn camelot_of(key: &str, minor: bool) -> String {
    let mut ch = key.chars();
    let base: i32 = match ch.next() {
        Some('C') => 0,
        Some('D') => 2,
        Some('E') => 4,
        Some('F') => 5,
        Some('G') => 7,
        Some('A') => 9,
        Some('B') => 11,
        _ => return String::new(),
    };
    let shift: i32 = ch
        .map(|c| match c {
            '#' | '\u{266f}' => 1,
            'b' | '\u{266d}' => -1,
            _ => 0,
        })
        .sum();
    let pc = (base + shift + if minor { 3 } else { 0 }).rem_euclid(12);
    let n = (pc * 7 + 7) % 12 + 1;
    format!("{n}{}", if minor { 'A' } else { 'B' })
}

fn list_info_parse(v: &Value) -> ListInfo {
    let items = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| (s(&x[0]), x[1].as_i64().or_else(|| x[1].as_f64().map(|f| f as i64)).unwrap_or(0), s(&x[2]), s(&x[3]), s(&x[4]), audio_attrs(x[5].as_str().unwrap_or(""))))
        .collect();
    let mix = if v["mix"] == true { Some((v["can"] == true, v["on"] == true)) } else { None };
    ListInfo { items, collab: v["collab"].as_u64().unwrap_or(0), dates: v["dates"] != false, mix, banner: s(&v["banner"]), ignored: v["ignored"].as_bool() }
}

pub fn added_text(added: i64, now: i64) -> String {
    if added <= 0 {
        return String::new();
    }
    let ago = (now - added).max(1) as f64;
    if ago < 30.0 * 86400.0 {
        let r = |x: f64| ((x - 0.5).ceil()).max(0.0) as u64;
        let (secs, mins, hours, days, weeks) = (r(ago), r(ago / 60.0), r(ago / 3600.0), r(ago / 86400.0), r(ago / 604800.0));
        return if days >= 7 {
            trn(weeks, "{} неделю назад", "{} недели назад", "{} недель назад")
        } else if hours >= 24 {
            trn(days, "{} день назад", "{} дня назад", "{} дней назад")
        } else if mins >= 60 {
            trn(hours, "{} час назад", "{} часа назад", "{} часов назад")
        } else if secs >= 60 {
            trn(mins, "{} минуту назад", "{} минуты назад", "{} минут назад")
        } else {
            trn(secs, "{} секунду назад", "{} секунды назад", "{} секунд назад")
        };
    }
    let z = added.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let mon = [tr!("янв."), tr!("февр."), tr!("мар."), tr!("апр."), tr!("мая"), tr!("июн."), tr!("июл."), tr!("авг."), tr!("сент."), tr!("окт."), tr!("нояб."), tr!("дек.")];
    tr!("{0} {1} {2} г.", d, mon[(m - 1) as usize], y)
}

#[cfg(test)]
mod cols_tests {
    use super::*;

    #[test]
    fn added_relative_and_date() {
        let now = 1_797_800_000;
        assert_eq!(added_text(0, now), "");
        assert_eq!(added_text(now - 5, now), "5 секунд назад");
        assert_eq!(added_text(now - 61, now), "1 минуту назад");
        assert_eq!(added_text(now - 3 * 3600, now), "3 часа назад");
        assert_eq!(added_text(now - 86400 - 7200, now), "1 день назад");
        assert_eq!(added_text(now - 5 * 86400, now), "5 дней назад");
        assert_eq!(added_text(now - 22 * 86400, now), "3 недели назад");
        assert_eq!(added_text(now - 29 * 86400, now), "4 недели назад");
        assert_eq!(added_text(1_747_008_000, now), "12 мая 2025 г.");
        assert_eq!(added_text(1_704_067_200, now), "1 янв. 2024 г.");
        assert_eq!(added_text(1_735_603_200, now), "31 дек. 2024 г.");
        assert_eq!(added_text(951_782_400, now), "29 февр. 2000 г.");
    }

    #[test]
    fn plays_grouped() {
        assert_eq!(plays_of(&json!("1234567")), "1\u{a0}234\u{a0}567");
        assert_eq!(plays_of(&json!(999)), "999");
        assert_eq!(plays_of(&json!("0")), "");
        assert_eq!(plays_of(&Value::Null), "");
    }

    fn rd(u: &str) -> RowD {
        RowD { uri: u.into(), ..Default::default() }
    }

    #[test]
    fn list_info_rows() {
        let v = json!({ "collab": 0, "dates": true, "items": [["a", 100, "spotify:user:x", "X", ""], ["b", 200, "spotify:user:y", "Y", "spotify:image:1"], ["a", 300, "spotify:user:x", "X", ""]], "mix": true, "can": true, "on": false });
        let i = list_info_parse(&v);
        assert_eq!(i.mix, Some((true, false)));
        assert!(i.collab());
        let mut rows = vec![rd("a"), rd("b"), rd("a")];
        i.apply(&mut rows);
        assert_eq!(rows.iter().map(|r| r.added).collect::<Vec<_>>(), vec![100, 200, 300]);
        assert_eq!(rows[1].by, "Y");
        assert_eq!(rows[1].by_img, "spotify:image:1");
        let mut rows = vec![rd("a"), rd("a"), rd("c")];
        i.apply(&mut rows);
        assert_eq!(rows.iter().map(|r| r.added).collect::<Vec<_>>(), vec![100, 300, 0]);
        let v = json!({ "collab": 1, "dates": false, "items": [["a", 100, "spotify:user:x", "X", ""]] });
        let i = list_info_parse(&v);
        assert!(!i.collab());
        assert_eq!(i.mix, None);
        let mut rows = vec![rd("a")];
        i.apply(&mut rows);
        assert_eq!(rows[0].added, 0);
    }

    const C_MAJOR: &str = "09c74b378941c0614012140a014310021a0d0a023842120723656538326439";
    const FS_MINOR: &str = "09000000002740604012160a02462310011a0e0a03313141120723383965336639";

    #[test]
    fn audio_attrs_parsed() {
        let a = audio_attrs(C_MAJOR).unwrap();
        assert_eq!((a.bpm.round(), a.key.as_str(), a.minor, a.camelot.as_str(), a.color.as_str()), (142.0, "C", false, "8B", "#ee82d9"));
        let a = audio_attrs(FS_MINOR).unwrap();
        assert_eq!((a.key.as_str(), a.minor, a.camelot.as_str(), a.color.as_str()), ("F#", true, "11A", "#89e3f9"));
        assert_eq!(audio_attrs(""), None);
        assert_eq!(audio_attrs("zz"), None);
        assert_eq!(audio_attrs(&C_MAJOR[..20]), None);
    }

    #[test]
    fn camelot_from_key() {
        for (k, minor, c) in [("C", false, "8B"), ("G", true, "6A"), ("F", true, "4A"), ("D", false, "10B"), ("C", true, "5A"), ("F#", true, "11A"), ("A#", false, "6B"), ("B", false, "1B"), ("E", false, "12B"), ("C#", true, "12A"), ("E", true, "9A"), ("G#", true, "1A")] {
            assert_eq!(camelot_of(k, minor), c, "{k} {minor}");
        }
        assert_eq!(camelot_of("A", true), "8A");
        assert_eq!(camelot_of("Bb", false), "6B");
        assert_eq!(camelot_of("E\u{266d}", true), "2A");
        assert_eq!(camelot_of("", false), "");
    }

    #[test]
    fn attrs_to_rows() {
        let v = json!({ "items": [["a", 100, "", "", "", C_MAJOR], ["b", 200, "", "", "", ""]] });
        let mut rows = vec![rd("a"), rd("b")];
        list_info_parse(&v).apply(&mut rows);
        assert_eq!((rows[0].bpm, rows[0].camelot.as_str(), rows[0].camelot_color.as_str()), (142, "8B", "#ee82d9"));
        assert_eq!((rows[1].bpm, rows[1].camelot.as_str()), (0, ""));
        let items = vec![("b".to_string(), audio_attrs(FS_MINOR)), ("a".to_string(), audio_attrs(C_MAJOR))];
        let mut rows = vec![rd("a"), rd("b"), rd("c")];
        apply_attrs(&mut rows, &items);
        assert_eq!(rows.iter().map(|r| r.camelot.as_str()).collect::<Vec<_>>(), vec!["8B", "11A", ""]);
        assert_eq!(rows[1].bpm, 130);
    }
}

fn page_file(uri: &str) -> Option<std::path::PathBuf> {
    let d = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("pages");
    std::fs::create_dir_all(&d).ok()?;
    let mut h: u64 = 0xcbf29ce484222325;
    for b in uri.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Some(d.join(format!("{h:016x}.json")))
}

fn load_page(uri: &str) -> Option<DetailD> {
    let d: DetailD = serde_json::from_slice(&std::fs::read(page_file(uri)?).ok()?).ok()?;
    (d.uri == uri).then_some(d)
}

const SAVED_IN_WAIT_MS: u64 = 2500;
const SAVED_IN_LATE: &str = "hyperion:late";
static SAVED_IN_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn merge_same(shelves: Vec<ShelfD>) -> Vec<ShelfD> {
    let mut out: Vec<ShelfD> = Vec::with_capacity(shelves.len());
    for sh in shelves {
        match out.last_mut() {
            Some(prev) if prev.title == sh.title && (prev.spot || sh.spot) => {
                prev.items.extend(sh.items);
                prev.spot = false;
                prev.over.clear();
                prev.head = None;
            }
            _ => out.push(sh),
        }
    }
    out
}

fn saved_in_parse(v: &Value) -> (Option<bool>, Option<Vec<String>>) {
    let mut liked = None;
    let mut lists = Vec::new();
    let mut known = false;
    for e in v["pinnedEntity"].as_array().into_iter().flatten().chain(v["entity"].as_array().into_iter().flatten()) {
        let info = &e["entityInfo"];
        let uri = s(&info["uri"]);
        let has = info["hasCuratedItems"].as_bool();
        known |= has.is_some();
        if uri.ends_with(":collection") {
            if has.is_some() {
                liked = has;
            }
        } else if has == Some(true) && uri.starts_with("spotify:playlist:") && !lists.contains(&uri) {
            lists.push(uri);
        }
    }
    (liked, known.then_some(lists))
}

fn saved_in_shape(v: &Value) -> String {
    let keys = |x: &Value| x.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_else(|| "-".into());
    let mut out = format!("ключи [{}]", keys(v));
    for k in ["pinnedEntity", "entity"] {
        let Some(a) = v[k].as_array() else { continue };
        out.push_str(&format!("; {k} {}", a.len()));
        let liked = a.iter().find(|e| s(&e["entityInfo"]["uri"]).ends_with(":collection"));
        for e in a.iter().take(3).chain(liked) {
            let i = &e["entityInfo"];
            out.push_str(&format!(" | {} has={} [{}]", s(&i["uri"]), i["hasCuratedItems"], keys(i)));
        }
    }
    out
}

fn playlist_items(api: &Api, uri: &str) -> Result<(u64, Vec<Value>), String> {
    let part = |start: usize| -> Result<Value, String> {
        let v = api.eval(format!("__h.playlistItems({}, {start})", serde_json::to_string(uri).unwrap_or_default()))?;
        v.as_str().and_then(|t| serde_json::from_str(t).ok()).ok_or_else(|| format!("ответ {}", v.to_string().chars().take(200).collect::<String>()))
    };
    let mut r = part(0)?;
    let mut full = r["full"] == true;
    let mut at = 0;
    while full {
        let from = r["items"].as_array().map_or(0, |a| a.len());
        let mut n = match part(from) {
            Ok(n) => n,
            Err(e) => {
                crate::log(&format!("плейлист {uri}: строки с {from} не получены: {e}"));
                break;
            }
        };
        full = n["full"] == true;
        let (Some(all), Some(next)) = (r["items"].as_array_mut(), n["items"].as_array_mut()) else { break };
        if next.is_empty() || all[at..] == next[..] {
            break;
        }
        at = from;
        all.append(next);
    }
    playlist_items_parse(&r)
}

fn playlist_items_parse(r: &Value) -> Result<(u64, Vec<Value>), String> {
    let items = r["items"].as_array().ok_or("нет списка")?;
    let rows: Vec<Value> = items.iter().filter(|t| !s(&t["uri"]).is_empty()).cloned().collect();
    let total = r["total"].as_u64().unwrap_or(0).max(rows.len() as u64);
    Ok((total, rows))
}

fn row_to_remove(uris: &[String], track: &str, pos: usize) -> Option<usize> {
    if uris.get(pos).is_some_and(|u| u == track) {
        return Some(pos);
    }
    let mut at = uris.iter().enumerate().filter(|(_, u)| *u == track).map(|(i, _)| i);
    match (at.next(), at.next()) {
        (Some(i), None) => Some(i),
        _ => None,
    }
}

pub fn liked_cached() -> Vec<String> {
    load_page(LIKED).map(|d| d.tracks.into_iter().map(|t| t.uri).collect()).unwrap_or_default()
}

fn save_page(uri: &str, d: &DetailD) {
    if let (Some(f), Ok(b)) = (page_file(uri), serde_json::to_vec(d)) {
        let _ = std::fs::write(f, b);
    }
}

fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').filter(|&e| e <= 10);
        let ch = end.and_then(|e| {
            let name = &tail[1..e];
            match name {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some('\u{a0}'),
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix('x').or_else(|| n.strip_prefix('X')) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse::<u32>().ok()?,
                    };
                    char::from_u32(code)
                }
            }
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn search_tracks(api: &mut Api, q: &str) -> Result<Vec<crate::import::Cand>, String> {
    let d = api.query(
        "searchDesktop",
        json!({
            "searchTerm": q, "offset": 0, "limit": 10, "numberOfTopResults": 5, "includeAudiobooks": false,
            "includeArtistHasConcertsField": false, "includePreReleases": true, "includeAlbumPreReleases": false,
            "includeAuthors": false, "includeEpisodeContentRatingsV2": false
        }),
    )?;
    let items = d["searchV2"]["tracksV2"]["items"].as_array().cloned().unwrap_or_default();
    Ok(items
        .iter()
        .map(|it| if it["item"]["data"].is_object() { &it["item"]["data"] } else { &it["data"] })
        .filter(|t| s(&t["uri"]).starts_with("spotify:track:"))
        .map(|t| crate::import::Cand {
            uri: s(&t["uri"]),
            title: s(&t["name"]),
            artists: links(&t["artists"]).into_iter().map(|x| x.0).collect(),
            ms: t["duration"]["totalMilliseconds"].as_u64().unwrap_or(0),
        })
        .collect())
}

fn is_uri_of(u: &str, kind: &str) -> bool {
    u.strip_prefix("spotify:").and_then(|r| r.strip_prefix(kind)).and_then(|r| r.strip_prefix(':')).is_some_and(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn is_track_uri(u: &str) -> bool {
    is_uri_of(u, "track")
}

fn radio_parse(v: &Value) -> Option<String> {
    fn find(v: &Value) -> Option<String> {
        match v {
            Value::String(t) if is_uri_of(t, "playlist") => Some(t.clone()),
            Value::Array(a) => a.iter().find_map(find),
            Value::Object(o) => o.values().find_map(find),
            _ => None,
        }
    }
    v["mediaItems"][0]["uri"].as_str().filter(|u| is_uri_of(u, "playlist")).map(str::to_string).or_else(|| find(v))
}

fn recs_parse(v: &Value) -> Vec<RowD> {
    let Some(a) = v["recommendedTracks"].as_array() else { return Vec::new() };
    a.iter()
        .filter_map(|t| {
            let orig = s(&t["originalId"]);
            let uri = if is_track_uri(&orig) { orig } else { format!("spotify:track:{}", s(&t["id"])) };
            let title = s(&t["name"]);
            if !is_track_uri(&uri) || title.is_empty() {
                return None;
            }
            let links: Vec<(String, String)> = t["artists"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| (s(&x["name"]), s(&x["id"])))
                .filter(|(n, _)| !n.is_empty())
                .map(|(n, id)| (n, if id.is_empty() { String::new() } else { format!("spotify:artist:{id}") }))
                .collect();
            let al = &t["album"];
            let img = [&al["imageUrl"], &al["largeImageUrl"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_default();
            Some(RowD {
                uri,
                title,
                artists: links.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "),
                album: s(&al["name"]),
                duration: t["duration"].as_u64().map(mmss).unwrap_or_default(),
                img,
                album_uri: if s(&al["id"]).is_empty() { String::new() } else { format!("spotify:album:{}", s(&al["id"])) },
                artist_uri: links.first().map(|l| l.1.clone()).unwrap_or_default(),
                links,
                ..Default::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod recs_tests {
    use super::*;

    #[test]
    fn recs_rows_from_answer() {
        let v = json!({ "recommendedTracks": [
            { "id": "5k2KBOHdgCeLR6GiVWN4pH", "originalId": "spotify:track:5k2KBOHdgCeLR6GiVWN4pH", "name": "Break My Soul",
              "artists": [{ "id": "2JiYSBxjbbgw90VRkAHVO5", "name": "safetypleace" }, { "id": "6bafdHhgdyXXTbWwc6CaKe", "name": "Nia.wave" }],
              "album": { "id": "1Kx8Z2EmP5tAMWHTaifLG6", "name": "A Week Long Story", "largeImageUrl": "https://i.scdn.co/image/b273", "imageUrl": "https://i.scdn.co/image/1e02" },
              "duration": 105937, "explicit": false },
            { "id": "4uLU6hMCjMI75M1A2tKUQC", "name": "Snow", "artists": [{ "id": "", "name": "GRAVECHILL" }], "duration": 146057 },
            { "id": "4uLU6hMCjMI75M1A2tKUQD" },
            { "id": "../x", "name": "x" },
        ]});
        let r = recs_parse(&v);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].uri, "spotify:track:5k2KBOHdgCeLR6GiVWN4pH");
        assert_eq!(r[0].artists, "safetypleace, Nia.wave");
        assert_eq!(r[0].links[1], ("Nia.wave".to_string(), "spotify:artist:6bafdHhgdyXXTbWwc6CaKe".to_string()));
        assert_eq!(r[0].artist_uri, "spotify:artist:2JiYSBxjbbgw90VRkAHVO5");
        assert_eq!(r[0].album, "A Week Long Story");
        assert_eq!(r[0].album_uri, "spotify:album:1Kx8Z2EmP5tAMWHTaifLG6");
        assert_eq!(r[0].img, "https://i.scdn.co/image/1e02");
        assert_eq!(r[0].duration, "1:45");
        assert_eq!(r[1].uri, "spotify:track:4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!(r[1].artist_uri, "");
        assert_eq!(r[1].album_uri, "");
        assert!(recs_parse(&json!({ "error": "x" })).is_empty());
        assert!(recs_parse(&json!("text")).is_empty());
    }
}

#[cfg(test)]
mod radio_tests {
    use super::*;

    #[test]
    fn radio_playlist_from_answer() {
        let p = "spotify:playlist:37i9dQZF1E8AbCdEfGhIjK";
        assert_eq!(radio_parse(&json!({ "mediaItems": [{ "uri": p }] })), Some(p.to_string()));
        assert_eq!(radio_parse(&json!({ "result": { "items": [{ "id": 1 }, { "link": p }] } })), Some(p.to_string()));
        assert_eq!(radio_parse(&json!({ "mediaItems": [{ "uri": "spotify:station:track:x" }] })), None);
        assert_eq!(radio_parse(&json!({ "mediaItems": [{ "uri": "spotify:playlist:../x" }] })), None);
        assert_eq!(radio_parse(&json!({ "error": "x" })), None);
        assert_eq!(radio_parse(&json!("text")), None);
    }

    #[test]
    fn radio_only_spotify_tracks() {
        assert!(is_track_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQC"));
        assert!(!is_track_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQ"));
        assert!(!is_track_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQ?x"));
        assert!(!is_track_uri("spotify:episode:4uLU6hMCjMI75M1A2tKUQC"));
        assert!(!is_track_uri("sc:track:123"));
        assert!(!is_track_uri("spotify:local:a:b:c:1"));
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;

    #[test]
    fn saved_in_lists_and_liked() {
        let v = json!({ "entity": [
            { "entityInfo": { "uri": "spotify:user:me:collection", "hasCuratedItems": true } },
            { "entityInfo": { "uri": "spotify:playlist:a", "hasCuratedItems": true } },
            { "entityInfo": { "uri": "spotify:playlist:b" } },
            { "entityInfo": { "uri": "spotify:folder:f", "hasCuratedItems": true } },
        ]});
        assert_eq!(saved_in_parse(&v), (Some(true), Some(vec!["spotify:playlist:a".to_string()])));
        let v = json!({ "entity": [{ "entityInfo": { "uri": "spotify:playlist:a", "hasCuratedItems": true } }] });
        assert_eq!(saved_in_parse(&v).0, None);
        let v = json!({ "entity": [{ "entityInfo": { "uri": "spotify:user:me:collection", "hasCuratedItems": false } }, { "entityInfo": { "uri": "spotify:playlist:a", "hasCuratedItems": false } }] });
        assert_eq!(saved_in_parse(&v), (Some(false), Some(vec![])));
    }

    #[test]
    fn saved_in_unknown_is_not_false() {
        let v = json!({ "entity": [{ "entityInfo": { "uri": "spotify:user:me:collection" } }, { "entityInfo": { "uri": "spotify:playlist:a", "hasCuratedItems": true } }] });
        assert_eq!(saved_in_parse(&v), (None, Some(vec!["spotify:playlist:a".to_string()])));
        let v = json!({ "entity": [{ "entityInfo": { "uri": "spotify:user:me:collection" } }, { "entityInfo": { "uri": "spotify:playlist:a" } }] });
        assert_eq!(saved_in_parse(&v), (None, None));
        assert_eq!(saved_in_parse(&json!({ "error": "x" })), (None, None));
        assert_eq!(saved_in_parse(&json!("text")), (None, None));
        let v = json!({ "entity": [{ "entityInfo": { "uri": "spotify:user:me:collection", "hasCuratedItems": "yes" } }] });
        assert_eq!(saved_in_parse(&v), (None, None));
        let v = json!({ "entity": [{ "entityInfo": { "uri": "spotify:user:me:collection", "hasCuratedItems": true } }] });
        let shape = saved_in_shape(&v);
        assert!(shape.contains("entity 1") && shape.contains("has=true"), "{shape}");
    }

    #[test]
    fn playlist_items_rows_and_total() {
        let r = json!({ "total": 145, "items": [
            { "uri": "spotify:track:a", "name": "A", "artists": [{ "name": "X", "uri": "spotify:artist:x" }], "album": "Al" },
            { "uri": "", "name": "", "artists": [], "album": "" },
        ] });
        let (total, rows) = playlist_items_parse(&r).unwrap();
        assert_eq!((total, rows.len()), (145, 1));
        assert_eq!(names(&rows[0]["artists"]), "X");
        assert_eq!(links(&rows[0]["artists"]), vec![("X".to_string(), "spotify:artist:x".to_string())]);
        let (total, _) = playlist_items_parse(&json!({ "items": [{ "uri": "spotify:track:a" }] })).unwrap();
        assert_eq!(total, 1);
        assert!(playlist_items_parse(&json!({})).is_err());
    }

    #[test]
    fn remove_row_position() {
        let l: Vec<String> = ["t1", "t2", "t1", "t3"].iter().map(|x| x.to_string()).collect();
        assert_eq!(row_to_remove(&l, "t1", 2), Some(2));
        assert_eq!(row_to_remove(&l, "t2", 1), Some(1));
        assert_eq!(row_to_remove(&l, "t3", 1), Some(3));
        assert_eq!(row_to_remove(&l, "t1", 1), None);
        assert_eq!(row_to_remove(&l, "t9", 0), None);
    }
}
