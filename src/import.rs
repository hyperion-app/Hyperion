// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::api::Api;
use crate::cli;
use crate::engine::EngReq;
use crate::http;
use crate::tr;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

pub static STOP: AtomicBool = AtomicBool::new(false);

const SEARCH_EVERY: Duration = Duration::from_millis(2000);
const ADD_EVERY: Duration = Duration::from_millis(1000);
const ADD_BATCH: usize = 50;
const RETRY: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Src {
    pub title: String,
    pub artists: Vec<String>,
    pub ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Found {
    pub uri: String,
    pub title: String,
    pub artists: String,
    pub sure: bool,
    #[serde(default)]
    pub why: String,
}

pub static SKIP: Mutex<Vec<bool>> = Mutex::new(Vec::new());

fn skipped(i: usize) -> bool {
    SKIP.lock().map(|s| s.get(i).copied().unwrap_or(false)).unwrap_or(false)
}

pub enum Req {
    Link(String),
    VkLogin { login: String, pass: String },
    VkCode(String),
    VkCaptcha(String),
    VkAgain,
    VkForget,
    VkQr,
    VkQrEvent(u64, QrOut),
    VkToken { token: String, user: i64 },
    Search { list: Vec<Src>, todo: Vec<usize>, name: String },
    Add { uris: Vec<String>, name: String, playlist: String, added: usize, failed: usize },
}

pub enum Out {
    Error(String),
    VkCode(String),
    VkCaptcha(Option<crate::images::Rgba>),
    VkPage(String),
    VkQr(QrOut),
    List { name: String, list: Vec<Src> },
    Match(usize, Option<Found>),
    MatchDone,
    Added { added: usize, failed: usize },
    Created { name: String, uri: String },
    AddDone { added: usize, failed: usize, paused: bool, name: String, uri: String },
}

pub fn spawn(eng: mpsc::Sender<EngReq>, out: Box<dyn Fn(Out) + Send>) -> mpsc::Sender<Req> {
    let (tx, rx) = mpsc::channel::<Req>();
    let me = tx.clone();
    std::thread::spawn(move || {
        let mut w = Worker { api: Api::new(eng), out, vk: None, name: String::new(), me };
        while let Ok(r) = rx.recv() {
            STOP.store(false, Ordering::Relaxed);
            w.handle(r);
        }
    });
    tx
}

struct Worker {
    api: Api,
    out: Box<dyn Fn(Out) + Send>,
    vk: Option<VkLogin>,
    name: String,
    me: mpsc::Sender<Req>,
}

impl Worker {
    fn emit(&self, o: Out) {
        (self.out)(o);
    }

    fn handle(&mut self, r: Req) {
        match r {
            Req::Link(link) => {
                let got = if is_youtube(&link) {
                    youtube(&link).map(|(t, l)| (playlist_name(&t, "YouTube Music"), l))
                } else if is_yandex(&link) {
                    yandex(&link).map(|(t, l)| (playlist_name(&t, &tr!("Яндекс Музыка")), l))
                } else {
                    Err(tr!("Это не ссылка на плейлист Яндекс Музыки или YouTube Music."))
                };
                self.got(got);
            }
            Req::VkLogin { login, pass } => {
                self.vk = Some(VkLogin { login: login.trim().to_string(), pass, sid: String::new(), code: String::new(), captcha: None });
                self.vk_step();
            }
            Req::VkAgain => self.vk_step(),
            Req::VkForget => self.vk = None,
            Req::VkQr => {
                self.vk = None;
                let gen = QR_GEN.fetch_add(1, Ordering::SeqCst) + 1;
                if let Ok(mut c) = QR_CODE.lock() {
                    *c = None;
                }
                let me = self.me.clone();
                std::thread::spawn(move || qr_run(gen, me));
            }
            Req::VkQrEvent(gen, o) => {
                if gen == QR_GEN.load(Ordering::SeqCst) {
                    self.emit(Out::VkQr(o));
                }
            }
            Req::VkToken { token, user } => self.vk_list(&token, user),
            Req::VkCode(code) => {
                if let Some(v) = &mut self.vk {
                    v.code = code.trim().to_string();
                }
                self.vk_step();
            }
            Req::VkCaptcha(key) => {
                if let Some(v) = &mut self.vk {
                    if let Some(c) = &mut v.captcha {
                        c.1 = key.trim().to_string();
                    }
                }
                self.vk_step();
            }
            Req::Search { list, todo, name } => {
                self.name = name;
                crate::log(&format!("импорт: продолжаю поиск, осталось {} из {}", todo.len(), list.len()));
                self.search(&list, todo);
            }
            Req::Add { uris, name, playlist, added, failed } => {
                if !name.is_empty() {
                    self.name = name;
                }
                self.add(uris, playlist, added, failed);
            }
        }
    }

    fn got(&mut self, got: Result<(String, Vec<Src>), String>) {
        let list = match got {
            Ok((_, l)) if l.is_empty() => return self.emit(Out::Error(tr!("В списке нет треков."))),
            Ok((name, l)) => {
                self.name = name;
                l
            }
            Err(e) => return self.emit(Out::Error(e)),
        };
        crate::log(&format!("импорт: {} треков, ищу в Spotify", list.len()));
        if let Ok(mut s) = SKIP.lock() {
            *s = vec![false; list.len()];
        }
        self.emit(Out::List { name: self.name.clone(), list: list.clone() });
        let todo = (0..list.len()).collect();
        self.search(&list, todo);
    }

    fn search(&mut self, list: &[Src], todo: Vec<usize>) {
        let (api, out) = (&mut self.api, &self.out);
        let mut ask = |i: usize| {
            let Some(t) = list.get(i) else { return true };
            let q = query(t);
            match crate::data::search_tracks(api, &q) {
                Ok(c) => {
                    out(Out::Match(i, best(t, &c)));
                    true
                }
                Err(e) => {
                    crate::log(&format!("импорт: поиск «{q}»: {e}"));
                    false
                }
            }
        };
        if !walk(todo, &skipped, &mut ask, &mut wait) {
            crate::log("импорт: поиск остановлен, остальное ищет «Продолжить»");
        }
        self.emit(Out::MatchDone);
    }

    fn add(&mut self, uris: Vec<String>, playlist: String, added: usize, failed: usize) {
        let total = uris.len();
        let name = if self.name.is_empty() { tr!("Перенос музыки") } else { self.name.clone() };
        let (uri, todo, added, failed) = if playlist.is_empty() {
            let uri = match cli::run(&["playlist", "create", &name]) {
                Ok(v) => {
                    let u = find_playlist_uri(&v);
                    if u.is_none() {
                        crate::log(&format!("импорт: ответ playlist create без uri: {}", crate::http::head(&v.to_string(), 400)));
                        return self.emit(Out::AddDone { added: 0, failed: total, paused: false, name, uri: "?".into() });
                    }
                    u
                }
                Err(e) => {
                    crate::log(&format!("импорт: создать плейлист «{name}»: {e}"));
                    None
                }
            };
            let Some(uri) = uri else {
                return self.emit(Out::AddDone { added: 0, failed: total, paused: false, name, uri: String::new() });
            };
            crate::log(&format!("импорт: плейлист «{name}» {uri}"));
            self.emit(Out::Created { name: name.clone(), uri: uri.clone() });
            (uri, uris, 0, 0)
        } else {
            let mut have = playlist_have(&playlist);
            for p in RETRY {
                if have.is_ok() || !wait(p) {
                    break;
                }
                have = playlist_have(&playlist);
            }
            match have {
                Ok(h) => {
                    let (todo, added, failed) = plan(&uris, &h, added, failed);
                    crate::log(&format!("импорт: продолжаю добавление в {playlist}: уже в плейлисте {added}, осталось {}", todo.len()));
                    (playlist, todo, added, failed)
                }
                Err(e) => {
                    crate::log(&format!("импорт: playlist get {playlist}: {e}"));
                    return self.emit(Out::AddDone { added, failed, paused: true, name, uri: playlist });
                }
            }
        };
        let mut put = |chunk: &[String]| {
            let mut args = vec!["playlist", "add", uri.as_str()];
            args.extend(chunk.iter().map(String::as_str));
            cli::run(&args).map(|_| ()).map_err(|e| crate::log(&format!("импорт: добавить {} треков в {uri}: {e}", chunk.len()))).is_ok()
        };
        let mut have = || playlist_have(&uri).map_err(|e| crate::log(&format!("импорт: playlist get {uri}: {e}"))).ok();
        let out = &self.out;
        let (added, failed, all) = pour(&todo, (added, failed), &mut put, &mut have, &mut wait, &mut |added, failed| out(Out::Added { added, failed }));
        crate::log(&format!("импорт: в плейлист добавлено {added}, ошибок {failed}{}", if all { "" } else { ", остановлено" }));
        self.emit(Out::AddDone { added, failed, paused: !all || failed > 0, name, uri });
    }

    fn vk_step(&mut self) {
        let Some(v) = self.vk.as_mut() else {
            return self.emit(Out::Error(tr!("Введите логин и пароль VK ещё раз.")));
        };
        match vk_token(v) {
            Ok(VkAuth::Token { token, user }) => {
                self.vk = None;
                self.vk_list(&token, user);
            }
            Ok(VkAuth::Code(hint)) => self.emit(Out::VkCode(hint)),
            Ok(VkAuth::Captcha(img)) => {
                let pic = http::get(&img).and_then(|b| crate::images::decode(&b));
                self.emit(Out::VkCaptcha(pic));
            }
            Ok(VkAuth::Page(url)) => self.emit(Out::VkPage(url)),
            Err(e) => {
                self.vk = None;
                self.emit(Out::Error(e));
            }
        }
    }

    fn vk_list(&mut self, token: &str, user: i64) {
        match vk_audio(token, user) {
            Ok(list) => self.got(Ok((playlist_name(&tr!("Моя музыка"), "VK Музыка"), list))),
            Err(e) => {
                crate::log(&format!("импорт VK: audio.get: {e}"));
                self.emit(Out::Error(tr!("VK не отдал список музыки. Попробуйте позже.")));
            }
        }
    }
}

fn wait(d: Duration) -> bool {
    let end = Instant::now() + d;
    loop {
        if STOP.load(Ordering::Relaxed) {
            return false;
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(Duration::from_millis(200)));
    }
}

fn walk(todo: Vec<usize>, skip: &dyn Fn(usize) -> bool, ask: &mut dyn FnMut(usize) -> bool, wait: &mut dyn FnMut(Duration) -> bool) -> bool {
    let mut last: Option<Instant> = None;
    let mut errors = 0;
    let mut queue = todo;
    for pass in 0..2 {
        let mut later: Vec<usize> = Vec::new();
        for i in std::mem::take(&mut queue) {
            loop {
                if !skip(i) && !wait(last.map_or(Duration::ZERO, |t| SEARCH_EVERY.saturating_sub(t.elapsed()))) {
                    return false;
                }
                if skip(i) {
                    later.push(i);
                    break;
                }
                last = Some(Instant::now());
                if ask(i) {
                    errors = 0;
                    break;
                }
                errors += 1;
                if errors == 1 {
                    later.push(i);
                    break;
                }
                match RETRY.get(errors - 2) {
                    Some(p) if wait(*p) => {}
                    _ => return false,
                }
            }
        }
        if pass == 0 {
            queue = later;
        }
    }
    true
}

struct Have {
    uris: HashSet<String>,
    all: bool,
    count: Option<usize>,
}

fn playlist_have(uri: &str) -> Result<Have, String> {
    let p = cli::playlist_all(uri)?;
    let t = p["tracks"].as_array().ok_or("ответ без списка треков")?;
    Ok(Have { uris: t.iter().filter_map(|t| t["uri"].as_str().map(str::to_string)).collect(), all: p["more"] != true, count: p["track_count"].as_u64().map(|n| n as usize) })
}

fn missing(chunk: &[String], h: &Have, before: usize) -> Option<Vec<String>> {
    if h.all {
        return Some(chunk.iter().filter(|u| !h.uris.contains(*u)).cloned().collect());
    }
    match h.count {
        Some(n) if n == before => Some(chunk.to_vec()),
        Some(n) if n == before + chunk.len() => Some(Vec::new()),
        _ => None,
    }
}

fn plan(uris: &[String], h: &Have, added: usize, failed: usize) -> (Vec<String>, usize, usize) {
    if h.all {
        let todo = resume_todo(uris, &h.uris);
        let added = unique(uris).len() - todo.len();
        return (todo, added, 0);
    }
    let rest = &uris[(added + failed).min(uris.len())..];
    let (chunk, rest) = rest.split_at(rest.len().min(ADD_BATCH));
    match missing(chunk, h, added) {
        Some(m) => {
            let done = added + chunk.len() - m.len();
            ([m, rest.to_vec()].concat(), done, failed)
        }
        None => (rest.to_vec(), added, failed + chunk.len()),
    }
}

fn pour(
    todo: &[String],
    (mut added, mut failed): (usize, usize),
    put: &mut dyn FnMut(&[String]) -> bool,
    have: &mut dyn FnMut() -> Option<Have>,
    wait: &mut dyn FnMut(Duration) -> bool,
    step: &mut dyn FnMut(usize, usize),
) -> (usize, usize, bool) {
    let mut refused = false;
    for chunk in todo.chunks(ADD_BATCH) {
        if !wait(ADD_EVERY) {
            return (added, failed, false);
        }
        let mut rest = chunk.to_vec();
        let mut lost = 0;
        let mut pauses = RETRY.iter().take(if std::mem::take(&mut refused) { 1 } else { RETRY.len() });
        let mut alive = false;
        while !rest.is_empty() && !put(&rest) {
            loop {
                match pauses.next() {
                    Some(p) if wait(*p) => {}
                    None if alive => {
                        lost = std::mem::take(&mut rest).len();
                        refused = true;
                        break;
                    }
                    _ => return (added, failed, false),
                }
                let h = have();
                alive = h.is_some();
                let Some(h) = h else { continue };
                match missing(&rest, &h, added + chunk.len() - rest.len()) {
                    Some(m) => rest = m,
                    None => lost = std::mem::take(&mut rest).len(),
                }
                break;
            }
        }
        added += chunk.len() - lost;
        failed += lost;
        step(added, failed);
    }
    (added, failed, true)
}

fn playlist_name(title: &str, service: &str) -> String {
    let t: String = title.trim().chars().take(80).collect();
    if t.is_empty() {
        tr!("Из сервиса {}", service)
    } else {
        format!("{t} ({service})")
    }
}

fn find_playlist_uri(v: &Value) -> Option<String> {
    fn id_after(s: &str, mark: &str) -> Option<String> {
        let i = s.find(mark)?;
        let id: String = s[i + mark.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        (id.len() == 22).then_some(id)
    }
    let id = match v {
        Value::String(s) => id_after(s, "spotify:playlist:").or_else(|| id_after(s, "/playlist/")),
        Value::Array(a) => return a.iter().find_map(find_playlist_uri),
        Value::Object(o) => {
            return o.values().find_map(find_playlist_uri).or_else(|| {
                let id = o.get("id")?.as_str()?;
                (id.len() == 22 && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| format!("spotify:playlist:{id}"))
            })
        }
        _ => None,
    };
    id.map(|id| format!("spotify:playlist:{id}"))
}

pub fn unique(uris: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    uris.iter().filter(|u| seen.insert(u.as_str())).cloned().collect()
}

fn resume_todo(uris: &[String], have: &HashSet<String>) -> Vec<String> {
    unique(uris).into_iter().filter(|u| !have.contains(u)).collect()
}

#[derive(Clone, Debug, Default)]
pub struct Cand {
    pub uri: String,
    pub title: String,
    pub artists: Vec<String>,
    pub ms: u64,
}

fn query(t: &Src) -> String {
    let title = core_title(&t.title);
    let title = if title.is_empty() { t.title.clone() } else { title };
    match t.artists.first() {
        Some(a) if !a.is_empty() => format!("{a} {title}"),
        _ => title,
    }
}

fn norm(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        match c {
            'ё' => out.push('е'),
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    let mut lat = String::new();
    for c in out.chars() {
        lat.push_str(match c {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'э' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' | 'й' | 'ы' => "i",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "h",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "sch",
            'ъ' | 'ь' => "",
            'ю' => "yu",
            'я' => "ya",
            _ => {
                let mut b = [0u8; 4];
                lat.push_str(c.encode_utf8(&mut b));
                continue;
            }
        });
    }
    let lat = lat.replace(['y', 'j'], "i");
    let mut res = String::new();
    for w in lat.split_whitespace() {
        if !res.is_empty() {
            res.push(' ');
        }
        let mut prev = '\0';
        for c in w.chars() {
            if c != prev {
                res.push(c);
            }
            prev = c;
        }
    }
    res
}

fn core_title(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = match out.find(" - ") {
        Some(i) if i > 0 => out[..i].to_string(),
        _ => out,
    };
    let lower = out.to_lowercase();
    let cut = [" feat.", " feat ", " ft.", " ft ", " prod."].iter().filter_map(|m| lower.find(m)).min();
    let out = match cut {
        Some(i) if i > 0 && out.is_char_boundary(i) => out[..i].to_string(),
        _ => out,
    };
    out.trim().to_string()
}

fn versions(title: &str) -> Vec<&'static str> {
    let low = title.to_lowercase();
    let mut out: Vec<&'static str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| match w {
            "live" | "лайв" => Some("live"),
            w if w.starts_with("концерт") => Some("live"),
            w if w.starts_with("remix") || w.starts_with("ремикс") => Some("remix"),
            "rmx" | "bootleg" | "mashup" => Some("remix"),
            w if w.starts_with("instrumental") || w.starts_with("инструментал") || w.starts_with("минусов") => Some("instrumental"),
            "karaoke" | "караоке" => Some("karaoke"),
            "acoustic" | "unplugged" => Some("acoustic"),
            w if w.starts_with("акусти") => Some("acoustic"),
            "acapella" | "acappella" | "cappella" => Some("acapella"),
            "slowed" | "reverb" => Some("slowed"),
            "sped" | "nightcore" => Some("sped"),
            "cover" | "кавер" => Some("cover"),
            "demo" | "демо" => Some("demo"),
            "extended" => Some("extended"),
            _ => None,
        })
        .collect();
    if low.contains("speed up") {
        out.push("sped");
    }
    out.sort();
    out.dedup();
    out
}

pub fn best(t: &Src, cands: &[Cand]) -> Option<Found> {
    let want_t = norm(&core_title(&t.title));
    let want_a: Vec<String> = t.artists.iter().map(|a| norm(a)).filter(|a| !a.is_empty()).collect();
    let want_v = versions(&t.title);
    let want_full = norm(&t.title);
    let mut top: Option<((i32, bool), i32, bool, String, &Cand)> = None;
    for c in cands {
        let ct = norm(&core_title(&c.title));
        let title_eq = !want_t.is_empty() && ct == want_t;
        let title_near = title_eq || (want_t.len() >= 4 && ct.len() >= 4 && (ct.contains(&want_t) || want_t.contains(&ct)));
        let ca: Vec<String> = c.artists.iter().map(|a| norm(a)).collect();
        let artist = want_a.iter().any(|w| ca.iter().any(|a| a == w || (w.len() >= 4 && a.len() >= 4 && (a.contains(w.as_str()) || w.contains(a.as_str())))));
        let dur = if t.ms > 0 && c.ms > 0 { Some(t.ms.abs_diff(c.ms)) } else { None };
        let dur_close = dur.is_some_and(|d| d <= 3000);
        let dur_far = dur.is_some_and(|d| d > 15000);
        let mut score = 0;
        if title_eq {
            score += 4;
        } else if title_near {
            score += 2;
        }
        if artist {
            score += 4;
        }
        if dur_close {
            score += 2;
        }
        if dur_far {
            score -= 3;
        }
        if !title_near {
            continue;
        }
        let same = versions(&c.title) == want_v;
        let sure = title_near && artist && same && !dur_far && (title_eq || dur_close);
        let key = (score + if same { 3 } else { 0 }, norm(&c.title) == want_full);
        if top.as_ref().is_none_or(|(k, ..)| key > *k) {
            let why = if sure {
                String::new()
            } else if !artist {
                tr!("Другой исполнитель: {}", c.artists.join(", "))
            } else if !same {
                tr!("Другая версия трека")
            } else if dur_far {
                tr!("Другая длительность: {} вместо {}", crate::data::mmss(c.ms), crate::data::mmss(t.ms))
            } else {
                tr!("Похожее название")
            };
            top = Some((key, score, sure, why, c));
        }
    }
    let (_, score, sure, why, c) = top?;
    if score < 4 {
        return None;
    }
    Some(Found { uri: c.uri.clone(), title: c.title.clone(), artists: c.artists.join(", "), sure, why })
}

fn is_yandex(link: &str) -> bool {
    host_of(link).is_some_and(|h| h.starts_with("music.yandex.") || h == "api.music.yandex.net")
}

fn is_youtube(link: &str) -> bool {
    host_of(link).is_some_and(|h| h == "music.youtube.com" || h == "youtube.com" || h.ends_with(".youtube.com") || h == "youtu.be")
}

fn host_of(link: &str) -> Option<String> {
    let l = link.trim();
    let rest = l.strip_prefix("https://").or_else(|| l.strip_prefix("http://")).unwrap_or(l);
    let host = rest.split(['/', '?', '#']).next()?.to_lowercase();
    Some(host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

fn path_parts(link: &str) -> Vec<String> {
    let l = link.trim();
    let rest = l.strip_prefix("https://").or_else(|| l.strip_prefix("http://")).unwrap_or(l);
    let path = rest.split_once('/').map(|x| x.1).unwrap_or("");
    let path = path.split(['?', '#']).next().unwrap_or("");
    path.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect()
}

fn yandex_get(path: &str) -> Result<Value, String> {
    let r = http::request_as("Mozilla/5.0 (Windows NT 10.0; Win64; x64)", "GET", "api.music.yandex.net", path, "Accept: application/json", None)
        .map_err(|e| {
            crate::log(&format!("импорт Яндекс {path}: {e}"));
            tr!("Нет связи с Яндекс Музыкой.")
        })?;
    let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let err = v["error"]["name"].as_str().unwrap_or("");
    if r.code == 451 || err.contains("Legal") {
        return Err(tr!("Яндекс Музыка недоступна в вашей стране. Включите VPN с выходом в России и попробуйте снова."));
    }
    if r.code == 404 || err == "not-found" || err == "playlist-not-found" {
        return Err(tr!("Плейлист не найден. Проверьте ссылку: плейлист должен быть открыт."));
    }
    if r.code != 200 || v["result"].is_null() {
        crate::log(&format!("импорт Яндекс {path}: {} {}", r.code, http::head(&String::from_utf8_lossy(&r.body), 300)));
        return Err(tr!("Яндекс Музыка не отдала плейлист. Проверьте ссылку."));
    }
    Ok(v["result"].clone())
}

fn yandex(link: &str) -> Result<(String, Vec<Src>), String> {
    let p = path_parts(link);
    let p: Vec<&str> = p.iter().map(String::as_str).collect();
    let res = match p.as_slice() {
        ["playlists", id, ..] => yandex_get(&format!("/playlist/{id}?richTracks=true"))?,
        ["users", user, "playlists", kind, ..] => yandex_get(&format!("/users/{user}/playlists/{kind}?richTracks=true"))?,
        ["album", id, ..] => {
            let a = yandex_get(&format!("/albums/{id}/with-tracks"))?;
            let tracks: Vec<Value> = a["volumes"].as_array().into_iter().flatten().flat_map(|v| v.as_array().cloned().unwrap_or_default()).collect();
            return Ok((a["title"].as_str().unwrap_or("").to_string(), tracks.iter().filter_map(yandex_track).collect()));
        }
        _ => return Err(tr!("Это не ссылка на плейлист Яндекс Музыки. Откройте плейлист, нажмите «Поделиться» и скопируйте ссылку.")),
    };
    let items = res["tracks"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for it in &items {
        let t = if it["track"].is_object() { &it["track"] } else { it };
        match yandex_track(t) {
            Some(s) => out.push((out.len() + missing.len(), s)),
            None => {
                let id = match &it["id"] {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                missing.push((out.len() + missing.len(), id));
            }
        }
    }
    for chunk in missing.chunks(100) {
        let ids: Vec<&str> = chunk.iter().map(|x| x.1.as_str()).collect();
        let body = format!("track-ids={}", ids.join(","));
        let r = http::request_as("Mozilla/5.0 (Windows NT 10.0; Win64; x64)", "POST", "api.music.yandex.net", "/tracks", "Content-Type: application/x-www-form-urlencoded\r\nAccept: application/json", Some(body.as_bytes()));
        let Ok(r) = r else { continue };
        let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        for (k, t) in v["result"].as_array().into_iter().flatten().enumerate() {
            if let (Some(s), Some(pos)) = (yandex_track(t), chunk.get(k)) {
                out.push((pos.0, s));
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    out.sort_by_key(|x| x.0);
    Ok((res["title"].as_str().unwrap_or("").to_string(), out.into_iter().map(|x| x.1).collect()))
}

fn yandex_track(t: &Value) -> Option<Src> {
    let title = t["title"].as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let version = t["version"].as_str().unwrap_or("").trim();
    let title = if version.is_empty() { title } else { format!("{title} ({version})") };
    let artists = t["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).map(str::to_string).collect();
    Some(Src { title, artists, ms: t["durationMs"].as_u64().unwrap_or(0) })
}

fn youtube(link: &str) -> Result<(String, Vec<Src>), String> {
    let l = link.trim();
    let list = l
        .split(['?', '&', '#'])
        .find_map(|kv| kv.strip_prefix("list="))
        .map(str::to_string)
        .or_else(|| path_parts(l).iter().find_map(|p| p.strip_prefix("VL").map(str::to_string)))
        .unwrap_or_default();
    if list.is_empty() {
        return Err(tr!("В ссылке нет плейлиста. Откройте плейлист в YouTube Music, нажмите «Поделиться» и скопируйте ссылку."));
    }
    if list == "LM" || list == "LL" {
        return Err(tr!("Понравившиеся треки YouTube открыть по ссылке нельзя, они видны только вам. Сохраните их в открытый плейлист и вставьте ссылку на него."));
    }
    let ctx = serde_json::json!({ "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20241211.01.00", "hl": "ru" } });
    let mut body = serde_json::json!({ "context": ctx, "browseId": format!("VL{list}") });
    let mut out = Vec::new();
    let mut title = String::new();
    for page in 0..60 {
        if page > 0 {
            std::thread::sleep(Duration::from_millis(700));
        }
        let r = http::request_as(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36",
            "POST",
            "music.youtube.com",
            "/youtubei/v1/browse?prettyPrint=false",
            "Content-Type: application/json\r\nOrigin: https://music.youtube.com\r\nReferer: https://music.youtube.com/",
            Some(body.to_string().as_bytes()),
        )
        .map_err(|e| {
            crate::log(&format!("импорт YouTube: {e}"));
            tr!("Нет связи с YouTube Music.")
        })?;
        if r.code == 404 || r.code == 400 {
            return Err(tr!("Плейлист не найден. Проверьте ссылку: плейлист должен быть открыт или доступен по ссылке."));
        }
        if r.code != 200 {
            crate::log(&format!("импорт YouTube: {} {}", r.code, http::head(&String::from_utf8_lossy(&r.body), 300)));
            return Err(tr!("YouTube Music не отдал плейлист. Попробуйте позже."));
        }
        let v: Value = serde_json::from_slice(&r.body).map_err(|_| tr!("YouTube Music ответил непонятно."))?;
        if page == 0 {
            title = v["microformat"]["microformatDataRenderer"]["title"].as_str().unwrap_or("").trim().to_string();
        }
        let mut items = Vec::new();
        let mut next = None;
        walk_yt(&v, &mut items, &mut next);
        let before = out.len();
        out.extend(items.iter().filter_map(|r| yt_track(r)));
        match next {
            Some(tok) if out.len() > before => body = serde_json::json!({ "context": ctx, "continuation": tok }),
            _ => break,
        }
    }
    if out.is_empty() {
        return Err(tr!("Плейлист пустой или закрыт. Проверьте, что он открыт или доступен по ссылке."));
    }
    Ok((title, out))
}

fn walk_yt<'a>(v: &'a Value, items: &mut Vec<&'a Value>, next: &mut Option<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match k.as_str() {
                    "musicResponsiveListItemRenderer" => items.push(x),
                    "continuationCommand" if next.is_none() => *next = x["token"].as_str().map(str::to_string),
                    "nextContinuationData" if next.is_none() => *next = x["continuation"].as_str().map(str::to_string),
                    _ => walk_yt(x, items, next),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| walk_yt(x, items, next)),
        _ => {}
    }
}

fn yt_track(r: &Value) -> Option<Src> {
    let col = |i: usize| r["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array().cloned().unwrap_or_default();
    let title: String = col(0).iter().filter_map(|x| x["text"].as_str()).collect();
    let title = title.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let runs = col(1);
    let page = |x: &Value| x["navigationEndpoint"]["browseEndpoint"]["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"].as_str().unwrap_or("").to_string();
    let mut artists: Vec<String> = runs.iter().filter(|x| page(x) == "MUSIC_PAGE_TYPE_ARTIST").filter_map(|x| x["text"].as_str()).map(str::to_string).collect();
    let uploaded = artists.is_empty();
    if uploaded {
        artists = runs.iter().filter(|x| !page(x).is_empty()).filter_map(|x| x["text"].as_str()).map(str::to_string).take(1).collect();
    }
    let mut title = title;
    if uploaded {
        if let Some((a, t)) = title.split_once(" - ") {
            if !a.trim().is_empty() && !t.trim().is_empty() {
                artists = vec![a.trim().to_string()];
                title = t.trim().to_string();
            }
        }
    }
    let dur = r["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"]["runs"][0]["text"].as_str().unwrap_or("");
    Some(Src { title, artists, ms: parse_dur(dur) })
}

fn parse_dur(s: &str) -> u64 {
    let mut t = 0u64;
    for p in s.trim().split(':') {
        let Ok(n) = p.parse::<u64>() else { return 0 };
        t = t * 60 + n;
    }
    t * 1000
}

const VK_APP: (&str, &str, &str) = ("2274003", "hHbZxrka2uZ6jB1inYsH", "VKAndroidApp/4.13.1-1206 (Android 4.4.3; SDK 19; armeabi; ; ru)");
const VK_V: &str = "5.131";

struct VkLogin {
    login: String,
    pass: String,
    sid: String,
    code: String,
    captcha: Option<(String, String)>,
}

enum VkAuth {
    Token { token: String, user: i64 },
    Code(String),
    Captcha(String),
    Page(String),
}

#[derive(Debug, PartialEq)]
enum VkReply {
    Token { token: String, user: i64 },
    Code { kind: String, sid: String, phone: String },
    Captcha { sid: String, img: String },
    Robot,
    Page(String),
    Flood,
    BadPassword,
    BadCode,
    Other(String),
}

fn vk_parse(j: &Value, sent_code: bool) -> VkReply {
    let s = |k: &str| j[k].as_str().unwrap_or("").trim().to_string();
    if let Some(t) = j["access_token"].as_str().filter(|t| !t.is_empty()) {
        return VkReply::Token { token: t.to_string(), user: j["user_id"].as_i64().unwrap_or(0) };
    }
    let (err, desc, kind) = (s("error"), s("error_description"), s("error_type"));
    let low = format!("{err} {desc} {kind}").to_lowercase();
    if low.contains("bruteforce") || low.contains("flood") || low.contains("слишком много попыток") || low.contains("too many") {
        return VkReply::Flood;
    }
    match err.as_str() {
        "need_validation" => {
            let vt = s("validation_type");
            let uri = s("redirect_uri");
            if !vt.is_empty() {
                VkReply::Code { kind: vt, sid: s("validation_sid"), phone: s("phone_mask") }
            } else if is_vk_page(&uri) {
                VkReply::Page(uri)
            } else {
                VkReply::Other(desc)
            }
        }
        "need_captcha" => {
            let img = s("captcha_img");
            if s("redirect_uri").is_empty() && img.starts_with("https://") {
                VkReply::Captcha { sid: s("captcha_sid"), img }
            } else {
                VkReply::Robot
            }
        }
        "invalid_client" => VkReply::BadPassword,
        "invalid_request" if sent_code || low.contains("code") || low.contains("otp") => VkReply::BadCode,
        _ if low.contains("password") => VkReply::BadPassword,
        _ => VkReply::Other(if desc.is_empty() { err } else { desc }),
    }
}

pub fn is_vk_page(url: &str) -> bool {
    url.starts_with("https://")
        && host_of(url).is_some_and(|h| ["vk.com", "vk.ru"].iter().any(|d| h == *d || h.ends_with(&format!(".{d}"))))
}

fn vk_code_hint(kind: &str, phone: &str) -> String {
    match kind {
        "2fa_app" => tr!("Введите код из приложения для кодов или из сообщения от VK."),
        "2fa_callreset" if !phone.is_empty() => tr!("VK позвонит на номер {}. Введите последние 4 цифры номера, с которого звонят.", phone),
        "2fa_callreset" => tr!("VK позвонит вам. Введите последние 4 цифры номера, с которого звонят."),
        _ if !phone.is_empty() => tr!("Введите код из SMS на номер {}.", phone),
        "2fa_sms" => tr!("Введите код из SMS."),
        _ => tr!("Введите код, который прислал VK."),
    }
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn vk_secret(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    k.ends_with("token") || k.ends_with("hash") || k.contains("secret") || k.contains("password") || k == "code" || k == "captcha_key"
        || ["auth_url", "auth_code", "auth_id", "validation_code"].contains(&k.as_str())
}

fn vk_mask_url(s: &str) -> String {
    fn put(seg: &str, out: &mut String) {
        match seg.split_once('=') {
            Some((k, _)) if vk_secret(k) => {
                out.push_str(k);
                out.push_str("=…");
            }
            _ => out.push_str(seg),
        }
    }
    let mut out = String::new();
    let mut seg = String::new();
    let mut query = false;
    for c in s.chars() {
        if c == '?' || c == '&' || c == '#' {
            if query {
                put(&seg, &mut out);
            } else {
                out.push_str(&seg);
            }
            seg.clear();
            out.push(c);
            query = true;
        } else {
            seg.push(c);
        }
    }
    if query {
        put(&seg, &mut out);
    } else {
        out.push_str(&seg);
    }
    out
}

fn vk_mask(v: &mut Value) {
    match v {
        Value::Object(m) => {
            let pair = m.get("key").and_then(Value::as_str).is_some_and(vk_secret);
            for (k, x) in m.iter_mut() {
                if (vk_secret(k) || (pair && k == "value")) && !x.is_null() {
                    *x = Value::String("…".into());
                } else {
                    vk_mask(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(vk_mask),
        Value::String(s) if s.starts_with("http") => *s = vk_mask_url(s),
        _ => {}
    }
}

fn vk_safe_body(body: &[u8]) -> String {
    match serde_json::from_slice::<Value>(body) {
        Ok(mut j) => {
            vk_mask(&mut j);
            http::head(&j.to_string(), 2000).to_string()
        }
        Err(_) => format!("не JSON: {}", http::head(&String::from_utf8_lossy(body), 300)),
    }
}

fn vk_token(v: &mut VkLogin) -> Result<VkAuth, String> {
    let (id, secret, agent) = VK_APP;
    let mut path = format!(
        "/token?grant_type=password&client_id={id}&client_secret={secret}&username={}&password={}&scope=audio,offline&2fa_supported=1&force_sms=1&v={VK_V}",
        enc(&v.login),
        enc(&v.pass)
    );
    let sent_code = !v.code.is_empty();
    if sent_code {
        path.push_str(&format!("&code={}", enc(&v.code)));
    }
    let captcha = v.captcha.take();
    if let Some((sid, key)) = &captcha {
        path.push_str(&format!("&captcha_sid={}&captcha_key={}", enc(sid), enc(key)));
    }
    let what = match (sent_code, captcha.is_some()) {
        (false, false) => "вход",
        (true, false) => "вход с кодом",
        (false, true) => "вход с капчей",
        (true, true) => "вход с кодом и капчей",
    };
    let r = http::request_as(agent, "GET", "oauth.vk.com", &path, "", None).map_err(|e| {
        crate::log(&format!("импорт VK: {what}: {e}"));
        tr!("Нет связи с VK.")
    })?;
    let j: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let reply = vk_parse(&j, sent_code);
    if !matches!(reply, VkReply::Token { .. }) {
        crate::log(&format!("импорт VK: {what} (приложение {id}): HTTP {}, ответ {}", r.code, vk_safe_body(&r.body)));
    }
    match reply {
        VkReply::Token { token, user } => {
            crate::log(&format!("импорт VK: вход выполнен (приложение {id})"));
            Ok(VkAuth::Token { token, user })
        }
        VkReply::Code { kind, sid, phone } => {
            v.code.clear();
            if !sid.is_empty() && v.sid != sid && kind != "2fa_app" {
                v.sid = sid.clone();
                let p = format!("/method/auth.validatePhone?sid={}&v={VK_V}", enc(&sid));
                match http::request_as(agent, "GET", "api.vk.com", &p, "", None) {
                    Ok(r) => crate::log(&format!("импорт VK: запрос кода: HTTP {}, ответ {}", r.code, vk_safe_body(&r.body))),
                    Err(e) => crate::log(&format!("импорт VK: запрос кода: {e}")),
                }
            }
            let hint = vk_code_hint(&kind, &phone);
            Ok(VkAuth::Code(if sent_code { tr!("Код не подошёл. {}", hint) } else { hint }))
        }
        VkReply::Captcha { sid, img } => {
            v.captcha = Some((sid, String::new()));
            Ok(VkAuth::Captcha(img))
        }
        VkReply::Page(url) => {
            v.code.clear();
            Ok(VkAuth::Page(url))
        }
        VkReply::Robot => Err(tr!("VK попросил пройти проверку «Я не робот», а её Hyperion показать не может. Попробуйте войти через час. Если включён VPN, выключите его.")),
        VkReply::Flood => Err(tr!("VK временно не пускает в этот аккаунт по паролю. Попробуйте через несколько часов.")),
        VkReply::BadPassword => Err(tr!("Неверный логин или пароль VK.")),
        VkReply::BadCode => {
            v.code.clear();
            Ok(VkAuth::Code(tr!("Код не подошёл. Проверьте его и введите снова.")))
        }
        VkReply::Other(d) => Err(if d.is_empty() { tr!("VK не пустил. Попробуйте позже.") } else { tr!("VK не пустил: {}", d) }),
    }
}

fn vk_audio(token: &str, user: i64) -> Result<Vec<Src>, String> {
    let agent = VK_APP.2;
    let mut out = Vec::new();
    for page in 0..20 {
        if page > 0 {
            std::thread::sleep(Duration::from_millis(700));
        }
        let path = format!("/method/audio.get?owner_id={user}&count=1000&offset={}&access_token={}&v={VK_V}", out.len(), enc(token));
        let r = http::request_as(agent, "GET", "api.vk.com", &path, "", None)?;
        let j: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        if !j["error"].is_null() {
            return Err(format!("HTTP {}, ответ {}", r.code, vk_safe_body(&r.body)));
        }
        let items = j["response"]["items"].as_array().cloned().unwrap_or_default();
        let count = j["response"]["count"].as_u64().unwrap_or(0) as usize;
        let n = items.len();
        for it in &items {
            let title = it["title"].as_str().unwrap_or("").trim().to_string();
            if title.is_empty() {
                continue;
            }
            let sub = it["subtitle"].as_str().unwrap_or("").trim();
            let title = if sub.is_empty() { title } else { format!("{title} ({sub})") };
            let artists = match it["main_artists"].as_array() {
                Some(a) if !a.is_empty() => a.iter().filter_map(|x| x["name"].as_str()).map(str::to_string).collect(),
                _ => vec![it["artist"].as_str().unwrap_or("").trim().to_string()],
            };
            out.push(Src { title, artists, ms: it["duration"].as_u64().unwrap_or(0) * 1000 });
        }
        if n == 0 || out.len() >= count {
            break;
        }
    }
    Ok(out)
}

pub static QR_GEN: AtomicU64 = AtomicU64::new(0);
pub static QR_CODE: Mutex<Option<String>> = Mutex::new(None);

const QR_EVERY: Duration = Duration::from_secs(3);
const QR_CODES: u32 = 3;
const QR_V: &str = "5.126";
const QR_DEVICE: &str = "Hyperion";

#[derive(Clone, Debug, PartialEq)]
pub enum QrOut {
    Code(String),
    Scanned,
    NeedCode,
    BadCode,
    CodeLost,
    Confirmed,
    Expired,
    Error(String),
}

#[derive(Debug, PartialEq)]
struct QrIssued {
    url: String,
    hash: String,
    life: u64,
}

#[derive(Debug, PartialEq)]
enum QrCheck {
    Wait,
    Scanned,
    NeedCode,
    Token { token: String, user: i64 },
    Declined,
    Expired,
    Partial,
    Error(String),
}

#[derive(Debug, PartialEq)]
enum QrValid {
    Ok,
    Bad,
    Expired,
    Error(String),
}

fn api_error(j: &Value) -> Option<String> {
    let e = j.get("error")?;
    Some(format!("ошибка {} {}", e["error_code"].as_i64().unwrap_or(0), e["error_msg"].as_str().unwrap_or("")))
}

fn qr_life(expires: u64, now: u64) -> u64 {
    let life = if expires > 1_000_000_000 { expires.saturating_sub(now) } else { expires };
    if (30..=600).contains(&life) {
        life
    } else {
        180
    }
}

fn qr_parse_code(j: &Value, now: u64) -> Result<QrIssued, String> {
    if let Some(e) = api_error(j) {
        return Err(e);
    }
    let r = &j["response"];
    let url = r["auth_url"].as_str().unwrap_or("").to_string();
    let hash = r["auth_hash"].as_str().unwrap_or("").to_string();
    if hash.is_empty() || !is_vk_page(&url) {
        return Err("нет auth_url или auth_hash".into());
    }
    Ok(QrIssued { url, hash, life: qr_life(r["expires_in"].as_u64().unwrap_or(0), now) })
}

fn qr_parse_check(j: &Value) -> QrCheck {
    if let Some(e) = api_error(j) {
        return QrCheck::Error(e);
    }
    let r = &j["response"];
    match r["status"].as_i64() {
        Some(0) => QrCheck::Wait,
        Some(1) => QrCheck::Scanned,
        Some(5) => QrCheck::NeedCode,
        Some(3) => QrCheck::Declined,
        Some(4) => QrCheck::Expired,
        Some(2) => {
            if r["is_partial"].as_bool() == Some(true) || r["need_password"].as_bool() == Some(true) {
                return QrCheck::Partial;
            }
            let token = r["access_token"].as_str().unwrap_or("").trim();
            let user = r["user_id"].as_i64().or_else(|| r["user_id"].as_str()?.parse().ok()).unwrap_or(0);
            if token.is_empty() || user <= 0 {
                QrCheck::Error("подтверждён, но нет access_token или user_id".into())
            } else {
                QrCheck::Token { token: token.to_string(), user }
            }
        }
        Some(s) => QrCheck::Error(format!("незнакомый статус {s}")),
        None => QrCheck::Error("нет статуса".into()),
    }
}

fn qr_parse_valid(j: &Value) -> QrValid {
    if let Some(e) = api_error(j) {
        return QrValid::Error(e);
    }
    match j["response"]["status"].as_i64() {
        Some(0) => QrValid::Ok,
        Some(1) => QrValid::Bad,
        Some(2) => QrValid::Expired,
        _ => QrValid::Error("незнакомый ответ".into()),
    }
}

fn qr_call(method: &str, v: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let body: Vec<String> = form.iter().map(|(k, x)| format!("{k}={}", enc(x))).collect();
    let path = format!("/method/{method}?v={v}&client_id={}&lang=ru", VK_APP.0);
    let r = http::request_as(VK_APP.2, "POST", "api.vk.com", &path, "Content-Type: application/x-www-form-urlencoded", Some(body.join("&").as_bytes()))?;
    serde_json::from_slice(&r.body).map_err(|_| format!("HTTP {}, ответ {}", r.code, vk_safe_body(&r.body)))
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn qr_run(gen: u64, me: mpsc::Sender<Req>) {
    let live = || QR_GEN.load(Ordering::SeqCst) == gen;
    let send = |o: QrOut| drop(me.send(Req::VkQrEvent(gen, o)));
    let fail = |what: &str, e: &str, text: &str| {
        crate::log(&format!("импорт VK: вход по QR: {what}: {e}"));
        send(QrOut::Error(text.into()));
    };
    let (id, secret, _) = VK_APP;
    let anon = match qr_call("auth.getAnonymToken", "5.199", &[("client_id", id), ("client_secret", secret)]) {
        Ok(j) => match j["response"]["token"].as_str().filter(|t| !t.is_empty()) {
            Some(t) => t.to_string(),
            None => return fail("auth.getAnonymToken", &vk_safe_body(j.to_string().as_bytes()), &tr!("VK не выдал код для входа. Попробуйте позже.")),
        },
        Err(e) => return fail("auth.getAnonymToken", &e, &tr!("Нет связи с VK.")),
    };
    for _ in 0..QR_CODES {
        if !live() {
            return;
        }
        let form = [("device_name", QR_DEVICE), ("auth_code_flow", "0"), ("force_regenerate", "1"), ("anonymous_token", anon.as_str())];
        let code = match qr_call("auth.getAuthCode", QR_V, &form) {
            Ok(j) => match qr_parse_code(&j, unix_now()) {
                Ok(c) => c,
                Err(e) => return fail("auth.getAuthCode", &format!("{e}, ответ {}", vk_safe_body(j.to_string().as_bytes())), &tr!("VK не выдал код для входа. Попробуйте позже.")),
            },
            Err(e) => return fail("auth.getAuthCode", &e, &tr!("Нет связи с VK.")),
        };
        if !live() {
            return;
        }
        crate::log(&format!("импорт VK: вход по QR: код выдан, живёт {} с", code.life));
        send(QrOut::Code(code.url.clone()));
        let end = Instant::now() + Duration::from_secs(code.life);
        let mut last = QrCheck::Wait;
        let mut net = 0;
        loop {
            let next = Instant::now() + QR_EVERY;
            while Instant::now() < next {
                if !live() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if Instant::now() >= end {
                crate::log("импорт VK: вход по QR: код истёк по сроку");
                break;
            }
            let typed = QR_CODE.lock().ok().and_then(|mut c| c.take());
            if let Some(c) = typed {
                let form = [("auth_hash", code.hash.as_str()), ("validation_code", c.as_str()), ("access_token", anon.as_str())];
                match qr_call("auth.validateAuthCode", QR_V, &form).map(|j| (qr_parse_valid(&j), j)) {
                    Ok((QrValid::Ok, _)) => {}
                    Ok((QrValid::Bad, _)) => send(QrOut::BadCode),
                    Ok((QrValid::Expired, _)) => break,
                    Ok((QrValid::Error(e), j)) => {
                        crate::log(&format!("импорт VK: вход по QR: auth.validateAuthCode: {e}, ответ {}", vk_safe_body(j.to_string().as_bytes())));
                        send(QrOut::CodeLost);
                    }
                    Err(e) => {
                        crate::log(&format!("импорт VK: вход по QR: auth.validateAuthCode: {e}"));
                        send(QrOut::CodeLost);
                    }
                }
            }
            let form = [("auth_hash", code.hash.as_str()), ("web_auth", "0"), ("anonymous_token", anon.as_str())];
            let j = match qr_call("auth.checkAuthCode", QR_V, &form) {
                Ok(j) => j,
                Err(e) => {
                    net += 1;
                    crate::log(&format!("импорт VK: вход по QR: auth.checkAuthCode: {e}"));
                    if net >= 3 {
                        return send(QrOut::Error(tr!("Нет связи с VK.")));
                    }
                    continue;
                }
            };
            net = 0;
            if !live() {
                return;
            }
            let check = qr_parse_check(&j);
            if !matches!(check, QrCheck::Wait | QrCheck::Token { .. }) && check != last {
                crate::log(&format!("импорт VK: вход по QR: ответ {}", vk_safe_body(j.to_string().as_bytes())));
            }
            match check {
                QrCheck::Wait => {}
                QrCheck::Scanned if last != QrCheck::Scanned => send(QrOut::Scanned),
                QrCheck::NeedCode if last != QrCheck::NeedCode => send(QrOut::NeedCode),
                QrCheck::Scanned | QrCheck::NeedCode => {}
                QrCheck::Token { token, user } => {
                    crate::log(&format!("импорт VK: вход по QR выполнен (приложение {id})"));
                    send(QrOut::Confirmed);
                    let _ = me.send(Req::VkToken { token, user });
                    return;
                }
                QrCheck::Expired => break,
                QrCheck::Declined => return send(QrOut::Error(tr!("Вход отклонён в приложении VK."))),
                QrCheck::Partial => return send(QrOut::Error(tr!("VK просит завершить проверку в приложении VK. Завершите её и войдите снова."))),
                QrCheck::Error(_) => return send(QrOut::Error(tr!("VK не пустил. Попробуйте позже."))),
            }
            last = check;
        }
    }
    if live() {
        send(QrOut::Expired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(title: &str, artists: &[&str], ms: u64) -> Cand {
        Cand { uri: format!("spotify:track:{title}"), title: title.into(), artists: artists.iter().map(|a| a.to_string()).collect(), ms }
    }

    #[test]
    fn translit_matches() {
        assert_eq!(norm("Звери"), norm("Zveri"));
        assert_eq!(norm("Кино"), norm("Kino"));
        assert_eq!(norm("Ёлка"), norm("Елка"));
    }

    #[test]
    fn core_strips_notes() {
        assert_eq!(core_title("Dai Dai (Official Video)"), "Dai Dai");
        assert_eq!(core_title("Song - Remastered 2011"), "Song");
        assert_eq!(core_title("Track feat. Someone"), "Track");
    }

    #[test]
    fn picks_same_track() {
        let t = Src { title: "Районы-кварталы".into(), artists: vec!["Звери".into()], ms: 200_000 };
        let c = [cand("Другая", &["Звери"], 200_000), cand("Районы-кварталы", &["Звери"], 201_000)];
        let f = best(&t, &c).unwrap();
        assert!(f.sure);
        assert_eq!(f.title, "Районы-кварталы");
    }

    #[test]
    fn other_artist_is_doubtful() {
        let t = Src { title: "Hello".into(), artists: vec!["Adele".into()], ms: 295_000 };
        let c = [cand("Hello", &["Lionel Richie"], 250_000)];
        assert!(best(&t, &c).is_none_or(|f| !f.sure));
    }

    #[test]
    fn doubt_says_why() {
        let t = Src { title: "Можно я с тобой".into(), artists: vec!["DVN".into()], ms: 160_000 };
        let f = best(&t, &[cand("Можно я с тобой", &["AP$ENT"], 161_000)]).unwrap();
        assert!(!f.sure);
        assert_eq!(f.why, "Другой исполнитель: AP$ENT");
        let f = best(&t, &[cand("Можно я с тобой", &["DVN"], 192_000)]).unwrap();
        assert!(!f.sure);
        assert_eq!(f.why, "Другая длительность: 3:12 вместо 2:40");
        let f = best(&t, &[cand("Можно я с тобой", &["DVN"], 160_500)]).unwrap();
        assert!(f.sure);
        assert_eq!(f.why, "");
    }

    #[test]
    fn resume_add_skips_present() {
        let uris: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        let have: std::collections::HashSet<String> = ["b", "a", "x"].iter().map(|s| s.to_string()).collect();
        assert_eq!(resume_todo(&uris, &have), vec!["c".to_string(), "d".to_string()]);
        assert_eq!(resume_todo(&[uris.clone(), uris].concat(), &have), vec!["c".to_string(), "d".to_string()]);
    }

    #[test]
    fn other_version() {
        let t = |title: &str| Src { title: title.into(), artists: vec!["Кино".into()], ms: 200_000 };
        let (plain, live) = (cand("Группа крови", &["Кино"], 200_000), cand("Группа крови - Live", &["Кино"], 209_000));
        let f = best(&t("Группа крови (Live)"), &[plain.clone(), live.clone()]).unwrap();
        assert!(f.sure && f.title.ends_with("Live"));
        let f = best(&t("Группа крови"), &[live.clone(), plain.clone()]).unwrap();
        assert!(f.sure && f.title == plain.title);
        for (want, have) in [("Группа крови (Remix)", &plain), ("Группа крови", &live)] {
            let f = best(&t(want), std::slice::from_ref(have)).unwrap();
            assert!(!f.sure);
            assert_eq!(f.why, "Другая версия трека");
        }
        let f = best(&t("Группа крови (Live)"), &[cand("Группа крови (Live)", &["Другие"], 230_000), plain.clone()]).unwrap();
        assert_eq!(f.artists, "Кино");
        for s in ["Группа крови - 2011 Remaster", "Группа крови (Remastered 2020)", "Группа крови (feat. Кто-то)", "Группа крови (Official Video)", "Группа крови (Original Mix)"] {
            assert!(best(&t(s), std::slice::from_ref(&plain)).unwrap().sure, "{s}");
            assert!(best(&t("Группа крови"), &[cand(s, &["Кино"], 200_500)]).unwrap().sure, "{s}");
        }
        assert_eq!(versions("Song (slowed + reverb)"), ["slowed"]);
        assert!(versions("Alive, Oliver, Delivery").is_empty());
        assert_eq!(versions("Live Forever"), versions("Live Forever - Remastered"));
    }

    #[test]
    fn search_order() {
        let run = |todo: Vec<usize>, skip: &dyn Fn(usize) -> bool, bad: &dyn Fn(usize, usize) -> bool| {
            let (mut asked, mut long) = (Vec::new(), 0);
            let done = walk(
                todo,
                skip,
                &mut |i| {
                    asked.push(i);
                    !bad(i, asked.len())
                },
                &mut |d| {
                    long += usize::from(d > SEARCH_EVERY);
                    true
                },
            );
            (asked, long, done)
        };
        let no = |_: usize| false;
        assert_eq!(run(vec![0, 1, 2], &no, &|_, _| false), (vec![0, 1, 2], 0, true));
        assert_eq!(run(vec![0, 1, 2], &no, &|_, n| n == 2), (vec![0, 1, 2, 1], 0, true));
        assert_eq!(run(vec![0, 1, 2], &no, &|i, _| i == 1), (vec![0, 1, 2, 1], 0, true));
        assert_eq!(run(vec![0, 1, 2], &no, &|_, n| n == 1 || n == 2), (vec![0, 1, 1, 2, 0], 1, true));
        assert_eq!(run(vec![0, 1, 2], &no, &|_, _| true), (vec![0, 1, 1, 1, 1], 3, false));
        assert_eq!(run(vec![0, 1], &|i| i == 0, &|_, _| false), (vec![1], 0, true));
        let mut asked = 0;
        assert!(!walk(
            vec![0, 1],
            &no,
            &mut |_| {
                asked += 1;
                true
            },
            &mut |_| false
        ));
        assert_eq!(asked, 0);
    }

    fn ids(r: std::ops::Range<usize>) -> Vec<String> {
        r.map(|i| i.to_string()).collect()
    }

    #[test]
    fn add_never_twice() {
        let uris = ids(0..120);
        let list = std::cell::RefCell::new(Vec::<String>::new());
        let have = |all: bool| {
            let l = list.borrow();
            Have { uris: l.iter().take(if all { l.len() } else { 10 }).cloned().collect(), all, count: Some(l.len()) }
        };
        for all in [true, false] {
            list.borrow_mut().clear();
            let mut n = 0;
            let mut put = |c: &[String]| {
                n += 1;
                if n < 3 {
                    list.borrow_mut().extend(c.iter().cloned());
                }
                n == 1
            };
            let mut steps = Vec::new();
            let mut asked = 0;
            let mut see = || {
                asked += 1;
                (asked == 1).then(|| have(all))
            };
            let r = pour(&uris, (0, 0), &mut put, &mut see, &mut |_| true, &mut |a, f| steps.push((a, f)));
            assert_eq!((r, steps), ((100, 0, false), vec![(50, 0), (100, 0)]));
            assert_eq!(*list.borrow(), uris[..100]);
            assert_eq!(plan(&uris, &have(all), 100, 0), (uris[100..].to_vec(), 100, 0));
            assert_eq!(plan(&uris, &have(all), 50, 0), (uris[100..].to_vec(), 100, 0));
        }
        let odd = Have { uris: HashSet::new(), all: false, count: Some(77) };
        assert_eq!(plan(&uris, &odd, 50, 0), (uris[100..].to_vec(), 50, 50));
        let mut first = true;
        let r = pour(&uris[..60], (0, 0), &mut |_| !std::mem::take(&mut first), &mut || Some(Have { uris: HashSet::new(), all: false, count: None }), &mut |_| true, &mut |_, _| {});
        assert_eq!(r, (10, 50, true));
        assert_eq!(plan(&uris, &odd, 200, 0), (vec![], 200, 0));
    }

    #[test]
    fn refused_batch_does_not_stop() {
        let uris = ids(0..150);
        let list = std::cell::RefCell::new(Vec::<String>::new());
        let mut put = |c: &[String]| {
            let ok = !c.contains(&"70".to_string());
            if ok {
                list.borrow_mut().extend(c.iter().cloned());
            }
            ok
        };
        let mut have = || Some(Have { uris: list.borrow().iter().cloned().collect(), all: true, count: None });
        let mut waits = Vec::new();
        let r = pour(&uris, (0, 0), &mut put, &mut have, &mut |d| { waits.push(d); true }, &mut |_, _| {});
        assert_eq!(r, (100, 50, true));
        assert_eq!(waits.len(), 3 + RETRY.len());
        assert_eq!(*list.borrow(), [&uris[..50], &uris[100..]].concat());
    }

    #[test]
    fn nothing_for_other_title() {
        let t = Src { title: "Hello".into(), artists: vec!["Adele".into()], ms: 0 };
        let c = [cand("Skyfall", &["Adele"], 0)];
        assert!(best(&t, &c).is_none());
    }

    #[test]
    fn youtube_uploaded_title_split() {
        let r: Value = serde_json::json!({
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Кино - Группа крови"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Some Channel", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_USER_CHANNEL"}}}}}]}}}
            ],
            "fixedColumns": [{"musicResponsiveListItemFixedColumnRenderer": {"text": {"runs": [{"text": "4:46"}]}}}]
        });
        let s = yt_track(&r).unwrap();
        assert_eq!(s.title, "Группа крови");
        assert_eq!(s.artists, vec!["Кино".to_string()]);
        assert_eq!(s.ms, 286_000);
    }

    #[test]
    #[ignore]
    fn live_youtube() {
        let id = std::env::var("HYPERION_YT_LIST").unwrap_or_else(|_| "PL4fGSI1pDJn5kI81J1fYWK5eZRl1zJ5kM".into());
        let (title, l) = youtube(&format!("https://music.youtube.com/playlist?list={id}")).unwrap();
        eprintln!("«{title}», треков: {}, первые: {:?}, последний: {:?}", l.len(), &l[..3.min(l.len())], l.last());
        assert!(!title.is_empty(), "нет названия");
        assert!(l.len() >= 50, "мало треков: {}", l.len());
    }

    #[test]
    fn new_playlist() {
        assert_eq!(playlist_name(" Мне нравится ", "Яндекс Музыка"), "Мне нравится (Яндекс Музыка)");
        assert_eq!(playlist_name("", "YouTube Music"), "Из сервиса YouTube Music");
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        let want = Some(format!("spotify:playlist:{id}"));
        assert_eq!(find_playlist_uri(&serde_json::json!({"uri": format!("spotify:playlist:{id}"), "owner": "spotify:user:x"})), want);
        assert_eq!(find_playlist_uri(&serde_json::json!({"playlist": {"id": id, "name": "x"}})), want);
        assert_eq!(find_playlist_uri(&Value::String(format!("Created playlist https://open.spotify.com/playlist/{id}"))), want);
        assert_eq!(find_playlist_uri(&serde_json::json!({"ok": true})), None);
    }

    fn vk(j: serde_json::Value) -> VkReply {
        vk_parse(&j, false)
    }

    #[test]
    fn vk_token_ok() {
        let r = vk(serde_json::json!({"access_token": "vk1.a.TOKEN", "expires_in": 0, "user_id": 12345}));
        assert_eq!(r, VkReply::Token { token: "vk1.a.TOKEN".into(), user: 12345 });
    }

    #[test]
    fn vk_two_factor() {
        let sms = vk(serde_json::json!({
            "error": "need_validation", "error_description": "sms sent, use code param", "validation_type": "2fa_sms",
            "validation_sid": "2fa_1_2_3", "phone_mask": "+7 *** *** ** 12",
            "redirect_uri": "https://m.vk.com/login?act=authcheck&api_hash=SECRET", "validation_resend": "sms"
        }));
        assert_eq!(sms, VkReply::Code { kind: "2fa_sms".into(), sid: "2fa_1_2_3".into(), phone: "+7 *** *** ** 12".into() });
        assert_eq!(vk_code_hint("2fa_sms", "+7 *** *** ** 12"), "Введите код из SMS на номер +7 *** *** ** 12.");
        let app = vk(serde_json::json!({"error": "need_validation", "error_description": "use app code", "validation_type": "2fa_app", "validation_sid": "x"}));
        assert!(matches!(app, VkReply::Code { ref kind, .. } if kind == "2fa_app"));
        assert_eq!(vk_code_hint("2fa_app", ""), "Введите код из приложения для кодов или из сообщения от VK.");
        let call = vk(serde_json::json!({"error": "need_validation", "validation_type": "2fa_callreset", "validation_sid": "y"}));
        assert!(matches!(call, VkReply::Code { ref kind, .. } if kind == "2fa_callreset"));
        assert!(vk_code_hint("2fa_callreset", "").contains("последние 4 цифры"));
    }

    #[test]
    fn vk_captcha() {
        let robot = vk(serde_json::json!({
            "error": "need_captcha", "captcha_sid": "575877115543",
            "captcha_img": "https://vk.ru/captcha.php?sid=575877115543&source=api-oauth&app_id=2274003&device_id=&resized=1",
            "redirect_uri": "https://id.vk.com/not_robot_captcha?domain=vk.com&session_token=eyJhbGci.TOKEN&variant=popup&blank=1"
        }));
        assert_eq!(robot, VkReply::Robot);
        let pic = vk(serde_json::json!({
            "error": "need_captcha", "redirect_uri": "", "captcha_sid": "575877115543",
            "captcha_img": "https://vk.ru/captcha.php?sid=575877115543&s=1&resized=1"
        }));
        assert_eq!(pic, VkReply::Captcha { sid: "575877115543".into(), img: "https://vk.ru/captcha.php?sid=575877115543&s=1&resized=1".into() });
    }

    #[test]
    fn vk_page_validation() {
        let r = vk(serde_json::json!({
            "error": "need_validation", "error_description": "please open redirect_uri in browser",
            "redirect_uri": "https://m.vk.com/login?act=security_check&api_hash=SECRET"
        }));
        assert_eq!(r, VkReply::Page("https://m.vk.com/login?act=security_check&api_hash=SECRET".into()));
        let bad = vk(serde_json::json!({"error": "need_validation", "redirect_uri": "https://vk.com.example.org/login"}));
        assert_eq!(bad, VkReply::Other(String::new()));
        assert!(is_vk_page("https://id.vk.ru/not_robot_captcha?x=1") && is_vk_page("https://vk.com/login"));
        assert!(!is_vk_page("http://vk.com/login") && !is_vk_page("https://evilvk.com/"));
    }

    #[test]
    fn vk_too_many_attempts() {
        let text = "Произведено слишком много попыток входа в этот аккаунт по паролю. Воспользуйтесь другим способом входа или попробуйте через несколько часов.";
        let full = vk(serde_json::json!({"error": "9;Flood control", "error_description": text, "error_type": "password_bruteforce_attempt"}));
        assert_eq!(full, VkReply::Flood);
        assert_eq!(vk(serde_json::json!({"error": "invalid_client", "error_type": "password_bruteforce_attempt"})), VkReply::Flood);
        assert_eq!(vk(serde_json::json!({"error": "invalid_request", "error_description": text})), VkReply::Flood);
    }

    #[test]
    fn vk_wrong_password_and_code() {
        let r = vk(serde_json::json!({"error": "invalid_client", "error_description": "Username or password is incorrect", "error_type": "username_or_password_is_incorrect"}));
        assert_eq!(r, VkReply::BadPassword);
        let code = vk_parse(&serde_json::json!({"error": "invalid_request", "error_description": "wrong code", "error_type": "wrong_otp"}), true);
        assert_eq!(code, VkReply::BadCode);
        assert_eq!(vk(serde_json::json!({"error": "invalid_request", "error_description": "wrong code"})), VkReply::BadCode);
        assert_eq!(vk(serde_json::json!({"error": "something_new", "error_description": "Что-то новое"})), VkReply::Other("Что-то новое".into()));
        assert_eq!(vk(Value::Null), VkReply::Other(String::new()));
    }

    #[test]
    fn vk_log_has_no_secrets() {
        let body = serde_json::json!({
            "error": "need_validation", "error_description": "please open redirect_uri in browser",
            "redirect_uri": "https://m.vk.com/login?act=security_check&api_hash=SECRET1#access_token=SECRET2&user_id=5",
            "access_token": "SECRET3", "success_token": "SECRET4",
            "error_obj": {"request_params": [{"key": "method", "value": "audio.get"}, {"key": "access_token", "value": "SECRET5"}]}
        });
        let s = vk_safe_body(body.to_string().as_bytes());
        assert!(!s.contains("SECRET"), "{s}");
        assert!(s.contains("act=security_check") && s.contains("api_hash=…") && s.contains("user_id=5"), "{s}");
        assert!(s.contains("audio.get") && s.contains("please open redirect_uri"), "{s}");
        assert_eq!(vk_mask_url("https://oauth.vk.com/token?username=a&password=b&code=1"), "https://oauth.vk.com/token?username=a&password=…&code=…");
        assert!(vk_safe_body(b"<html>").starts_with("не JSON: <html>"));
    }

    #[test]
    fn qr_code_issued() {
        let now = 1_797_780_759;
        let j = serde_json::json!({"response": {"auth_code": "123456", "auth_hash": "0123456789abcdef0123456789abcdef0123", "auth_id": "AbCdEf", "auth_url": "https://qr.vk.ru/ca?q=AbCdEf", "expires_in": 1_797_780_938u64}});
        let c = qr_parse_code(&j, now).unwrap();
        assert_eq!(c, QrIssued { url: "https://qr.vk.ru/ca?q=AbCdEf".into(), hash: "0123456789abcdef0123456789abcdef0123".into(), life: 179 });
        assert_eq!(qr_life(180, now), 180);
        assert_eq!(qr_life(now - 500, now), 180);
        assert_eq!(qr_life(now + 86_400, now), 180);
        let bad = serde_json::json!({"response": {"auth_hash": "h", "auth_url": "https://qr.vk.ru.example.org/ca?q=x", "expires_in": 180}});
        assert!(qr_parse_code(&bad, now).is_err());
        let err = serde_json::json!({"error": {"error_code": 100, "error_msg": "One of the parameters specified was missing or invalid", "error_subcode": 6}});
        assert_eq!(qr_parse_code(&err, now).unwrap_err(), "ошибка 100 One of the parameters specified was missing or invalid");
    }

    #[test]
    fn qr_waiting_and_scanned() {
        assert_eq!(qr_parse_check(&serde_json::json!({"response": {"expires_in": 1_797_780_938u64, "status": 0}})), QrCheck::Wait);
        assert_eq!(qr_parse_check(&serde_json::json!({"response": {"status": 1}})), QrCheck::Scanned);
        assert_eq!(qr_parse_check(&serde_json::json!({"response": {"status": 5}})), QrCheck::NeedCode);
    }

    #[test]
    fn qr_confirmed() {
        let ok = serde_json::json!({"response": {"status": 2, "user_id": 42, "is_partial": false, "access_token": "vk1.a.TOKEN", "expires_in": 0}});
        assert_eq!(qr_parse_check(&ok), QrCheck::Token { token: "vk1.a.TOKEN".into(), user: 42 });
        let as_text = serde_json::json!({"response": {"status": 2, "user_id": "42", "access_token": "vk1.a.TOKEN"}});
        assert_eq!(qr_parse_check(&as_text), QrCheck::Token { token: "vk1.a.TOKEN".into(), user: 42 });
        let partial = serde_json::json!({"response": {"status": 2, "user_id": 42, "is_partial": true, "access_token": "vk1.a.TOKEN"}});
        assert_eq!(qr_parse_check(&partial), QrCheck::Partial);
        let empty = serde_json::json!({"response": {"status": 2, "user_id": 42}});
        assert!(matches!(qr_parse_check(&empty), QrCheck::Error(_)));
    }

    #[test]
    fn qr_expired_and_declined() {
        assert_eq!(qr_parse_check(&serde_json::json!({"response": {"status": 4}})), QrCheck::Expired);
        assert_eq!(qr_parse_check(&serde_json::json!({"response": {"status": 3}})), QrCheck::Declined);
        assert!(matches!(qr_parse_check(&serde_json::json!({"response": {"status": 9}})), QrCheck::Error(_)));
        let err = serde_json::json!({"error": {"error_code": 100, "error_msg": "One of the parameters specified was missing or invalid", "error_subcode": 6}});
        assert!(matches!(qr_parse_check(&err), QrCheck::Error(e) if e.starts_with("ошибка 100")));
    }

    #[test]
    fn qr_phone_code() {
        assert_eq!(qr_parse_valid(&serde_json::json!({"response": {"status": 0}})), QrValid::Ok);
        assert_eq!(qr_parse_valid(&serde_json::json!({"response": {"status": 1}})), QrValid::Bad);
        assert_eq!(qr_parse_valid(&serde_json::json!({"response": {"status": 2}})), QrValid::Expired);
        assert!(matches!(qr_parse_valid(&serde_json::json!({"error": {"error_code": 5, "error_msg": "User authorization failed"}})), QrValid::Error(_)));
    }

    #[test]
    fn qr_log_has_no_secrets() {
        let body = serde_json::json!({"response": {"auth_code": "SECRET1", "auth_hash": "SECRET2", "auth_id": "SECRET3", "auth_url": "https://qr.vk.ru/ca?q=SECRET4", "expires_in": 1, "status": 2, "access_token": "SECRET5", "user_id": 42}});
        let s = vk_safe_body(body.to_string().as_bytes());
        assert!(!s.contains("SECRET"), "{s}");
        assert!(s.contains("\"status\":2") && s.contains("\"user_id\":42"), "{s}");
    }

    #[test]
    fn links_parse() {
        assert!(is_yandex("https://music.yandex.ru/playlists/lk.f26e6e00-c0cb-4ef1-86f1-9213f6dc9a25?utm_source=x"));
        assert_eq!(path_parts("https://music.yandex.ru/playlists/lk.abc?x=1"), vec!["playlists", "lk.abc"]);
        assert!(is_youtube("https://music.youtube.com/playlist?list=PL123"));
        assert!(is_youtube("https://www.youtube.com/playlist?list=PL123"));
    }
}
