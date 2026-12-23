// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::data::{CardD, RowD};
use crate::tr;
use serde::{Deserialize, Serialize};

pub const MAX: usize = 24;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub uri: String,
    pub title: String,
    pub sub: String,
    pub img: String,
    #[serde(default)]
    pub round: bool,
}

impl Item {
    pub fn card(&self) -> CardD {
        CardD { uri: self.uri.clone(), title: self.title.clone(), subtitle: relabel(&self.uri, &self.sub), img: self.img.clone(), round: self.round, ..Default::default() }
    }
}

fn relabel(uri: &str, sub: &str) -> String {
    let kinds = ["Трек", "Альбом", "Плейлист", "Исполнитель", "Профиль"];
    for k in kinds.iter().flat_map(|k| crate::i18n::all(k)) {
        if sub == k {
            return self::sub(uri, "");
        }
        if let Some(rest) = sub.strip_prefix(&format!("{k}, ")) {
            return self::sub(uri, rest);
        }
    }
    sub.to_string()
}

fn sub(uri: &str, under: &str) -> String {
    let kind = match uri.split(':').nth(1).unwrap_or("") {
        "track" => tr!("Трек"),
        "album" => tr!("Альбом"),
        "playlist" => tr!("Плейлист"),
        "artist" => return tr!("Исполнитель"),
        "user" => return tr!("Профиль"),
        _ => return under.to_string(),
    };
    if under.is_empty() {
        kind
    } else {
        format!("{kind}, {under}")
    }
}

pub fn from_row(r: &RowD) -> Item {
    Item { uri: r.uri.clone(), title: r.title.clone(), sub: sub(&r.uri, &r.artists), img: r.img.clone(), round: false }
}

pub fn from_card(c: &CardD) -> Item {
    Item { uri: c.uri.clone(), title: c.title.clone(), sub: sub(&c.uri, &c.subtitle), img: c.img.clone(), round: c.round }
}

pub fn note(list: &mut Vec<Item>, it: Item) {
    list.retain(|x| x.uri != it.uri);
    list.insert(0, it);
    list.truncate(MAX);
}

fn path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hyperion").join("recent-search.json"))
}

pub fn load() -> Vec<Item> {
    let Some(p) = path() else { return Vec::new() };
    let mut v: Vec<Item> = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    v.retain(|x| !x.uri.is_empty());
    v.truncate(MAX);
    v
}

pub fn save(list: &[Item]) {
    let Some(p) = path() else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec(list) {
        let part = p.with_extension("part");
        if std::fs::write(&part, b).is_ok() {
            let _ = std::fs::rename(&part, &p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(uri: &str) -> Item {
        Item { uri: uri.into(), title: uri.into(), ..Default::default() }
    }

    #[test]
    fn note_moves_to_front_and_caps() {
        let mut l = vec![it("a"), it("b"), it("c")];
        note(&mut l, it("c"));
        assert_eq!(l.iter().map(|x| x.uri.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
        for i in 0..MAX + 5 {
            note(&mut l, it(&format!("x{i}")));
        }
        assert_eq!(l.len(), MAX);
        assert_eq!(l[0].uri, format!("x{}", MAX + 4));
    }

    #[test]
    fn subtitles() {
        assert_eq!(sub("spotify:track:1", "Downfvll, Kordhell"), "Трек, Downfvll, Kordhell");
        assert_eq!(sub("spotify:album:1", "Pouya"), "Альбом, Pouya");
        assert_eq!(sub("spotify:playlist:1", ""), "Плейлист");
        assert_eq!(sub("spotify:artist:1", "Исполнитель"), "Исполнитель");
        assert_eq!(sub("spotify:user:x", "Профиль"), "Профиль");
        let r = RowD { uri: "spotify:track:9".into(), title: "Sahara".into(), artists: "Hensonn".into(), img: "spotify:image:ab".into(), ..Default::default() };
        let i = from_row(&r);
        assert_eq!((i.sub.as_str(), i.round, i.img.as_str()), ("Трек, Hensonn", false, "spotify:image:ab"));
    }
}
