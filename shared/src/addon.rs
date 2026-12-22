// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::zip::{self, ZipErr};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const EXT: &str = "hyperion";
pub const FORMAT: u32 = 1;
pub const MAX_PACKAGE: usize = 4 * 1024 * 1024;
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_MAIN: usize = 1024 * 1024;
const MAX_ICON: usize = 512 * 1024;
const MAX_DOC: usize = 256 * 1024;
const MAX_LOCALE: usize = 64 * 1024;
const MAX_LOCALES: usize = 20;
pub const ICON_MIN: u32 = 128;
pub const ICON_MAX: u32 = 1024;
const DOCS: [&str; 4] = ["LICENSE", "LICENSE.txt", "THIRD-PARTY.txt", "README.md"];

pub const SIG_FILE: &str = "author.sig";
const SIG_PREFIX: &[u8] = b"hyperion-addon-author\n";

pub const KEY_SIG_FILE: &str = "update.sig";
const KEY_PREFIX: &[u8] = b"hyperion-addon-package\n";
const RELEASE_PREFIX: &[u8] = b"hyperion-addon-release\n";

fn author_signed<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    content(SIG_PREFIX, files.filter(|(n, _)| *n != SIG_FILE))
}

fn key_signed<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    content(KEY_PREFIX, files.filter(|(n, _)| *n != SIG_FILE && *n != KEY_SIG_FILE))
}

fn content<'a>(prefix: &[u8], files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let mut v: Vec<(&str, &[u8])> = files.collect();
    v.sort();
    let mut out = prefix.to_vec();
    for (n, b) in v {
        out.extend((n.len() as u64).to_le_bytes());
        out.extend(n.as_bytes());
        out.extend((b.len() as u64).to_le_bytes());
        out.extend(b);
    }
    out
}

fn file_limit(name: &str) -> Option<usize> {
    match name {
        "manifest.json" => Some(MAX_MANIFEST),
        "main.js" => Some(MAX_MAIN),
        "icon.png" => Some(MAX_ICON),
        SIG_FILE | KEY_SIG_FILE => Some(128),
        n if DOCS.contains(&n) => Some(MAX_DOC),
        n if locale_of(n).is_some() => Some(MAX_LOCALE),
        _ => None,
    }
}

fn valid_locale(s: &str) -> bool {
    let (a, b) = s.split_once('-').unwrap_or((s, "XX"));
    (2..=3).contains(&a.len()) && a.bytes().all(|c| c.is_ascii_lowercase()) && (2..=4).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn locale_of(name: &str) -> Option<&str> {
    name.strip_prefix("locales/")?.strip_suffix(".json").filter(|l| valid_locale(l))
}

#[derive(Debug, PartialEq, Clone)]
pub enum Bad {
    Read,
    NotPackage(String),
    TooBig,
    Missing(&'static str),
    Icon(String),
    Manifest(String),
    Forbidden(String),
    NeedNewer(String),
    Signature,
}

impl std::fmt::Display for Bad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Bad::Read => write!(f, "файл не читается"),
            Bad::NotPackage(e) => write!(f, "не пакет дополнения: {e}"),
            Bad::TooBig => write!(f, "больше разрешённого размера"),
            Bad::Missing(k) => write!(f, "нет обязательного: {k}"),
            Bad::Icon(e) => write!(f, "аватар: {e}; нужен квадратный PNG со стороной от {ICON_MIN} до {ICON_MAX}"),
            Bad::Manifest(e) => write!(f, "manifest.json: {e}"),
            Bad::Forbidden(s) => write!(f, "закрытый доступ: {s}"),
            Bad::NeedNewer(v) => write!(f, "нужен Hyperion версии {v} или новее"),
            Bad::Signature => write!(f, "{KEY_SIG_FILE}: подпись не подходит к author_key и этим файлам (addon-pack <папка> --key <файл ключа>)"),
        }
    }
}

impl From<ZipErr> for Bad {
    fn from(e: ZipErr) -> Bad {
        match e {
            ZipErr::Broken(s) => Bad::NotPackage(s.into()),
            ZipErr::TooBig => Bad::TooBig,
            ZipErr::Extra(n) => Bad::NotPackage(format!("лишний файл {n}")),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Perm {
    PlayerRead,
    Player,
    LibraryRead,
    Library,
    History,
}

const PLAYER: &str = "spotify.player.esperanto.proto.ContextPlayer";
const PLAYBACK: &str = "spotify.playback_esperanto.proto.PlaybackService";
const COLLECTION: &str = "spotify.collection_esperanto.proto.CollectionService";
const PLATFORM: &str = "spotify.collection_platform_esperanto.proto.CollectionPlatformService";
const YOUR_LIBRARY: &str = "spotify.your_library_esperanto.proto.YourLibraryService";
const PLAYLIST: &str = "spotify.playlist_esperanto.proto.PlaylistService";
const PLAYLIST_DATA: &str = "spotify.playlist_esperanto.proto.PlaylistDataService";
const ROOTLIST: &str = "spotify.playlist_esperanto.proto.RootlistDataService";
const ROOTLIST_EDIT: &str = "spotify.playlist_esperanto.proto.RootlistModificationService";
const RECENT: &str = "spotify.recently_played_esperanto.proto.RecentlyPlayedService";

const GROUPS: &[(Perm, &str, &[&str])] = &[
    (Perm::PlayerRead, PLAYER, &["getState", "getQueue", "getPositionState", "getError"]),
    (Perm::PlayerRead, PLAYBACK, &["getVolume", "subVolume", "getPlaybackInfo", "subPlaybackInfo", "subPosition"]),
    (
        Perm::Player,
        PLAYER,
        &[
            "play", "pause", "resume", "skipNext", "skipPrev", "seekTo", "stop", "setOptions", "setRepeatingContext", "setRepeatingTrack", "setShufflingContext", "setQueue", "addToQueue",
            "playAsNextInQueue", "setSleepTimer",
        ],
    ),
    (Perm::Player, PLAYBACK, &["setVolume", "raiseVolume", "lowerVolume"]),
    (Perm::LibraryRead, YOUR_LIBRARY, &["all", "streamAll", "contains", "streamContains", "decorate", "streamDecorate"]),
    (Perm::LibraryRead, PLAYLIST_DATA, &["find", "get", "subscribe", "multiGet"]),
    (Perm::LibraryRead, ROOTLIST, &["get", "subscribe"]),
    (Perm::LibraryRead, COLLECTION, &["contains", "streamContains", "getTrackList", "streamTrackList", "getArtistTrackList", "streamArtistTrackList", "getArtistView", "streamArtistView"]),
    (Perm::LibraryRead, PLATFORM, &["contains", "streamContains", "get", "streamGet"]),
    (Perm::Library, YOUR_LIBRARY, &["pin", "unPin", "movePin"]),
    (Perm::Library, PLAYLIST, &["modify", "copy"]),
    (Perm::Library, ROOTLIST_EDIT, &["modify"]),
    (Perm::Library, COLLECTION, &["add", "remove", "ban", "unban"]),
    (Perm::Library, PLATFORM, &["add", "remove"]),
    (Perm::History, RECENT, &["stream", "tracks"]),
    (Perm::History, PLAYER, &["getPlayHistory"]),
];

fn grants(have: &[Perm], need: Perm) -> bool {
    have.iter().any(|&p| p == need || (p == Perm::Player && need == Perm::PlayerRead) || (p == Perm::Library && need == Perm::LibraryRead))
}

fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut prev = ' ';
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            prev = ' ';
            continue;
        }
        if prev == ' ' || (c.is_ascii_uppercase() && !prev.is_ascii_uppercase()) {
            out.push(String::new());
        }
        if let Some(w) = out.last_mut() {
            w.push(c.to_ascii_lowercase());
        }
        prev = c;
    }
    out
}

const SERVICE_NO: &[&str] = &[
    "auth", "authentication", "authorization", "login", "login5", "logout", "token", "tokens", "credential", "credentials", "account", "accounts", "session",
    "profile", "profiles", "scrobble", "paywall", "paywalls", "exclusive", "playback",
    "connect", "connectivity", "network", "http", "https", "url", "proxy", "host", "hosts", "pubsub", "socket", "dns", "cosmos", "request", "requests", "image", "web", "jam", "dealer",
    "file", "files", "storage", "cache", "offline", "download", "logs", "log", "issue",
    "prefs", "preferences", "remote", "config", "desktop", "update", "lifecycle", "shell", "command", "commands", "debug", "platform", "system",
    "event", "events", "pending", "reporting", "telemetry", "payment", "payments", "checkout",
];

const METHOD_NO: &[&str] = &[
    "auth", "token", "tokens", "header", "headers", "credential", "credentials", "password", "login", "logout", "path", "folder", "folders", "file", "files", "proxy", "launch", "restart", "shutdown", "debug", "account",
    "accounts",
];

fn nameable(service: &str, method: &str) -> Result<(), String> {
    let plain = |s: &str| !s.is_empty() && s.len() <= 120 && s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !service.starts_with("spotify.") || service.len() > 160 || !service.split('.').all(plain) {
        return Err(format!("имя службы {service:?}"));
    }
    if !plain(method) || !method.starts_with(|c: char| c.is_ascii_lowercase()) || ["constructor", "then", "transport", "options", "putValues", "putValuesSync"].contains(&method) {
        return Err(format!("имя метода {method:?}"));
    }
    if GROUPS.iter().any(|(_, s, _)| *s == service) {
        return Err(format!("{service}: для этой службы есть обычные разрешения"));
    }
    if words(service).iter().any(|w| SERVICE_NO.contains(&w.as_str())) {
        return Err(service.to_string());
    }
    if words(method).iter().any(|w| METHOD_NO.contains(&w.as_str())) {
        return Err(format!("{service} {method}"));
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Translation {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub translations: BTreeMap<String, Translation>,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default)]
    pub license: String,
    #[serde(default = "main_js")]
    pub main: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub default_locale: String,
    #[serde(default)]
    pub permissions: Vec<Perm>,
    #[serde(default)]
    pub services: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub min_hyperion: String,
    #[serde(default)]
    pub updates: String,
    #[serde(default)]
    pub author_key: String,
}

fn updates_ok(s: &str) -> bool {
    let Some((owner, repo)) = s.strip_prefix("https://github.com/").and_then(|r| r.split_once('/')) else { return false };
    let owner_ok = (1..=39).contains(&owner.len()) && owner.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') && !owner.starts_with('-') && !owner.ends_with('-');
    let repo_ok = (1..=100).contains(&repo.len()) && repo.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) && !repo.bytes().all(|c| c == b'.') && !repo.ends_with(".git");
    owner_ok && repo_ok
}

fn key_ok(s: &str) -> bool {
    use base64::Engine;
    crate::b64().decode(s).is_ok_and(|b| b.len() == 32 && crate::b64().encode(&b) == s)
}

pub const HOSTS_SINCE: &str = "0.1.52";
const MAX_HOSTS: usize = 10;

pub fn host_ok(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    let plain = |l: &&str| (1..=63).contains(&l.len()) && l.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') && !l.starts_with('-') && !l.ends_with('-');
    let zone = labels.last().copied().unwrap_or_default();
    let home = ["local", "localhost", "localdomain", "internal", "intranet", "lan", "home", "corp", "private", "arpa", "test", "invalid", "example", "onion"].contains(&zone);
    let spotify = h.contains("spotify") || ["scdn.co", "pscdn.co", "spoti.fi"].iter().any(|s| h == *s || h.strip_suffix(s).is_some_and(|x| x.ends_with('.')));
    h.len() <= 253 && labels.len() >= 2 && labels.iter().all(plain) && zone.len() >= 2 && (zone.bytes().all(|c| c.is_ascii_lowercase()) || zone.starts_with("xn--")) && !home && !spotify
}

pub fn url_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").filter(|_| url.len() <= 8000)?;
    if !url.bytes().all(|c| c.is_ascii_graphic() && !b"\\\"<>^`{|}".contains(&c)) {
        return None;
    }
    let host = rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())].to_ascii_lowercase();
    host_ok(&host).then_some(host)
}

fn main_js() -> String {
    "main.js".into()
}

pub fn valid_id(s: &str) -> bool {
    let win = ["con", "prn", "aux", "nul"].contains(&s) || ((s.starts_with("com") || s.starts_with("lpt")) && s.len() == 4 && s.ends_with(|c: char| c.is_ascii_digit()));
    !win && !s.is_empty() && s.len() <= 64 && s.starts_with(|c: char| c.is_ascii_alphanumeric()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

const MAX_DESC: usize = 3000;
const MAX_DESC_LINES: usize = 80;

fn hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

fn fake_name(s: &str) -> bool {
    let same = |c: char| match c {
        'а' | 'α' | 'á' | 'à' | 'ä' => 'a',
        'е' | 'ё' | 'ε' | 'é' | 'è' | 'ë' | 'ē' => 'e',
        'о' | 'ο' | 'σ' | '0' | 'ó' | 'ò' | 'ö' | 'ø' | 'ō' => 'o',
        'р' | 'ρ' | 'þ' => 'p',
        'с' | 'ϲ' => 'c',
        'у' | 'υ' | 'γ' | 'ý' | 'ÿ' | 'ү' => 'y',
        'і' | 'ї' | 'ι' | 'ί' | 'ӏ' | 'l' | '1' | 'í' | 'ì' | 'ï' | 'ı' | 'ī' => 'i',
        'һ' | 'н' | 'η' | 'ħ' => 'h',
        'т' | 'τ' => 't',
        'ѕ' | '5' | '$' => 's',
        'п' | 'ո' | 'ñ' => 'n',
        'г' => 'r',
        'ғ' | 'ƒ' => 'f',
        c => c,
    };
    let wide = |c: char| if ('\u{ff01}'..='\u{ff5e}').contains(&c) { char::from_u32(c as u32 - 0xfee0).unwrap_or(c) } else { c };
    let f: String = s.chars().map(wide).flat_map(char::to_lowercase).map(same).filter(|c| c.is_alphanumeric()).collect();
    f.contains("hyperion") || f.contains("spotify")
}

pub fn shown_text(s: &str, max: usize) -> String {
    let one: String = s.chars().take(max * 4).map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden_char(*c)).take(max).collect();
    one.trim().to_string()
}

fn desc_ok(s: &str) -> bool {
    let blank = s.split('\n').map(|l| l.trim().is_empty()).collect::<Vec<_>>().windows(2).any(|w| w[0] && w[1]);
    s.trim() == s && !blank && s.split('\n').count() <= MAX_DESC_LINES && s.chars().count() <= MAX_DESC && s.split('\n').all(|l| text_ok(l.trim(), MAX_DESC))
}

fn text_ok(s: &str, max: usize) -> bool {
    s.trim() == s && s.chars().count() <= max && !s.chars().any(hidden_char)
}

impl Manifest {
    fn check(&self) -> Result<(), Bad> {
        let bad = |s: &str| Err(Bad::Manifest(s.to_string()));
        if self.format != FORMAT {
            return Err(Bad::Manifest(format!("формат {} не поддерживается", self.format)));
        }
        if !valid_id(&self.id) {
            return Err(Bad::Manifest(format!("id {:?}: строчная латиница, цифры, - и _", self.id)));
        }
        if std::iter::once(&self.name).chain(self.translations.values().map(|t| &t.name)).chain([&self.author]).any(|n| fake_name(n)) {
            return bad("name и author: слова Hyperion и Spotify заняты");
        }
        for (v, k) in [(&self.name, "name"), (&self.description, "description"), (&self.version, "version"), (&self.author, "author")] {
            if v.trim().is_empty() {
                return Err(Bad::Missing(k));
            }
        }
        if !text_ok(&self.name, 60) || !desc_ok(&self.description) || !text_ok(&self.author, 60) || !text_ok(&self.license, 80) {
            return bad("name до 60 знаков, author до 60, license до 80, в одну строку; description до 3000 знаков и 80 строк, без пустых строк подряд");
        }
        if self.translations.len() > 40 || self.translations.iter().any(|(k, t)| !valid_locale(k) || !text_ok(&t.name, 60) || !desc_ok(&t.description)) {
            return bad("translations");
        }
        if !crate::valid_version(&self.version) {
            return bad("version: цифры через точку");
        }
        if !self.min_hyperion.is_empty() && !crate::valid_version(&self.min_hyperion) {
            return bad("min_hyperion: цифры через точку");
        }
        let link = |s: &str| s.len() <= 300 && s.starts_with("https://") && s.chars().all(|c| c.is_ascii_graphic() && c != '"');
        if !self.homepage.is_empty() && !link(&self.homepage) {
            return bad("homepage: адрес https://");
        }
        if self.main != main_js() || !(self.icon.is_empty() || self.icon == "icon.png") {
            return bad("main и icon: только main.js и icon.png");
        }
        if !self.default_locale.is_empty() && !valid_locale(&self.default_locale) {
            return bad("default_locale: код языка, например en");
        }
        if !self.author_key.is_empty() && !key_ok(&self.author_key) {
            return bad("author_key: открытый ключ из addon-keygen");
        }
        if !self.updates.is_empty() && !updates_ok(&self.updates) {
            return bad("updates: https://github.com/<аккаунт>/<репозиторий>");
        }
        if !self.updates.is_empty() && self.author_key.is_empty() {
            return bad("updates: без author_key и подписи нельзя (addon-keygen, addon-pack --key)");
        }
        if self.hosts.len() > MAX_HOSTS || self.hosts.iter().enumerate().any(|(i, h)| !host_ok(h) || self.hosts[..i].contains(h)) {
            return bad("hosts: до 10 имён серверов без https:// и пути, например api.example.com");
        }
        if !self.hosts.is_empty() && (self.min_hyperion.is_empty() || crate::newer(HOSTS_SINCE, &self.min_hyperion)) {
            return Err(Bad::Manifest(format!("hosts: нужен min_hyperion {HOSTS_SINCE} или новее")));
        }
        if self.services.len() > 20 || self.services.values().any(|m| m.is_empty() || m.len() > 40) {
            return bad("services: до 20 служб, у каждой список методов");
        }
        for (s, methods) in &self.services {
            for m in methods {
                nameable(s, m).map_err(Bad::Forbidden)?;
            }
        }
        Ok(())
    }

    pub fn text(&self, lang: &str) -> (&str, &str) {
        let t = self.translations.get(lang);
        let name = t.map(|t| t.name.as_str()).filter(|s| !s.is_empty()).unwrap_or(&self.name);
        let desc = t.map(|t| t.description.as_str()).filter(|s| !s.is_empty()).unwrap_or(&self.description);
        (name, desc)
    }

    pub fn allows(&self, service: &str, method: &str) -> bool {
        if GROUPS.iter().any(|(_, s, _)| *s == service) {
            return GROUPS.iter().any(|(p, s, m)| *s == service && m.contains(&method) && grants(&self.permissions, *p));
        }
        self.services.get(service).is_some_and(|m| m.iter().any(|x| x == method)) && nameable(service, method).is_ok()
    }

    pub fn shown_perms(&self) -> Vec<Perm> {
        let mut v = self.permissions.clone();
        v.sort();
        v.dedup();
        if v.contains(&Perm::Player) {
            v.retain(|p| *p != Perm::PlayerRead);
        }
        if v.contains(&Perm::Library) {
            v.retain(|p| *p != Perm::LibraryRead);
        }
        v
    }

    pub fn wants_more(&self, old: &Manifest) -> bool {
        self.hosts.iter().any(|h| !old.hosts.contains(h)) || self.permissions.iter().any(|p| !grants(&old.permissions, *p)) || self.services.iter().any(|(s, m)| m.iter().any(|m| !old.services.get(s).is_some_and(|o| o.contains(m))))
    }

    pub fn release_url(&self, ext: &str) -> String {
        format!("{}/releases/latest/download/{}.{ext}", self.updates, self.id)
    }
}

pub fn short_service(s: &str) -> String {
    let v: Vec<&str> = s.split('.').filter(|p| !matches!(*p, "spotify" | "esperanto" | "proto" | "impl")).collect();
    v.join(".").replace("_esperanto", "")
}

fn url_ok(scheme: &str, host: &str) -> bool {
    match scheme {
        "context" => host.starts_with("spotify:"),
        "http" => host == "localhost",
        "https" => host == "open.spotify.com" || host.ends_with(".scdn.co") || host.ends_with(".spotifycdn.com"),
        _ => false,
    }
}

fn string_ok(s: &str) -> bool {
    let l = s.to_lowercase();
    if l.starts_with("//") || l.starts_with("\\\\") || l.contains("file:") {
        return false;
    }
    for k in ["http:", "https:"] {
        let mut at = 0;
        while let Some(i) = l[at..].find(k) {
            at += i + k.len();
            if !l[at..].starts_with("//") {
                return false;
            }
        }
    }
    let mut at = 0;
    while let Some(i) = l[at..].find("://") {
        let p = at + i;
        at = p + 3;
        let scheme: String = l[..p].chars().rev().take_while(|c| c.is_ascii_alphanumeric() || "+.-".contains(*c)).collect::<Vec<_>>().into_iter().rev().collect();
        let host: String = l[at..].chars().take_while(|c| !"/?#\\".contains(*c) && !c.is_whitespace()).collect();
        if !url_ok(&scheme, &host) || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:_".contains(c)) || (scheme != "context" && host.contains(':')) {
            return false;
        }
    }
    true
}

fn address_field(key: &str) -> bool {
    words(key).iter().any(|w| matches!(w.as_str(), "url" | "urls" | "endpoint" | "endpoints" | "host" | "hosts" | "hostname" | "domain" | "server" | "address"))
}

fn address_ok(v: &Value) -> bool {
    match v {
        Value::String(s) => s.is_empty() || s.starts_with("spotify:") || ["http://", "https://", "context://"].iter().any(|p| s.starts_with(p)),
        Value::Array(a) => a.iter().all(address_ok),
        Value::Object(o) => !o.contains_key("$hex"),
        _ => true,
    }
}

fn hex_bytes(h: &str) -> Option<Vec<u8>> {
    if h.len() % 2 != 0 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()
}

pub fn args_ok(v: &Value) -> Result<(), String> {
    match v {
        Value::String(s) if !string_ok(s) => Err("посторонний адрес в данных".into()),
        Value::Array(a) => a.iter().try_for_each(args_ok),
        Value::Object(o) => {
            if o.len() == 1 {
                if let Some(Value::String(s)) = o.get("$big") {
                    let d = s.strip_prefix('-').unwrap_or(s);
                    return if !d.is_empty() && d.len() <= 20 && d.bytes().all(|b| b.is_ascii_digit()) { Ok(()) } else { Err("число".into()) };
                }
                if let Some(Value::String(s)) = o.get("$hex") {
                    let b = hex_bytes(s).ok_or("байты")?;
                    return if string_ok(&String::from_utf8_lossy(&b)) { Ok(()) } else { Err("посторонний адрес в данных".into()) };
                }
            }
            for (k, x) in o {
                if k == "__proto__" || !string_ok(k) {
                    return Err("имя поля".into());
                }
                if address_field(k) && !address_ok(x) {
                    return Err("посторонний адрес в данных".into());
                }
                args_ok(x)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub signed: bool,
    pub manifest: Manifest,
    pub main: String,
    pub icon: Option<Vec<u8>>,
    pub locales: BTreeMap<String, BTreeMap<String, String>>,
    pub sha256: String,
}

fn check_icon(b: &[u8]) -> Result<(), Bad> {
    let bad = |s: &str| Bad::Icon(s.to_string());
    if b.len() < 33 || !b.starts_with(b"\x89PNG\r\n\x1a\n") || &b[12..16] != b"IHDR" {
        return Err(bad("не PNG"));
    }
    let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (w, h) = (n(16), n(20));
    if w != h {
        return Err(bad("не квадрат"));
    }
    if !(ICON_MIN..=ICON_MAX).contains(&w) {
        return Err(Bad::Icon(format!("сторона {w}")));
    }
    let mut d = png::Decoder::new_with_limits(std::io::Cursor::new(b), png::Limits { bytes: 16 * 1024 * 1024 });
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| Bad::Icon(e.to_string()))?;
    let size = r.output_buffer_size().filter(|s| *s <= (ICON_MAX * ICON_MAX * 4) as usize).ok_or_else(|| bad("размер"))?;
    r.next_frame(&mut vec![0u8; size]).map_err(|e| Bad::Icon(e.to_string()))?;
    Ok(())
}

pub fn parse(bytes: &[u8], hyperion: Option<&str>) -> Result<Package, Bad> {
    parse_with(crate::pubkey_b64(), bytes, hyperion)
}

fn parse_with(pubkey: &str, bytes: &[u8], hyperion: Option<&str>) -> Result<Package, Bad> {
    if bytes.len() > MAX_PACKAGE {
        return Err(Bad::TooBig);
    }
    let mut files: BTreeMap<String, Vec<u8>> = zip::read(bytes, &file_limit, 4 + DOCS.len() + MAX_LOCALES)?.into_iter().collect();
    let signed = files.get(SIG_FILE).and_then(|s| std::str::from_utf8(s).ok()).is_some_and(|s| {
        let data = author_signed(files.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
        crate::check_sig(pubkey, &data, s).is_ok()
    });
    let Some(m) = files.get("manifest.json") else { return Err(Bad::NotPackage("нет manifest.json".into())) };
    let m = m.strip_prefix(b"\xef\xbb\xbf").unwrap_or(m);
    if let Some(cur) = hyperion {
        let min = serde_json::from_slice::<Value>(m).ok().and_then(|v| v["min_hyperion"].as_str().map(str::to_string)).unwrap_or_default();
        if crate::valid_version(&min) && crate::newer(&min, cur) {
            return Err(Bad::NeedNewer(min));
        }
    }
    let manifest: Manifest = serde_json::from_slice(m).map_err(|e| Bad::Manifest(e.to_string()))?;
    manifest.check()?;
    match files.get(KEY_SIG_FILE).map(|s| String::from_utf8_lossy(s)) {
        Some(_) if manifest.author_key.is_empty() => return Err(Bad::Manifest(format!("{KEY_SIG_FILE} есть, а author_key не указан"))),
        None if manifest.author_key.is_empty() => {}
        s => {
            let data = key_signed(files.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
            crate::check_sig(&manifest.author_key, &data, &s.unwrap_or_default()).map_err(|_| Bad::Signature)?;
        }
    }
    let main = files.remove("main.js").ok_or(Bad::Missing("main"))?;
    let main = String::from_utf8(main).map_err(|_| Bad::NotPackage("main.js не UTF-8".into()))?;
    if main.trim().is_empty() {
        return Err(Bad::Missing("main"));
    }
    if main.contains('\0') {
        return Err(Bad::NotPackage("main.js не текст".into()));
    }
    let icon = files.remove("icon.png");
    if let Some(i) = &icon {
        check_icon(i)?;
    }
    let mut locales = BTreeMap::new();
    for (name, b) in &files {
        let Some(l) = locale_of(name) else { continue };
        let d: BTreeMap<String, String> = serde_json::from_slice(b).map_err(|e| Bad::Manifest(format!("{name}: {e}")))?;
        locales.insert(l.to_string(), d);
    }
    if !manifest.default_locale.is_empty() && !locales.contains_key(&manifest.default_locale) {
        return Err(Bad::Manifest(format!("default_locale: нет locales/{}.json", manifest.default_locale)));
    }
    if !locales.is_empty() && manifest.default_locale.is_empty() {
        return Err(Bad::Manifest("default_locale: не указан, а переводы есть".into()));
    }
    Ok(Package { manifest, main, icon, locales, signed, sha256: crate::sha256_hex(bytes) })
}

pub fn pack(files: &[(&str, &[u8])]) -> Result<Vec<u8>, Bad> {
    let v = packed(files);
    let refs: Vec<(&str, &[u8])> = v.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    let out = zip::write(&refs);
    parse(&out, None)?;
    Ok(out)
}

pub fn to_sign(files: &[(&str, &[u8])]) -> Vec<u8> {
    let v = packed(files);
    author_signed(v.iter().map(|(n, b)| (*n, b.as_slice())))
}

pub fn to_sign_key(files: &[(&str, &[u8])]) -> Vec<u8> {
    let v = packed(files);
    key_signed(v.iter().map(|(n, b)| (*n, b.as_slice())))
}

fn packed<'a>(files: &[(&'a str, &'a [u8])]) -> Vec<(&'a str, Vec<u8>)> {
    let mut v: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut langs: Vec<&str> = files.iter().map(|f| f.0).filter(|n| locale_of(n).is_some()).collect();
    langs.sort();
    for name in ["manifest.json", "main.js", "icon.png", SIG_FILE, KEY_SIG_FILE].into_iter().chain(DOCS).chain(langs) {
        if let Some((name, b)) = files.iter().find(|(n, _)| *n == name).copied() {
            let b = if name == "icon.png" { b.to_vec() } else { String::from_utf8_lossy(b).trim_start_matches('\u{feff}').replace("\r\n", "\n").into_bytes() };
            v.push((name, b));
        }
    }
    v
}

pub const MAX_RELEASE: usize = 4096;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Release {
    pub format: u32,
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub min_hyperion: String,
    #[serde(default)]
    pub sig: String,
}

fn sha_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Release {
    pub fn of(p: &Package, size: u64) -> Release {
        let m = &p.manifest;
        Release { format: FORMAT, id: m.id.clone(), version: m.version.clone(), sha256: p.sha256.clone(), size, min_hyperion: m.min_hyperion.clone(), sig: String::new() }
    }

    pub fn to_sign(&self) -> Vec<u8> {
        [RELEASE_PREFIX, format!("{}\n{}\n{}\n{}\n{}\n{}\n", self.format, self.id, self.version, self.sha256, self.size, self.min_hyperion).as_bytes()].concat()
    }

    pub fn verify(bytes: &[u8], id: &str, key: &str) -> Result<Release, String> {
        if bytes.len() > MAX_RELEASE {
            return Err("запись о выпуске слишком большая".into());
        }
        let r: Release = serde_json::from_slice(bytes).map_err(|e| format!("запись о выпуске: {e}"))?;
        if r.format != FORMAT {
            return Err(format!("запись о выпуске: формат {}", r.format));
        }
        if r.id != id {
            return Err("запись о выпуске другого дополнения".into());
        }
        if !crate::valid_version(&r.version) || !(r.min_hyperion.is_empty() || crate::valid_version(&r.min_hyperion)) || !sha_ok(&r.sha256) || r.size == 0 || r.size > MAX_PACKAGE as u64 {
            return Err("запись о выпуске: поля".into());
        }
        crate::check_sig(key, &r.to_sign(), &r.sig).map_err(|e| format!("запись о выпуске: {e}"))?;
        Ok(r)
    }

    pub fn open(&self, bytes: &[u8], key: &str, hyperion: Option<&str>) -> Result<Package, Bad> {
        if bytes.len() as u64 != self.size || crate::sha256_hex(bytes) != self.sha256 {
            return Err(Bad::NotPackage("не тот файл, что в записи о выпуске".into()));
        }
        let p = parse(bytes, hyperion)?;
        if p.manifest.author_key != key {
            return Err(Bad::Signature);
        }
        if p.manifest.id != self.id || p.manifest.version != self.version {
            return Err(Bad::Manifest("описание не совпало с записью о выпуске".into()));
        }
        Ok(p)
    }
}

pub const INDEX_ASSET: &str = "index.json";
pub const INDEX_SIG_ASSET: &str = "index.sig";
pub const MAX_INDEX: usize = 2 * 1024 * 1024;
pub const MAX_INDEX_ICON: usize = 64 * 1024;

const INDEX_PREFIX: &[u8] = b"hyperion addons index v1\n";

pub fn index_signed(bytes: &[u8]) -> Vec<u8> {
    [INDEX_PREFIX, bytes].concat()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub size: u64,
    pub file: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub translations: BTreeMap<String, Translation>,
    pub author: String,
    #[serde(default)]
    pub permissions: Vec<Perm>,
    #[serde(default)]
    pub services: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub min_hyperion: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Index {
    pub format: u32,
    pub seq: u64,
    pub addons: Vec<Entry>,
    #[serde(default)]
    pub revoked: Vec<String>,
}

impl Entry {
    pub fn of(p: &Package, file: &str, size: u64) -> Result<Entry, String> {
        use base64::Engine;
        if p.icon.as_ref().is_some_and(|i| i.len() > MAX_INDEX_ICON) {
            return Err(format!("{}: аватар для каталога до {} КБ", p.manifest.id, MAX_INDEX_ICON / 1024));
        }
        let m = &p.manifest;
        Ok(Entry {
            id: m.id.clone(),
            version: m.version.clone(),
            sha256: p.sha256.clone(),
            size,
            file: file.into(),
            name: m.name.clone(),
            description: m.description.clone(),
            translations: m.translations.clone(),
            author: m.author.clone(),
            permissions: m.permissions.clone(),
            services: m.services.clone(),
            hosts: m.hosts.clone(),
            min_hyperion: m.min_hyperion.clone(),
            icon: p.icon.as_ref().map(|i| crate::b64().encode(i)).unwrap_or_default(),
        })
    }

    pub fn manifest(&self) -> Manifest {
        Manifest {
            format: FORMAT,
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            translations: self.translations.clone(),
            version: self.version.clone(),
            author: self.author.clone(),
            main: main_js(),
            permissions: self.permissions.clone(),
            services: self.services.clone(),
            hosts: self.hosts.clone(),
            min_hyperion: self.min_hyperion.clone(),
            ..Manifest::default()
        }
    }

    pub fn icon_png(&self) -> Option<Vec<u8>> {
        use base64::Engine;
        crate::b64().decode(&self.icon).ok().filter(|b| b.len() <= MAX_INDEX_ICON && check_icon(b).is_ok())
    }

    fn check(&self) -> Result<(), String> {
        self.manifest().check().map_err(|e| format!("{}: {e}", self.id))?;
        if !crate::safe_name(&self.file) || self.size == 0 || self.size > MAX_PACKAGE as u64 {
            return Err(format!("{}: файл", self.id));
        }
        if !sha_ok(&self.sha256) {
            return Err(format!("{}: хеш", self.id));
        }
        Ok(())
    }

    pub fn open(&self, bytes: &[u8], hyperion: Option<&str>) -> Result<Package, Bad> {
        if bytes.len() as u64 != self.size || crate::sha256_hex(bytes) != self.sha256 {
            return Err(Bad::NotPackage("не тот файл, что в каталоге".into()));
        }
        let p = parse(bytes, hyperion)?;
        let mut m = p.manifest.clone();
        m.homepage.clear();
        m.license.clear();
        m.icon.clear();
        m.default_locale.clear();
        m.updates.clear();
        m.author_key.clear();
        if m != self.manifest() {
            return Err(Bad::Manifest("описание не совпало с каталогом".into()));
        }
        Ok(p)
    }
}

pub fn verify_index(bytes: &[u8], sig_b64: &str, seen: u64) -> Result<Index, String> {
    verify_index_with(crate::pubkey_b64(), bytes, sig_b64, seen)
}

pub fn verify_index_with(pubkey_b64: &str, bytes: &[u8], sig_b64: &str, seen: u64) -> Result<Index, String> {
    crate::check_sig(pubkey_b64, &index_signed(bytes), sig_b64)?;
    let ix: Index = serde_json::from_slice(bytes).map_err(|e| format!("каталог: {e}"))?;
    if ix.format != FORMAT {
        return Err(format!("каталог: формат {}", ix.format));
    }
    if ix.seq < seen {
        return Err(format!("каталог: список {} старше виденного {seen}", ix.seq));
    }
    if ix.revoked.len() > 10_000 || ix.revoked.iter().any(|s| !sha_ok(s)) {
        return Err("каталог: список отозванных".into());
    }
    let mut ok: Vec<Entry> = Vec::new();
    for e in &ix.addons {
        e.check()?;
        if ok.iter().any(|o| o.id == e.id) {
            return Err(format!("каталог: {} дважды", e.id));
        }
        ok.push(e.clone());
    }
    Ok(ix)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, w, h);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&vec![90u8; (w * h * 4) as usize]).unwrap();
        }
        out
    }

    fn manifest() -> Value {
        json!({"format":1,"id":"test","name":"Проба","description":"Проверка","version":"1.0","author":"Кто-то","permissions":["player-read"]})
    }

    fn package(m: &Value, js: &str) -> Vec<u8> {
        let (m, i) = (m.to_string(), png(128, 128));
        zip::write(&[("manifest.json", m.as_bytes()), ("main.js", js.as_bytes()), ("icon.png", &i)])
    }

    fn with(k: &str, v: Value) -> Result<Package, Bad> {
        let mut m = manifest();
        m[k] = v;
        parse(&package(&m, "1"), Some("0.1.46"))
    }

    #[test]
    fn hosts() {
        for h in ["api.example.com", "a.co", "xn--e1afmkfd.xn--p1ai", "my-site.dev"] {
            assert!(host_ok(h), "{h}");
        }
        for h in [
            "", "localhost", "router", "192.168.1.1", "1.1.1.1", "api.example.com:80", "https://a.com", "a.com/", "A.com", "a..com", ".a.com", "a.com.", "-a.com", "nas.local", "x.lan", "spotify.com", "api.spotify.com", "i.scdn.co", "a b.com",
            "*.a.com", "аpi.com", "a.1",
        ] {
            assert!(!host_ok(h), "{h}");
        }
        assert!(!host_ok("spotify-com.akamaized.net") && !host_ok("x.pscdn.co") && host_ok("myscdn.co"));
        assert_eq!(url_host("https://API.example.com?q=1").as_deref(), Some("api.example.com"));
        assert_eq!(url_host("https://a.com/x#y").as_deref(), Some("a.com"));
        for u in ["http://a.com", "https://a.com:443/", "https://u@a.com/", "https://a.com\\b", "https://a.com/ x", "https://a.com/\n", "https:///a.com", "HTTPS://a.com"] {
            assert_eq!(url_host(u), None, "{u}");
        }
        let two = |min: &str, h: Value| {
            let mut m = manifest();
            m["min_hyperion"] = min.into();
            m["hosts"] = h;
            parse(&package(&m, "1"), None)
        };
        let p = two("0.1.52", json!(["api.example.com"])).unwrap();
        assert!(two("0.1.51", json!(["api.example.com"])).is_err() && two("", json!(["api.example.com"])).is_err());
        assert!(two("0.1.52", json!(["a.com", "a.com"])).is_err() && two("0.1.52", json!(["https://a.com"])).is_err());
        let bare = with("name", "Проба".into()).unwrap();
        assert!(p.manifest.wants_more(&bare.manifest) && !bare.manifest.wants_more(&p.manifest) && !p.manifest.wants_more(&p.manifest));
        let b = {
            let mut m = manifest();
            m["min_hyperion"] = "0.1.52".into();
            m["hosts"] = json!(["api.example.com"]);
            package(&m, "1")
        };
        let mut e = Entry::of(&parse(&b, None).unwrap(), "test-1.0.hyperion", b.len() as u64).unwrap();
        assert!(e.manifest().hosts == ["api.example.com"] && e.open(&b, None).is_ok());
        e.hosts.clear();
        assert!(e.open(&b, None).is_err());
        for n in ["Spotify", "Hyperi\u{ad}on", "Hyperi\u{43e}n", "Обновление Hyperion", "\u{3164}", "SPOTlFY", "Ｓｐｏｔｉｆｙ", "Hyper ion", "НУРЕRION"] {
            assert!(with("name", n.into()).is_err(), "{n}");
        }
        assert!(with("author", "Spotify AB".into()).is_err() && with("name", "Без повторов".into()).is_ok());
        assert!(with("description", format!("а{}б", "\n".repeat(200)).into()).is_err() && with("description", "а\n\nб".into()).is_ok());
        assert_eq!(shown_text(" a\nb\u{202e}c\u{7} ", 10), "a bc");
        assert_eq!(shown_text("абвгд", 3), "абв");
    }

    #[test]
    fn good_package() {
        let b = package(&manifest(), "hyperion.addon({start(){}})");
        let p = parse(&b, Some("0.1.46")).unwrap();
        assert_eq!((p.manifest.id.as_str(), p.main.as_str()), ("test", "hyperion.addon({start(){}})"));
        assert_eq!(p.sha256, crate::sha256_hex(&b));
        let i = png(128, 128);
        let m = manifest().to_string();
        let a = pack(&[("icon.png", &i), ("manifest.json", m.as_bytes()), ("main.js", b"a\r\nb"), ("notes.psd", b"x")]).unwrap();
        assert_eq!(a, pack(&[("manifest.json", m.as_bytes()), ("main.js", b"a\nb"), ("icon.png", &i)]).unwrap());
    }

    #[test]
    fn required() {
        for k in ["name", "description", "version", "author"] {
            assert_eq!(with(k, json!(" ")).unwrap_err(), Bad::Missing(["name", "description", "version", "author"].into_iter().find(|x| *x == k).unwrap()));
        }
        let (m, i) = (manifest().to_string(), png(128, 128));
        assert_eq!(parse(&zip::write(&[("manifest.json", m.as_bytes()), ("icon.png", &i)]), None).unwrap_err(), Bad::Missing("main"));
        assert_eq!(parse(&zip::write(&[("manifest.json", m.as_bytes()), ("main.js", b"1")]), None).unwrap().icon, None);
        assert_eq!(parse(&package(&manifest(), " \n"), None).unwrap_err(), Bad::Missing("main"));
        assert_eq!(with("min_hyperion", json!("0.2")).unwrap_err(), Bad::NeedNewer("0.2".into()));
        for (k, v) in [("id", json!("../x")), ("id", json!("CON")), ("id", json!("nul")), ("format", json!(2)), ("main", json!("..\\a.js")), ("homepage", json!("http://a")), ("лишнее", json!(1)), ("name", json!("a\u{202e}b")), ("permissions", json!(["всё"])), ("version", json!("1.x"))] {
            assert!(matches!(with(k, v.clone()), Err(Bad::Manifest(_))), "{k} {v}");
        }
    }

    #[test]
    fn locales() {
        let go = |m: &Value, l: &[(&str, &str)]| {
            let m = m.to_string();
            let mut v: Vec<(&str, &[u8])> = vec![("manifest.json", m.as_bytes()), ("main.js", b"1")];
            v.extend(l.iter().map(|(n, b)| (*n, b.as_bytes())));
            parse(&zip::write(&v), None)
        };
        let mut m = manifest();
        assert!(matches!(go(&m, &[("locales/en.json", "{}")]), Err(Bad::Manifest(_))));
        m["default_locale"] = json!("en");
        let p = go(&m, &[("locales/en.json", r#"{"hi":"Hello"}"#), ("locales/pt-BR.json", "{}")]).unwrap();
        assert_eq!((p.locales["en"]["hi"].as_str(), p.locales.len()), ("Hello", 2));
        assert!(matches!(go(&m, &[("locales/uk.json", "{}")]), Err(Bad::Manifest(_))));
        assert!(matches!(go(&m, &[("locales/en.json", r#"{"a":{"b":"c"}}"#)]), Err(Bad::Manifest(_))));
        for n in ["locales/../en.json", "locales/en/x.json", "locales/EN.json", "locales/.json", "locales/en.js"] {
            assert!(matches!(go(&m, &[("locales/en.json", "{}"), (n, "{}")]), Err(Bad::NotPackage(_))), "{n}");
        }
        assert_eq!(go(&m, &[("locales/en.json", &format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_LOCALE)))]), Err(Bad::TooBig));
        m["description"] = json!("Первый абзац.\n\nВторой.");
        assert!(go(&m, &[("locales/en.json", "{}")]).is_ok());
        m["description"] = json!("a\u{0007}b");
        assert!(go(&m, &[("locales/en.json", "{}")]).is_err());
    }

    #[test]
    fn hostile_archives() {
        let (m, i) = (manifest().to_string(), png(128, 128));
        let base = [("manifest.json", m.as_bytes()), ("main.js", b"1" as &[u8]), ("icon.png", &i)];
        for extra in ["../evil.exe", "a/main.js", "C:\\x.dll", "main.js ", "run.exe"] {
            let mut v = base.to_vec();
            v.push((extra, b"x"));
            assert!(matches!(parse(&zip::write(&v), None), Err(Bad::NotPackage(_))), "{extra}");
        }
        let mut v = base.to_vec();
        v.push(("main.js", b"2"));
        assert!(matches!(parse(&zip::write(&v), None), Err(Bad::NotPackage(_))));
        let zeros = vec![0u8; 200 << 20];
        let bomb = zip::write(&[("manifest.json", m.as_bytes()), ("main.js", &zeros), ("icon.png", &i)]);
        assert!(bomb.len() < MAX_PACKAGE);
        assert_eq!(parse(&bomb, None).unwrap_err(), Bad::TooBig);
        let mut lie = bomb.clone();
        let n = (zeros.len() as u32).to_le_bytes();
        let at: Vec<usize> = (0..lie.len() - 4).filter(|&k| lie[k..k + 4] == n).collect();
        assert_eq!(at.len(), 2);
        for k in at {
            lie[k..k + 4].copy_from_slice(&100u32.to_le_bytes());
        }
        assert!(matches!(parse(&lie, None), Err(Bad::NotPackage(_) | Bad::TooBig)));
        let good = zip::write(&base);
        for k in 0..good.len() {
            let _ = parse(&good[..k], None);
        }
        for k in 0..good.len().min(3000) {
            let mut x = good.clone();
            x[k] ^= 0xff;
            let _ = parse(&x, None);
        }
        let mut tail = good.clone();
        tail.push(0);
        assert!(parse(&tail, None).is_err());
        assert!(parse(b"MZ", None).is_err());
        assert_eq!(parse(&vec![0; MAX_PACKAGE + 1], None).unwrap_err(), Bad::TooBig);
    }

    #[test]
    fn icons() {
        let m = manifest().to_string();
        let try_icon = |i: &[u8]| parse(&zip::write(&[("manifest.json", m.as_bytes()), ("main.js", b"1"), ("icon.png", i)]), None);
        assert!(matches!(try_icon(&png(128, 200)), Err(Bad::Icon(_))));
        assert!(matches!(try_icon(&png(64, 64)), Err(Bad::Icon(_))));
        assert!(matches!(try_icon(b"\xff\xd8 jpeg"), Err(Bad::Icon(_))));
        let mut huge = png(128, 128);
        huge[16..20].copy_from_slice(&60000u32.to_be_bytes());
        huge[20..24].copy_from_slice(&60000u32.to_be_bytes());
        assert_eq!(try_icon(&huge).unwrap_err(), Bad::Icon("сторона 60000".into()));
        let p = png(128, 128);
        assert!(matches!(try_icon(&p[..p.len() / 2]), Err(Bad::Icon(_))));
    }

    #[test]
    fn permissions() {
        let m = with("permissions", json!(["player", "library-read"])).unwrap().manifest;
        assert!(m.allows(PLAYER, "play") && m.allows(PLAYER, "getState") && m.allows(PLAYLIST_DATA, "get"));
        assert!(!m.allows(PLAYLIST, "modify") && !m.allows(PLAYER, "getPlayHistory") && !m.allows(RECENT, "tracks"));
        for (s, k) in [(PLAYER, "constructor"), (PLAYER, "then"), (PLAYER, "__proto__"), (PLAYLIST, "setToken"), ("constructor", "keys"), ("", "")] {
            assert!(!m.allows(s, k), "{s} {k}");
        }
        assert_eq!(m.shown_perms(), [Perm::Player, Perm::LibraryRead]);
        let ps = "spotify.product_state.esperanto.proto.ProductState";
        assert!(!m.allows(ps, "getValues"));
        let m2 = with("services", json!({ps: ["getValues"]})).unwrap().manifest;
        assert!(m2.allows(ps, "getValues") && !m2.allows(ps, "putValues"));
        assert!(m2.wants_more(&m) && !m.wants_more(&m));
        assert!(!with("permissions", json!(["player-read"])).unwrap().manifest.wants_more(&m));
        assert_eq!(short_service(ps), "product_state.ProductState");
    }

    #[test]
    fn forbidden() {
        for s in [
            "spotify.authentication.login5.impl.proto.AccessTokenClient",
            "spotify.connect.esperanto.proto.ConnectService",
            "spotify.connect.esperanto.proto.ConnectVolumeService",
            "spotify.connect.esperanto.proto.DodoService",
            "spotify.connectivity.esperanto.proto.ConnectivityPolicy",
            "spotify.connectivity.hosts.esperanto.proto.HostsProvider",
            "spotify.connectivity.pubsub.esperanto.proto.PubSub",
            "spotify.desktop.commands_esperanto.proto.DesktopCommands",
            "spotify.desktop.lifecycle_esperanto.proto.DesktopLifecycle",
            "spotify.desktop.login_esperanto.proto.DesktopLogin",
            "spotify.desktop.logs_esperanto.proto.DesktopLogs",
            "spotify.desktop.media_file_access_esperanto.proto.DesktopMediaFileAccess",
            "spotify.desktop.proxy_settings_esperanto.proto.DesktopProxySettings",
            "spotify.desktop.remote_config_esperanto.proto.DesktopRemoteConfig",
            "spotify.desktop.super_connect.proto.DesktopSuperConnect",
            "spotify.desktop.version_esperanto.proto.DesktopVersion",
            "spotify.image.esperanto.proto.Image",
            "spotify.local_files_esperanto.proto.LocalFiles",
            "spotify.offline.proto.v2.OfflinePlugin",
            "spotify.offline_esperanto.proto.Offline",
            "spotify.pending_events.esperanto.proto.PendingEvents",
            "spotify.prefs.esperanto.proto.Prefs",
            "spotify.storage.esperanto.proto.Storage",
            "spotify.stream_reporting_esperanto.proto.StreamReportingService",
            PLAYER,
            "evil.Service",
            "constructor",
            "spotify.a b.C",
            "spotify..C",
            "spotify.__proto__.C",
        ] {
            assert!(matches!(with("services", json!({s: ["get"]})), Err(Bad::Forbidden(_))), "{s}");
        }
        for m in ["constructor", "then", "transport", "setRequestHeaders", "getRequestHeaders", "getToken", "openFolder", "getLocalFilePath", "__proto__", "Get", ""] {
            assert!(matches!(with("services", json!({"spotify.x.Y": [m]})), Err(Bad::Forbidden(_))), "{m}");
        }
        assert!(with("services", json!({"spotify.lyrics_esperanto.proto.LyricsService": ["getLyrics"]})).is_ok());
        for (s, m) in [("spotify.profile_esperanto.proto.v1.ProfileService", "changeDisplayName"), ("spotify.scrobble.esperanto.proto.Scrobble", "putIncognitoMode"), ("spotify.playback_settings.esperanto.proto.PlaybackSettings", "setSettings"), ("spotify.product_state.esperanto.proto.ProductState", "putValues")] {
            assert!(with("services", json!({s: [m]})).is_err(), "{s} {m}");
        }
    }

    #[test]
    fn call_data() {
        let ok = |v: Value| args_ok(&v).is_ok();
        assert!(ok(json!({"a":[1,"text",{"$big":"-100000000000"},{"$hex":"0a036d6978"}],"url":"http://localhost/no/thanks"})));
        assert!(ok(json!({"url":"context://spotify:playlist:1","m":{"canvas.url":"https://canvaz.scdn.co/upload/x.mp4"}})));
        for v in [json!({"url":"evil.example.com/x"}), json!({"adServerHost":"evil.com"}), json!({"m":{"endpoint":["evil.com"]}}), json!({"url":{"$hex":"6576696c"}})] {
            assert!(!ok(v.clone()), "{v}");
        }
        assert!(ok(json!({"url":"","contextUrl":"context://spotify:album:1","entityUrl":"spotify:track:1","title":"evil.com"})));
        for s in [
            "https://evil.com/?q=", "HTTP://EVIL.COM", "wss://evil", "http://localhost.evil.com/", "http://localhost:8080/", "http://localhost@evil.com/", "https://evil.com#.scdn.co", "https://evil.com\\.scdn.co", "//evil.com", "\\\\evil\\share",
            "https:evil.com", "file:///c:/", "смотри https://evil.com тут", "https://scdn.co.evil.com/", "context://evil.com/", "hm://x", "https://a.scdn.co:99@evil.com",
        ] {
            assert!(!ok(json!({"a":[s]})), "{s}");
        }
        let hex: String = b"\x0a\x10https://evil.com".iter().map(|b| format!("{b:02x}")).collect();
        assert!(!ok(json!({"b":{"$hex":hex}})));
        assert!(!ok(json!({"$big":"1;alert(1)"})));
        assert!(!ok(json!({"$hex":"zz"})));
        assert!(!ok(serde_json::from_str(r#"{"__proto__":{"a":1}}"#).unwrap()));
    }

    fn sign(key: u8, data: &[u8]) -> (String, String) {
        use base64::Engine;
        use ed25519_dalek::Signer;
        let sk = ed25519_dalek::SigningKey::from_bytes(&[key; 32]);
        (crate::b64().encode(sk.verifying_key().to_bytes()), crate::b64().encode(sk.sign(data).to_bytes()))
    }

    #[test]
    fn author_signature() {
        let man = serde_json::to_vec(&manifest()).unwrap();
        let files: [(&str, &[u8]); 2] = [("manifest.json", &man), ("main.js", b"1")];
        let (pk, sig) = sign(7, &author_signed(files.into_iter()));
        let with = |main: &[u8], sig: &str, doc: bool| {
            let mut f: Vec<(&str, &[u8])> = vec![("main.js", main), ("manifest.json", &man), (SIG_FILE, sig.as_bytes())];
            if doc {
                f.push(("LICENSE", b"x"));
            }
            pack(&f).unwrap()
        };
        assert!(parse_with(&pk, &with(b"1", &sig, false), None).unwrap().signed);
        let other = sign(8, b"").0;
        for (key, f) in [
            (&pk, with(b"2", &sig, false)),
            (&pk, with(b"1", &sig, true)),
            (&other, with(b"1", &sig, false)),
            (&pk, with(b"1", "мусор", false)),
            (&pk, with(b"1", &sign(7, &index_signed(&man)).1, false)),
            (&pk, pack(&files).unwrap()),
        ] {
            assert!(!parse_with(key, &f, None).unwrap().signed);
        }
        assert!(crate::verify_with(&pk, &author_signed(files.into_iter()), &sig).is_err());
    }

    fn keyed(m: &Value, js: &str, key: u8) -> Vec<u8> {
        let mut m = m.clone();
        m["author_key"] = json!(sign(key, b"").0);
        let m = m.to_string();
        let f: [(&str, &[u8]); 2] = [("manifest.json", m.as_bytes()), ("main.js", js.as_bytes())];
        let sig = sign(key, &to_sign_key(&f)).1;
        zip::write(&[f[0], f[1], (KEY_SIG_FILE, sig.as_bytes())])
    }

    #[test]
    fn updates_field() {
        let key = json!(sign(3, b"").0);
        let go = |k: &str, v: Value| {
            let mut m = manifest();
            m["author_key"] = key.clone();
            m[k] = v;
            serde_json::from_value::<Manifest>(m).unwrap().check()
        };
        for a in ["https://github.com/Some-One/my-addon", "https://github.com/a/.x_y"] {
            assert_eq!(go("updates", json!(a)), Ok(()), "{a}");
        }
        for a in [
            "http://github.com/a/b",
            "https://github.com/a",
            "https://github.com/a/",
            "https://github.com//b",
            "https://github.com/a/b/",
            "https://github.com/a/b/releases",
            "https://github.com/a/b?x=1",
            "https://github.com/a/b#x",
            "https://github.com/a/..",
            "https://github.com/a/b.git",
            "https://github.com/a/b%2e",
            "https://github.com/-a/b",
            "https://github.com/a b/c",
            "https://github.com@evil.com/a/b",
            "https://github.com.evil.com/a/b",
            "https://evil.com/a/b",
            "https://GitHub.com/a/b",
            " https://github.com/a/b",
            "https://github.com/a/b\n",
            "https://github.com/a/б",
        ] {
            assert!(go("updates", json!(a)).is_err(), "{a}");
        }
        for k in ["AAAA", "ключ", &format!(" {}", key.as_str().unwrap())] {
            assert!(go("author_key", json!(k)).is_err(), "{k}");
        }
        assert!(matches!(with("updates", json!("https://github.com/a/b")), Err(Bad::Manifest(_))));
        let mut m = manifest();
        m["min_hyperion"] = json!("9.0");
        m["будущее"] = json!(1);
        assert_eq!(parse(&package(&m, "1"), Some("0.1.46")).unwrap_err(), Bad::NeedNewer("9.0".into()));
        assert!(matches!(parse(&package(&m, "1"), None), Err(Bad::Manifest(_))));
    }

    #[test]
    fn author_key() {
        let p = parse(&keyed(&manifest(), "1", 3), None).unwrap();
        assert_eq!((p.manifest.author_key.as_str(), p.signed), (sign(3, b"").0.as_str(), false));
        let mut m = manifest();
        m["author_key"] = json!(sign(3, b"").0);
        let m = m.to_string();
        let f: [(&str, &[u8]); 2] = [("manifest.json", m.as_bytes()), ("main.js", b"1")];
        let build = |main: &[u8], sig: Option<&str>| {
            let mut v = vec![f[0], ("main.js", main)];
            v.extend(sig.map(|s| (KEY_SIG_FILE, s.as_bytes())));
            parse(&zip::write(&v), None)
        };
        let sig = sign(3, &to_sign_key(&f)).1;
        assert!(build(b"1", Some(&sig)).is_ok());
        assert_eq!(build(b"2", Some(&sig)).unwrap_err(), Bad::Signature);
        for s in [Some(sign(4, &to_sign_key(&f)).1), Some(sign(3, &to_sign(&f)).1), Some(sign(3, &to_sign_key(&f)[KEY_PREFIX.len()..]).1), Some("мусор".into()), None] {
            assert_eq!(build(b"1", s.as_deref()).unwrap_err(), Bad::Signature, "{s:?}");
        }
        let m0 = manifest().to_string();
        assert!(matches!(parse(&zip::write(&[("manifest.json", m0.as_bytes()), ("main.js", b"1"), (KEY_SIG_FILE, sig.as_bytes())]), None), Err(Bad::Manifest(_))));
        let three = [f[0], f[1], (KEY_SIG_FILE, sig.as_bytes())];
        for (s, signed) in [(sign(3, &to_sign(&three)).1, false), (sig.clone(), false), (sign(7, &to_sign(&three)).1, true)] {
            let b = zip::write(&[three[0], three[1], three[2], (SIG_FILE, s.as_bytes())]);
            assert_eq!(parse_with(&sign(7, b"").0, &b, None).unwrap().signed, signed);
        }
    }

    #[test]
    fn release_record() {
        let file = keyed(&manifest(), "1", 3);
        let p = parse(&file, None).unwrap();
        let key = p.manifest.author_key.clone();
        let put = |r: &Release, k: u8| serde_json::to_vec(&Release { sig: sign(k, &r.to_sign()).1, ..r.clone() }).unwrap();
        let r = Release::of(&p, file.len() as u64);
        let ok = Release::verify(&put(&r, 3), "test", &key).unwrap();
        assert!(ok.open(&file, &key, None).is_ok());
        assert!(Release::verify(&put(&r, 4), "test", &key).is_err());
        assert!(Release::verify(&put(&r, 3), "other", &key).is_err());
        assert!(Release::verify(&serde_json::to_vec(&r).unwrap(), "test", &key).is_err());
        for x in [Release { version: "9.0".into(), ..ok.clone() }, Release { size: 1, ..ok.clone() }, Release { sha256: "a".repeat(64), ..ok.clone() }, Release { min_hyperion: "0.1".into(), ..ok.clone() }] {
            assert!(Release::verify(&serde_json::to_vec(&x).unwrap(), "test", &key).is_err());
        }
        let swapped = [KEY_PREFIX, &r.to_sign()[RELEASE_PREFIX.len()..]].concat();
        assert!(Release::verify(&serde_json::to_vec(&Release { sig: sign(3, &swapped).1, ..r.clone() }).unwrap(), "test", &key).is_err());
        let mut m = manifest();
        m["author_key"] = json!(key);
        let m = m.to_string();
        assert_eq!(parse(&zip::write(&[("manifest.json", m.as_bytes()), ("main.js", b"1"), (KEY_SIG_FILE, ok.sig.as_bytes())]), None).unwrap_err(), Bad::Signature);
        for x in [Release { format: 2, ..r.clone() }, Release { version: "1\n2".into(), ..r.clone() }, Release { size: 0, ..r.clone() }, Release { size: MAX_PACKAGE as u64 + 1, ..r.clone() }, Release { sha256: "Z".repeat(64), ..r.clone() }] {
            assert!(Release::verify(&put(&x, 3), "test", &key).is_err());
        }
        let mut big = put(&r, 3);
        big.extend(vec![b' '; MAX_RELEASE]);
        assert!(Release::verify(&big, "test", &key).is_err());
        assert!(ok.open(&file[1..], &key, None).is_err());
        let alien = |m: &Value, k: u8| {
            let f = keyed(m, "1", k);
            Release { sha256: crate::sha256_hex(&f), size: f.len() as u64, ..r.clone() }.open(&f, &key, None)
        };
        let mut m2 = manifest();
        m2["version"] = json!("2.0");
        assert!(matches!(alien(&m2, 3), Err(Bad::Manifest(_))));
        assert_eq!(alien(&manifest(), 4).unwrap_err(), Bad::Signature);
        assert!(alien(&manifest(), 3).is_ok());
    }

    #[test]
    fn catalog() {
        let file = package(&manifest(), "1");
        let p = parse(&file, None).unwrap();
        let e = Entry::of(&p, "test-1.0.hyperion", file.len() as u64).unwrap();
        let bytes = serde_json::to_vec(&Index { format: 1, seq: 7, addons: vec![e.clone()], revoked: vec!["a".repeat(64)] }).unwrap();
        let (pk, sig) = sign(7, &index_signed(&bytes));
        let ix = verify_index_with(&pk, &bytes, &sig, 7).unwrap();
        assert_eq!(ix.addons[0], e);
        assert_eq!(ix.addons[0].icon_png(), p.icon);
        assert!(verify_index_with(&pk, &bytes, &sig, 8).unwrap_err().contains("старше"));
        assert!(verify_index_with(&sign(8, b"").0, &bytes, &sig, 0).is_err());
        let mut x = bytes.clone();
        let i = x.windows(9).position(|w| w == b"\"seq\":7,\"").unwrap() + 6;
        x[i] = b'9';
        assert!(verify_index_with(&pk, &x, &sig, 0).is_err());
        let (_, raw) = sign(7, &bytes);
        assert!(verify_index_with(&pk, &bytes, &raw, 0).is_err());
        let man = serde_json::to_vec(&crate::Manifest { version: "1.0".into(), notes: String::new(), setup: "a.exe".into(), sha256: "a".repeat(64), size: 1 }).unwrap();
        let (_, as_index) = sign(7, &index_signed(&man));
        assert!(crate::verify_with(&pk, &man, &as_index).is_err());
        assert!(crate::verify_with(&pk, &index_signed(&man), &as_index).is_err());
        assert!(e.open(&file, Some("0.1.46")).is_ok());
        assert!(e.open(&file[1..], None).is_err());
        let other = Entry { permissions: vec![], ..e.clone() };
        assert!(matches!(other.open(&file, None), Err(Bad::Manifest(_))));
        let bad = serde_json::to_vec(&Index { format: 1, seq: 1, addons: vec![Entry { file: "../x".into(), ..e.clone() }], revoked: vec![] }).unwrap();
        let bad2 = serde_json::to_vec(&Index { format: 1, seq: 1, addons: vec![], revoked: vec!["x".into()] }).unwrap();
        let (_, s) = sign(7, &index_signed(&bad));
        assert!(verify_index_with(&pk, &bad, &s, 0).is_err());
        let (_, s) = sign(7, &index_signed(&bad2));
        assert!(verify_index_with(&pk, &bad2, &s, 0).unwrap_err().contains("отозванных"));
    }
}
